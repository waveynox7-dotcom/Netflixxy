import React, { useState, useEffect, useRef } from 'react';
import {
  ArrowLeft,
  ArrowRight,
  RotateCw,
  CloudOff,
  Star,
  Globe,
  ExternalLink,
  Play,
  Clock
} from 'lucide-react';
import {
  OnlineUrlEntry,
  normalizeOnlineUrl,
  detectOnlineUrlType,
  getOnlineUrlDisplayLabel,
  getOnlineUrlTypeBadge,
  formatRelativeTime,
  isUrlSaved
} from '../utils/onlineMode';

interface OnlineBrowserViewProps {
  activeUrl: string;
  isOverlayOpen: boolean;
  savedUrls: OnlineUrlEntry[];
  recentUrls: OnlineUrlEntry[];
  onNavigate: (url: string, label?: string) => void;
  onPlayStream: (url: string, label?: string) => void;
  onOpenNativeWindow: (url: string) => void;
  onToggleSaveUrl: (url: string, label?: string) => void;
  onSwitchToOffline: () => void;
}

export const OnlineBrowserView: React.FC<OnlineBrowserViewProps> = ({
  activeUrl,
  isOverlayOpen,
  savedUrls,
  recentUrls,
  onNavigate,
  onPlayStream,
  onOpenNativeWindow,
  onToggleSaveUrl,
  onSwitchToOffline
}) => {
  const [addressInput, setAddressInput] = useState(activeUrl || '');
  const [frameKey, setFrameKey] = useState<number>(0);
  const viewportRef = useRef<HTMLDivElement>(null);

  const hasNativeEmbed =
    typeof window !== 'undefined' &&
    Boolean((window as any).electronAPI?.openOnlineEmbed);

  const currentType = detectOnlineUrlType(activeUrl);
  const isWebsiteUrl = Boolean(activeUrl) && currentType === 'website';

  useEffect(() => {
    setAddressInput(activeUrl || '');
  }, [activeUrl]);

  // Listen to navigation URL updates from embedded Webview2
  useEffect(() => {
    const api = (window as any).electronAPI;
    if (!api?.onOnlineUrlChanged) return;
    const unsub = api.onOnlineUrlChanged((newUrl: string) => {
      if (newUrl && typeof newUrl === 'string') {
        setAddressInput(newUrl);
      }
    });
    return () => {
      if (typeof unsub === 'function') unsub();
    };
  }, []);

  // Mount/navigate embedded native child Webview2 at exact viewport bounds
  useEffect(() => {
    const api = (window as any).electronAPI;
    if (!hasNativeEmbed || !api?.openOnlineEmbed) return;

    if (!isWebsiteUrl) {
      api.closeOnlineEmbed?.();
      return;
    }

    const syncOpenOrBounds = (open: boolean) => {
      const el = viewportRef.current;
      if (!el) return;
      const rect = el.getBoundingClientRect();
      if (rect.width < 50 || rect.height < 50) return;
      if (open) {
        api.openOnlineEmbed(activeUrl, rect.left, rect.top, rect.width, rect.height).catch?.(() => {});
      } else {
        api.setOnlineEmbedBounds?.(rect.left, rect.top, rect.width, rect.height).catch?.(() => {});
      }
    };

    const raf = requestAnimationFrame(() => syncOpenOrBounds(true));

    const ro = new ResizeObserver(() => syncOpenOrBounds(false));
    if (viewportRef.current) ro.observe(viewportRef.current);

    const onResize = () => syncOpenOrBounds(false);
    window.addEventListener('resize', onResize);

    return () => {
      cancelAnimationFrame(raf);
      ro.disconnect();
      window.removeEventListener('resize', onResize);
    };
  }, [hasNativeEmbed, isWebsiteUrl, activeUrl]);

  // Hide embedded native Webview2 whenever a modal or fullscreen player is open above it
  useEffect(() => {
    const api = (window as any).electronAPI;
    if (!hasNativeEmbed || !isWebsiteUrl || !api?.setOnlineEmbedVisible) return;
    api.setOnlineEmbedVisible(!isOverlayOpen).catch?.(() => {});
  }, [hasNativeEmbed, isWebsiteUrl, isOverlayOpen]);

  // Ensure embedded Webview2 closes when OnlineBrowserView unmounts
  useEffect(() => {
    return () => {
      (window as any).electronAPI?.closeOnlineEmbed?.();
    };
  }, []);

  const handleAddressSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    const normalized = normalizeOnlineUrl(addressInput);
    if (!normalized) return;
    const type = detectOnlineUrlType(normalized);
    if (type === 'hls' || type === 'video') {
      onPlayStream(normalized);
    } else {
      onNavigate(normalized);
    }
  };

  const handleBack = () => {
    if (hasNativeEmbed) {
      (window as any).electronAPI?.navOnlineEmbed?.('back');
    }
  };

  const handleForward = () => {
    if (hasNativeEmbed) {
      (window as any).electronAPI?.navOnlineEmbed?.('forward');
    }
  };

  const handleReload = () => {
    if (hasNativeEmbed) {
      (window as any).electronAPI?.navOnlineEmbed?.('reload');
    } else {
      setFrameKey((k) => k + 1);
    }
  };

  const currentBadge = getOnlineUrlTypeBadge(currentType);
  const currentSaved = activeUrl ? isUrlSaved(activeUrl, savedUrls) : false;

  return (
    <div
      style={{
        paddingTop: '68px',
        height: '100vh',
        display: 'flex',
        flexDirection: 'column',
        background: '#0d0d11',
        color: '#fff'
      }}
    >
      {/* Liquid Glass Browser Bar */}
      <div
        style={{
          display: 'flex',
          alignItems: 'center',
          gap: '10px',
          padding: '10px 20px',
          background: 'rgba(18, 18, 24, 0.92)',
          backdropFilter: 'blur(14px)',
          borderBottom: '1px solid rgba(255, 255, 255, 0.08)',
          zIndex: 25
        }}
      >
        {/* Switch back to Offline Mode */}
        <button
          type="button"
          onClick={onSwitchToOffline}
          title="Switch Back to Offline Mode"
          style={{
            display: 'flex',
            alignItems: 'center',
            gap: '6px',
            padding: '7px 12px',
            borderRadius: '8px',
            border: '1px solid rgba(229, 9, 20, 0.45)',
            background: 'rgba(229, 9, 20, 0.16)',
            color: '#fff',
            fontSize: '12px',
            fontWeight: 700,
            cursor: 'pointer',
            flexShrink: 0,
            transition: 'background 0.15s'
          }}
          onMouseEnter={(e) => (e.currentTarget.style.background = 'rgba(229, 9, 20, 0.3)')}
          onMouseLeave={(e) => (e.currentTarget.style.background = 'rgba(229, 9, 20, 0.16)')}
        >
          <CloudOff size={14} />
          Offline Mode
        </button>

        {/* Nav Controls */}
        <div style={{ display: 'flex', alignItems: 'center', gap: '4px', flexShrink: 0 }}>
          <button
            type="button"
            disabled={!isWebsiteUrl}
            onClick={handleBack}
            title="Back"
            style={{
              width: '32px',
              height: '32px',
              borderRadius: '8px',
              border: '1px solid rgba(255, 255, 255, 0.08)',
              background: 'rgba(255, 255, 255, 0.05)',
              color: isWebsiteUrl ? '#fff' : 'rgba(255, 255, 255, 0.25)',
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'center',
              cursor: isWebsiteUrl ? 'pointer' : 'not-allowed'
            }}
          >
            <ArrowLeft size={15} />
          </button>
          <button
            type="button"
            disabled={!isWebsiteUrl}
            onClick={handleForward}
            title="Forward"
            style={{
              width: '32px',
              height: '32px',
              borderRadius: '8px',
              border: '1px solid rgba(255, 255, 255, 0.08)',
              background: 'rgba(255, 255, 255, 0.05)',
              color: isWebsiteUrl ? '#fff' : 'rgba(255, 255, 255, 0.25)',
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'center',
              cursor: isWebsiteUrl ? 'pointer' : 'not-allowed'
            }}
          >
            <ArrowRight size={15} />
          </button>
          <button
            type="button"
            disabled={!activeUrl}
            onClick={handleReload}
            title="Reload"
            style={{
              width: '32px',
              height: '32px',
              borderRadius: '8px',
              border: '1px solid rgba(255, 255, 255, 0.08)',
              background: 'rgba(255, 255, 255, 0.05)',
              color: activeUrl ? '#fff' : 'rgba(255, 255, 255, 0.25)',
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'center',
              cursor: activeUrl ? 'pointer' : 'not-allowed'
            }}
          >
            <RotateCw size={14} />
          </button>
        </div>

        {/* Address Bar */}
        <form
          onSubmit={handleAddressSubmit}
          style={{
            flex: 1,
            display: 'flex',
            alignItems: 'center',
            gap: '8px',
            background: 'rgba(0, 0, 0, 0.45)',
            border: '1px solid rgba(255, 255, 255, 0.14)',
            borderRadius: '9px',
            padding: '5px 10px'
          }}
        >
          <Globe size={14} color="#38bdf8" style={{ flexShrink: 0 }} />
          <input
            type="text"
            value={addressInput}
            onChange={(e) => setAddressInput(e.target.value)}
            placeholder="Enter website URL or .m3u8 / .mp4 stream link..."
            style={{
              flex: 1,
              background: 'transparent',
              border: 'none',
              outline: 'none',
              color: '#fff',
              fontSize: '13px'
            }}
          />
          {activeUrl && (
            <span
              style={{
                fontSize: '10px',
                fontWeight: 700,
                padding: '2px 7px',
                borderRadius: '999px',
                background: currentBadge.bg,
                color: currentBadge.color,
                flexShrink: 0
              }}
            >
              {currentBadge.label}
            </span>
          )}
        </form>

        {/* Action Buttons */}
        {activeUrl && (
          <>
            <button
              type="button"
              onClick={() => onToggleSaveUrl(addressInput || activeUrl)}
              title={currentSaved ? 'Remove from Saved URLs' : 'Save URL'}
              style={{
                width: '34px',
                height: '34px',
                borderRadius: '8px',
                border: '1px solid rgba(255, 255, 255, 0.12)',
                background: currentSaved ? 'rgba(251, 191, 36, 0.14)' : 'rgba(255, 255, 255, 0.06)',
                color: currentSaved ? '#fbbf24' : '#fff',
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
                cursor: 'pointer',
                flexShrink: 0
              }}
            >
              <Star size={15} fill={currentSaved ? '#fbbf24' : 'none'} />
            </button>

            <button
              type="button"
              onClick={() => onPlayStream(normalizeOnlineUrl(addressInput || activeUrl))}
              title="Play URL directly in NetFlixxy Player (.m3u8 / .mp4)"
              style={{
                display: 'flex',
                alignItems: 'center',
                gap: '6px',
                padding: '7px 12px',
                borderRadius: '8px',
                border: '1px solid rgba(56, 189, 248, 0.35)',
                background: 'rgba(56, 189, 248, 0.14)',
                color: '#38bdf8',
                fontSize: '12px',
                fontWeight: 700,
                cursor: 'pointer',
                flexShrink: 0
              }}
            >
              <Play size={13} fill="#38bdf8" />
              Play Stream
            </button>

            <button
              type="button"
              onClick={() => onOpenNativeWindow(addressInput || activeUrl)}
              title="Pop out into separate window"
              style={{
                display: 'flex',
                alignItems: 'center',
                gap: '6px',
                padding: '7px 12px',
                borderRadius: '8px',
                border: '1px solid rgba(255, 255, 255, 0.14)',
                background: 'rgba(255, 255, 255, 0.07)',
                color: '#fff',
                fontSize: '12px',
                fontWeight: 600,
                cursor: 'pointer',
                flexShrink: 0
              }}
            >
              <ExternalLink size={13} />
              Pop Out
            </button>
          </>
        )}
      </div>

      {/* Viewport */}
      <div ref={viewportRef} style={{ flex: 1, position: 'relative', overflow: 'hidden', background: '#0a0a0d' }}>
        {isWebsiteUrl ? (
          hasNativeEmbed ? (
            <div
              style={{
                width: '100%',
                height: '100%',
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
                color: 'rgba(255, 255, 255, 0.4)',
                fontSize: '13px'
              }}
            >
              {isOverlayOpen ? 'Paused while modal is open...' : `Loading ${activeUrl}...`}
            </div>
          ) : (
            <iframe
              key={`${frameKey}_${activeUrl}`}
              src={activeUrl}
              title="NetFlixxy Online Browser"
              allow="autoplay; fullscreen; encrypted-media; picture-in-picture"
              allowFullScreen
              style={{
                width: '100%',
                height: '100%',
                border: 'none',
                background: '#0a0a0d'
              }}
            />
          )
        ) : (
          <div
            style={{
              height: '100%',
              overflowY: 'auto',
              padding: '36px 48px',
              display: 'flex',
              flexDirection: 'column',
              gap: '28px',
              maxWidth: '960px',
              margin: '0 auto'
            }}
          >
            <div>
              <h2 style={{ fontSize: '26px', fontWeight: 800, marginBottom: '6px' }}>Online Mode</h2>
              <p style={{ fontSize: '13.5px', color: 'rgba(255,255,255,0.62)' }}>
                Select a saved or recent URL below, or enter a website / direct <code style={{ color: '#38bdf8' }}>.m3u8</code> /{' '}
                <code style={{ color: '#4ade80' }}>.mp4</code> stream above.
              </p>
            </div>

            {savedUrls.length > 0 && (
              <div>
                <div style={{ display: 'flex', alignItems: 'center', gap: '8px', fontSize: '13px', fontWeight: 700, color: '#fbbf24', marginBottom: '12px' }}>
                  <Star size={14} fill="#fbbf24" />
                  Saved URLs
                </div>
                <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(260px, 1fr))', gap: '12px' }}>
                  {savedUrls.map((entry) => {
                    const badge = getOnlineUrlTypeBadge(entry.type);
                    return (
                      <button
                        key={`hub_saved_${entry.url}`}
                        type="button"
                        onClick={() =>
                          entry.type === 'website'
                            ? onNavigate(entry.url, entry.label)
                            : onPlayStream(entry.url, entry.label)
                        }
                        style={{
                          textAlign: 'left',
                          padding: '14px',
                          borderRadius: '12px',
                          background: 'rgba(255, 255, 255, 0.05)',
                          border: '1px solid rgba(255, 255, 255, 0.1)',
                          color: '#fff',
                          cursor: 'pointer',
                          display: 'flex',
                          flexDirection: 'column',
                          gap: '6px'
                        }}
                      >
                        <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: '8px' }}>
                          <span style={{ fontWeight: 700, fontSize: '14px', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                            {getOnlineUrlDisplayLabel(entry.url, entry.label)}
                          </span>
                          <span style={{ fontSize: '10px', fontWeight: 700, padding: '2px 7px', borderRadius: '999px', background: badge.bg, color: badge.color, flexShrink: 0 }}>
                            {badge.label}
                          </span>
                        </div>
                        <span style={{ fontSize: '11.5px', color: 'rgba(255,255,255,0.5)', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                          {entry.url}
                        </span>
                      </button>
                    );
                  })}
                </div>
              </div>
            )}

            {recentUrls.length > 0 && (
              <div>
                <div style={{ display: 'flex', alignItems: 'center', gap: '8px', fontSize: '13px', fontWeight: 700, color: 'rgba(255,255,255,0.75)', marginBottom: '12px' }}>
                  <Clock size={14} />
                  Recent URLs
                </div>
                <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(260px, 1fr))', gap: '12px' }}>
                  {recentUrls.map((entry) => {
                    const badge = getOnlineUrlTypeBadge(entry.type);
                    return (
                      <button
                        key={`hub_recent_${entry.url}`}
                        type="button"
                        onClick={() =>
                          entry.type === 'website'
                            ? onNavigate(entry.url, entry.label)
                            : onPlayStream(entry.url, entry.label)
                        }
                        style={{
                          textAlign: 'left',
                          padding: '14px',
                          borderRadius: '12px',
                          background: 'rgba(255, 255, 255, 0.04)',
                          border: '1px solid rgba(255, 255, 255, 0.08)',
                          color: '#fff',
                          cursor: 'pointer',
                          display: 'flex',
                          flexDirection: 'column',
                          gap: '6px'
                        }}
                      >
                        <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: '8px' }}>
                          <span style={{ fontWeight: 700, fontSize: '14px', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                            {getOnlineUrlDisplayLabel(entry.url, entry.label)}
                          </span>
                          <span style={{ fontSize: '10px', fontWeight: 700, padding: '2px 7px', borderRadius: '999px', background: badge.bg, color: badge.color, flexShrink: 0 }}>
                            {badge.label}
                          </span>
                        </div>
                        <span style={{ fontSize: '11.5px', color: 'rgba(255,255,255,0.5)', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                          {entry.url} • {formatRelativeTime(entry.lastUsedAt)}
                        </span>
                      </button>
                    );
                  })}
                </div>
              </div>
            )}
          </div>
        )}
      </div>
    </div>
  );
};
