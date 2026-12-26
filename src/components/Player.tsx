import React, { useRef, useState, useEffect, useCallback, useMemo } from 'react';
import {
  Play,
  Pause,
  Maximize,
  Maximize2,
  Minimize,
  ArrowLeft,
  FastForward,
  SkipForward,
  Captions,
  FilePlus,
  ListVideo,
  X,
  Check,
  Clock,
  Sparkles,
  RotateCcw,
  RotateCw,
  PictureInPicture,
  Volume2
} from 'lucide-react';
import Hls from 'hls.js';
import logoPng from '../assets/logo.png';
import { SkipBadge } from './SkipBadge';
import { VolumeIcon } from './VolumeIcon';
import { CenterPopup, CenterPopupRef } from './CenterPopup';
import { EpisodeDeckOverlay } from './EpisodeDeckOverlay';
import { useMediaPlayer, formatMediaTime, formatSkipDelta } from '../hooks/useMediaPlayer';
import { MediaItem, SeriesItem, EpisodeItem, WatchProgress } from '../types/media';
import {
  findBestMatchingSubtitleTrack,
  loadMediaSubtitlePref,
  persistMediaSubtitlePref,
  loadCustomSubPaths,
  persistCustomSubPaths
} from '../utils/subtitles';

export interface AudioTrackInfo {
  index: number;
  audioIndex: number;
  codec: string;
  channels: number;
  layout: string;
  language: string;
  title: string;
  label: string;
}

export interface SubtitleTrackInfo {
  id: string;
  type: 'embedded' | 'external';
  streamIndex?: number;
  subIndex?: number;
  codec?: string;
  language?: string;
  title?: string;
  path?: string;
  isForced?: boolean;
  isCustom?: boolean;
  label: string;
  url: string;
}

function buildCustomSubTrack(subPath: string, videoPath: string): SubtitleTrackInfo {
  const fileName = subPath.split(/[\\/]/).pop() || 'Custom Subtitle';
  const ext = fileName.includes('.') ? (fileName.split('.').pop() || 'SRT').toUpperCase() : 'SRT';
  const baseName = fileName.replace(/\.[^.]+$/, '') || fileName;
  return {
    id: `custom_${subPath}`,
    type: 'external',
    path: subPath,
    codec: ext,
    title: fileName,
    label: baseName,
    isCustom: true,
    url: `http://127.0.0.1:39281/sub?file=${encodeURIComponent(subPath)}&video=${encodeURIComponent(videoPath)}`
  };
}

function loadSavedCustomSubTracks(videoPath: string): SubtitleTrackInfo[] {
  if (!videoPath) return [];
  try {
    const raw = localStorage.getItem(`custom_subs_${videoPath}`);
    if (!raw) return [];
    const paths = JSON.parse(raw);
    if (!Array.isArray(paths)) return [];
    return paths.filter((p) => typeof p === 'string' && p.trim().length > 0).map((p) => buildCustomSubTrack(p, videoPath));
  } catch {
    return [];
  }
}

function saveCustomSubTracks(videoPath: string, tracks: SubtitleTrackInfo[]): void {
  if (!videoPath) return;
  const paths = tracks.map((t) => t.path).filter((p): p is string => Boolean(p));
  persistCustomSubPaths(videoPath, paths);
}

export interface SubtitleCue {
  startTime: number;
  endTime: number;
  text: string;
}

export function parseVttCues(vttContent: string): SubtitleCue[] {
  const cues: SubtitleCue[] = [];
  if (!vttContent) return cues;
  const normalized = vttContent.replace(/\r\n/g, '\n').replace(/\r/g, '\n');
  const lines = normalized.split('\n');

  let i = 0;
  // Skip WEBVTT header and comment/style blocks before first cue
  while (i < lines.length) {
    if (lines[i].includes('-->')) break;
    i++;
  }

  const timeRegex = /(?:(\d+):)?(\d{2}):(\d{2})[.,](\d{3})\s+-->\s+(?:(\d+):)?(\d{2}):(\d{2})[.,](\d{3})/;

  while (i < lines.length) {
    const line = lines[i].trim();
    const match = line.match(timeRegex);
    if (match) {
      const h1 = match[1] ? parseInt(match[1], 10) : 0;
      const m1 = parseInt(match[2], 10);
      const s1 = parseInt(match[3], 10);
      const ms1 = parseInt(match[4], 10);
      const start = h1 * 3600 + m1 * 60 + s1 + ms1 / 1000;

      const h2 = match[5] ? parseInt(match[5], 10) : 0;
      const m2 = parseInt(match[6], 10);
      const s2 = parseInt(match[7], 10);
      const ms2 = parseInt(match[8], 10);
      const end = h2 * 3600 + m2 * 60 + s2 + ms2 / 1000;

      i++;
      const textLines: string[] = [];
      while (i < lines.length && lines[i].trim() !== '' && !lines[i].includes('-->')) {
        const cleanLine = lines[i].replace(/<[^>]+>/g, '').trim();
        if (cleanLine) {
          textLines.push(cleanLine);
        }
        i++;
      }
      const rawText = textLines.join('\n').trim();
      if (rawText) {
        cues.push({ startTime: start, endTime: end, text: rawText });
      }
    } else {
      i++;
    }
  }

  cues.sort((a, b) => a.startTime - b.startTime);
  return cues;
}

export function findActiveCue(
  cues: SubtitleCue[],
  currentTime: number,
  subDelay: number
): SubtitleCue | null {
  if (!cues || cues.length === 0) return null;
  // Apply saved delay once here: cue matches if start <= (currentTime - subDelay) < end
  const targetTime = currentTime - subDelay;
  if (targetTime < 0) return null;

  let low = 0;
  let high = cues.length - 1;

  while (low <= high) {
    const mid = (low + high) >> 1;
    const cue = cues[mid];
    if (cue.startTime <= targetTime && targetTime < cue.endTime) {
      let startIdx = mid;
      while (startIdx > 0 && cues[startIdx - 1].startTime <= targetTime && targetTime < cues[startIdx - 1].endTime) {
        startIdx--;
      }
      let endIdx = mid;
      while (endIdx < cues.length - 1 && cues[endIdx + 1].startTime <= targetTime && targetTime < cues[endIdx + 1].endTime) {
        endIdx++;
      }
      if (startIdx === endIdx) {
        return cue;
      }
      const combinedText = cues.slice(startIdx, endIdx + 1).map((c) => c.text).join('\n');
      return {
        startTime: cues[startIdx].startTime,
        endTime: Math.max(...cues.slice(startIdx, endIdx + 1).map((c) => c.endTime)),
        text: combinedText
      };
    }
    if (targetTime < cue.startTime) {
      high = mid - 1;
    } else {
      low = mid + 1;
    }
  }

  return null;
}

interface PlayerProps {
  item: MediaItem;
  episode?: EpisodeItem | null;
  progress?: WatchProgress | null;
  progressMap?: Record<string, WatchProgress>;
  onClose: () => void;
  onUpdateProgress: (filePath: string, current: number, total: number) => void;
  onNextEpisode?: () => void;
  onSelectEpisode?: (episode: EpisodeItem) => void;
  hasNextEpisode?: boolean;
  onOpenMiniPlayer?: (currentTime: number, isPlaying: boolean) => void;
  isSettingsOpen?: boolean;
}

