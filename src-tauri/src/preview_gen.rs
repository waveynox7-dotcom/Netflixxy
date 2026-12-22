use crate::ffmpeg::{get_ffmpeg_path, low_priority_hidden_command};
use crate::models::LibraryData;
use crate::store;
use once_cell::sync::Lazy;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::fs;
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::Mutex;

#[derive(Debug, Clone)]
struct PreviewJob {
    id: String,
    file_path: String,
}

struct QueueState {
    queue: VecDeque<PreviewJob>,
    is_processing: bool,
    is_paused_for_playback: bool,
    current_video_id: Option<String>,
    current_pid: Option<u32>,
    current_child: Option<Child>,
}

static STATE: Lazy<Mutex<QueueState>> = Lazy::new(|| {
    Mutex::new(QueueState {
        queue: VecDeque::new(),
        is_processing: false,
        is_paused_for_playback: false,
        current_video_id: None,
        current_pid: None,
        current_child: None,
    })
});

pub fn current_video_id() -> Option<String> {
    STATE.lock().unwrap().current_video_id.clone()
}

pub fn clean_old_preview_cache() {
    let dir = &store::get_paths().previews_cache_dir;
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                let manifest = p.join("manifest.json");
                let mut valid = false;
                if let Ok(raw) = fs::read_to_string(&manifest) {
                    if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                        if v.get("width").and_then(|x| x.as_i64()) == Some(480)
                            && v.get("interval").and_then(|x| x.as_i64()) == Some(5)
                        {
                            valid = true;
                        }
                    }
                }
                if !valid {
                    let _ = fs::remove_dir_all(p);
                }
            }
        }
    }
}

pub fn has_preview_frames(video_id: &str) -> bool {
    if video_id.is_empty() {
        return false;
    }
    let video_dir = store::get_paths().previews_cache_dir.join(video_id);
    let manifest_path = video_dir.join("manifest.json");
    let first_frame = video_dir.join("00001.jpg");
    if !manifest_path.exists() || !first_frame.exists() {
        return false;
    }
    if let Ok(raw) = fs::read_to_string(&manifest_path) {
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            return v.get("width").and_then(|x| x.as_i64()) == Some(480)
                && v.get("interval").and_then(|x| x.as_i64()) == Some(5);
        }
    }
    false
}

pub fn enqueue_library(lib: &LibraryData) {
    if crate::cache_cleaner::is_previews_over_budget() {
        return;
    }
    let mut items = Vec::new();
    for m in &lib.movies {
        items.push(PreviewJob {
            id: m.id.clone(),
            file_path: m.file_path.clone(),
        });
    }
    for s in &lib.series {
        for eps in s.seasons.values() {
            for ep in eps {
                items.push(PreviewJob {
                    id: ep.id.clone(),
                    file_path: ep.file_path.clone(),
                });
            }
        }
    }
    for a in &lib.anime {
        for eps in a.seasons.values() {
            for ep in eps {
                items.push(PreviewJob {
                    id: ep.id.clone(),
                    file_path: ep.file_path.clone(),
                });
            }
        }
    }

    let should_start = {
        let mut st = STATE.lock().unwrap();
        for job in items {
            if job.id.is_empty() || job.file_path.is_empty() || has_preview_frames(&job.id) {
                continue;
            }
            if !st.queue.iter().any(|q| q.id == job.id) {
                st.queue.push_back(job);
            }
        }
        !st.is_processing && !st.is_paused_for_playback && !st.queue.is_empty()
    };

    if should_start {
        spawn_worker();
    }
}

pub fn pause_for_playback() {
    let child_opt = {
        let mut st = STATE.lock().unwrap();
        st.is_paused_for_playback = true;
        st.current_video_id = None;
        st.current_pid = None;
        st.current_child.take()
    };
    if let Some(mut c) = child_opt {
        let _ = c.kill();
        let _ = c.wait();
    }
}

pub fn resume_after_playback() {
    let should_start = {
        let mut st = STATE.lock().unwrap();
        st.is_paused_for_playback = false;
        !st.is_processing && !st.queue.is_empty()
    };
    if should_start {
        spawn_worker();
    }
}

fn spawn_worker() {
    std::thread::spawn(|| loop {
        let job_opt = {
            let mut st = STATE.lock().unwrap();
            if st.is_paused_for_playback || st.is_processing {
                None
            } else if let Some(job) = st.queue.pop_front() {
                st.is_processing = true;
                Some(job)
            } else {
                None
            }
        };

        let Some(job) = job_opt else {
            break;
        };

        if Path::new(&job.file_path).exists() && !has_preview_frames(&job.id) {
            if crate::cache_cleaner::is_previews_over_budget() {
                let mut st = STATE.lock().unwrap();
                st.is_processing = false;
                st.current_video_id = None;
                st.queue.clear();
                break;
            }
            let video_dir = store::get_paths().previews_cache_dir.join(&job.id);
            let _ = fs::create_dir_all(&video_dir);
            let output_pattern = video_dir.join("%05d.jpg").to_string_lossy().to_string();
            let manifest_path = video_dir.join("manifest.json");

            let spawn_res = low_priority_hidden_command(&get_ffmpeg_path())
                .args([
                    "-y",
                    "-threads",
                    "2",
                    "-i",
                    &job.file_path,
                    "-vf",
                    "fps=1/5,scale=480:-2",
                    "-q:v",
                    "2",
                    &output_pattern,
                ])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();

            if let Ok(mut child) = spawn_res {
                let pid = child.id();
                {
                    let mut st = STATE.lock().unwrap();
                    if st.is_paused_for_playback {
                        let _ = child.kill();
                    } else {
                        st.current_video_id = Some(job.id.clone());
                        st.current_pid = Some(pid);
                        st.current_child = Some(child);
                    }
                }

                // Wait without holding mutex forever
                loop {
                    let done = {
                        let mut st = STATE.lock().unwrap();
                        if st.is_paused_for_playback {
                            if let Some(mut c) = st.current_child.take() {
                                let _ = c.kill();
                                let _ = c.wait();
                            }
                            st.current_video_id = None;
                            st.current_pid = None;
                            Some(false)
                        } else if let Some(c) = st.current_child.as_mut() {
                            match c.try_wait() {
                                Ok(Some(status)) => {
                                    st.current_child = None;
                                    st.current_video_id = None;
                                    st.current_pid = None;
                                    Some(status.success())
                                }
                                Ok(None) => None,
                                Err(_) => {
                                    st.current_child = None;
                                    st.current_video_id = None;
                                    st.current_pid = None;
                                    Some(false)
                                }
                            }
                        } else {
                            st.current_video_id = None;
                            Some(false)
                        }
                    };

                    if let Some(ok) = done {
                        if ok {
                            let manifest = json!({
                                "videoId": job.id,
                                "filePath": job.file_path,
                                "width": 480,
                                "interval": 5,
                                "pattern": "%05d.jpg",
                                "createdAt": chrono::Utc::now().to_rfc3339()
                            });
                            if let Ok(s) = serde_json::to_string_pretty(&manifest) {
                                let _ = fs::write(&manifest_path, s);
                            }
                        }
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(250));
                }
            }
        }

        {
            let mut st = STATE.lock().unwrap();
            st.is_processing = false;
            if st.queue.is_empty() || st.is_paused_for_playback {
                break;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    });
}
