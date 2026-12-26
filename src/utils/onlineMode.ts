export type OnlineUrlType = 'website' | 'hls' | 'video';

export interface OnlineUrlEntry {
  url: string;
  label?: string;
  type: OnlineUrlType;
  lastUsedAt: number;
}

const SAVED_URLS_KEY = 'netflixxy_online_saved_urls';
const RECENT_URLS_KEY = 'netflixxy_online_recent_urls';
const MAX_RECENT_URLS = 15;

export function normalizeOnlineUrl(rawInput: string): string {
  const trimmed = rawInput.trim();
  if (!trimmed) return '';
  if (/^https?:\/\//i.test(trimmed)) return trimmed;
  return `https://${trimmed}`;
}

export function detectOnlineUrlType(url: string): OnlineUrlType {
  if (!url) return 'website';
  const cleanPath = url.split(/[?#]/)[0].toLowerCase();
  if (cleanPath.endsWith('.m3u8')) return 'hls';
  if (
    cleanPath.endsWith('.mp4') ||
    cleanPath.endsWith('.webm') ||
    cleanPath.endsWith('.m4v') ||
    cleanPath.endsWith('.mov') ||
    cleanPath.endsWith('.ogg')
  ) {
    return 'video';
  }
  return 'website';
}

export function getOnlineUrlDisplayLabel(url: string, customLabel?: string): string {
  if (customLabel && customLabel.trim()) return customLabel.trim();
  try {
    const parsed = new URL(url);
    const pathParts = parsed.pathname.split('/').filter(Boolean);
    const lastPart = pathParts[pathParts.length - 1];
    if (lastPart && /\.(m3u8|mp4|webm|m4v|mov|ogg)$/i.test(lastPart)) {
      return `${parsed.hostname} / ${decodeURIComponent(lastPart)}`;
    }
    return parsed.hostname.replace(/^www\./i, '');
  } catch {
    return url;
  }
}

export function getOnlineUrlTypeBadge(type: OnlineUrlType): { label: string; color: string; bg: string } {
  switch (type) {
    case 'hls':
      return { label: 'HLS .m3u8', color: '#38bdf8', bg: 'rgba(56, 189, 248, 0.14)' };
    case 'video':
      return { label: 'Direct Video', color: '#4ade80', bg: 'rgba(74, 222, 128, 0.14)' };
    default:
      return { label: 'Website', color: '#e2e8f0', bg: 'rgba(255, 255, 255, 0.1)' };
  }
}

export function formatRelativeTime(ts: number): string {
  if (!ts) return '';
  const diff = Math.max(0, Date.now() - ts);
  const mins = Math.floor(diff / 60000);
  if (mins < 1) return 'Just now';
  if (mins < 60) return `${mins}m ago`;
  const hours = Math.floor(mins / 60);
  if (hours < 24) return `${hours}h ago`;
  const days = Math.floor(hours / 24);
  if (days < 30) return `${days}d ago`;
  return new Date(ts).toLocaleDateString();
}

export function loadSavedOnlineUrls(): OnlineUrlEntry[] {
  try {
    const raw = localStorage.getItem(SAVED_URLS_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.filter((item) => item && typeof item.url === 'string');
  } catch {
    return [];
  }
}

export function saveOnlineUrl(rawUrl: string, label?: string): OnlineUrlEntry[] {
  const url = normalizeOnlineUrl(rawUrl);
  if (!url) return loadSavedOnlineUrls();
  const current = loadSavedOnlineUrls();
  const type = detectOnlineUrlType(url);
  const filtered = current.filter((item) => item.url.toLowerCase() !== url.toLowerCase());
  const next: OnlineUrlEntry[] = [
    {
      url,
      label: label?.trim() || undefined,
      type,
      lastUsedAt: Date.now()
    },
    ...filtered
  ];
  try {
    localStorage.setItem(SAVED_URLS_KEY, JSON.stringify(next));
  } catch {}
  return next;
}

export function removeSavedOnlineUrl(url: string): OnlineUrlEntry[] {
  const current = loadSavedOnlineUrls();
  const next = current.filter((item) => item.url.toLowerCase() !== url.toLowerCase());
  try {
    localStorage.setItem(SAVED_URLS_KEY, JSON.stringify(next));
  } catch {}
  return next;
}

export function isUrlSaved(url: string, savedList: OnlineUrlEntry[]): boolean {
  const normalized = normalizeOnlineUrl(url).toLowerCase();
  return savedList.some((item) => item.url.toLowerCase() === normalized);
}

export function loadRecentOnlineUrls(): OnlineUrlEntry[] {
  try {
    const raw = localStorage.getItem(RECENT_URLS_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.filter((item) => item && typeof item.url === 'string');
  } catch {
    return [];
  }
}

export function recordRecentOnlineUrl(rawUrl: string, label?: string): OnlineUrlEntry[] {
  const url = normalizeOnlineUrl(rawUrl);
  if (!url) return loadRecentOnlineUrls();
  const current = loadRecentOnlineUrls();
  const type = detectOnlineUrlType(url);
  const existing = current.find((item) => item.url.toLowerCase() === url.toLowerCase());
  const filtered = current.filter((item) => item.url.toLowerCase() !== url.toLowerCase());
  const next: OnlineUrlEntry[] = [
    {
      url,
      label: label?.trim() || existing?.label,
      type,
      lastUsedAt: Date.now()
    },
    ...filtered
  ].slice(0, MAX_RECENT_URLS);
  try {
    localStorage.setItem(RECENT_URLS_KEY, JSON.stringify(next));
  } catch {}
  return next;
}

export function removeRecentOnlineUrl(url: string): OnlineUrlEntry[] {
  const current = loadRecentOnlineUrls();
  const next = current.filter((item) => item.url.toLowerCase() !== url.toLowerCase());
  try {
    localStorage.setItem(RECENT_URLS_KEY, JSON.stringify(next));
  } catch {}
  return next;
}

export function clearRecentOnlineUrls(): OnlineUrlEntry[] {
  try {
    localStorage.removeItem(RECENT_URLS_KEY);
  } catch {}
  return [];
}