export const Player: React.FC<PlayerProps> = ({
  item,
  episode,
  progress,
  progressMap = {},
  onClose,
  onUpdateProgress,
  onNextEpisode,
  onSelectEpisode,
  hasNextEpisode,
  onOpenMiniPlayer,
  isSettingsOpen = false
}) => {
  const currentFilePath = episode ? episode.filePath : (item as any).filePath;
  const isSeries = item.type === 'series' || Boolean((item as any).seasons);
  const mediaPrefKey = isSeries ? (item.id || item.title) : (item.id || currentFilePath || item.title);
  const autoPlayedRef = useRef(false);
  const [nextCountdown, setNextCountdown] = useState<number | null>(null);

  // Reset autoPlay flag and countdown when switching episode/file
  useEffect(() => {
    autoPlayedRef.current = false;
    setNextCountdown(null);
  }, [currentFilePath]);

  const [activePlayer, setActivePlayer] = useState<'main' | 'mini'>('main');
  const activePlayerRef = useRef<'main' | 'mini'>('main');
  activePlayerRef.current = activePlayer;

  const [isMiniMode, setIsMiniMode] = useState(false);
  const isMiniModeRef = useRef(false);
  isMiniModeRef.current = isMiniMode;
  const miniProgressFillRef = useRef<HTMLDivElement>(null);
  const miniTimeLabelRef = useRef<HTMLSpanElement>(null);

  const initialResume = progress && progress.currentTime > 5 && !progress.completed ? progress.currentTime : 0;
  const [streamStartOffset, setStreamStartOffset] = useState<number>(initialResume);
  const streamStartOffsetRef = useRef<number>(initialResume);
  streamStartOffsetRef.current = streamStartOffset;
  const seekDebounceRef = useRef<NodeJS.Timeout | null>(null);

  const [selectedAudioIndex, setSelectedAudioIndex] = useState<number>(0);
  const selectedAudioIndexRef = useRef<number>(0);
  selectedAudioIndexRef.current = selectedAudioIndex;

  const [mediaDetails, setMediaDetails] = useState<{
    duration: number;
    isDirectPlayable: boolean;
    vCodec: string;
    aCodec: string;
    audioTracks?: AudioTrackInfo[];
    subtitleTracks?: SubtitleTrackInfo[];
  } | null>(null);
  const mediaDetailsRef = useRef<any>(null);
  mediaDetailsRef.current = mediaDetails;

  const progressFillRef = useRef<HTMLDivElement>(null);
  const scrubberThumbRef = useRef<HTMLDivElement>(null);
  const timeLabelRef = useRef<HTMLSpanElement>(null);
  const rafIdRef = useRef<number | null>(null);
  const lastSavedSecRef = useRef<number>(-1);
  const pendingResumeRef = useRef<number>(initialResume);
  const hlsRef = useRef<Hls | null>(null);
  const dragTargetRef = useRef<number | null>(null);
  const lastLoadedFileRef = useRef<string | null>(null);

  const updateProgressDOM = useCallback((cur: number, dur: number) => {
    const pct = dur > 0 ? Math.min(100, Math.max(0, (cur / dur) * 100)) : 0;
    if (progressFillRef.current) {
      progressFillRef.current.style.width = `${pct}%`;
    }
    if (scrubberThumbRef.current) {
      scrubberThumbRef.current.style.left = `${pct}%`;
    }
    const label = `${formatMediaTime(cur, dur >= 3600)} / ${formatMediaTime(dur, dur >= 3600)}`;
    if (timeLabelRef.current) {
      timeLabelRef.current.textContent = label;
    }
    if (miniProgressFillRef.current) {
      miniProgressFillRef.current.style.width = `${pct}%`;
    }
    if (miniTimeLabelRef.current) {
      miniTimeLabelRef.current.textContent = label;
    }
  }, []);


  const centerPopupRef = useRef<CenterPopupRef>(null);

  const [subDelay, setSubDelay] = useState<number>(() => {
    try {
      const saved = localStorage.getItem(`subDelay_${currentFilePath}`);
      if (saved !== null) {
        return parseFloat(saved) || 0;
      }
    } catch {}
    return (progress as any)?.subDelay ?? 0;
  });
  const subDelayRef = useRef<number>(subDelay);
  subDelayRef.current = subDelay;

  // Custom subtitle cues state (sorted cues, binary search lookup, delay applied once)
  const [cues, setCues] = useState<SubtitleCue[]>([]);
  const [cuesLoaded, setCuesLoaded] = useState<boolean>(false);
  const [activeCue, setActiveCue] = useState<SubtitleCue | null>(null);
  const cuesRef = useRef<SubtitleCue[]>([]);
  cuesRef.current = cues;
  const activeCueRef = useRef<SubtitleCue | null>(null);

  const updateCueAtTime = useCallback((time: number) => {
    if (!cuesLoaded || cuesRef.current.length === 0) {
      if (activeCueRef.current !== null) {
        activeCueRef.current = null;
        setActiveCue(null);
      }
      return;
    }
    const cue = findActiveCue(cuesRef.current, time, subDelayRef.current);
    if (cue !== activeCueRef.current) {
      activeCueRef.current = cue;
      setActiveCue(cue);
    }
  }, [cuesLoaded]);

  const [delayPillText, setDelayPillText] = useState<string | null>(null);
  const delayPillTimerRef = useRef<NodeJS.Timeout | null>(null);

  const showDelayPill = useCallback((val: number) => {
    if (delayPillTimerRef.current) clearTimeout(delayPillTimerRef.current);
    const sign = val > 0 ? '+' : '';
    setDelayPillText(`Subtitle Delay: ${sign}${val.toFixed(1)} s`);
    delayPillTimerRef.current = setTimeout(() => {
      setDelayPillText(null);
    }, 1800);
  }, []);

  const [showControls, setShowControls] = useState(true);
  const [showSettings, setShowSettings] = useState(false);
  const [showEpisodesDrawer, setShowEpisodesDrawer] = useState(false);
  const controlsTimeoutRef = useRef<NodeJS.Timeout | null>(null);
  const lastPointerPosRef = useRef<{ x: number; y: number } | null>(null);

  // Controls auto-hide (3 seconds after last mouse movement, key press, or click, whether playing or paused)
  const resetControlsTimeout = useCallback(() => {
    if (isSettingsOpen) {
      setShowControls(true);
      if (controlsTimeoutRef.current) clearTimeout(controlsTimeoutRef.current);
      return;
    }
    setShowControls(true);
    if (controlsTimeoutRef.current) clearTimeout(controlsTimeoutRef.current);
    controlsTimeoutRef.current = setTimeout(() => {
      if (!showSettings && !showEpisodesDrawer && !isSettingsOpen) {
        setShowControls(false);
      }
    }, 3000);
  }, [showSettings, showEpisodesDrawer, isSettingsOpen]);

  const {
    videoRef,
    isPlaying,
    currentTime,
    duration,
    setDuration,
    setCurrentTime,
    volume,
    isMuted,
    isBuffering,
    centerFlash,
    volumeMeterActive,
    skipBadge,
    play,
    pause,
    togglePlay,
    setVolumeLevel,
    changeVolume,
    toggleMute,
    seekTo,
    skip,
    handleSeeking,
    handleWaiting,
    handleSeeked,
    handleCanPlay,
    handlePlaying: originalHandlePlaying,
    handlePause: originalHandlePause,
    handleTimeUpdate: hookTimeUpdate,
    handleEnded: hookEnded
  } = useMediaPlayer({
    initialVolume: 1.0,
    isPlayerActive: activePlayer === 'main',
    onFlashCallback: (flash) => {
      centerPopupRef.current?.trigger(flash);
    },
    onVolumeChangeCallback: (newVol, muted) => {
      (window as any).electronAPI?.syncVolume?.({ volume: newVol, isMuted: muted });
    },
    onTimeUpdateCallback: (cur, dur) => {
      if (activePlayerRef.current !== 'main') return;
      const actualDur = duration > 0 ? duration : (mediaDetailsRef.current?.duration || dur);

      // Update seek bar fill and time label directly through refs in requestAnimationFrame
      if (rafIdRef.current) cancelAnimationFrame(rafIdRef.current);
      rafIdRef.current = requestAnimationFrame(() => {
        updateProgressDOM(cur, actualDur);
      });

      if (pendingResumeRef.current > 5 && cur >= 5 && Math.abs(cur - pendingResumeRef.current) <= 5) {
        pendingResumeRef.current = 0;
      }

      // Periodic progress save to store every 15 seconds (pause/seek/close also save immediately)
      const secFloor = Math.floor(cur);
      const isWaitingInitialResume = pendingResumeRef.current > 5 && cur < 5;
      if (!isWaitingInitialResume && secFloor !== lastSavedSecRef.current && secFloor > 0 && secFloor % 15 === 0 && actualDur > 0) {
        lastSavedSecRef.current = secFloor;
        onUpdateProgress(currentFilePath, cur, actualDur);
      }

      // Next Episode Countdown: ONLY for series with next episode, and ONLY in the last 5 seconds (5 to 1)
      if (isSeries && hasNextEpisode && actualDur > 5) {
        const remaining = actualDur - cur;
        if (remaining <= 5 && remaining > 0) {
          const sec = Math.max(1, Math.min(5, Math.ceil(remaining)));
          setNextCountdown(sec);
        } else if (remaining <= 0) {
          if (!autoPlayedRef.current) {
            autoPlayedRef.current = true;
            setNextCountdown(null);
            if (onNextEpisode) onNextEpisode();
          }
        } else {
          setNextCountdown(null);
          autoPlayedRef.current = false;
        }
      } else {
        setNextCountdown(null);
      }
    },
    onSeekCallback: (targetSec) => {
      // Seek progress DOM update only - currentTime is already set cleanly once by useMediaPlayer
      if (videoRef.current) {
        const actualDur = duration > 0 ? duration : (mediaDetailsRef.current?.duration || 0);
        updateProgressDOM(targetSec, actualDur);
      }
      syncDiscordPresence(isPlaying, targetSec);
    },
    onEndedCallback: () => {
      if (activePlayerRef.current !== 'main') return;
      const dur = duration || (videoRef.current?.duration && isFinite(videoRef.current.duration) ? videoRef.current.duration : 0);
      onUpdateProgress(currentFilePath, dur, dur);
      if (isSeries && hasNextEpisode && onNextEpisode && !autoPlayedRef.current) {
        autoPlayedRef.current = true;
        setNextCountdown(null);
        onNextEpisode();
      }
    }
  });

  const syncDiscordPresence = useCallback((playing: boolean, cur?: number, dur?: number) => {
    try {
      const curTime = cur !== undefined ? cur : (videoRef.current?.currentTime || 0);
      const totalDur = dur !== undefined ? dur : (duration > 0 ? duration : (mediaDetailsRef.current?.duration || videoRef.current?.duration || 0));
      (window as any).electronAPI?.updateDiscordPresence?.({
        item,
        episode,
        isPlaying: playing,
        currentTime: curTime,
        duration: totalDur
      });
    } catch {}
  }, [item, episode, duration]);

  useEffect(() => {
    syncDiscordPresence(true);
    return () => {
      (window as any).electronAPI?.clearDiscordPresence?.();
    };
  }, [item, episode, syncDiscordPresence]);

  useEffect(() => {
    if (duration > 0) {
      syncDiscordPresence(isPlaying, videoRef.current?.currentTime || 0, duration);
    }
  }, [duration, isPlaying, syncDiscordPresence]);

  const handlePlaying = useCallback(() => {
    originalHandlePlaying();
    (window as any).electronAPI?.notifyPlaybackStatus?.('playing');
    syncDiscordPresence(true);
  }, [originalHandlePlaying, syncDiscordPresence]);

  const handlePause = useCallback(() => {
    originalHandlePause();
    if (activePlayerRef.current === 'main') {
      setShowControls(true);
      resetControlsTimeout();
    }
    if (videoRef.current && currentFilePath) {
      const cur = videoRef.current.currentTime;
      const dur = duration > 0 ? duration : (mediaDetailsRef.current?.duration || videoRef.current.duration || 0);
      if (dur > 0 && cur > 0 && !(pendingResumeRef.current > 5 && cur < 5)) {
        onUpdateProgress(currentFilePath, cur, dur);
      }
    }
    (window as any).electronAPI?.notifyPlaybackStatus?.('paused');
    syncDiscordPresence(false);
  }, [originalHandlePause, currentFilePath, duration, onUpdateProgress, resetControlsTimeout, syncDiscordPresence]);

  const handlePlayerClose = useCallback(() => {
    if (videoRef.current && currentFilePath) {
      const cur = videoRef.current.currentTime;
      const dur = duration > 0 ? duration : (mediaDetailsRef.current?.duration || videoRef.current.duration || 0);
      if (dur > 0 && cur > 0 && !(pendingResumeRef.current > 5 && cur < 5)) {
        onUpdateProgress(currentFilePath, cur, dur);
      }
    }
    if (isMiniModeRef.current) {
      isMiniModeRef.current = false;
      setIsMiniMode(false);
      (window as any).electronAPI?.closeMiniPlayer?.({ closePlayback: true });
    }
    (window as any).electronAPI?.notifyPlaybackStatus?.('stopped');
    (window as any).electronAPI?.clearDiscordPresence?.();
    document.body.style.overflow = '';
    document.documentElement.style.overflow = '';
    onClose();
  }, [currentFilePath, duration, onClose, onUpdateProgress]);

  // Ensure progress is always saved on unmount even if player is closed unexpectedly
  const currentFilePathRef = useRef(currentFilePath);
  currentFilePathRef.current = currentFilePath;
  const durationRef = useRef(duration);
  durationRef.current = duration;

  useEffect(() => {
    return () => {
      if (isMiniModeRef.current) {
        isMiniModeRef.current = false;
        (window as any).electronAPI?.closeMiniPlayer?.({ closePlayback: true });
      }
      const path = currentFilePathRef.current;
      const vid = videoRef.current;
      if (vid && path) {
        const cur = vid.currentTime;
        const dur = durationRef.current > 0 ? durationRef.current : (vid.duration || 0);
        if (dur > 0 && cur > 0 && !(pendingResumeRef.current > 5 && cur < 5)) {
          onUpdateProgress(path, cur, dur);
        }
      }
    };
  }, [onUpdateProgress]);

  const updateSubDelay = useCallback((newDelay: number) => {
    const rounded = Math.round(newDelay * 10) / 10;
    setSubDelay(rounded);
    subDelayRef.current = rounded;
    try {
      localStorage.setItem(`subDelay_${currentFilePath}`, rounded.toString());
    } catch {}
    if (videoRef.current && currentFilePath) {
      const cur = videoRef.current.currentTime;
      const dur = duration > 0 ? duration : (mediaDetailsRef.current?.duration || videoRef.current.duration || 0);
      onUpdateProgress(currentFilePath, cur, dur);
      updateCueAtTime(cur);
    }
    showDelayPill(rounded);
  }, [currentFilePath, duration, onUpdateProgress, showDelayPill, updateCueAtTime]);

  // Sync volume with electron store and other windows
  useEffect(() => {
    (window as any).electronAPI?.getSettings?.().then((sets: any) => {
      if (sets && typeof sets.volume === 'number') {
        setVolumeLevel(sets.volume, false);
      }
    });
    const unsub = (window as any).electronAPI?.onVolumeUpdate?.((data: any) => {
      if (data && typeof data.volume === 'number') {
        setVolumeLevel(data.volume, false);
      }
    });
    return () => {
      if (unsub) unsub();
    };
  }, []);

  const containerRef = useRef<HTMLDivElement>(null);
  const seekTrackRef = useRef<HTMLDivElement>(null);

  // Exact seek bar state
  const [isDraggingSeek, setIsDraggingSeek] = useState(false);
  const [isHoveringSeek, setIsHoveringSeek] = useState(false);
  const [hoverTime, setHoverTime] = useState<number | null>(null);
  const [hoverPosition, setHoverPosition] = useState<number>(0);



  // Instant 1-click in-place MiniPlayer handoff (keeps video & decoder alive with 0 re-buffering)
  const handleOpenMiniPlayer = useCallback(() => {
    if (isMiniModeRef.current) return;

    const video = videoRef.current;
    const wasPlaying = isPlaying || (video ? !video.paused : false);
    const curTime = video ? video.currentTime : currentTime;

    isMiniModeRef.current = true;
    setIsMiniMode(true);
    setShowSettings(false);
    setShowEpisodesDrawer(false);
    resetControlsTimeout();

    const payload = {
      filePath: currentFilePath,
      currentTime: curTime,
      isPlaying: wasPlaying,
      item,
      episode
    };
    if ((window as any).electronAPI?.openMiniPlayer) {
      (window as any).electronAPI.openMiniPlayer(payload);
    } else if (onOpenMiniPlayer) {
      onOpenMiniPlayer(curTime, wasPlaying);
    }
  }, [isPlaying, currentTime, resetControlsTimeout, onOpenMiniPlayer, currentFilePath, item, episode]);

  const handleExitMiniPlayer = useCallback(() => {
    if (!isMiniModeRef.current) return;
    const video = videoRef.current;
    const wasPlaying = isPlaying || (video ? !video.paused : false);
    isMiniModeRef.current = false;
    setIsMiniMode(false);
    resetControlsTimeout();
    (window as any).electronAPI?.closeMiniPlayer?.({ expand: true });
    if (wasPlaying && video) {
      setTimeout(() => {
        if (video.paused) video.play().catch(() => {});
      }, 90);
    }
  }, [isPlaying, resetControlsTimeout]);

  // Mini player handoff: handle global toggle (Ctrl+M / Right Alt) and restore events
  useEffect(() => {
    const unsubResume = (window as any).electronAPI?.onMiniCloseResume?.((data: any) => {
      if (data?.closePlayback) {
        handlePlayerClose();
        return;
      }
      isMiniModeRef.current = false;
      setIsMiniMode(false);
      setActivePlayer('main');
      activePlayerRef.current = 'main';
    });

    const unsubGlobalToggle = (window as any).electronAPI?.onGlobalToggleMini?.(() => {
      handleOpenMiniPlayer();
    });

    const unsubRequestClose = (window as any).electronAPI?.onRequestCloseMini?.(() => {
      handleExitMiniPlayer();
    });

    return () => {
      if (unsubResume) unsubResume();
      if (unsubGlobalToggle) unsubGlobalToggle();
      if (unsubRequestClose) unsubRequestClose();
    };
  }, [handleOpenMiniPlayer, handleExitMiniPlayer, handlePlayerClose]);

  // Lock root document scroll while player is open, restore when closed
  useEffect(() => {
    const originalBodyOverflow = document.body.style.overflow;
    const originalHtmlOverflow = document.documentElement.style.overflow;
    document.body.style.overflow = 'hidden';
    document.documentElement.style.overflow = 'hidden';

    return () => {
      document.body.style.overflow = originalBodyOverflow || '';
      document.documentElement.style.overflow = originalHtmlOverflow || '';
      if (seekDebounceRef.current) clearTimeout(seekDebounceRef.current);
    };
  }, []);

  const [isFullscreen, setIsFullscreen] = useState(false);

  // Modals & Panels
  const [settingsTab, setSettingsTab] = useState<'audio' | 'subtitles' | 'quality'>('audio');

  // Subtitle custom state
  const [selectedSubId, setSelectedSubId] = useState<string>('off');
  const [customSubTracks, setCustomSubTracks] = useState<SubtitleTrackInfo[]>(() =>
    loadSavedCustomSubTracks(currentFilePath)
  );
  const subFileInputRef = useRef<HTMLInputElement>(null);
  const [subFontSize, setSubFontSize] = useState<number>(22);
  const [subColor, setSubColor] = useState<string>('#ffffff');

  const allSubtitleTracks = useMemo(() => {
    const base = mediaDetails?.subtitleTracks || [];
    const seen = new Set(base.map((t) => (t.path ? t.path.toLowerCase() : t.id)));
    const extras = customSubTracks.filter((t) => !seen.has(t.path ? t.path.toLowerCase() : t.id));
    return [...base, ...extras];
  }, [mediaDetails?.subtitleTracks, customSubTracks]);

  useEffect(() => {
    setCustomSubTracks(loadSavedCustomSubTracks(currentFilePath));
  }, [currentFilePath]);

  const handleSelectSubtitle = useCallback((subId: string) => {
    setSelectedSubId(subId);
    if (mediaPrefKey) {
      if (subId === 'off') {
        persistMediaSubtitlePref(mediaPrefKey, { off: true });
      } else {
        const chosen = allSubtitleTracks.find((t: any) => t.id === subId);
        if (chosen) {
          persistMediaSubtitlePref(mediaPrefKey, {
            off: false,
            trackId: chosen.id,
            language: (chosen.language || '').toLowerCase().trim(),
            label: (chosen.label || '').trim(),
            title: (chosen.title || '').trim(),
            isForced: Boolean(chosen.isForced || /forced/i.test(chosen.label || '') || /forced/i.test(chosen.title || '')),
            isCustom: Boolean(chosen.isCustom),
            customPath: chosen.path || null
          });
        }
      }
    }
  }, [mediaPrefKey, allSubtitleTracks]);

  const addCustomSubPath = useCallback((subPath: string) => {
    if (!subPath || !currentFilePath) return;
    const existingDetected = (mediaDetails?.subtitleTracks || []).find(
      (t) => t.path && t.path.toLowerCase() === subPath.toLowerCase()
    );
    if (existingDetected) {
      handleSelectSubtitle(existingDetected.id);
      return;
    }

    const newTrack = buildCustomSubTrack(subPath, currentFilePath);
    setCustomSubTracks((prev) => {
      const exists = prev.some((t) => t.path?.toLowerCase() === subPath.toLowerCase());
      const next = exists ? prev : [...prev, newTrack];
      saveCustomSubTracks(currentFilePath, next);
      return next;
    });
    setSelectedSubId(newTrack.id);
    if (mediaPrefKey) {
      persistMediaSubtitlePref(mediaPrefKey, {
        off: false,
        trackId: newTrack.id,
        language: '',
        label: newTrack.label,
        title: newTrack.title,
        isForced: false,
        isCustom: true,
        customPath: subPath
      });
    }
  }, [currentFilePath, mediaPrefKey, mediaDetails?.subtitleTracks, handleSelectSubtitle]);

  const handleRemoveCustomSub = useCallback((e: React.MouseEvent, subId: string) => {
    e.stopPropagation();
    setCustomSubTracks((prev) => {
      const next = prev.filter((t) => t.id !== subId);
      saveCustomSubTracks(currentFilePath, next);
      return next;
    });
    if (selectedSubId === subId) {
      handleSelectSubtitle('off');
    }
  }, [currentFilePath, selectedSubId, handleSelectSubtitle]);

  const handleAddSubtitleFile = useCallback(async () => {
    try {
      if ((window as any).electronAPI?.openSubtitleFile) {
        const res = await (window as any).electronAPI.openSubtitleFile();
        if (res && !res.canceled && res.filePath) {
          addCustomSubPath(res.filePath);
        }
        return;
      }
    } catch (err) {
      console.warn('[Player] Native subtitle dialog failed, falling back to file input', err);
    }
    subFileInputRef.current?.click();
  }, [addCustomSubPath]);

  const handleSubtitleInputChange = useCallback(async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = '';
    if (!file) return;
    const filePath = (file as any).path;
    if (filePath) {
      addCustomSubPath(filePath);
      return;
    }
    // Browser-only fallback using Blob URL
    try {
      const text = await file.text();
      const ext = (file.name.split('.').pop() || 'srt').toLowerCase();
      const vttText = ext === 'vtt'
        ? text
        : 'WEBVTT\n\n' + text.replace(/^\uFEFF/, '').replace(/\r\n|\r/g, '\n').replace(/(\d{1,2}:\d{2}:\d{2}),(\d{3})/g, '$1.$2');
      const blobUrl = URL.createObjectURL(new Blob([vttText], { type: 'text/vtt' }));
      const track: SubtitleTrackInfo = {
        id: `custom_blob_${Date.now()}_${file.name}`,
        type: 'external',
        codec: ext.toUpperCase(),
        title: file.name,
        label: file.name.replace(/\.[^.]+$/, '') || file.name,
        isCustom: true,
        url: blobUrl
      };
      setCustomSubTracks((prev) => [...prev, track]);
      setSelectedSubId(track.id);
    } catch (err) {
      console.warn('[Player] Failed to read subtitle file', err);
    }
  }, [addCustomSubPath]);

  // Quality & Playback options
  const [playbackSpeed, setPlaybackSpeed] = useState<number>(1.0);
  const [aspectRatio, setAspectRatio] = useState<'contain' | 'cover' | 'fill'>('contain');

  const series = isSeries ? (item as SeriesItem) : null;
  const seasonsList = series ? Object.keys(series.seasons).map(Number).sort((a, b) => a - b) : [];
  const [drawerSeason, setDrawerSeason] = useState<number>(episode?.season || seasonsList[0] || 1);

  const epName = episode?.episodeTitle || (episode?.title && !episode.title.startsWith('Episode') ? episode.title : null);
  const currentTitle = episode
    ? `${item.title} • S${episode.season}:E${episode.episode}${epName ? ` "${epName}"` : ''}`
    : item.title;
  const currentResolution = episode?.resolution || (item as any).resolution || '1080P';

  const [videoError, setVideoError] = useState<string | null>(null);
  const streamSessionRef = useRef<number>(0);

  const applyNativeAudioTrack = useCallback((video: HTMLVideoElement, audioIdx: number): boolean => {
    const tracks = (video as any)?.audioTracks;
    if (!tracks || tracks.length <= audioIdx) return false;
    for (let i = 0; i < tracks.length; i++) {
      tracks[i].enabled = i === audioIdx;
    }
    return true;
  }, []);

  const startHlsPlayback = useCallback((
    video: HTMLVideoElement,
    filePath: string,
    audioIdx: number,
    resumePos: number,
    isCancelled: () => boolean
  ) => {
    if (hlsRef.current) {
      hlsRef.current.destroy();
      hlsRef.current = null;
    }
    if (Hls.isSupported()) {
      if (video.src) {
        video.removeAttribute('src');
        video.load();
      }
      const hls = new Hls({
        enableWorker: true,
        lowLatencyMode: false,
        startFragPrefetch: true,
        backBufferLength: 30,
        maxBufferLength: 60,
        maxMaxBufferLength: 120,
        maxBufferSize: 120 * 1000 * 1000,
        maxBufferHole: 1.0,
        maxFragLookUpTolerance: 0.5,
        highBufferWatchdogPeriod: 2,
        nudgeMaxRetry: 8,
        nudgeOffset: 0.2,
        startPosition: resumePos > 0 ? resumePos : 0
      });
      hlsRef.current = hls;

      const isRemoteUrl = /^https?:\/\//i.test(filePath);
      const hlsUrl = isRemoteUrl
        ? filePath
        : (window as any).electronAPI.getHlsUrl(filePath, audioIdx, 'main');
      hls.loadSource(hlsUrl);
      hls.attachMedia(video);

      hls.on(Hls.Events.MANIFEST_PARSED, () => {
        if (isCancelled()) return;
        if (resumePos > 5 && Math.abs(video.currentTime - resumePos) > 3) {
          video.currentTime = resumePos;
        }
        video.play().catch(() => {});
      });

      hls.once(Hls.Events.FRAG_BUFFERED, () => {
        if (isCancelled()) return;
        if (resumePos > 5 && video.currentTime < 3) {
          video.currentTime = resumePos;
        } else {
          pendingResumeRef.current = 0;
        }
        video.play().catch(() => {});
      });

      hls.on(Hls.Events.ERROR, (_event, data) => {
        if (data.fatal) {
          console.warn('[HLS Error]', data);
          switch (data.type) {
            case Hls.ErrorTypes.NETWORK_ERROR:
              hls.startLoad();
              break;
            case Hls.ErrorTypes.MEDIA_ERROR:
              hls.recoverMediaError();
              break;
            default:
              hls.destroy();
              break;
          }
        }
      });
    } else if (video.canPlayType('application/vnd.apple.mpegurl')) {
      video.src = /^https?:\/\//i.test(filePath)
        ? filePath
        : (window as any).electronAPI.getHlsUrl(filePath, audioIdx, 'main');
      if (resumePos > 0) video.currentTime = resumePos;
      video.play().catch(() => {});
    }
  }, []);

  useEffect(() => {
    if (episode) {
      setDrawerSeason(episode.season);
    }
  }, [episode]);

  // Stream initialization: Direct Range 206 for native formats, HLS with hls.js for MKV/HEVC/AC3/DTS
  useEffect(() => {
    const video = videoRef.current;
    if (!video || !currentFilePath) return;

    (window as any).electronAPI?.notifyPlaybackStatus?.('loading');

    let destroyed = false;
    const sessionId = ++streamSessionRef.current;
    const isCancelled = () => destroyed || streamSessionRef.current !== sessionId;
    const resume = progress && progress.currentTime > 5 && !progress.completed ? progress.currentTime : 0;
    pendingResumeRef.current = resume;
    let directCleanup: (() => void) | null = null;

    const isRemoteUrl = /^https?:\/\//i.test(currentFilePath);
    if (isRemoteUrl) {
      const cleanRemotePath = currentFilePath.split(/[?#]/)[0].toLowerCase();
      const isRemoteHls = cleanRemotePath.endsWith('.m3u8');
      setMediaDetails({
        duration: 0,
        audioTracks: [],
        subtitleTracks: [],
        isDirectPlayable: !isRemoteHls
      });
      setCustomSubTracks([]);
      setSelectedSubId('off');

      if (isRemoteHls) {
        startHlsPlayback(video, currentFilePath, 0, resume, isCancelled);
      } else {
        if (hlsRef.current) {
          hlsRef.current.destroy();
          hlsRef.current = null;
        }
        const onLoadedMeta = () => {
          if (isCancelled()) return;
          if (video.duration && isFinite(video.duration)) setDuration(video.duration);
          video.play().catch(() => {});
        };
        video.addEventListener('loadedmetadata', onLoadedMeta, { once: true });
        directCleanup = () => {
          video.removeEventListener('loadedmetadata', onLoadedMeta);
        };
        video.src = currentFilePath;
        if (video.readyState >= 1) {
          onLoadedMeta();
        }
      }

      return () => {
        destroyed = true;
        if (directCleanup) directCleanup();
        if (hlsRef.current) {
          hlsRef.current.destroy();
          hlsRef.current = null;
        }
      };
    }

    Promise.all([
      (window as any).electronAPI?.getMediaInfo(currentFilePath),
      loadMediaSubtitlePref(mediaPrefKey),
      loadCustomSubPaths(currentFilePath)
    ])
      .then(([details, savedPref, savedCustomPaths]: [any, any, string[]]) => {
        if (isCancelled() || !details) return;
        setMediaDetails(details);
        if (details.duration > 0) {
          setDuration(details.duration);
        }
        const audioCount = details.audioTracks?.length || 1;
        const effectiveAudioIdx = selectedAudioIndexRef.current < audioCount ? selectedAudioIndexRef.current : 0;
        if (effectiveAudioIdx !== selectedAudioIndexRef.current) {
          selectedAudioIndexRef.current = effectiveAudioIdx;
          setSelectedAudioIndex(effectiveAudioIdx);
        }
        const loadedCustomTracks = (savedCustomPaths || []).map((p) => buildCustomSubTrack(p, currentFilePath));
        setCustomSubTracks(loadedCustomTracks);

        // Subtitles: No forced subtitles by default on everything.
        // Restore remembered subtitle for this show/movie (or custom file) if available; otherwise disabled ('off').
        if (lastLoadedFileRef.current !== currentFilePath) {
          lastLoadedFileRef.current = currentFilePath;
          let defaultSubId = 'off';

          if (savedPref && !savedPref.off) {
            const baseTracks = details.subtitleTracks || [];
            const seen = new Set(baseTracks.map((t: any) => (t.path ? t.path.toLowerCase() : t.id)));
            const combinedTracks = [
              ...baseTracks,
              ...loadedCustomTracks.filter((t) => !seen.has(t.path ? t.path.toLowerCase() : t.id))
            ];
            const matched = findBestMatchingSubtitleTrack(combinedTracks, savedPref);
            if (matched && matched.id) {
              defaultSubId = matched.id;
            }
          }

          setSelectedSubId(defaultSubId);
        }

        const ext = (details.ext || '').toLowerCase();
        const vCodec = (details.vCodec || '').toLowerCase();
        const aCodec = (details.aCodec || '').toLowerCase();
        const nativeContainers = ['.mp4', '.webm', '.m4v'];
        const nativeVideoCodecs = ['h264', 'avc', 'avc1', 'vp8', 'vp9', 'av1', 'av01'];
        const nativeAudioCodecs = ['aac', 'mp3', 'opus', 'vorbis', 'flac', 'wav', 'pcm_s16le', 'pcm_s24le', ''];

        const isDirectFile =
          (nativeContainers.includes(ext) || (ext === '.mkv' && ['av1', 'av01', 'vp9', 'vp8'].includes(vCodec))) &&
          nativeVideoCodecs.includes(vCodec) &&
          nativeAudioCodecs.includes(aCodec);

        if (isDirectFile) {
          if (hlsRef.current) {
            hlsRef.current.destroy();
            hlsRef.current = null;
          }
          const directUrl = `http://127.0.0.1:39281/stream?file=${encodeURIComponent(currentFilePath)}`;
          if (video.src !== directUrl) {
            const seekToResume = () => {
              if (isCancelled() || resume <= 0) return;
              if (Math.abs(video.currentTime - resume) > 1.5) {
                video.currentTime = resume;
              }
              pendingResumeRef.current = 0;
            };
            const onLoadedMeta = () => {
              seekToResume();
              video.play().catch(() => {});
            };
            const onCanPlay = () => {
              if (resume > 0 && video.currentTime < 3) {
                seekToResume();
              }
            };
            video.addEventListener('loadedmetadata', onLoadedMeta, { once: true });
            video.addEventListener('canplay', onCanPlay, { once: true });
            directCleanup = () => {
              video.removeEventListener('loadedmetadata', onLoadedMeta);
              video.removeEventListener('canplay', onCanPlay);
            };
            video.src = directUrl;
            if (video.readyState >= 1) {
              seekToResume();
              video.play().catch(() => {});
            }
          } else {
            applyNativeAudioTrack(video, effectiveAudioIdx);
          }
        } else {
          // MKV (H264/HEVC), AC3, DTS: Use HLS with hls.js
          startHlsPlayback(video, currentFilePath, effectiveAudioIdx, resume, isCancelled);
        }
      })
      .catch((err: any) => {
        console.warn('Could not probe media info:', err);
      });

    return () => {
      destroyed = true;
      if (directCleanup) directCleanup();
      if (hlsRef.current) {
        hlsRef.current.destroy();
        hlsRef.current = null;
      }
    };
  }, [currentFilePath, mediaPrefKey, applyNativeAudioTrack, startHlsPlayback]);

  const isDirect =
    (mediaDetails?.isDirectPlayable ?? true) &&
    (selectedAudioIndex === 0 || !hlsRef.current);

  // Switch audio tracks in-place via native audioTracks when available, falling back to HLS at current timestamp only if needed
  const handleAudioChange = (newAudioIdx: number) => {
    if (newAudioIdx === selectedAudioIndex) return;
    setSelectedAudioIndex(newAudioIdx);
    const video = videoRef.current;
    if (!video || !currentFilePath) return;

    if (!hlsRef.current && applyNativeAudioTrack(video, newAudioIdx)) {
      return;
    }

    const sessionId = ++streamSessionRef.current;
    const livePos = video.currentTime > 0 && isFinite(video.currentTime) ? video.currentTime : 0;
    startHlsPlayback(video, currentFilePath, newAudioIdx, livePos, () => streamSessionRef.current !== sessionId);
  };

  // Apply playback speed
  useEffect(() => {
    if (videoRef.current) {
      videoRef.current.playbackRate = playbackSpeed;
    }
  }, [playbackSpeed]);

  // Load saved delay per video when currentFilePath changes
  useEffect(() => {
    if (!currentFilePath) return;
    try {
      const saved = localStorage.getItem(`subDelay_${currentFilePath}`);
      const val = saved !== null ? (parseFloat(saved) || 0) : ((progress as any)?.subDelay ?? 0);
      setSubDelay(val);
      subDelayRef.current = val;
    } catch {}
  }, [currentFilePath]);

  // When video changes, clear old cues immediately and don't show text until new ones load
  useEffect(() => {
    setCues([]);
    setCuesLoaded(false);
    setActiveCue(null);
    activeCueRef.current = null;
  }, [currentFilePath]);

  // Load and parse cues whenever selectedSubId or allSubtitleTracks changes
  useEffect(() => {
    if (selectedSubId === 'off' || !allSubtitleTracks.length) {
      setCues([]);
      setCuesLoaded(true);
      setActiveCue(null);
      activeCueRef.current = null;
      return;
    }

    const currentTrack = allSubtitleTracks.find((t) => t.id === selectedSubId);
    if (!currentTrack || !currentTrack.url) {
      setCues([]);
      setCuesLoaded(true);
      setActiveCue(null);
      activeCueRef.current = null;
      return;
    }

    let cancelled = false;
    setCuesLoaded(false);
    setActiveCue(null);
    activeCueRef.current = null;

    const resolvedSubUrl = currentTrack.url.startsWith('/')
      ? `http://127.0.0.1:39281${currentTrack.url}`
      : currentTrack.url;

    fetch(resolvedSubUrl)
      .then((res) => {
        if (!res.ok) throw new Error(`HTTP ${res.status}`);
        return res.text();
      })
      .then((vtt) => {
        if (cancelled) return;
        const parsed = parseVttCues(vtt);
        cuesRef.current = parsed;
        setCues(parsed);
        setCuesLoaded(true);
        if (videoRef.current) {
          const active = findActiveCue(parsed, videoRef.current.currentTime, subDelayRef.current);
          setActiveCue(active);
          activeCueRef.current = active;
        }
      })
      .catch((err) => {
        console.warn('[Player] Subtitle fetch failed', err);
        if (!cancelled) {
          setCues([]);
          setCuesLoaded(true);
          setActiveCue(null);
          activeCueRef.current = null;
        }
      });

    return () => {
      cancelled = true;
    };
  }, [selectedSubId, allSubtitleTracks]);

  // Update active cue on timeupdate and seeked events
  useEffect(() => {
    const video = videoRef.current;
    if (!video) return;

    const onTimeOrSeek = () => {
      updateCueAtTime(video.currentTime);
    };

    video.addEventListener('timeupdate', onTimeOrSeek);
    video.addEventListener('seeked', onTimeOrSeek);
    return () => {
      video.removeEventListener('timeupdate', onTimeOrSeek);
      video.removeEventListener('seeked', onTimeOrSeek);
    };
  }, [updateCueAtTime]);

  // Expose active subtitle information for inspection and testing
  useEffect(() => {
    const selectedTrack = allSubtitleTracks.find((t) => t.id === selectedSubId);
    const pathBasename = (p: string) => p.split(/[\\/]/).pop() || p;
    (window as any).__activeSubtitleCue = activeCue
      ? {
          start: activeCue.startTime + subDelayRef.current,
          end: activeCue.endTime + subDelayRef.current,
          origStart: activeCue.startTime,
          origEnd: activeCue.endTime,
          text: activeCue.text,
          currentTime: videoRef.current?.currentTime,
          videoFile: currentFilePath ? pathBasename(currentFilePath) : '',
          fullVideoPath: currentFilePath,
          subtitleFile: selectedTrack?.label || selectedTrack?.path || selectedSubId,
          delay: subDelayRef.current
        }
      : null;
    (window as any).__subtitleCues = cues;
    (window as any).__findActiveCue = (t: number) => findActiveCue(cuesRef.current, t, subDelayRef.current);
  }, [activeCue, cues, currentFilePath, selectedSubId, allSubtitleTracks]);

  // When SettingsModal opens on top of player, pause video, disable auto-hide, keep controls visible
  useEffect(() => {
    if (isSettingsOpen) {
      if (isPlaying) {
        pause();
      }
      setShowControls(true);
      if (controlsTimeoutRef.current) clearTimeout(controlsTimeoutRef.current);
    }
  }, [isSettingsOpen, isPlaying, pause]);

  useEffect(() => {
    const handleMouseMove = (e: MouseEvent) => {
      if (activePlayerRef.current !== 'main' || isSettingsOpen) return;
      if (
        lastPointerPosRef.current &&
        lastPointerPosRef.current.x === e.clientX &&
        lastPointerPosRef.current.y === e.clientY
      ) {
        return; // Synthetic mousemove without pointer coordinate change
      }
      lastPointerPosRef.current = { x: e.clientX, y: e.clientY };
      resetControlsTimeout();
    };

    const handlePointerClick = (e: MouseEvent) => {
      if (activePlayerRef.current !== 'main' || isSettingsOpen) return;
      lastPointerPosRef.current = { x: e.clientX, y: e.clientY };
      resetControlsTimeout();
    };

    window.addEventListener('mousemove', handleMouseMove);
    window.addEventListener('mousedown', handlePointerClick);
    window.addEventListener('click', handlePointerClick);

    return () => {
      window.removeEventListener('mousemove', handleMouseMove);
      window.removeEventListener('mousedown', handlePointerClick);
      window.removeEventListener('click', handlePointerClick);
      if (controlsTimeoutRef.current) clearTimeout(controlsTimeoutRef.current);
    };
  }, [resetControlsTimeout, isSettingsOpen]);

  // Show controls on initial mount for 3 seconds then auto-hide
  useEffect(() => {
    resetControlsTimeout();
  }, [resetControlsTimeout]);

  // Keyboard shortcuts
  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      if (activePlayerRef.current !== 'main') return;
      // When Settings is open, disable all player shortcuts so typing in inputs doesn't trigger playback actions
      if (isSettingsOpen) return;
      if (!videoRef.current) return;

      if (e.key === '[' || e.code === 'BracketLeft') {
        e.preventDefault();
        updateSubDelay(subDelayRef.current - 0.1);
        return;
      }
      if (e.key === ']' || e.code === 'BracketRight') {
        e.preventDefault();
        updateSubDelay(subDelayRef.current + 0.1);
        return;
      }

      switch (e.code) {
        case 'Space':
        case 'KeyK':
          e.preventDefault();
          togglePlay();
          break;
        case 'ArrowLeft':
          e.preventDefault();
          skip(-5);
          break;
        case 'KeyJ':
          e.preventDefault();
          skip(-10);
          break;
        case 'ArrowRight':
          e.preventDefault();
          skip(5);
          break;
        case 'KeyL':
          e.preventDefault();
          skip(10);
          break;
        case 'ArrowUp':
          e.preventDefault();
          changeVolume(0.05);
          break;
        case 'ArrowDown':
          e.preventDefault();
          changeVolume(-0.05);
          break;
        case 'KeyM':
          e.preventDefault();
          toggleMute();
          break;
        case 'KeyF':
          e.preventDefault();
          toggleFullscreen();
          break;
        case 'KeyN':
          e.preventDefault();
          if (hasNextEpisode && onNextEpisode) onNextEpisode();
          break;
        case 'Escape':
          e.preventDefault();
          if (showSettings) {
            setShowSettings(false);
          } else if (showEpisodesDrawer) {
            setShowEpisodesDrawer(false);
          } else if (document.fullscreenElement) {
            document.exitFullscreen().catch(() => {});
          } else {
            handlePlayerClose();
          }
          break;
      }
    };

    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [
    currentTime,
    togglePlay,
    seekTo,
    changeVolume,
    toggleMute,
    hasNextEpisode,
    onNextEpisode,
    showSettings,
    showEpisodesDrawer,
    onClose
  ]);

  // Mouse wheel volume control
  useEffect(() => {
    let wheelAccumulator = 0;
    let wheelTimer: NodeJS.Timeout | null = null;

    const isInsideScrollable = (el: HTMLElement | null): boolean => {
      let curr = el;
      while (curr && curr !== containerRef.current && curr !== document.body) {
        if (curr.classList.contains('episodes-drawer') || curr.classList.contains('settings-modal')) {
          return true;
        }
        const style = window.getComputedStyle(curr);
        const overflowY = style.overflowY;
        if ((overflowY === 'auto' || overflowY === 'scroll') && curr.scrollHeight > curr.clientHeight) {
          return true;
        }
        curr = curr.parentElement;
      }
      return false;
    };

    const handleWheel = (e: WheelEvent) => {
      if (activePlayerRef.current !== 'main' || isSettingsOpen) return;

      const target = e.target as HTMLElement | null;
      if (isInsideScrollable(target)) {
        return;
      }

      e.preventDefault();
      resetControlsTimeout();

      if (wheelTimer) clearTimeout(wheelTimer);
      wheelTimer = setTimeout(() => {
        wheelAccumulator = 0;
      }, 300);

      const deltaY = e.deltaY;
      const TRACKPAD_STEP = 50;

      if (Math.abs(deltaY) >= 50) {
        // Discrete mouse wheel notch: exactly 1 point (0.01) per notch
        wheelAccumulator = 0;
        const steps = Math.max(1, Math.round(Math.abs(deltaY) / 100));
        const direction = deltaY < 0 ? 0.01 : -0.01;
        changeVolume(direction * steps);
      } else {
        // Trackpad sends many small wheel events: accumulate and step 1 point per notch's worth
        if (Math.sign(deltaY) !== Math.sign(wheelAccumulator)) {
          wheelAccumulator = 0;
        }
        wheelAccumulator += deltaY;
        if (Math.abs(wheelAccumulator) >= TRACKPAD_STEP) {
          const steps = Math.floor(Math.abs(wheelAccumulator) / TRACKPAD_STEP);
          const direction = wheelAccumulator < 0 ? 0.01 : -0.01;
          wheelAccumulator -= Math.sign(wheelAccumulator) * steps * TRACKPAD_STEP;
          changeVolume(direction * steps);
        }
      }
    };

    window.addEventListener('wheel', handleWheel, { passive: false });
    return () => {
      window.removeEventListener('wheel', handleWheel);
      if (wheelTimer) clearTimeout(wheelTimer);
    };
  }, [changeVolume, resetControlsTimeout, isSettingsOpen]);

  const toggleFullscreen = useCallback(() => {
    if (!document.fullscreenElement) {
      (document.documentElement.requestFullscreen?.() || containerRef.current?.requestFullscreen?.())
        ?.then(() => setIsFullscreen(true))
        ?.catch(() => {});
    } else {
      document.exitFullscreen()
        ?.then(() => setIsFullscreen(false))
        ?.catch(() => {});
    }
  }, []);

  // Keep isFullscreen in sync with actual document fullscreen state
  useEffect(() => {
    const handleFullscreenChange = () => {
      setIsFullscreen(!!document.fullscreenElement);
    };
    document.addEventListener('fullscreenchange', handleFullscreenChange);
    return () => document.removeEventListener('fullscreenchange', handleFullscreenChange);
  }, []);

  // Exact Seek Bar handlers using pointer events and getBoundingClientRect
  const handleSeekPointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!seekTrackRef.current || duration <= 0) return;
    try {
      e.currentTarget.setPointerCapture(e.pointerId);
    } catch {}
    setIsDraggingSeek(true);
    const rect = seekTrackRef.current.getBoundingClientRect();
    const ratio = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
    const target = ratio * duration;
    dragTargetRef.current = target;
    updateProgressDOM(target, duration);
    setHoverPosition(ratio * 100);
    setHoverTime(target);
  };

  const handleSeekPointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!seekTrackRef.current || duration <= 0) return;
    const rect = seekTrackRef.current.getBoundingClientRect();
    const ratio = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
    const target = ratio * duration;
    setHoverPosition(ratio * 100);
    setHoverTime(target);
    if (isDraggingSeek) {
      dragTargetRef.current = target;
      updateProgressDOM(target, duration);
    }
  };

  const handleSeekPointerUp = (e: React.PointerEvent<HTMLDivElement>) => {
    if (isDraggingSeek) {
      setIsDraggingSeek(false);
      try {
        e.currentTarget.releasePointerCapture(e.pointerId);
      } catch {}
      if (dragTargetRef.current !== null) {
        seekTo(dragTargetRef.current);
        dragTargetRef.current = null;
      }
    }
  };

  const handleSeekPointerEnter = () => {
    setIsHoveringSeek(true);
  };

  const handleSeekPointerLeave = () => {
    if (!isDraggingSeek) {
      setIsHoveringSeek(false);
      setHoverTime(null);
    }
  };

  // Subtitle cue styling: hide browser native cues so only our binary-searched custom overlay renders
  const customCueStyle = `
    video::cue {
      display: none !important;
      opacity: 0 !important;
      visibility: hidden !important;
    }
  `;

  return (
    <div
      className={`video-player-container ${showControls ? '' : 'player-cursor-hidden'}`}
      ref={containerRef}
      style={{
        position: 'fixed',
        inset: 0,
        width: '100vw',
        height: '100vh',
        boxSizing: 'border-box',
        overflow: 'hidden',
        userSelect: 'none',
        cursor: showControls || isMiniMode ? 'default' : 'none',
        display: 'flex'
      }}
      onDoubleClick={(e) => {
        if ((e.target as HTMLElement).closest('button, input, select, textarea, .player-controls')) return;
        if (isMiniMode || isMiniModeRef.current) {
          handleExitMiniPlayer();
        } else {
          toggleFullscreen();
        }
      }}
    >
      <style>{customCueStyle}</style>

      {/* MiniPlayer OS drag overlay (single drag moves window cleanly, double-click expands back) */}
      {isMiniMode && (
        <div
          data-tauri-drag-region=""
          onMouseDown={(e) => {
            resetControlsTimeout();
            if (e.button === 0 && e.detail === 1) {
              const api = (window as any).electronAPI;
              if (api?.startWindowDrag) {
                api.startWindowDrag().catch(() => {});
              } else {
                (window as any).__TAURI_INTERNALS__?.invoke('plugin:window|start_dragging').catch(() => {});
              }
            }
          }}
          onDoubleClick={(e) => {
            e.stopPropagation();
            handleExitMiniPlayer();
          }}
          style={{
            position: 'absolute',
            inset: 0,
            zIndex: 10,
            cursor: 'move'
          }}
        />
      )}

      {/* HTML5 Video Element */}
      <video
        ref={videoRef}
        crossOrigin="anonymous"
        autoPlay
        playsInline
        onTimeUpdate={hookTimeUpdate}
        onSeeking={handleSeeking}
        onWaiting={handleWaiting}
        onSeeked={handleSeeked}
        onCanPlay={handleCanPlay}
        onPlaying={handlePlaying}
        onPause={() => {
          handlePause();
        }}
        onLoadedMetadata={() => {
          const video = videoRef.current;
          if (video) {
            if (!hlsRef.current && selectedAudioIndexRef.current > 0) {
              const applied = applyNativeAudioTrack(video, selectedAudioIndexRef.current);
              if (!applied && currentFilePath) {
                const sessionId = ++streamSessionRef.current;
                const livePos = video.currentTime > 0 && isFinite(video.currentTime) ? video.currentTime : 0;
                startHlsPlayback(video, currentFilePath, selectedAudioIndexRef.current, livePos, () => streamSessionRef.current !== sessionId);
                return;
              }
            }
            const isDirectNow = (mediaDetails?.isDirectPlayable ?? true) && !hlsRef.current;
            // Preserve real duration from ffprobe for ffmpeg streams
            if (isDirectNow && (!mediaDetails || !mediaDetails.duration || mediaDetails.duration <= 0)) {
              if (video.duration && isFinite(video.duration)) {
                setDuration(video.duration);
              }
            } else if (mediaDetails?.duration && mediaDetails.duration > 0) {
              setDuration(mediaDetails.duration);
            }
            video.volume = volume;
            video.playbackRate = playbackSpeed;
          }
        }}
        onError={() => {
          console.warn('[Player] Video element error');
          setVideoError('Video playback error. Please check format or retry.');
        }}
        onEnded={hookEnded}
        onClick={() => {
          if (!isMiniMode) togglePlay();
        }}
        onDoubleClick={(e) => {
          e.stopPropagation();
          if (isMiniMode || isMiniModeRef.current) handleExitMiniPlayer();
          else toggleFullscreen();
        }}
        style={{
          width: '100%',
          height: '100%',
          objectFit: isMiniMode ? 'contain' : (aspectRatio === 'fill' ? 'fill' : aspectRatio === 'cover' ? 'cover' : 'contain'),
          backgroundColor: '#000',
          cursor: showControls || isMiniMode ? 'default' : 'none'
        }}
      />

      {/* Buffering & Seeking Spinner: keeps last frame visible, shows spinner over it, never black screen */}
      {(isBuffering || !mediaDetails) && !videoError && (
        <div
          style={{
            position: 'absolute',
            top: '50%',
            left: '50%',
            transform: 'translate(-50%, -50%)',
            pointerEvents: 'none',
            zIndex: 150,
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'center',
            background: 'rgba(0, 0, 0, 0.45)',
            borderRadius: '50%',
            width: '64px',
            height: '64px',
            boxShadow: '0 4px 20px rgba(0,0,0,0.5)'
          }}
        >
          <div className="netflix-spinner" />
        </div>
      )}

      {/* Video Loading/Error Overlay */}
      {videoError && (
        <div
          style={{
            position: 'absolute',
            top: 0,
            left: 0,
            right: 0,
            bottom: 0,
            display: 'flex',
            flexDirection: 'column',
            alignItems: 'center',
            justifyContent: 'center',
            background: 'rgba(0,0,0,0.85)',
            zIndex: 100,
            gap: '16px'
          }}
        >
          <img src={logoPng} alt="NetFlixxy" style={{ width: '44px', height: '44px', objectFit: 'contain' }} />
          <span style={{ fontSize: '15px', color: '#ccc', fontWeight: 600 }}>{videoError}</span>
          <button
            onClick={() => {
              setVideoError(null);
              if (videoRef.current) {
                const isRemote = /^https?:\/\//i.test(currentFilePath);
                if (isRemote && currentFilePath.split(/[?#]/)[0].toLowerCase().endsWith('.m3u8')) {
                  const sessionId = ++streamSessionRef.current;
                  startHlsPlayback(videoRef.current, currentFilePath, 0, currentTime, () => streamSessionRef.current !== sessionId);
                } else {
                  videoRef.current.src = isRemote
                    ? currentFilePath
                    : (window as any).electronAPI?.getStreamUrl(currentFilePath, currentTime);
                  videoRef.current.load();
                  videoRef.current.play().catch(() => {});
                }
              }
            }}
            style={{
              background: '#e50914',
              border: 'none',
              borderRadius: '6px',
              padding: '8px 20px',
              color: '#fff',
              fontWeight: 700,
              cursor: 'pointer',
              display: 'flex',
              alignItems: 'center',
              gap: '8px'
            }}
          >
            <RotateCcw size={16} />
            <span>Retry Playback</span>
          </button>
        </div>
      )}

      {/* Subtitle Cue Overlay (Rendered using binary search over sorted cues, with delay applied once) */}
      {activeCue && cuesLoaded && selectedSubId !== 'off' && (
        <div
          className="custom-subtitle-overlay"
          style={{
            position: 'absolute',
            bottom: showControls ? '92px' : '44px',
            left: '50%',
            transform: 'translateX(-50%)',
            maxWidth: '85%',
            textAlign: 'center',
            pointerEvents: 'none',
            zIndex: 140,
            transition: 'bottom 0.2s ease',
            fontSize: `${subFontSize}px`,
            color: subColor,
            backgroundColor: 'rgba(0, 0, 0, 0.75)',
            padding: '4px 14px',
            borderRadius: '4px',
            textShadow: '0 2px 4px rgba(0, 0, 0, 0.95), 0 0 2px #000',
            fontFamily: "'Inter', -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif",
            whiteSpace: 'pre-wrap',
            lineHeight: 1.35
          }}
        >
          {activeCue.text}
        </div>
      )}

      {/* Center Popup (One mounted element, 64px, 120ms fade-in, 600ms hold, 300ms fade-out, 80ms pulse) */}
      <CenterPopup ref={centerPopupRef} />

      {/* On-screen Subtitle Delay Pill */}
      {delayPillText && (
        <div
          className="liquid-glass-surface"
          style={{
            position: 'absolute',
            top: '70px',
            left: '50%',
            transform: 'translateX(-50%)',
            borderRadius: '20px',
            padding: '8px 18px',
            color: '#fff',
            fontSize: '13px',
            fontWeight: 700,
            pointerEvents: 'none',
            zIndex: 260,
            letterSpacing: '0.3px',
            fontVariantNumeric: 'tabular-nums',
            animation: 'tabPaneSlide 0.2s ease'
          }}
        >
          {delayPillText}
        </div>
      )}

      {/* Skip Badge (Top-Left 24px) */}
      <SkipBadge data={skipBadge} />

      {/* Top Header Bar */}
      {!isMiniMode && (
      <div
        style={{
          position: 'absolute',
          top: 0,
          left: 0,
          right: 0,
          padding: '24px 36px',
          background: 'linear-gradient(180deg, rgba(0,0,0,0.9) 0%, transparent 100%)',
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          opacity: showControls ? 1 : 0,
          transition: 'opacity 0.3s ease',
          zIndex: 210,
          pointerEvents: showControls ? 'auto' : 'none'
        }}
      >
        <button
          onClick={handlePlayerClose}
          style={{
            background: 'none',
            border: 'none',
            color: '#fff',
            display: 'flex',
            alignItems: 'center',
            gap: '14px',
            fontSize: '17px',
            cursor: 'pointer'
          }}
        >
          <div
            style={{
              width: '38px',
              height: '38px',
              borderRadius: '50%',
              background: 'rgba(255,255,255,0.12)',
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'center',
              transition: 'background 0.2s'
            }}
            onMouseEnter={(e) => (e.currentTarget.style.background = 'rgba(255,255,255,0.25)')}
            onMouseLeave={(e) => (e.currentTarget.style.background = 'rgba(255,255,255,0.12)')}
          >
            <ArrowLeft size={22} />
          </div>
          <div style={{ display: 'flex', alignItems: 'center', gap: '12px' }}>
            <img src={logoPng} alt="NetFlixxy" style={{ width: '28px', height: '28px', objectFit: 'contain' }} />
            <div style={{ display: 'flex', flexDirection: 'column', alignItems: 'flex-start' }}>
              <span style={{ fontWeight: 800, fontSize: '18px', color: '#fff', letterSpacing: '0.2px' }}>
                {currentTitle}
              </span>
              <span style={{ fontSize: '12px', color: '#aaa', fontWeight: 500 }}>
                {currentResolution} • {isDirect ? 'Direct Play' : 'FFmpeg Stream'}
              </span>
            </div>
          </div>
        </button>

        {/* Brand label on the right */}
        <div style={{ display: 'flex', alignItems: 'center', gap: '16px' }}>
          <span style={{ fontSize: '12px', color: '#777', fontWeight: 700, letterSpacing: '1px' }}>
            NetFlixxy
          </span>
        </div>
      </div>
      )}

      {/* Next Episode Floating Card (End of episode countdown: last 5 seconds only) */}
      {!isMiniMode && nextCountdown !== null && isSeries && hasNextEpisode && (
        <div
          className="liquid-glass-surface"
          style={{
            position: 'absolute',
            bottom: '120px',
            right: '48px',
            borderColor: 'rgba(229, 9, 20, 0.72)',
            borderRadius: '12px',
            padding: '20px 24px',
            display: 'flex',
            flexDirection: 'column',
            gap: '10px',
            zIndex: 220,
            animation: 'modalIn 0.28s cubic-bezier(0.22, 1, 0.36, 1)'
          }}
        >
          <div style={{ display: 'flex', alignItems: 'center', gap: '8px', color: '#aaa', fontSize: '13px' }}>
            <Clock size={16} color="#e50914" />
            <span>Next episode playing in <b style={{ color: '#fff' }}>{nextCountdown}s</b></span>
          </div>
          <button
            className="nfx-play-btn"
            onClick={() => {
              setNextCountdown(null);
              autoPlayedRef.current = true;
              if (onNextEpisode) onNextEpisode();
            }}
            style={{
              background: '#e50914',
              color: '#fff',
              border: 'none',
              borderRadius: '6px',
              padding: '10px 20px',
              fontWeight: 700,
              fontSize: '14px',
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'center',
              gap: '8px',
              cursor: 'pointer',
              boxShadow: '0 4px 15px rgba(229, 9, 20, 0.4)'
            }}
          >
            <FastForward size={18} />
            <span>Play Next Episode</span>
          </button>
        </div>
      )}

      {/* Fullscreen Vertical Stacked Episodes Overlay */}
      {!isMiniMode && showEpisodesDrawer && isSeries && series && (
        <EpisodeDeckOverlay
          series={series}
          currentEpisode={episode}
          seasonsList={seasonsList}
          drawerSeason={drawerSeason}
          onChangeSeason={setDrawerSeason}
          progressMap={progressMap}
          onSelectEpisode={onSelectEpisode}
          onClose={() => setShowEpisodesDrawer(false)}
        />
      )}

      {/* Settings Modal (Edit Quality & Subtitles) */}
      {!isMiniMode && showSettings && (
        <div
          className="settings-modal liquid-glass-popup"
          style={{
            position: 'absolute',
            bottom: '90px',
            right: '36px',
            width: '380px',
            maxWidth: '92vw',
            borderRadius: '14px',
            zIndex: 250,
            overflow: 'hidden'
          }}
          onClick={(e) => e.stopPropagation()}
        >
          {/* Settings Tabs */}
          <div
            className="liquid-glass-tabs"
            style={{
              display: 'flex'
            }}
          >
            <button
              className="liquid-glass-tab"
              onClick={() => setSettingsTab('audio')}
              style={{
                flex: 1,
                padding: '14px 6px',
                background: 'none',
                border: 'none',
                borderBottom: settingsTab === 'audio' ? '2px solid #e50914' : '2px solid transparent',
                color: settingsTab === 'audio' ? '#fff' : '#888',
                fontWeight: 700,
                fontSize: '13px',
                cursor: 'pointer',
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
                gap: '6px'
              }}
            >
              <Volume2 size={16} color={settingsTab === 'audio' ? '#e50914' : '#888'} />
              <span>Audio</span>
            </button>
            <button
              className="liquid-glass-tab"
              onClick={() => setSettingsTab('subtitles')}
              style={{
                flex: 1,
                padding: '14px 6px',
                background: 'none',
                border: 'none',
                borderBottom: settingsTab === 'subtitles' ? '2px solid #e50914' : '2px solid transparent',
                color: settingsTab === 'subtitles' ? '#fff' : '#888',
                fontWeight: 700,
                fontSize: '13px',
                cursor: 'pointer',
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
                gap: '6px'
              }}
            >
              <Captions size={16} color={settingsTab === 'subtitles' ? '#e50914' : '#888'} />
              <span>Subtitles</span>
            </button>
            <button
              className="liquid-glass-tab"
              onClick={() => setSettingsTab('quality')}
              style={{
                flex: 1,
                padding: '14px 6px',
                background: 'none',
                border: 'none',
                borderBottom: settingsTab === 'quality' ? '2px solid #e50914' : '2px solid transparent',
                color: settingsTab === 'quality' ? '#fff' : '#888',
                fontWeight: 700,
                fontSize: '13px',
                cursor: 'pointer',
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
                gap: '6px'
              }}
            >
              <Sparkles size={16} color={settingsTab === 'quality' ? '#e50914' : '#888'} />
              <span>Quality</span>
            </button>
            <button
              onClick={() => setShowSettings(false)}
              style={{
                background: 'none',
                border: 'none',
                color: '#888',
                padding: '0 14px',
                cursor: 'pointer'
              }}
            >
              <X size={18} />
            </button>
          </div>

          {/* Settings Content */}
          <div style={{ padding: '20px', maxHeight: '390px', overflowY: 'auto' }}>
            {settingsTab === 'audio' && (
              <div className="liquid-glass-tab-pane" style={{ display: 'flex', flexDirection: 'column', gap: '16px' }}>
                <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
                  <span style={{ fontSize: '11px', fontWeight: 800, color: '#bbb', textTransform: 'uppercase', letterSpacing: '0.05em' }}>
                    Select Audio Track
                  </span>
                  <span style={{ fontSize: '11px', color: '#e50914', fontWeight: 700 }}>
                    {mediaDetails?.audioTracks?.length || 1} Detected
                  </span>
                </div>

                <div style={{ display: 'flex', flexDirection: 'column', gap: '8px' }}>
                  {mediaDetails?.audioTracks && mediaDetails.audioTracks.length > 0 ? (
                    mediaDetails.audioTracks.map((track) => {
                      const isSelected = selectedAudioIndex === track.audioIndex;
                      return (
                        <button
                          key={track.audioIndex}
                          className={`liquid-glass-card ${isSelected ? 'is-selected' : ''}`}
                          onClick={() => handleAudioChange(track.audioIndex)}
                          style={{
                            padding: '12px 14px',
                            borderRadius: '8px',
                            color: isSelected ? '#fff' : '#ccc',
                            textAlign: 'left',
                            cursor: 'pointer',
                            display: 'flex',
                            alignItems: 'center',
                            justifyContent: 'space-between'
                          }}
                        >
                          <div style={{ display: 'flex', alignItems: 'center', gap: '12px', minWidth: 0 }}>
                            <Volume2 size={18} color={isSelected ? '#e50914' : '#888'} />
                            <div style={{ minWidth: 0 }}>
                              <div style={{ fontSize: '14px', fontWeight: 700, color: '#fff' }}>
                                {track.label}
                              </div>
                              <div style={{ fontSize: '11px', color: '#a0a0a6', marginTop: '2px' }}>
                                {track.codec.toUpperCase()} • {track.channels} Channels ({track.layout || 'Stereo'})
                              </div>
                            </div>
                          </div>
                          {isSelected && <Check className="liquid-check-pop" size={18} color="#e50914" />}
                        </button>
                      );
                    })
                  ) : (
                    <button
                      className="liquid-glass-card is-selected"
                      style={{
                        padding: '12px 14px',
                        borderRadius: '8px',
                        color: '#fff',
                        textAlign: 'left',
                        cursor: 'default',
                        display: 'flex',
                        alignItems: 'center',
                        justifyContent: 'space-between'
                      }}
                    >
                      <div style={{ display: 'flex', alignItems: 'center', gap: '12px' }}>
                        <Volume2 size={18} color="#e50914" />
                        <div>
                          <div style={{ fontSize: '14px', fontWeight: 700, color: '#fff' }}>
                            Default Audio Track
                          </div>
                          <div style={{ fontSize: '11px', color: '#a0a0a6' }}>
                            {mediaDetails?.aCodec?.toUpperCase() || 'Stereo'}
                          </div>
                        </div>
                      </div>
                      <Check className="liquid-check-pop" size={18} color="#e50914" />
                    </button>
                  )}
                </div>
              </div>
            )}

            {settingsTab === 'subtitles' && (
              <div className="liquid-glass-tab-pane" style={{ display: 'flex', flexDirection: 'column', gap: '20px' }}>
                <input
                  ref={subFileInputRef}
                  type="file"
                  accept=".srt,.vtt,.ass,.ssa,.sub"
                  onChange={handleSubtitleInputChange}
                  style={{ display: 'none' }}
                />

                {/* Subtitle Track Selection */}
                <div>
                  <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: '8px' }}>
                    <span style={{ fontSize: '11px', fontWeight: 800, color: '#bbb', textTransform: 'uppercase', letterSpacing: '0.05em' }}>
                      Select Subtitle Track
                    </span>
                    <span style={{ fontSize: '11px', color: '#e50914', fontWeight: 700 }}>
                      {allSubtitleTracks.length} Detected
                    </span>
                  </div>

                  <div style={{ display: 'flex', flexDirection: 'column', gap: '6px' }}>
                    <button
                      className={`liquid-glass-card ${selectedSubId === 'off' ? 'is-selected' : ''}`}
                      onClick={() => handleSelectSubtitle('off')}
                      style={{
                        padding: '10px 14px',
                        borderRadius: '8px',
                        color: selectedSubId === 'off' ? '#fff' : '#ccc',
                        fontSize: '13px',
                        fontWeight: 600,
                        textAlign: 'left',
                        cursor: 'pointer',
                        display: 'flex',
                        alignItems: 'center',
                        justifyContent: 'space-between'
                      }}
                    >
                      <span style={{ fontWeight: 700 }}>Off</span>
                      {selectedSubId === 'off' && <Check className="liquid-check-pop" size={16} color="#e50914" />}
                    </button>

                    {allSubtitleTracks.length > 0 ? (
                      allSubtitleTracks.map((sub) => {
                        const isSelected = selectedSubId === sub.id;
                        return (
                          <div
                            key={sub.id}
                            className={`liquid-glass-card ${isSelected ? 'is-selected' : ''}`}
                            style={{
                              borderRadius: '8px',
                              display: 'flex',
                              alignItems: 'center',
                              overflow: 'hidden'
                            }}
                          >
                            <button
                              onClick={() => handleSelectSubtitle(sub.id)}
                              style={{
                                flex: 1,
                                minWidth: 0,
                                padding: '10px 14px',
                                border: 'none',
                                background: 'transparent',
                                color: isSelected ? '#fff' : '#ccc',
                                fontSize: '13px',
                                fontWeight: 600,
                                textAlign: 'left',
                                cursor: 'pointer',
                                display: 'flex',
                                alignItems: 'center',
                                justifyContent: 'space-between',
                                gap: '8px'
                              }}
                            >
                              <div style={{ display: 'flex', alignItems: 'center', gap: '10px', minWidth: 0 }}>
                                <Captions size={16} color={isSelected ? '#e50914' : '#888'} style={{ flexShrink: 0 }} />
                                <div style={{ minWidth: 0 }}>
                                  <div style={{ color: '#fff', fontWeight: 600, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                                    {sub.label}
                                  </div>
                                  <div style={{ fontSize: '10px', color: '#a0a0a6' }}>
                                    {sub.type === 'embedded'
                                      ? `Embedded (${sub.codec?.toUpperCase() || 'SRT'})`
                                      : sub.isCustom
                                        ? `Added File (${sub.codec?.toUpperCase() || 'SUB'})`
                                        : 'External File'}
                                  </div>
                                </div>
                              </div>
                              {isSelected && <Check className="liquid-check-pop" size={16} color="#e50914" style={{ flexShrink: 0 }} />}
                            </button>
                            {sub.isCustom && (
                              <button
                                onClick={(e) => handleRemoveCustomSub(e, sub.id)}
                                title="Remove added subtitle"
                                style={{
                                  padding: '10px 10px',
                                  border: 'none',
                                  borderLeft: '1px solid rgba(255,255,255,0.08)',
                                  background: 'transparent',
                                  color: '#888',
                                  cursor: 'pointer',
                                  display: 'flex',
                                  alignItems: 'center',
                                  justifyContent: 'center',
                                  alignSelf: 'stretch'
                                }}
                                onMouseEnter={(e) => (e.currentTarget.style.color = '#ff4d4d')}
                                onMouseLeave={(e) => (e.currentTarget.style.color = '#888')}
                              >
                                <X size={14} />
                              </button>
                            )}
                          </div>
                        );
                      })
                    ) : (
                      <div style={{ padding: '8px 12px', background: '#1c1c1c', borderRadius: '4px', border: '1px dashed #333', color: '#777', fontSize: '12px' }}>
                        No embedded or external subtitle tracks found in this file.
                      </div>
                    )}

                    <button
                      onClick={handleAddSubtitleFile}
                      style={{
                        marginTop: '4px',
                        padding: '10px 14px',
                        borderRadius: '6px',
                        border: '1px dashed rgba(255, 255, 255, 0.25)',
                        background: 'rgba(255, 255, 255, 0.04)',
                        color: '#e5e5e5',
                        fontSize: '13px',
                        fontWeight: 600,
                        cursor: 'pointer',
                        display: 'flex',
                        alignItems: 'center',
                        justifyContent: 'center',
                        gap: '8px',
                        transition: 'all 0.15s ease'
                      }}
                      onMouseEnter={(e) => {
                        e.currentTarget.style.borderColor = '#e50914';
                        e.currentTarget.style.background = 'rgba(229, 9, 20, 0.12)';
                      }}
                      onMouseLeave={(e) => {
                        e.currentTarget.style.borderColor = 'rgba(255, 255, 255, 0.25)';
                        e.currentTarget.style.background = 'rgba(255, 255, 255, 0.04)';
                      }}
                    >
                      <FilePlus size={15} color="#e50914" />
                      <span>Add Subtitle File (.srt, .vtt, .ass)</span>
                    </button>
                  </div>
                </div>

                {/* Subtitle Font Size */}
                <div>
                  <span style={{ fontSize: '11px', fontWeight: 700, color: '#888', textTransform: 'uppercase', letterSpacing: '0.05em' }}>
                    Subtitle Size
                  </span>
                  <div style={{ display: 'grid', gridTemplateColumns: 'repeat(4, 1fr)', gap: '6px', marginTop: '8px' }}>
                    {[
                      { size: 16, label: 'Small' },
                      { size: 22, label: 'Medium' },
                      { size: 28, label: 'Large' },
                      { size: 36, label: 'Huge' }
                    ].map((item) => (
                      <button
                        key={item.size}
                        className={`liquid-glass-chip ${subFontSize === item.size ? 'is-selected' : ''}`}
                        onClick={() => setSubFontSize(item.size)}
                        style={{
                          padding: '8px 0',
                          borderRadius: '6px',
                          color: subFontSize === item.size ? '#fff' : '#bbb',
                          fontSize: '12px',
                          fontWeight: subFontSize === item.size ? 700 : 500,
                          cursor: 'pointer'
                        }}
                      >
                        {item.label}
                      </button>
                    ))}
                  </div>
                </div>

                {/* Subtitle Color */}
                <div>
                  <span style={{ fontSize: '11px', fontWeight: 700, color: '#888', textTransform: 'uppercase', letterSpacing: '0.05em' }}>
                    Subtitle Color
                  </span>
                  <div style={{ display: 'grid', gridTemplateColumns: 'repeat(3, 1fr)', gap: '8px', marginTop: '8px' }}>
                    {[
                      { color: '#ffffff', label: 'White' },
                      { color: '#f5c518', label: 'Yellow' },
                      { color: '#00f0ff', label: 'Cyan' }
                    ].map((item) => (
                      <button
                        key={item.color}
                        className={`liquid-glass-chip ${subColor === item.color ? 'is-selected' : ''}`}
                        onClick={() => setSubColor(item.color)}
                        style={{
                          padding: '8px 0',
                          borderRadius: '6px',
                          color: item.color,
                          fontSize: '12px',
                          fontWeight: 700,
                          cursor: 'pointer'
                        }}
                      >
                        {item.label}
                      </button>
                    ))}
                  </div>
                </div>

                {/* Subtitle Delay Controls */}
                <div>
                  <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
                    <span style={{ fontSize: '11px', fontWeight: 700, color: '#888', textTransform: 'uppercase', letterSpacing: '0.05em' }}>
                      Subtitle Delay
                    </span>
                    <span style={{ fontSize: '13px', color: '#fff', fontWeight: 700, fontVariantNumeric: 'tabular-nums' }}>
                      {subDelay >= 0 ? '+' : ''}{subDelay.toFixed(1)} s
                    </span>
                  </div>
                  <div style={{ display: 'grid', gridTemplateColumns: 'repeat(3, 1fr)', gap: '8px', marginTop: '8px' }}>
                    <button
                      className="liquid-glass-chip"
                      onClick={() => updateSubDelay(subDelay - 0.1)}
                      style={{
                        padding: '8px 0',
                        borderRadius: '6px',
                        color: '#fff',
                        fontSize: '12px',
                        fontWeight: 700,
                        cursor: 'pointer'
                      }}
                      title="Step back 0.1s ([ key)"
                    >
                      - 0.1s
                    </button>
                    <button
                      className="liquid-glass-chip"
                      onClick={() => updateSubDelay(0)}
                      style={{
                        padding: '8px 0',
                        borderRadius: '6px',
                        color: '#ccc',
                        fontSize: '12px',
                        fontWeight: 600,
                        cursor: 'pointer'
                      }}
                      title="Reset Subtitle Delay"
                    >
                      Reset
                    </button>
                    <button
                      className="liquid-glass-chip"
                      onClick={() => updateSubDelay(subDelay + 0.1)}
                      style={{
                        padding: '8px 0',
                        borderRadius: '6px',
                        color: '#fff',
                        fontSize: '12px',
                        fontWeight: 700,
                        cursor: 'pointer'
                      }}
                      title="Step forward 0.1s (] key)"
                    >
                      + 0.1s
                    </button>
                  </div>
                </div>
              </div>
            )}

            {settingsTab === 'quality' && (
              <div className="liquid-glass-tab-pane" style={{ display: 'flex', flexDirection: 'column', gap: '20px' }}>
                {/* Video Quality Info */}
                <div>
                  <span style={{ fontSize: '11px', fontWeight: 700, color: '#bbb', textTransform: 'uppercase', letterSpacing: '0.05em' }}>
                    Video Quality & Codec
                  </span>
                  <div
                    className="liquid-glass-card"
                    style={{
                      marginTop: '8px',
                      padding: '10px 14px',
                      borderRadius: '8px',
                      display: 'flex',
                      alignItems: 'center',
                      justifyContent: 'space-between'
                    }}
                  >
                    <div>
                      <div style={{ fontSize: '14px', fontWeight: 600, color: '#fff' }}>
                        {currentResolution} • {mediaDetails?.vCodec?.toUpperCase() || 'H.264'}
                      </div>
                      <div style={{ fontSize: '11px', color: '#a0a0a6' }}>
                        {isDirect ? 'Direct Playback (Source)' : 'FFmpeg Stream Remux'}
                      </div>
                    </div>
                    <span
                      style={{
                        background: '#e50914',
                        color: '#fff',
                        fontSize: '10px',
                        fontWeight: 800,
                        padding: '2px 6px',
                        borderRadius: '4px'
                      }}
                    >
                      {isDirect ? 'DIRECT' : 'TRANSCODE'}
                    </span>
                  </div>
                </div>

                {/* Playback Speed */}
                <div>
                  <span style={{ fontSize: '11px', fontWeight: 700, color: '#bbb', textTransform: 'uppercase', letterSpacing: '0.05em' }}>
                    Playback Speed
                  </span>
                  <div style={{ display: 'grid', gridTemplateColumns: 'repeat(3, 1fr)', gap: '8px', marginTop: '8px' }}>
                    {[0.5, 0.75, 1.0, 1.25, 1.5, 2.0].map((rate) => (
                      <button
                        key={rate}
                        className={`liquid-glass-chip ${playbackSpeed === rate ? 'is-selected' : ''}`}
                        onClick={() => setPlaybackSpeed(rate)}
                        style={{
                          padding: '8px 0',
                          borderRadius: '6px',
                          color: playbackSpeed === rate ? '#fff' : '#bbb',
                          fontSize: '13px',
                          fontWeight: playbackSpeed === rate ? 700 : 500,
                          cursor: 'pointer'
                        }}
                      >
                        {rate === 1.0 ? '1.0x Normal' : `${rate}x`}
                      </button>
                    ))}
                  </div>
                </div>

                {/* Aspect Ratio / Fit */}
                <div>
                  <span style={{ fontSize: '11px', fontWeight: 700, color: '#bbb', textTransform: 'uppercase', letterSpacing: '0.05em' }}>
                    Aspect Ratio
                  </span>
                  <div style={{ display: 'grid', gridTemplateColumns: 'repeat(3, 1fr)', gap: '8px', marginTop: '8px' }}>
                    {[
                      { key: 'contain', label: 'Contain' },
                      { key: 'cover', label: 'Fill Screen' },
                      { key: 'fill', label: 'Stretch' }
                    ].map((mode) => (
                      <button
                        key={mode.key}
                        className={`liquid-glass-chip ${aspectRatio === mode.key ? 'is-selected' : ''}`}
                        onClick={() => setAspectRatio(mode.key as any)}
                        style={{
                          padding: '8px 0',
                          borderRadius: '6px',
                          color: aspectRatio === mode.key ? '#fff' : '#bbb',
                          fontSize: '13px',
                          fontWeight: aspectRatio === mode.key ? 700 : 500,
                          cursor: 'pointer'
                        }}
                      >
                        {mode.label}
                      </button>
                    ))}
                  </div>
                </div>
              </div>
            )}
          </div>
        </div>
      )}

      {/* Bottom Controls Bar */}
      {!isMiniMode && (
      <div className={`player-controls ${!showControls ? 'hidden-controls' : ''}`}>
        {/* Exact Pointer Seek Bar */}
        <div
          ref={seekTrackRef}
          className="seek-bar-container"
          tabIndex={-1}
          onKeyDown={(e) => {
            if (['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown', 'Space'].includes(e.code)) {
              e.preventDefault();
            }
          }}
          style={{
            position: 'relative',
            width: '100%',
            height: '24px',
            display: 'flex',
            alignItems: 'center',
            cursor: 'pointer',
            touchAction: 'none',
            marginBottom: '10px',
            outline: 'none'
          }}
          onPointerDown={handleSeekPointerDown}
          onPointerMove={handleSeekPointerMove}
          onPointerUp={handleSeekPointerUp}
          onPointerCancel={handleSeekPointerUp}
          onPointerEnter={handleSeekPointerEnter}
          onPointerLeave={handleSeekPointerLeave}
        >
          {/* Hover Time Tooltip (above pointer) */}
          {hoverTime !== null && (
            <div
              className="liquid-glass-surface"
              style={{
                position: 'absolute',
                bottom: '24px',
                left: `${hoverPosition}%`,
                transform: 'translateX(-50%)',
                color: '#fff',
                fontSize: '12px',
                fontWeight: 700,
                padding: '4px 9px',
                borderRadius: '8px',
                pointerEvents: 'none',
                whiteSpace: 'nowrap',
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
                zIndex: 220
              }}
            >
              <span>{formatMediaTime(hoverTime, duration >= 3600)}</span>
            </div>
          )}

          {/* Track background (unwatched: dark gray) */}
          <div
            style={{
              position: 'relative',
              width: '100%',
              height: isHoveringSeek || isDraggingSeek ? '6px' : '4px',
              backgroundColor: '#333333',
              borderRadius: '3px',
              transition: 'height 0.15s ease',
              overflow: 'hidden'
            }}
          >
            {/* Hover ghost highlight */}
            {hoverPosition > 0 && isHoveringSeek && (
              <div
                style={{
                  position: 'absolute',
                  top: 0,
                  left: 0,
                  height: '100%',
                  width: `${hoverPosition}%`,
                  backgroundColor: 'rgba(255, 255, 255, 0.2)',
                  pointerEvents: 'none'
                }}
              />
            )}

            {/* Watched progress fill (pure white) */}
            <div
              ref={progressFillRef}
              style={{
                position: 'absolute',
                top: 0,
                left: 0,
                height: '100%',
                width: `${duration > 0 ? Math.min(100, Math.max(0, (currentTime / duration) * 100)) : 0}%`,
                backgroundColor: '#ffffff',
                pointerEvents: 'none',
                transition: isDraggingSeek ? 'none' : 'width 0.1s linear'
              }}
            />
          </div>

          {/* Scrubber thumb handle (red) */}
          <div
            ref={scrubberThumbRef}
            style={{
              position: 'absolute',
              top: '50%',
              left: `${duration > 0 ? Math.min(100, Math.max(0, (currentTime / duration) * 100)) : 0}%`,
              transform: 'translate(-50%, -50%)',
              width: isHoveringSeek || isDraggingSeek ? '14px' : '0px',
              height: isHoveringSeek || isDraggingSeek ? '14px' : '0px',
              borderRadius: '50%',
              backgroundColor: '#e50914',
              boxShadow: '0 0 6px rgba(0,0,0,0.8), 0 0 2px #fff',
              transition: isDraggingSeek ? 'none' : 'width 0.15s ease, height 0.15s ease',
              pointerEvents: 'none',
              zIndex: 2
            }}
          />
        </div>

        {/* Action Controls Row */}
        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
          {/* Left Actions: Skip Back, Play/Pause, Skip Forward, Next Episode, Time Display */}
          <div style={{ display: 'flex', alignItems: 'center', gap: '16px' }}>
            {/* Skip Back 5s */}
            <button
              className="nfx-icon-btn"
              onClick={() => skip(-5)}
              style={{
                background: 'none',
                border: 'none',
                color: '#fff',
                cursor: 'pointer',
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
                position: 'relative',
                padding: '4px'
              }}
              title="Rewind 5s (Left Arrow)"
            >
              <RotateCcw size={22} />
              <span style={{ position: 'absolute', fontSize: '9px', fontWeight: 800, top: '50%', left: '50%', transform: 'translate(-50%, -42%)' }}>
                5
              </span>
            </button>

            {/* Play/Pause Button */}
            <button
              className="nfx-icon-btn"
              onClick={togglePlay}
              style={{ background: 'none', border: 'none', color: '#fff', cursor: 'pointer', display: 'flex', alignItems: 'center', padding: '4px' }}
              title={isPlaying ? 'Pause (Space)' : 'Play (Space)'}
            >
              {isPlaying ? <Pause size={26} /> : <Play size={26} fill="currentColor" />}
            </button>

            {/* Skip Forward 5s */}
            <button
              className="nfx-icon-btn"
              onClick={() => skip(5)}
              style={{
                background: 'none',
                border: 'none',
                color: '#fff',
                cursor: 'pointer',
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
                position: 'relative',
                padding: '4px'
              }}
              title="Forward 5s (Right Arrow)"
            >
              <RotateCw size={22} />
              <span style={{ position: 'absolute', fontSize: '9px', fontWeight: 800, top: '50%', left: '50%', transform: 'translate(-50%, -42%)' }}>
                5
              </span>
            </button>

            {/* Next Episode Button */}
            {isSeries && (
              <button
                className={hasNextEpisode ? 'nfx-icon-btn' : undefined}
                onClick={onNextEpisode}
                disabled={!hasNextEpisode}
                title={hasNextEpisode ? 'Next Episode (N)' : 'No Next Episode'}
                style={{
                  background: 'none',
                  border: 'none',
                  color: hasNextEpisode ? '#fff' : '#555',
                  cursor: hasNextEpisode ? 'pointer' : 'default',
                  display: 'flex',
                  alignItems: 'center',
                  padding: '2px'
                }}
              >
                <SkipForward size={24} fill={hasNextEpisode ? 'currentColor' : 'none'} />
              </button>
            )}

            {/* Time Stamp */}
            <span ref={timeLabelRef} style={{ fontSize: '13px', color: '#aaa', fontWeight: 500, marginLeft: '6px' }}>
              {formatMediaTime(currentTime, duration >= 3600)} / {formatMediaTime(duration, duration >= 3600)}
            </span>
          </div>

          {/* Right Actions: Volume (Icon + Slider + %), Episodes, Subtitles/Settings, Mini Player, Fullscreen */}
          <div style={{ display: 'flex', alignItems: 'center', gap: '16px', position: 'relative' }}>
            {/* Volume Control: 1% to 100%, mute toggle, animated level bars */}
            <div style={{ display: 'flex', alignItems: 'center', gap: '8px' }}>
              <button
                className="nfx-icon-btn"
                onClick={toggleMute}
                style={{
                  background: 'none',
                  border: 'none',
                  color: '#fff',
                  cursor: 'pointer',
                  display: 'flex',
                  alignItems: 'center',
                  padding: '4px'
                }}
                title="Mute / Unmute (M)"
              >
                <VolumeIcon volume={volume} isMuted={isMuted} size={22} isAnimating={volumeMeterActive} />
              </button>
              <input
                type="range"
                min={0}
                max={100}
                step={1}
                value={isMuted ? 0 : Math.round(volume * 100)}
                onKeyDown={(e) => {
                  if (['ArrowLeft', 'ArrowRight'].includes(e.code)) {
                    e.preventDefault();
                  }
                }}
                onChange={(e) => {
                  const val = parseInt(e.target.value, 10);
                  setVolumeLevel(val / 100, false);
                }}
                style={{ width: '80px', accentColor: '#e50914', cursor: 'pointer' }}
              />
              <span
                style={{
                  fontSize: '12px',
                  color: '#ccc',
                  minWidth: '34px',
                  textAlign: 'left',
                  fontWeight: 600
                }}
              >
                {isMuted ? '0%' : `${Math.round(volume * 100)}%`}
              </span>
            </div>

            {/* Netflix-style Episodes Selector Button */}
            {isSeries && (
              <button
                className="nfx-pill-btn"
                onClick={() => {
                  setShowEpisodesDrawer(!showEpisodesDrawer);
                  setShowSettings(false);
                }}
                aria-label="Episodes"
                title="Episodes"
                style={{
                  background: showEpisodesDrawer ? 'rgba(229, 9, 20, 0.22)' : 'rgba(255, 255, 255, 0.06)',
                  border: showEpisodesDrawer ? '1px solid #e50914' : '1px solid rgba(255, 255, 255, 0.14)',
                  borderRadius: '8px',
                  color: showEpisodesDrawer ? '#e50914' : '#fff',
                  cursor: 'pointer',
                  display: 'flex',
                  alignItems: 'center',
                  padding: '6px 10px',
                  fontSize: '13px',
                  fontWeight: 600
                }}
              >
                <ListVideo size={20} />
              </button>
            )}

            {/* Audio & Subtitles Menu */}
            <button
              className="nfx-pill-btn"
              onClick={() => {
                setShowSettings(!showSettings);
                setShowEpisodesDrawer(false);
              }}
              title="Audio Tracks & Subtitles"
              style={{
                background: showSettings ? 'rgba(229, 9, 20, 0.22)' : 'rgba(255, 255, 255, 0.06)',
                border: showSettings ? '1px solid #e50914' : '1px solid rgba(255, 255, 255, 0.14)',
                borderRadius: '8px',
                color: showSettings ? '#e50914' : '#fff',
                cursor: 'pointer',
                display: 'flex',
                alignItems: 'center',
                gap: '6px',
                padding: '6px 10px',
                fontSize: '13px',
                fontWeight: 600
              }}
            >
              <Captions size={20} />
              <span>Audio & Subs</span>
            </button>

            {/* Mini Player (PiP) Button */}
            <button
              className="nfx-icon-btn"
              onClick={handleOpenMiniPlayer}
              style={{
                background: 'none',
                border: 'none',
                color: '#fff',
                cursor: 'pointer',
                display: 'flex',
                alignItems: 'center',
                padding: '4px'
              }}
              title="Mini Player (Ctrl+M)"
            >
              <PictureInPicture size={22} />
            </button>

            {/* Fullscreen Button */}
            <button
              className="nfx-icon-btn"
              onClick={toggleFullscreen}
              style={{
                background: 'none',
                border: 'none',
                color: '#fff',
                cursor: 'pointer',
                display: 'flex',
                alignItems: 'center',
                padding: '4px'
              }}
              title="Toggle Fullscreen (F)"
            >
              {isFullscreen ? <Minimize size={22} /> : <Maximize size={22} />}
            </button>
          </div>
        </div>
      </div>
      )}

      {/* Instant In-Place MiniPlayer HUD Overlay (Zero-lag, zero re-buffering) */}
      {isMiniMode && (
        <>
          {/* Top Floating Bar */}
          <div
            style={{
              position: 'absolute',
              top: 0,
              left: 0,
              right: 0,
              padding: '8px 12px',
              background: 'linear-gradient(180deg, rgba(0,0,0,0.85) 0%, transparent 100%)',
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'space-between',
              opacity: showControls ? 1 : 0,
              transition: 'opacity 0.22s ease',
              zIndex: 100,
              pointerEvents: 'none'
            }}
          >
            <span
              style={{
                fontSize: '12px',
                fontWeight: 700,
                color: '#fff',
                maxWidth: '58%',
                overflow: 'hidden',
                textOverflow: 'ellipsis',
                whiteSpace: 'nowrap',
                textShadow: '0 1px 3px rgba(0,0,0,0.9)',
                pointerEvents: 'none'
              }}
              title={currentTitle}
            >
              {currentTitle}
            </span>

            <div style={{ display: 'flex', alignItems: 'center', gap: '6px', pointerEvents: showControls ? 'auto' : 'none' }}>
              <button
                className="nfx-pill-btn"
                onClick={handleExitMiniPlayer}
                style={{
                  background: 'rgba(18, 18, 22, 0.78)',
                  border: '1px solid rgba(255, 255, 255, 0.16)',
                  borderRadius: '6px',
                  color: '#fff',
                  cursor: 'pointer',
                  padding: '5px 7px',
                  display: 'flex',
                  alignItems: 'center',
                  justifyContent: 'center'
                }}
                title="Expand to Full Player (Ctrl+M)"
              >
                <Maximize2 size={13} />
              </button>

              <button
                className="nfx-pill-btn"
                onClick={handlePlayerClose}
                style={{
                  background: 'rgba(18, 18, 22, 0.78)',
                  border: '1px solid rgba(255, 255, 255, 0.16)',
                  borderRadius: '6px',
                  color: '#fff',
                  cursor: 'pointer',
                  padding: '5px 7px',
                  display: 'flex',
                  alignItems: 'center',
                  justifyContent: 'center'
                }}
                title="Close Player"
              >
                <X size={14} />
              </button>
            </div>
          </div>

          {/* Center Quick Controls */}
          <div
            style={{
              position: 'absolute',
              top: '50%',
              left: '50%',
              transform: 'translate(-50%, -50%)',
              display: 'flex',
              alignItems: 'center',
              gap: '16px',
              opacity: showControls ? 1 : 0,
              transition: 'opacity 0.22s ease',
              zIndex: 100,
              pointerEvents: 'none'
            }}
          >
            <button
              className="nfx-pill-btn"
              onClick={() => skip(-5)}
              style={{
                background: 'rgba(18, 18, 22, 0.78)',
                border: '1px solid rgba(255, 255, 255, 0.16)',
                borderRadius: '50%',
                color: '#fff',
                width: '34px',
                height: '34px',
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
                cursor: 'pointer',
                pointerEvents: showControls ? 'auto' : 'none'
              }}
              title="Rewind 5s (Left Arrow)"
            >
              <RotateCcw size={16} />
            </button>

            <button
              className="nfx-play-btn"
              onClick={togglePlay}
              style={{
                background: '#e50914',
                border: '1px solid rgba(255, 255, 255, 0.22)',
                borderRadius: '50%',
                color: '#fff',
                width: '42px',
                height: '42px',
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
                cursor: 'pointer',
                boxShadow: '0 4px 14px rgba(229, 9, 20, 0.5)',
                pointerEvents: showControls ? 'auto' : 'none'
              }}
              title={isPlaying ? 'Pause (Space)' : 'Play (Space)'}
            >
              {isPlaying ? <Pause size={20} fill="#fff" /> : <Play size={20} fill="#fff" style={{ marginLeft: '2px' }} />}
            </button>

            <button
              className="nfx-pill-btn"
              onClick={() => skip(5)}
              style={{
                background: 'rgba(18, 18, 22, 0.78)',
                border: '1px solid rgba(255, 255, 255, 0.16)',
                borderRadius: '50%',
                color: '#fff',
                width: '34px',
                height: '34px',
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
                cursor: 'pointer',
                pointerEvents: showControls ? 'auto' : 'none'
              }}
              title="Forward 5s (Right Arrow)"
            >
              <RotateCw size={16} />
            </button>
          </div>

          {/* Bottom Timestamp & Mute Bar */}
          <div
            style={{
              position: 'absolute',
              bottom: '4px',
              left: 0,
              right: 0,
              padding: '4px 10px',
              background: 'linear-gradient(0deg, rgba(0,0,0,0.85) 0%, transparent 100%)',
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'space-between',
              opacity: showControls ? 1 : 0,
              transition: 'opacity 0.22s ease',
              zIndex: 100,
              pointerEvents: 'none'
            }}
          >
            <span ref={miniTimeLabelRef} style={{ fontSize: '11px', color: '#ccc', fontWeight: 600, pointerEvents: 'none' }}>
              {formatMediaTime(videoRef.current?.currentTime || currentTime, duration >= 3600)} / {formatMediaTime(duration, duration >= 3600)}
            </span>

            <button
              className="nfx-icon-btn"
              onClick={toggleMute}
              style={{
                background: 'none',
                border: 'none',
                color: '#fff',
                cursor: 'pointer',
                display: 'flex',
                alignItems: 'center',
                padding: '2px',
                pointerEvents: showControls ? 'auto' : 'none'
              }}
              title="Mute / Unmute (M)"
            >
              <VolumeIcon volume={volume} isMuted={isMuted} size={16} isAnimating={volumeMeterActive} />
            </button>
          </div>

          {/* Thin always-visible bottom progress bar */}
          <div
            style={{
              position: 'absolute',
              bottom: 0,
              left: 0,
              right: 0,
              height: '3px',
              backgroundColor: 'rgba(255, 255, 255, 0.22)',
              zIndex: 120,
              pointerEvents: 'none'
            }}
          >
            <div
              ref={miniProgressFillRef}
              style={{
                height: '100%',
                width: `${duration > 0 ? Math.min(100, Math.max(0, ((videoRef.current?.currentTime || currentTime) / duration) * 100)) : 0}%`,
                backgroundColor: '#e50914',
                transition: 'width 0.1s linear'
              }}
            />
          </div>
        </>
      )}
    </div>
  );
};
