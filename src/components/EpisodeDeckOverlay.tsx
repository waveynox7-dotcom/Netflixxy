import React, { useState, useEffect, useRef, useCallback, useMemo } from 'react';
import { Play, X, ChevronDown, Check } from 'lucide-react';
import { EpisodeItem, SeriesItem, WatchProgress } from '../types/media';

interface EpisodeDeckOverlayProps {
  series: SeriesItem;
  currentEpisode?: EpisodeItem | null;
  seasonsList: number[];
  drawerSeason: number;
  onChangeSeason: (seasonNum: number) => void;
  progressMap: Record<string, WatchProgress>;
  onSelectEpisode?: (episode: EpisodeItem) => void;
  onClose: () => void;
}

function isSameEpisode(a?: EpisodeItem | null, b?: EpisodeItem | null): boolean {
  if (!a || !b) return false;
  if (a.filePath && b.filePath && a.filePath.toLowerCase() === b.filePath.toLowerCase()) return true;
  if (a.id && b.id && String(a.id) === String(b.id)) return true;
  return (
    a.season != null &&
    a.episode != null &&
    b.season != null &&
    b.episode != null &&
    Number(a.season) === Number(b.season) &&
    Number(a.episode) === Number(b.episode)
  );
}

function formatDurationLabel(seconds: number): string | null {
  if (!seconds || seconds <= 0 || !isFinite(seconds)) return null;
  const totalMins = Math.max(1, Math.round(seconds / 60));
  if (totalMins >= 60) {
    const h = Math.floor(totalMins / 60);
    const m = totalMins % 60;
    return m > 0 ? `${h}h ${m} min` : `${h}h`;
  }
  return `${totalMins} min`;
}

function getCleanEpisodeTitle(ep: EpisodeItem): string {
  const raw = (ep.episodeTitle || ep.title || '').trim();
  if (!raw) return '';
  if (new RegExp(`^episode\\s*${ep.episode}$`, 'i').test(raw)) return '';
  return raw;
}

