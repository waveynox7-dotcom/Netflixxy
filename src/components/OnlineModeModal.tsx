import React, { useState, useEffect } from 'react';
import {
  Cloud,
  CloudOff,
  Globe,
  Play,
  Star,
  Trash2,
  X,
  Clock,
  Film,
  ExternalLink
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

interface OnlineModeModalProps {
  isOpen: boolean;
  isOnlineMode: boolean;
  currentUrl: string;
  savedUrls: OnlineUrlEntry[];
  recentUrls: OnlineUrlEntry[];
  onClose: () => void;
  onLaunchUrl: (url: string, label?: string, openNativeWindow?: boolean) => void;
  onSwitchToOffline: () => void;
  onToggleSaveUrl: (url: string, label?: string) => void;
  onRemoveRecentUrl: (url: string) => void;
  onClearRecentUrls: () => void;
}

export const OnlineModeModal: React.FC<OnlineModeModalProps> = ({
  isOpen,
  isOnlineMode,
  currentUrl,
  savedUrls,
  recentUrls,
  onClose,
  onLaunchUrl,
  onSwitchToOffline,
  onToggleSaveUrl,
  onRemoveRecentUrl,
  onClearRecentUrls
}) => {
  const [urlInput, setUrlInput] = useState(currentUrl || '');
  const [labelInput, setLabelInput] = useState('');
  const [activeListTab, setActiveListTab] = useState<'all' | 'saved' | 'recent'>('all');

  useEffect(() => {
    if (isOpen) {
      setUrlInput(currentUrl || '');
      setLabelInput('');
    }
  }, [isOpen, currentUrl]);

  useEffect(() => {
    if (!isOpen) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        onClose();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [isOpen, onClose]);

  if (!isOpen) return null;

  const normalizedPreview = normalizeOnlineUrl(urlInput);
  const detectedType = detectOnlineUrlType(normalizedPreview);
  const typeBadge = getOnlineUrlTypeBadge(detectedType);
  const inputIsSaved = normalizedPreview ? isUrlSaved(normalizedPreview, savedUrls) : false;

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    const normalized = normalizeOnlineUrl(urlInput);
    if (!normalized) return;
    onLaunchUrl(normalized, labelInput.trim() || undefined, false);
  };

  const renderEntryRow = (entry: OnlineUrlEntry, source: 'saved' | 'recent') => {
    const badge = getOnlineUrlTypeBadge(entry.type);
    const saved = isUrlSaved(entry.url, savedUrls);
    const displayLabel = getOnlineUrlDisplayLabel(entry.url, entry.label);

    return (
      <div
        key={`${source}_${entry.url}`}
        style={{
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          gap: '12px',
          padding: '10px 12px',
          borderRadius: '10px',
          background: 'rgba(255, 255, 255, 0.04)',
          border: '1px solid rgba(255, 255, 255, 0.08)',
          transition: 'background 0.15s, border-color 0.15s'
        }}
        onMouseEnter={(e) => {
          e.currentTarget.style.background = 'rgba(255, 255, 255, 0.09)';
          e.currentTarget.style.borderColor = 'rgba(255, 255, 255, 0.18)';
        }}
        onMouseLeave={(e) => {
          e.currentTarget.style.background = 'rgba(255, 255, 255, 0.04)';
          e.currentTarget.style.borderColor = 'rgba(255, 255, 255, 0.08)';
        }}
      >
        <button
          type="button"
          onClick={() => onLaunchUrl(entry.url, entry.label, false)}
          style={{
            flex: 1,
            minWidth: 0,
            background: 'none',
            border: 'none',
            textAlign: 'left',
            cursor: 'pointer',
            color: '#fff',
            display: 'flex',
            alignItems: 'center',
            gap: '10px',
            padding: 0
          }}
        >
          <div
            style={{
              width: '32px',
              height: '32px',
              borderRadius: '8px',
              background: badge.bg,
              color: badge.color,
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'center',
              flexShrink: 0
            }}
          >
            {entry.type === 'website' ? <Globe size={15} /> : <Film size={15} />}
          </div>
          <div style={{ minWidth: 0, flex: 1 }}>
            <div
              style={{
                display: 'flex',
                alignItems: 'center',
                gap: '8px',
                fontSize: '13px',
                fontWeight: 600,
                color: '#fff',
                overflow: 'hidden',
                textOverflow: 'ellipsis',
                whiteSpace: 'nowrap'
              }}
            >
              <span style={{ overflow: 'hidden', textOverflow: 'ellipsis' }}>{displayLabel}</span>
              <span
                style={{
                  fontSize: '10px',
                  fontWeight: 700,
                  padding: '2px 6px',
                  borderRadius: '999px',
                  background: badge.bg,
                  color: badge.color,
                  flexShrink: 0
                }}
              >
                {badge.label}
              </span>
            </div>
            <div
              style={{
                fontSize: '11px',
                color: 'rgba(255, 255, 255, 0.5)',
                overflow: 'hidden',
                textOverflow: 'ellipsis',
                whiteSpace: 'nowrap',
                marginTop: '2px'
              }}
            >
              {entry.url}
              {entry.lastUsedAt ? ` • ${formatRelativeTime(entry.lastUsedAt)}` : ''}
            </div>
          </div>
        </button>

        <div style={{ display: 'flex', alignItems: 'center', gap: '4px', flexShrink: 0 }}>
          <button
            type="button"
            title={saved ? 'Remove from Saved' : 'Save URL'}
            onClick={() => onToggleSaveUrl(entry.url, entry.label)}
            style={{
              background: 'rgba(255, 255, 255, 0.06)',
              border: '1px solid rgba(255, 255, 255, 0.08)',
              borderRadius: '7px',
              width: '28px',
              height: '28px',
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'center',
              cursor: 'pointer',
              color: saved ? '#fbbf24' : 'rgba(255, 255, 255, 0.6)'
            }}
          >
            <Star size={13} fill={saved ? '#fbbf24' : 'none'} />
          </button>

          {entry.type === 'website' && (
            <button
              type="button"
              title="Open in Native App Window"
              onClick={() => onLaunchUrl(entry.url, entry.label, true)}
              style={{
                background: 'rgba(255, 255, 255, 0.06)',
                border: '1px solid rgba(255, 255, 255, 0.08)',
                borderRadius: '7px',
                width: '28px',
                height: '28px',
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
                cursor: 'pointer',
                color: 'rgba(255, 255, 255, 0.72)'
              }}
            >
              <ExternalLink size={13} />
            </button>
          )}

          {source === 'recent' && (
            <button
              type="button"
              title="Remove from Recent"
              onClick={() => onRemoveRecentUrl(entry.url)}
              style={{
                background: 'rgba(255, 255, 255, 0.06)',
                border: '1px solid rgba(255, 255, 255, 0.08)',
                borderRadius: '7px',
                width: '28px',
                height: '28px',
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
                cursor: 'pointer',
                color: 'rgba(255, 255, 255, 0.55)'
              }}
            >
              <Trash2 size={13} />
            </button>
          )}
        </div>
      </div>
    );
  };

  return (
    <div
      className="modal-overlay"
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
      style={{ zIndex: 350 }}
    >
      <div
        className="modal-content"
        style={{
          width: '100%',
          maxWidth: '640px',
          maxHeight: '86vh',
          overflowY: 'auto',
          borderRadius: '18px',
          padding: '24px',
          background: 'linear-gradient(165deg, rgba(24, 24, 30, 0.96) 0%, rgba(14, 14, 18, 0.98) 100%)',
          backdropFilter: 'blur(24px)',
          border: '1px solid rgba(255, 255, 255, 0.12)',
          boxShadow: '0 28px 70px rgba(0, 0, 0, 0.85)'
        }}
      >
        {/* Header */}
        <div style={{ display: 'flex', alignItems: 'flex-start', justifyContent: 'space-between', gap: '12px', marginBottom: '18px' }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: '12px' }}>
            <div
              style={{
                width: '42px',
                height: '42px',
                borderRadius: '12px',
                background: isOnlineMode ? 'rgba(56, 189, 248, 0.16)' : 'rgba(229, 9, 20, 0.16)',
                border: isOnlineMode ? '1px solid rgba(56, 189, 248, 0.35)' : '1px solid rgba(229, 9, 20, 0.35)',
                color: isOnlineMode ? '#38bdf8' : '#e50914',
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center'
              }}
            >
              <Cloud size={21} />
            </div>
            <div>
              <div style={{ display: 'flex', alignItems: 'center', gap: '10px' }}>
                <h2 style={{ fontSize: '20px', fontWeight: 800, color: '#fff', margin: 0 }}>
                  {isOnlineMode ? 'Online Mode' : 'Switch to Online Mode?'}
                </h2>
                <span
                  style={{
                    fontSize: '11px',
                    fontWeight: 700,
                    padding: '2px 8px',
                    borderRadius: '999px',
                    background: isOnlineMode ? 'rgba(56, 189, 248, 0.18)' : 'rgba(255, 255, 255, 0.1)',
                    color: isOnlineMode ? '#38bdf8' : 'rgba(255, 255, 255, 0.72)'
                  }}
                >
                  {isOnlineMode ? 'Active' : 'Currently Offline'}
                </span>
              </div>
              <p style={{ fontSize: '12.5px', color: 'rgba(255, 255, 255, 0.65)', marginTop: '4px' }}>
                Enter a movie/series website URL or a direct <code style={{ color: '#38bdf8' }}>.m3u8</code> /{' '}
                <code style={{ color: '#4ade80' }}>.mp4</code> stream link to access it inside NetFlixxy.
              </p>
            </div>
          </div>

          <button
            type="button"
            onClick={onClose}
            title="Close"
            style={{
              background: 'rgba(255, 255, 255, 0.08)',
              border: '1px solid rgba(255, 255, 255, 0.12)',
              borderRadius: '50%',
              width: '32px',
              height: '32px',
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'center',
              color: '#fff',
              cursor: 'pointer',
              flexShrink: 0
            }}
          >
            <X size={16} />
          </button>
        </div>

        {/* Quick Switch Back to Offline Mode Banner when active */}
        {isOnlineMode && (
          <div
            style={{
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'space-between',
              gap: '12px',
              padding: '10px 14px',
              borderRadius: '10px',
              background: 'rgba(229, 9, 20, 0.1)',
              border: '1px solid rgba(229, 9, 20, 0.28)',
              marginBottom: '16px'
            }}
          >
            <span style={{ fontSize: '12.5px', color: 'rgba(255, 255, 255, 0.85)' }}>
              Want to return to your local movies, series, and anime library?
            </span>
            <button
              type="button"
              onClick={onSwitchToOffline}
              style={{
                display: 'flex',
                alignItems: 'center',
                gap: '6px',
                padding: '7px 13px',
                borderRadius: '8px',
                border: 'none',
                background: '#e50914',
                color: '#fff',
                fontSize: '12px',
                fontWeight: 700,
                cursor: 'pointer',
                flexShrink: 0
              }}
            >
              <CloudOff size={14} />
              Switch to Offline Mode
            </button>
          </div>
        )}

        {/* URL Prompt Form */}
        <form onSubmit={handleSubmit} style={{ display: 'flex', flexDirection: 'column', gap: '10px', marginBottom: '20px' }}>
          <div
            style={{
              display: 'flex',
              alignItems: 'center',
              gap: '8px',
              background: 'rgba(0, 0, 0, 0.45)',
              border: '1px solid rgba(255, 255, 255, 0.16)',
              borderRadius: '10px',
              padding: '6px 10px'
            }}
          >
            <Globe size={16} color="rgba(255,255,255,0.55)" style={{ flexShrink: 0 }} />
            <input
              type="text"
              value={urlInput}
              onChange={(e) => setUrlInput(e.target.value)}
              placeholder="https://example.com or https://.../stream.m3u8"
              autoFocus
              style={{
                flex: 1,
                background: 'transparent',
                border: 'none',
                outline: 'none',
                color: '#fff',
                fontSize: '13.5px',
                padding: '6px 2px'
              }}
            />
            {urlInput.trim() && (
              <span
                style={{
                  fontSize: '10.5px',
                  fontWeight: 700,
                  padding: '3px 8px',
                  borderRadius: '999px',
                  background: typeBadge.bg,
                  color: typeBadge.color,
                  flexShrink: 0
                }}
              >
                {typeBadge.label}
              </span>
            )}
            {urlInput && (
              <button
                type="button"
                onClick={() => setUrlInput('')}
                title="Clear URL"
                style={{
                  background: 'none',
                  border: 'none',
                  color: 'rgba(255,255,255,0.45)',
                  cursor: 'pointer',
                  display: 'flex',
                  padding: '2px'
                }}
              >
                <X size={14} />
              </button>
            )}
          </div>

          <div style={{ display: 'flex', alignItems: 'center', gap: '8px' }}>
            <input
              type="text"
              value={labelInput}
              onChange={(e) => setLabelInput(e.target.value)}
              placeholder="Optional name / label (for saving)"
              style={{
                flex: 1,
                background: 'rgba(0, 0, 0, 0.32)',
                border: '1px solid rgba(255, 255, 255, 0.1)',
                borderRadius: '8px',
                outline: 'none',
                color: '#fff',
                fontSize: '12.5px',
                padding: '8px 12px'
              }}
            />
            <button
              type="button"
              disabled={!normalizedPreview}
              onClick={() => {
                if (normalizedPreview) onToggleSaveUrl(normalizedPreview, labelInput.trim() || undefined);
              }}
              title={inputIsSaved ? 'Remove from Saved URLs' : 'Save URL'}
              style={{
                display: 'flex',
                alignItems: 'center',
                gap: '6px',
                padding: '8px 12px',
                borderRadius: '8px',
                border: '1px solid rgba(255, 255, 255, 0.14)',
                background: inputIsSaved ? 'rgba(251, 191, 36, 0.14)' : 'rgba(255, 255, 255, 0.06)',
                color: inputIsSaved ? '#fbbf24' : 'rgba(255, 255, 255, 0.8)',
                fontSize: '12.5px',
                fontWeight: 600,
                cursor: normalizedPreview ? 'pointer' : 'not-allowed',
                opacity: normalizedPreview ? 1 : 0.5
              }}
            >
              <Star size={14} fill={inputIsSaved ? '#fbbf24' : 'none'} />
              {inputIsSaved ? 'Saved' : 'Save'}
            </button>

            <button
              type="submit"
              disabled={!normalizedPreview}
              style={{
                display: 'flex',
                alignItems: 'center',
                gap: '7px',
                padding: '8px 18px',
                borderRadius: '8px',
                border: 'none',
                background: normalizedPreview ? '#e50914' : 'rgba(229, 9, 20, 0.35)',
                color: '#fff',
                fontSize: '13px',
                fontWeight: 700,
                cursor: normalizedPreview ? 'pointer' : 'not-allowed'
              }}
            >
              <Play size={14} fill="#fff" />
              {isOnlineMode ? 'Open URL' : 'Switch & Open'}
            </button>
          </div>
        </form>

        {/* Saved & Recent Filter Tabs */}
        <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', marginBottom: '12px' }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: '6px' }}>
            {([
              { id: 'all', label: `All (${savedUrls.length + recentUrls.length})` },
              { id: 'saved', label: `Saved (${savedUrls.length})` },
              { id: 'recent', label: `Recent (${recentUrls.length})` }
            ] as const).map((tab) => (
              <button
                key={tab.id}
                type="button"
                onClick={() => setActiveListTab(tab.id)}
                style={{
                  padding: '5px 12px',
                  borderRadius: '999px',
                  border: activeListTab === tab.id ? '1px solid rgba(255,255,255,0.28)' : '1px solid transparent',
                  background: activeListTab === tab.id ? 'rgba(255,255,255,0.12)' : 'transparent',
                  color: activeListTab === tab.id ? '#fff' : 'rgba(255,255,255,0.6)',
                  fontSize: '12px',
                  fontWeight: 600,
                  cursor: 'pointer'
                }}
              >
                {tab.label}
              </button>
            ))}
          </div>

          {recentUrls.length > 0 && (activeListTab === 'all' || activeListTab === 'recent') && (
            <button
              type="button"
              onClick={onClearRecentUrls}
              style={{
                background: 'none',
                border: 'none',
                color: 'rgba(255, 255, 255, 0.5)',
                fontSize: '11.5px',
                cursor: 'pointer'
              }}
            >
              Clear Recent
            </button>
          )}
        </div>

        {/* Lists */}
        <div style={{ display: 'flex', flexDirection: 'column', gap: '14px' }}>
          {(activeListTab === 'all' || activeListTab === 'saved') && (
            <div>
              <div style={{ display: 'flex', alignItems: 'center', gap: '6px', fontSize: '11.5px', fontWeight: 700, color: 'rgba(255,255,255,0.55)', textTransform: 'uppercase', letterSpacing: '0.06em', marginBottom: '8px' }}>
                <Star size={12} color="#fbbf24" />
                Saved URLs
              </div>
              {savedUrls.length === 0 ? (
                <div style={{ fontSize: '12.5px', color: 'rgba(255,255,255,0.42)', padding: '10px 12px', borderRadius: '8px', background: 'rgba(255,255,255,0.02)', border: '1px dashed rgba(255,255,255,0.08)' }}>
                  No saved URLs yet. Star any website or stream link to keep it here.
                </div>
              ) : (
                <div style={{ display: 'flex', flexDirection: 'column', gap: '6px' }}>
                  {savedUrls.map((entry) => renderEntryRow(entry, 'saved'))}
                </div>
              )}
            </div>
          )}

          {(activeListTab === 'all' || activeListTab === 'recent') && (
            <div>
              <div style={{ display: 'flex', alignItems: 'center', gap: '6px', fontSize: '11.5px', fontWeight: 700, color: 'rgba(255,255,255,0.55)', textTransform: 'uppercase', letterSpacing: '0.06em', marginBottom: '8px' }}>
                <Clock size={12} />
                Recent URLs
              </div>
              {recentUrls.length === 0 ? (
                <div style={{ fontSize: '12.5px', color: 'rgba(255,255,255,0.42)', padding: '10px 12px', borderRadius: '8px', background: 'rgba(255,255,255,0.02)', border: '1px dashed rgba(255,255,255,0.08)' }}>
                  No recent URLs yet.
                </div>
              ) : (
                <div style={{ display: 'flex', flexDirection: 'column', gap: '6px' }}>
                  {recentUrls.map((entry) => renderEntryRow(entry, 'recent'))}
                </div>
              )}
            </div>
          )}
        </div>
      </div>
    </div>
  );
};
