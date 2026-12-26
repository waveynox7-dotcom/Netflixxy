import React, { useState, useEffect } from 'react';
import { Search, Cloud, Settings as SettingsIcon, Minus, Square, Copy, X } from 'lucide-react';
import logoPng from '../assets/logo.png';

interface NavbarProps {
  activeTab: 'home' | 'series' | 'movies' | 'anime' | 'watched';
  setActiveTab: (tab: 'home' | 'series' | 'movies' | 'anime' | 'watched') => void;
  searchQuery: string;
  setSearchQuery: (query: string) => void;
  onOpenSettings: () => void;
  isOnlineMode?: boolean;
  onOpenOnlineMode: () => void;
  watchedCount?: number;
}

export const Navbar: React.FC<NavbarProps> = ({
  activeTab,
  setActiveTab,
  searchQuery,
  setSearchQuery,
  onOpenSettings,
  isOnlineMode = false,
  onOpenOnlineMode
}) => {
  const [isScrolled, setIsScrolled] = useState(false);
  const [showSearchInput, setShowSearchInput] = useState(false);
  const [isMaximized, setIsMaximized] = useState(true);

  useEffect(() => {
    const api = (window as any).electronAPI;
    api?.windowIsMaximized?.().then((val: boolean) => setIsMaximized(!!val)).catch(() => {});
  }, []);

  useEffect(() => {
    const handleScroll = () => {
      setIsScrolled(window.scrollY > 30);
    };
    window.addEventListener('scroll', handleScroll);
    return () => window.removeEventListener('scroll', handleScroll);
  }, []);

  const handleHeaderMouseDown = (e: React.MouseEvent<HTMLElement>) => {
    if (e.button !== 0 || e.detail !== 1) return;
    if ((e.target as HTMLElement).closest('button, input, a, .no-drag')) return;
    (window as any).electronAPI?.startWindowDrag?.().catch?.(() => {});
  };

  const handleHeaderDoubleClick = (e: React.MouseEvent<HTMLElement>) => {
    if ((e.target as HTMLElement).closest('button, input, a, .no-drag')) return;
    (window as any).electronAPI?.windowToggleMaximize?.().then((val: boolean) => setIsMaximized(!!val)).catch?.(() => {});
  };

  return (
    <header
      data-tauri-drag-region=""
      onMouseDown={handleHeaderMouseDown}
      onDoubleClick={handleHeaderDoubleClick}
      className={`fixed top-0 left-0 right-0 z-50 transition-all duration-300 px-8 py-4 flex items-center justify-between ${
        isScrolled ? 'nav-solid' : 'nav-transparent'
      }`}
      style={{
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'space-between',
        padding: '16px 20px 16px 36px',
        position: 'fixed',
        top: 0,
        left: 0,
        right: 0,
        zIndex: 50,
        WebkitAppRegion: 'drag'
      } as React.CSSProperties}
    >
      <div style={{ display: 'flex', alignItems: 'center', gap: '36px' }}>
        {/* Brand Logo */}
        <div
          className="no-drag"
          onClick={() => setActiveTab('home')}
          style={{
            display: 'flex',
            alignItems: 'center',
            gap: '10px',
            cursor: 'pointer',
            background: 'transparent',
            borderRadius: 0,
            WebkitAppRegion: 'no-drag'
          } as React.CSSProperties}
        >
          <img
            src={logoPng}
            alt="NetFlixxy"
            style={{
              width: '28px',
              height: '28px',
              objectFit: 'contain',
              background: 'transparent',
              borderRadius: 0,
              display: 'block'
            }}
          />
          <span
            style={{
              fontFamily: "'Montserrat', sans-serif",
              fontWeight: 900,
              fontSize: '24px',
              letterSpacing: '0.04em',
              color: '#E50914',
              textTransform: 'uppercase',
              textShadow: '0 2px 10px rgba(229, 9, 20, 0.35)'
            }}
          >
            NetFlixxy
          </span>
        </div>

        {/* Navigation Tabs */}
        <nav className="no-drag" style={{ display: 'flex', gap: '20px', WebkitAppRegion: 'no-drag' } as React.CSSProperties}>
          {(['home', 'series', 'movies', 'anime', 'watched'] as const).map((tab) => (
            <button
              key={tab}
              onClick={() => setActiveTab(tab)}
              style={{
                background: 'none',
                border: 'none',
                color: activeTab === tab ? '#ffffff' : '#b3b3b3',
                fontWeight: activeTab === tab ? 700 : 500,
                fontSize: '14px',
                cursor: 'pointer',
                transition: 'color 0.2s',
                textTransform: 'capitalize'
              }}
              onMouseEnter={(e) => (e.currentTarget.style.color = '#ffffff')}
              onMouseLeave={(e) => {
                if (activeTab !== tab) e.currentTarget.style.color = '#b3b3b3';
              }}
            >
              {tab === 'home' ? 'Home' : tab === 'series' ? 'TV Shows' : tab === 'movies' ? 'Movies' : tab === 'anime' ? 'Anime' : 'Watched'}
            </button>
          ))}
        </nav>
      </div>

      {/* Right Action Icons */}
      <div className="no-drag" style={{ display: 'flex', alignItems: 'center', gap: '14px', WebkitAppRegion: 'no-drag' } as React.CSSProperties}>
        {/* Real-time Search */}
        <div
          style={{
            display: 'flex',
            alignItems: 'center',
            background: showSearchInput || searchQuery ? 'rgba(0,0,0,0.75)' : 'transparent',
            border: showSearchInput || searchQuery ? '1px solid rgba(255,255,255,0.4)' : '1px solid transparent',
            borderRadius: '4px',
            padding: '4px 10px',
            transition: 'all 0.3s'
          }}
        >
          <Search
            size={18}
            color="#ffffff"
            style={{ cursor: 'pointer' }}
            onClick={() => setShowSearchInput(!showSearchInput)}
          />
          {(showSearchInput || searchQuery) && (
            <input
              type="text"
              placeholder="Titles, people, genres..."
              value={searchQuery}
              onChange={(e) => setSearchQuery(e.target.value)}
              autoFocus
              style={{
                background: 'transparent',
                border: 'none',
                outline: 'none',
                color: '#fff',
                fontSize: '13px',
                marginLeft: '8px',
                width: '180px'
              }}
            />
          )}
        </div>

        {/* Online Mode (Cloud) Button beside Search */}
        <button
          type="button"
          onClick={onOpenOnlineMode}
          title={isOnlineMode ? 'Online Mode Active — Click to change URL or switch to Offline Mode' : 'Switch to Online Mode'}
          style={{
            background: isOnlineMode ? 'rgba(56, 189, 248, 0.16)' : 'rgba(255, 255, 255, 0.04)',
            border: isOnlineMode ? '1px solid rgba(56, 189, 248, 0.45)' : '1px solid rgba(255, 255, 255, 0.1)',
            borderRadius: '8px',
            color: isOnlineMode ? '#38bdf8' : '#fff',
            cursor: 'pointer',
            display: 'flex',
            alignItems: 'center',
            gap: '6px',
            padding: isOnlineMode ? '5px 10px' : '6px 8px',
            transition: 'all 0.2s ease'
          }}
          onMouseEnter={(e) => {
            if (!isOnlineMode) {
              e.currentTarget.style.background = 'rgba(255, 255, 255, 0.12)';
              e.currentTarget.style.borderColor = 'rgba(255, 255, 255, 0.25)';
            }
          }}
          onMouseLeave={(e) => {
            if (!isOnlineMode) {
              e.currentTarget.style.background = 'rgba(255, 255, 255, 0.04)';
              e.currentTarget.style.borderColor = 'rgba(255, 255, 255, 0.1)';
            }
          }}
        >
          <Cloud size={18} />
          {isOnlineMode && (
            <span style={{ fontSize: '11.5px', fontWeight: 700, letterSpacing: '0.02em' }}>
              Online
            </span>
          )}
        </button>

        {/* Settings Button */}
        <button
          onClick={onOpenSettings}
          title="Settings"
          style={{
            background: 'none',
            border: 'none',
            color: '#fff',
            cursor: 'pointer',
            display: 'flex',
            alignItems: 'center',
            padding: '4px'
          }}
        >
          <SettingsIcon size={20} />
        </button>

        {/* Minimal Frameless Window Controls */}
        <div style={{ display: 'flex', alignItems: 'center', gap: '2px', marginLeft: '6px' }}>
          <button
            type="button"
            title="Minimize"
            onClick={() => (window as any).electronAPI?.windowMinimize?.()}
            style={{
              width: '32px',
              height: '28px',
              borderRadius: '6px',
              border: 'none',
              background: 'transparent',
              color: 'rgba(255,255,255,0.82)',
              cursor: 'pointer',
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'center',
              transition: 'background 0.15s, color 0.15s'
            }}
            onMouseEnter={(e) => {
              e.currentTarget.style.background = 'rgba(255,255,255,0.14)';
              e.currentTarget.style.color = '#fff';
            }}
            onMouseLeave={(e) => {
              e.currentTarget.style.background = 'transparent';
              e.currentTarget.style.color = 'rgba(255,255,255,0.82)';
            }}
          >
            <Minus size={14} />
          </button>
          <button
            type="button"
            title={isMaximized ? 'Restore' : 'Maximize'}
            onClick={() =>
              (window as any).electronAPI?.windowToggleMaximize?.().then((val: boolean) => setIsMaximized(!!val)).catch?.(() => {})
            }
            style={{
              width: '32px',
              height: '28px',
              borderRadius: '6px',
              border: 'none',
              background: 'transparent',
              color: 'rgba(255,255,255,0.82)',
              cursor: 'pointer',
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'center',
              transition: 'background 0.15s, color 0.15s'
            }}
            onMouseEnter={(e) => {
              e.currentTarget.style.background = 'rgba(255,255,255,0.14)';
              e.currentTarget.style.color = '#fff';
            }}
            onMouseLeave={(e) => {
              e.currentTarget.style.background = 'transparent';
              e.currentTarget.style.color = 'rgba(255,255,255,0.82)';
            }}
          >
            {isMaximized ? <Copy size={11} /> : <Square size={11} />}
          </button>
          <button
            type="button"
            title="Close"
            onClick={() => (window as any).electronAPI?.windowClose?.()}
            style={{
              width: '32px',
              height: '28px',
              borderRadius: '6px',
              border: 'none',
              background: 'transparent',
              color: 'rgba(255,255,255,0.82)',
              cursor: 'pointer',
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'center',
              transition: 'background 0.15s, color 0.15s'
            }}
            onMouseEnter={(e) => {
              e.currentTarget.style.background = '#e50914';
              e.currentTarget.style.color = '#fff';
            }}
            onMouseLeave={(e) => {
              e.currentTarget.style.background = 'transparent';
              e.currentTarget.style.color = 'rgba(255,255,255,0.82)';
            }}
          >
            <X size={14} />
          </button>
        </div>
      </div>

      <style>{`
        @keyframes spin {
          from { transform: rotate(0deg); }
          to { transform: rotate(360deg); }
        }
      `}</style>
    </header>
  );
};