export const EpisodeDeckOverlay: React.FC<EpisodeDeckOverlayProps> = ({
  series,
  currentEpisode,
  seasonsList,
  drawerSeason,
  onChangeSeason,
  progressMap,
  onSelectEpisode,
  onClose
}) => {
  const episodes = useMemo(() => series.seasons[drawerSeason] || [], [series.seasons, drawerSeason]);
  const [seasonMenuOpen, setSeasonMenuOpen] = useState(false);

  const initialIndex = useMemo(() => {
    const idx = episodes.findIndex((ep) => isSameEpisode(ep, currentEpisode));
    return idx >= 0 ? idx : 0;
  }, [episodes, currentEpisode]);

  const [activeIndex, setActiveIndex] = useState<number>(initialIndex);
  const wheelAccumRef = useRef(0);
  const wheelLockRef = useRef(0);
  const dragStartYRef = useRef<number | null>(null);
  const dragDeltaYRef = useRef(0);
  const [dragOffsetY, setDragOffsetY] = useState(0);
  const wasDraggedRef = useRef(false);

  useEffect(() => {
    setActiveIndex(initialIndex);
  }, [drawerSeason, initialIndex]);

  const stepIndex = useCallback(
    (delta: number) => {
      if (episodes.length <= 1) return;
      setActiveIndex((prev) => Math.max(0, Math.min(episodes.length - 1, prev + delta)));
    },
    [episodes.length]
  );

  const playEpisode = useCallback(
    (ep: EpisodeItem) => {
      if (onSelectEpisode) {
        onSelectEpisode(ep);
      }
      onClose();
    },
    [onSelectEpisode, onClose]
  );

  const focusedEp = episodes[activeIndex] || episodes[0] || null;

  // Keyboard navigation while overlay is open
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.code === 'ArrowUp' || e.code === 'ArrowLeft') {
        e.preventDefault();
        e.stopPropagation();
        stepIndex(-1);
      } else if (e.code === 'ArrowDown' || e.code === 'ArrowRight') {
        e.preventDefault();
        e.stopPropagation();
        stepIndex(1);
      } else if (e.code === 'Enter' && focusedEp) {
        e.preventDefault();
        e.stopPropagation();
        playEpisode(focusedEp);
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [stepIndex, focusedEp, playEpisode]);

  const handleWheel = (e: React.WheelEvent<HTMLDivElement>) => {
    e.preventDefault();
    e.stopPropagation();
    const now = performance.now();
    if (now < wheelLockRef.current) return;

    if (Math.abs(e.deltaY) >= 40) {
      stepIndex(e.deltaY > 0 ? 1 : -1);
      wheelAccumRef.current = 0;
      wheelLockRef.current = now + 130;
    } else {
      wheelAccumRef.current += e.deltaY;
      if (Math.abs(wheelAccumRef.current) >= 45) {
        stepIndex(wheelAccumRef.current > 0 ? 1 : -1);
        wheelAccumRef.current = 0;
        wheelLockRef.current = now + 130;
      }
    }
  };

  const handleDeckPointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    dragStartYRef.current = e.clientY;
    dragDeltaYRef.current = 0;
    wasDraggedRef.current = false;
  };

  const handleDeckPointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    if (dragStartYRef.current === null) return;
    const dy = e.clientY - dragStartYRef.current;
    dragDeltaYRef.current = dy;
    if (Math.abs(dy) > 8) {
      wasDraggedRef.current = true;
    }
    const clamped = Math.max(-75, Math.min(75, dy * 0.45));
    setDragOffsetY(clamped);
  };

  const handleDeckPointerEnd = () => {
    if (dragStartYRef.current === null) return;
    const dy = dragDeltaYRef.current;
    dragStartYRef.current = null;
    dragDeltaYRef.current = 0;
    setDragOffsetY(0);
    if (dy < -36) {
      stepIndex(1);
    } else if (dy > 36) {
      stepIndex(-1);
    }
  };

  const focusedDurSec = focusedEp
    ? (focusedEp.duration && focusedEp.duration > 0
        ? focusedEp.duration
        : progressMap[focusedEp.filePath]?.duration || 0)
    : 0;
  const focusedDurLabel = formatDurationLabel(focusedDurSec);
  const focusedTitle = focusedEp ? getCleanEpisodeTitle(focusedEp) : '';
  const focusedOverview = focusedEp?.overview || series.overview || '';
  const focusedProg = focusedEp ? progressMap[focusedEp.filePath] : null;
  const focusedIsCurrent = isSameEpisode(focusedEp, currentEpisode);

  const metaParts: string[] = [`Season ${drawerSeason}`];
  if (series.year) metaParts.push(String(series.year));
  if (focusedDurLabel) metaParts.push(focusedDurLabel);

  return (
    <div
      className="episodes-drawer episode-deck-overlay"
      onClick={(e) => {
        e.stopPropagation();
        if (seasonMenuOpen) {
          setSeasonMenuOpen(false);
          return;
        }
        onClose();
      }}
      onWheel={handleWheel}
      onDoubleClick={(e) => e.stopPropagation()}
    >
      {/* Top Bar */}
      <div className="episode-deck-topbar" onClick={(e) => e.stopPropagation()}>
        <div className="episode-deck-watching">
          <span className="episode-deck-watching-label">You&apos;re Watching</span>
          <span className="episode-deck-watching-title">
            {series.title}
            {currentEpisode ? ` · S${currentEpisode.season} E${currentEpisode.episode}` : ''}
          </span>
        </div>

        <div className="episode-deck-actions">
          {seasonsList.length > 1 ? (
            <div style={{ position: 'relative' }}>
              <button
                type="button"
                className="episode-deck-season-btn"
                onClick={(e) => {
                  e.stopPropagation();
                  setSeasonMenuOpen((v) => !v);
                }}
              >
                <span>Season {drawerSeason}</span>
                <ChevronDown
                  size={15}
                  style={{
                    transform: seasonMenuOpen ? 'rotate(180deg)' : 'rotate(0deg)',
                    transition: 'transform 0.2s ease'
                  }}
                />
              </button>
              {seasonMenuOpen && (
                <div className="episode-deck-season-menu">
                  {seasonsList.map((sNum) => (
                    <button
                      key={sNum}
                      type="button"
                      className={`episode-deck-season-option ${sNum === drawerSeason ? 'is-active' : ''}`}
                      onClick={(e) => {
                        e.stopPropagation();
                        onChangeSeason(sNum);
                        setSeasonMenuOpen(false);
                      }}
                    >
                      <span>Season {sNum}</span>
                      {sNum === drawerSeason && <Check size={14} />}
                    </button>
                  ))}
                </div>
              )}
            </div>
          ) : (
            <div className="episode-deck-season-btn" style={{ cursor: 'default' }}>
              <span>Season {seasonsList[0] || 1}</span>
            </div>
          )}

          <button
            type="button"
            className="episode-deck-close-btn"
            onClick={onClose}
            title="Close Episodes (Esc)"
          >
            <X size={24} strokeWidth={2.2} />
          </button>
        </div>
      </div>

      {/* Main Split Content */}
      <div className="episode-deck-body">
        {/* Left Focused Episode Details */}
        {focusedEp && (
          <div
            key={`${drawerSeason}-${focusedEp.filePath || focusedEp.episode}`}
            className="episode-deck-info"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="episode-deck-series-name">{series.title}</div>
            <div className="episode-deck-meta">{metaParts.join(' · ')}</div>
            <h2 className="episode-deck-heading">Episode {focusedEp.episode}</h2>
            {focusedTitle && <div className="episode-deck-subtitle">{focusedTitle}</div>}
            {focusedOverview && <p className="episode-deck-overview">{focusedOverview}</p>}

            <button
              type="button"
              className="episode-deck-play-btn"
              onClick={() => playEpisode(focusedEp)}
            >
              <Play size={16} fill="#0d0d10" color="#0d0d10" />
              <span>
                {focusedIsCurrent
                  ? `Play episode ${focusedEp.episode}`
                  : focusedProg && focusedProg.percentage > 2 && !focusedProg.completed
                    ? `Resume episode ${focusedEp.episode}`
                    : `Play episode ${focusedEp.episode}`}
              </span>
            </button>
          </div>
        )}

        {/* Right Vertical Stacked Card Carousel */}
        <div
          className="episode-deck-stage-wrap"
          onClick={(e) => e.stopPropagation()}
          onPointerDown={handleDeckPointerDown}
          onPointerMove={handleDeckPointerMove}
          onPointerUp={handleDeckPointerEnd}
          onPointerCancel={handleDeckPointerEnd}
          onPointerLeave={handleDeckPointerEnd}
        >
          <div className="episode-deck-stage">
            {episodes.map((ep, idx) => {
              const offset = idx - activeIndex;
              if (Math.abs(offset) > 2) return null;

              const isFront = offset === 0;
              const isEpCurrent = isSameEpisode(ep, currentEpisode);
              const epThumb = (window as any).electronAPI?.getThumbUrl(ep.thumbnail || ep.filePath);
              const epDurSec =
                ep.duration && ep.duration > 0 ? ep.duration : progressMap[ep.filePath]?.duration || 0;
              const epDurLabel = formatDurationLabel(epDurSec);
              const epCleanTitle = getCleanEpisodeTitle(ep);
              const prog = progressMap[ep.filePath];
              const pct = prog ? Math.max(0, Math.min(100, prog.percentage || 0)) : 0;

              let translateY = 0;
              let scale = 1;
              let opacity = 1;
              let brightness = 1;
              let zIndex = 5;

              if (offset === -1) {
                translateY = -56;
                scale = 0.86;
                opacity = 0.78;
                brightness = 0.72;
                zIndex = 4;
              } else if (offset === 1) {
                translateY = 56;
                scale = 0.86;
                opacity = 0.78;
                brightness = 0.72;
                zIndex = 4;
              } else if (offset === -2) {
                translateY = -98;
                scale = 0.72;
                opacity = 0.34;
                brightness = 0.48;
                zIndex = 3;
              } else if (offset === 2) {
                translateY = 98;
                scale = 0.72;
                opacity = 0.34;
                brightness = 0.48;
                zIndex = 3;
              }

              return (
                <div
                  key={ep.filePath || `${ep.season}-${ep.episode}` || ep.id}
                  className={`episode-deck-card ${isFront ? 'is-front' : ''} ${isEpCurrent ? 'is-current' : ''}`}
                  style={{
                    zIndex,
                    opacity,
                    transform: `translate3d(0, calc(${translateY}% + ${isFront ? dragOffsetY : dragOffsetY * 0.45}px), 0) scale(${scale})`,
                    filter: brightness < 1 ? `brightness(${brightness})` : 'none'
                  }}
                  onClick={() => {
                    if (wasDraggedRef.current) return;
                    if (isFront) {
                      playEpisode(ep);
                    } else {
                      setActiveIndex(idx);
                    }
                  }}
                >
                  <img
                    src={epThumb}
                    alt={ep.title}
                    draggable={false}
                    decoding="async"
                    loading="eager"
                  />
                  <div className="episode-deck-card-scrim" />

                  {isFront && (
                    <div className="episode-deck-card-label">
                      <div className="episode-deck-card-title">
                        {ep.episode}. {epCleanTitle || `Episode ${ep.episode}`}
                      </div>
                      {epDurLabel && <div className="episode-deck-card-dur">{epDurLabel}</div>}
                    </div>
                  )}

                  {prog?.completed && (
                    <div className="episode-deck-card-check" title="Watched">
                      <Check size={12} strokeWidth={3} />
                    </div>
                  )}

                  {pct > 1 && !prog?.completed && (
                    <div className="episode-deck-card-progress">
                      <div style={{ width: `${pct}%` }} />
                    </div>
                  )}
                </div>
              );
            })}
          </div>

          <div className="episode-deck-hint">
            Scroll or swipe to browse · tap the front card to play
          </div>
        </div>
      </div>
    </div>
  );
};
