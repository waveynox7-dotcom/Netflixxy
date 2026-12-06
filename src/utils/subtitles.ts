export interface SubtitleTrackInfo {
  id?: string;
  index?: number;
  language?: string;
  label?: string;
  title?: string;
  path?: string;
  isForced?: boolean;
  isDefault?: boolean;
  isCustom?: boolean;
}

export interface SeriesSubtitlePref {
  off: boolean;
  trackId?: string;
  language?: string;
  label?: string;
  title?: string;
  isForced?: boolean;
  isCustom?: boolean;
  customPath?: string | null;
}

export type SubtitlePref = SeriesSubtitlePref;

function isForcedTrack(t: { isForced?: boolean; label?: string; title?: string } | null | undefined): boolean {
  if (!t) return false;
  return Boolean(t.isForced || /forced/i.test(t.label || '') || /forced/i.test(t.title || ''));
}

/**
 * Scores how well a candidate subtitle track matches a saved subtitle preference.
 * Higher score = better match; 0 = not a match.
 */
export function scoreSubtitleMatch(
  sub: SubtitleTrackInfo,
  pref: SeriesSubtitlePref
): number {
  if (!sub || !pref || pref.off) return 0;

  if (pref.customPath && sub.path) {
    if (sub.path.toLowerCase() === pref.customPath.toLowerCase()) {
      return 1000;
    }
  }

  // If preference was a custom file and exact path didn't match this track,
  // allow exact filename/label match only if both are custom/external, never random embedded.
  if (pref.isCustom && !sub.isCustom && sub.path?.toLowerCase() !== pref.customPath?.toLowerCase()) {
    return 0;
  }

  const subForced = isForcedTrack(sub);
  const prefForced = isForcedTrack(pref);
  // Never match a forced track when user selected full subtitles (or vice versa)
  if (subForced !== prefForced) {
    return 0;
  }

  const subLang = (sub.language || '').toLowerCase().trim();
  const prefLang = (pref.language || '').toLowerCase().trim();
  const hasLang = Boolean(subLang && prefLang && subLang !== 'und' && prefLang !== 'und');
  const exactLang = hasLang && subLang === prefLang;
  const prefixLang = hasLang && subLang.slice(0, 2) === prefLang.slice(0, 2);

  const subLabel = (sub.label || '').toLowerCase().trim();
  const prefLabel = (pref.label || '').toLowerCase().trim();
  const exactLabel = Boolean(subLabel && prefLabel && subLabel === prefLabel);

  const subTitle = (sub.title || '').toLowerCase().trim();
  const prefTitle = (pref.title || '').toLowerCase().trim();
  const exactTitle = Boolean(subTitle && prefTitle && subTitle === prefTitle);

  let score = 0;
  if (exactLabel && exactLang) {
    score = 800;
  } else if (exactLabel) {
    score = 700;
  } else if (exactTitle) {
    score = 600;
  } else if (exactLang) {
    score = 500;
  } else if (prefixLang) {
    score = 400;
  } else if (prefLabel && subLabel && prefLabel.length >= 3 && (subLabel.includes(prefLabel) || prefLabel.includes(subLabel))) {
    score = 300;
  }

  if (score > 0 && sub.id && pref.trackId && sub.id === pref.trackId) {
    score += 50;
  }

  return score;
}

export function matchesSubtitlePreference(
  sub: SubtitleTrackInfo,
  pref: SeriesSubtitlePref
): boolean {
  return scoreSubtitleMatch(sub, pref) > 0;
}

export function findBestMatchingSubtitleTrack<T extends SubtitleTrackInfo>(
  tracks: T[],
  pref: SeriesSubtitlePref | null
): T | null {
  if (!tracks || tracks.length === 0 || !pref || pref.off) return null;
  let bestTrack: T | null = null;
  let bestScore = 0;
  for (const track of tracks) {
    const score = scoreSubtitleMatch(track, pref);
    if (score > bestScore) {
      bestScore = score;
      bestTrack = track;
    }
  }
  return bestTrack;
}

export function getSeriesSubtitlePref(seriesId: string): SeriesSubtitlePref | null {
  if (!seriesId) return null;
  try {
    const raw = localStorage.getItem(`series_sub_pref_${seriesId}`);
    if (raw) return JSON.parse(raw);
  } catch {}
  return null;
}

export function saveSeriesSubtitlePref(seriesId: string, pref: SeriesSubtitlePref): void {
  if (!seriesId) return;
  try {
    localStorage.setItem(`series_sub_pref_${seriesId}`, JSON.stringify(pref));
  } catch {}
}

export async function loadMediaSubtitlePref(mediaKey: string): Promise<SeriesSubtitlePref | null> {
  if (!mediaKey) return null;
  try {
    const api = (window as any).electronAPI;
    if (api?.getSubtitlePref) {
      const diskPref = await api.getSubtitlePref(mediaKey);
      if (diskPref) {
        saveSeriesSubtitlePref(mediaKey, diskPref);
        return diskPref;
      }
    }
  } catch {}
  return getSeriesSubtitlePref(mediaKey);
}

export function persistMediaSubtitlePref(mediaKey: string, pref: SeriesSubtitlePref): void {
  if (!mediaKey) return;
  saveSeriesSubtitlePref(mediaKey, pref);
  try {
    const api = (window as any).electronAPI;
    if (api?.saveSubtitlePref) {
      api.saveSubtitlePref(mediaKey, pref).catch(() => {});
    }
  } catch {}
}

export async function loadCustomSubPaths(filePath: string): Promise<string[]> {
  if (!filePath) return [];
  const localPaths: string[] = (() => {
    try {
      const raw = localStorage.getItem(`custom_subs_${filePath}`);
      if (!raw) return [];
      const parsed = JSON.parse(raw);
      return Array.isArray(parsed) ? parsed.filter((p) => typeof p === 'string' && p.trim().length > 0) : [];
    } catch {
      return [];
    }
  })();

  try {
    const api = (window as any).electronAPI;
    if (api?.getCustomSubtitles) {
      const diskPaths: string[] = await api.getCustomSubtitles(filePath);
      if (Array.isArray(diskPaths) && diskPaths.length > 0) {
        const merged = Array.from(new Set([...diskPaths, ...localPaths]));
        try {
          localStorage.setItem(`custom_subs_${filePath}`, JSON.stringify(merged));
        } catch {}
        return merged;
      }
    }
  } catch {}

  return localPaths;
}

export function persistCustomSubPaths(filePath: string, paths: string[]): void {
  if (!filePath) return;
  const clean = paths.filter((p) => typeof p === 'string' && p.trim().length > 0);
  try {
    localStorage.setItem(`custom_subs_${filePath}`, JSON.stringify(clean));
  } catch {}
  try {
    const api = (window as any).electronAPI;
    if (api?.saveCustomSubtitles) {
      api.saveCustomSubtitles(filePath, clean).catch(() => {});
    }
  } catch {}
}
