import React, { useState, useEffect } from 'react';
import { X, Save, FileText, CheckCircle, AlertTriangle, Copy, Check, RefreshCw, Download, Smartphone, Wifi, Tv } from 'lucide-react';
import { Settings, ScanReport } from '../types/media';
import type { ScanProgressState } from '../hooks/useLibrary';

interface SettingsModalProps {
  settings: Settings | null;
  onClose: () => void;
  onSave: (settings: Partial<Settings>) => void;
  onRescanCurrent?: () => Promise<void> | void;
  onScanNewShows?: () => Promise<void> | void;
  scanning?: boolean;
  scanStatus?: string;
  scanProgress?: ScanProgressState | null;
}

export const SettingsModal: React.FC<SettingsModalProps> = ({
  settings,
  onClose,
  onSave,
  onRescanCurrent,
  onScanNewShows,
  scanning = false,
  scanStatus = '',
  scanProgress = null
}) => {
  const [activeTab, setActiveTab] = useState<'settings' | 'report'>('settings');
  const [movieDirs, setMovieDirs] = useState<string>(
    settings?.movieDirs ? settings.movieDirs.join('\n') : ''
  );
  const [seriesDirs, setSeriesDirs] = useState<string>(
    settings?.seriesDirs ? settings.seriesDirs.join('\n') : ''
  );
  const [animeDirs, setAnimeDirs] = useState<string>(
    settings?.animeDirs ? settings.animeDirs.join('\n') : 'D:\\Movies & Series\\Anime'
  );
  const [thumbDir, setThumbDir] = useState<string>(
    settings?.thumbnailCacheDir || ''
  );
  const [tmdbKey, setTmdbKey] = useState<string>(
    settings?.tmdbApiKey || ''
  );
  const [extPlayer, setExtPlayer] = useState<string>(
    settings?.externalPlayerPath || 'vlc'
  );
  const [miniShortcut, setMiniShortcut] = useState<string>(
    settings?.miniPlayerShortcut || 'CommandOrControl+M'
  );
  const [miniSize, setMiniSize] = useState<'S' | 'M' | 'L'>(
    settings?.miniPlayerSize || 'M'
  );
  const [autoPlayNext, setAutoPlayNext] = useState<boolean>(
    settings?.autoPlayNext ?? true
  );
  const [openInExternal, setOpenInExternal] = useState<boolean>(
    settings?.openInExternalPlayer ?? false
  );
  const [discordRpcEnabled, setDiscordRpcEnabled] = useState<boolean>(
    settings?.discordRpcEnabled ?? true
  );
  const [discordClientId, setDiscordClientId] = useState<string>(
    settings?.discordClientId || ''
  );
  const [phoneModeEnabled, setPhoneModeEnabled] = useState<boolean>(
    settings?.phoneModeEnabled ?? false
  );
  const [phoneUrl, setPhoneUrl] = useState<string>('');
  const [phoneAdapterName, setPhoneAdapterName] = useState<string>('');
  const [phoneIp, setPhoneIp] = useState<string>('');
  const [phoneCustomIp, setPhoneCustomIp] = useState<string>(settings?.phoneModeCustomIp || '');
  const [phonePin, setPhonePin] = useState<string>(settings?.phoneModePin || '1234');
  const [phoneCopied, setPhoneCopied] = useState<boolean>(false);
  const [isTogglingPhone, setIsTogglingPhone] = useState<boolean>(false);
  const [isRefreshingPhone, setIsRefreshingPhone] = useState<boolean>(false);

  // Sync state whenever settings prop updates
  useEffect(() => {
    if (settings) {
      setMovieDirs(settings.movieDirs ? settings.movieDirs.join('\n') : '');
      setSeriesDirs(settings.seriesDirs ? settings.seriesDirs.join('\n') : '');
      setAnimeDirs(settings.animeDirs ? settings.animeDirs.join('\n') : 'D:\\Movies & Series\\Anime');
      setThumbDir(settings.thumbnailCacheDir || '');
      setTmdbKey(settings.tmdbApiKey || '');
      setExtPlayer(settings.externalPlayerPath || 'vlc');
      setMiniShortcut(settings.miniPlayerShortcut || 'CommandOrControl+M');
      setMiniSize(settings.miniPlayerSize || 'M');
      setAutoPlayNext(settings.autoPlayNext ?? true);
      setOpenInExternal(settings.openInExternalPlayer ?? false);
      setDiscordRpcEnabled(settings.discordRpcEnabled ?? true);
      setDiscordClientId(settings.discordClientId || '');
      if (typeof settings.phoneModeEnabled === 'boolean') {
        setPhoneModeEnabled(settings.phoneModeEnabled);
      }
      if (settings.phoneModeCustomIp !== undefined) {
        setPhoneCustomIp(settings.phoneModeCustomIp);
      }
      if (settings.phoneModePin !== undefined) {
        setPhonePin(settings.phoneModePin);
      }
    }
  }, [settings]);

  // Auto-updater state
  const [appVersion, setAppVersion] = useState<string>('1.0.0');
  const [isCheckingUpdate, setIsCheckingUpdate] = useState(false);
  const [updateStatus, setUpdateStatus] = useState<{
    status: 'idle' | 'checking' | 'available' | 'not-available' | 'downloading' | 'downloaded' | 'error' | 'dev-mode';
    version?: string;
    percent?: number;
    message?: string;
  }>({ status: 'idle' });

  useEffect(() => {
    if (typeof window !== 'undefined' && (window as any).electronAPI) {
      const api = (window as any).electronAPI;
      if (api.getAppVersion) {
        api.getAppVersion().then((v: string) => {
          if (v) setAppVersion(v);
        }).catch(() => {});
      }
      if (api.getPhoneModeStatus) {
        api.getPhoneModeStatus().then((status: any) => {
          if (status) {
            setPhoneModeEnabled(Boolean(status.enabled));
            if (status.url) setPhoneUrl(status.url);
            if (status.adapterName) setPhoneAdapterName(status.adapterName);
            if (status.ip) setPhoneIp(status.ip);
            if (status.customIp !== undefined) setPhoneCustomIp(status.customIp);
            if (status.pin) setPhonePin(status.pin);
          }
        }).catch(() => {});
      }
      if (api.onUpdaterStatus) {
        const cleanup = api.onUpdaterStatus((data: any) => {
          if (data) {
            setUpdateStatus(data);
            if (data.status !== 'checking') {
              setIsCheckingUpdate(false);
            }
          }
        });
        return cleanup;
      }
    }
  }, []);

  const handleCheckForUpdates = async () => {
    setIsCheckingUpdate(true);
    setUpdateStatus({ status: 'checking' });
    try {
      if (typeof window !== 'undefined' && (window as any).electronAPI?.checkForUpdates) {
        const res = await (window as any).electronAPI.checkForUpdates();
        if (res && res.status === 'dev-mode') {
          setUpdateStatus({ status: 'dev-mode', message: res.message });
          setIsCheckingUpdate(false);
        } else if (res && res.status === 'error') {
          setUpdateStatus({ status: 'error', message: res.message });
          setIsCheckingUpdate(false);
        }
      }
    } catch (err: any) {
      setUpdateStatus({ status: 'error', message: err?.message || 'Check failed' });
      setIsCheckingUpdate(false);
    }
  };

  const handleQuitAndInstall = () => {
    if (typeof window !== 'undefined' && (window as any).electronAPI?.quitAndInstallUpdate) {
      (window as any).electronAPI.quitAndInstallUpdate();
    }
  };

  const handleTogglePhoneMode = async (enabled: boolean) => {
    setIsTogglingPhone(true);
    setPhoneModeEnabled(enabled);
    try {
      if (typeof window !== 'undefined' && (window as any).electronAPI?.togglePhoneMode) {
        const res = await (window as any).electronAPI.togglePhoneMode(enabled);
        if (res) {
          setPhoneModeEnabled(Boolean(res.enabled));
          if (res.url) setPhoneUrl(res.url);
          if (res.adapterName) setPhoneAdapterName(res.adapterName);
          if (res.ip) setPhoneIp(res.ip);
        }
      }
    } catch (err) {
      console.error('Failed to toggle phone mode:', err);
    } finally {
      setIsTogglingPhone(false);
    }
  };

  const handleRefreshPhoneNetwork = async () => {
    setIsRefreshingPhone(true);
    try {
      if (typeof window !== 'undefined' && (window as any).electronAPI?.refreshPhoneMode) {
        const res = await (window as any).electronAPI.refreshPhoneMode();
        if (res) {
          setPhoneModeEnabled(Boolean(res.enabled));
          if (res.url) setPhoneUrl(res.url);
          if (res.adapterName) setPhoneAdapterName(res.adapterName);
          if (res.ip) setPhoneIp(res.ip);
          if (res.customIp !== undefined) setPhoneCustomIp(res.customIp);
          if (res.pin) setPhonePin(res.pin);
        }
      }
    } catch (err) {
      console.error('Failed to refresh phone network info:', err);
    } finally {
      setIsRefreshingPhone(false);
    }
  };

  const handleCustomIpChange = (newIp: string) => {
    setPhoneCustomIp(newIp);
    if (typeof window !== 'undefined' && (window as any).electronAPI?.updatePhoneConfig) {
      (window as any).electronAPI.updatePhoneConfig({ customIp: newIp, pin: phonePin }).then((res: any) => {
        if (res) {
          if (res.url) setPhoneUrl(res.url);
          if (res.ip) setPhoneIp(res.ip);
          if (res.adapterName) setPhoneAdapterName(res.adapterName);
        }
      }).catch(() => {});
    }
  };

  const handlePinChange = (newPin: string) => {
    setPhonePin(newPin);
    if (typeof window !== 'undefined' && (window as any).electronAPI?.updatePhoneConfig) {
      (window as any).electronAPI.updatePhoneConfig({ customIp: phoneCustomIp, pin: newPin }).catch(() => {});
    }
  };

  const handleCopyPhoneUrl = () => {
    if (!phoneUrl) return;
    navigator.clipboard.writeText(phoneUrl);
    setPhoneCopied(true);
    setTimeout(() => setPhoneCopied(false), 2500);
  };

  // Scan Report state
  const [scanReport, setScanReport] = useState<ScanReport | null>(null);
  const [reportFilter, setReportFilter] = useState('');
  const [reportTab, setReportTab] = useState<'parsed' | 'skipped'>('parsed');
  const [copied, setCopied] = useState(false);
  const [loadingReport, setLoadingReport] = useState(false);

  useEffect(() => {
    if (activeTab === 'report') {
      loadReport();
    }
  }, [activeTab]);

  const loadReport = async () => {
    setLoadingReport(true);
    try {
      if (typeof window !== 'undefined' && (window as any).electronAPI?.getScanReport) {
        const report = await (window as any).electronAPI.getScanReport();
        setScanReport(report);
      }
    } catch (e) {
      console.error('Failed to load scan report:', e);
    } finally {
      setLoadingReport(false);
    }
  };

  // Auto-reload scan report if scanning finishes while viewing report
  useEffect(() => {
    if (!scanning && activeTab === 'report') {
      loadReport();
    }
  }, [scanning, activeTab]);

  const handleTriggerRescanCurrent = async () => {
    onSave({
      movieDirs: movieDirs.split('\n').map((s) => s.trim()).filter(Boolean),
      seriesDirs: seriesDirs.split('\n').map((s) => s.trim()).filter(Boolean),
      animeDirs: animeDirs.split('\n').map((s) => s.trim()).filter(Boolean)
    });
    if (onRescanCurrent) {
      await onRescanCurrent();
    }
  };

  const handleTriggerScanNewShows = async () => {
    onSave({
      movieDirs: movieDirs.split('\n').map((s) => s.trim()).filter(Boolean),
      seriesDirs: seriesDirs.split('\n').map((s) => s.trim()).filter(Boolean),
      animeDirs: animeDirs.split('\n').map((s) => s.trim()).filter(Boolean)
    });
    if (onScanNewShows) {
      await onScanNewShows();
    }
  };

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    onSave({
      movieDirs: movieDirs.split('\n').map((s) => s.trim()).filter(Boolean),
      seriesDirs: seriesDirs.split('\n').map((s) => s.trim()).filter(Boolean),
      animeDirs: animeDirs.split('\n').map((s) => s.trim()).filter(Boolean),
      thumbnailCacheDir: thumbDir.trim(),
      tmdbApiKey: tmdbKey.trim(),
      externalPlayerPath: extPlayer.trim(),
      miniPlayerShortcut: miniShortcut.trim() || 'CommandOrControl+M',
      miniPlayerSize: miniSize,
      autoPlayNext,
      openInExternalPlayer: openInExternal,
      discordRpcEnabled,
      discordClientId: discordClientId.trim(),
      phoneModeEnabled,
      phoneModeCustomIp: phoneCustomIp.trim(),
      phoneModePin: phonePin.trim()
    });
    onClose();
  };

  const handleCopyReport = () => {
    if (!scanReport) return;
    const lines: string[] = [];
    lines.push(`# NetFlixxy Scan Report`);
    lines.push(`Generated: ${scanReport.generatedAt || 'N/A'}`);
    lines.push(`Total Parsed Videos: ${scanReport.totalVideos}`);
    lines.push(`Total Skipped Files: ${scanReport.totalSkipped}`);
    lines.push('');
    lines.push(`## Parsed Files (${scanReport.parsedFiles?.length || 0})`);
    scanReport.parsedFiles?.forEach((f, idx) => {
      lines.push(`${idx + 1}. [${f.category.toUpperCase()}] ${f.title} ${f.season !== null ? `S${f.season}` : ''}${f.episode !== null ? `E${f.episode}` : ''} | Path: ${f.filePath}`);
    });
    lines.push('');
    lines.push(`## Skipped Files (${scanReport.skippedFiles?.length || 0})`);
    scanReport.skippedFiles?.forEach((f, idx) => {
      lines.push(`${idx + 1}. Reason: ${f.reason} | Path: ${f.filePath}`);
    });

    navigator.clipboard.writeText(lines.join('\n'));
    setCopied(true);
    setTimeout(() => setCopied(false), 2500);
  };

  const filteredParsed = (scanReport?.parsedFiles || []).filter((f) => {
    if (!reportFilter) return true;
    const q = reportFilter.toLowerCase();
    return f.title.toLowerCase().includes(q) || f.filePath.toLowerCase().includes(q);
  });

  const filteredSkipped = (scanReport?.skippedFiles || []).filter((f) => {
    if (!reportFilter) return true;
    const q = reportFilter.toLowerCase();
    return f.reason.toLowerCase().includes(q) || f.filePath.toLowerCase().includes(q);
  });

  // Escape key handler: closes SettingsModal first
  useEffect(() => {
    const handleEsc = (e: KeyboardEvent) => {
      if (e.key === 'Escape' || e.code === 'Escape' || e.keyCode === 27) {
        e.preventDefault();
        e.stopPropagation();
        onClose();
      }
    };
    document.addEventListener('keydown', handleEsc, true);
    window.addEventListener('keydown', handleEsc, true);
    return () => {
      document.removeEventListener('keydown', handleEsc, true);
      window.removeEventListener('keydown', handleEsc, true);
    };
  }, [onClose]);

  return (
    <div
      className="modal-overlay"
      style={{
        zIndex: 9999,
        position: 'fixed',
        inset: 0,
        backgroundColor: 'rgba(0, 0, 0, 0.78)',
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'center'
      }}
      onClick={onClose}
    >
      <div
        className="modal-content"
        onClick={(e) => e.stopPropagation()}
        style={{
          maxWidth: activeTab === 'report' ? '900px' : '640px',
          width: '95%',
          maxHeight: '90vh',
          display: 'flex',
          flexDirection: 'column',
          padding: '24px 28px',
          transition: 'max-width 0.2s ease'
        }}
      >
        {/* Header with Tabs */}
        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: '20px', borderBottom: '1px solid #333', paddingBottom: '14px' }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: '20px' }}>
            <h2 style={{ fontSize: '22px', fontWeight: 800, margin: 0 }}>Library Settings</h2>
            <div style={{ display: 'flex', background: '#222', borderRadius: '6px', padding: '3px' }}>
              <button
                type="button"
                onClick={() => setActiveTab('settings')}
                style={{
                  padding: '6px 14px',
                  borderRadius: '4px',
                  border: 'none',
                  fontSize: '13px',
                  fontWeight: 600,
                  cursor: 'pointer',
                  background: activeTab === 'settings' ? '#e50914' : 'transparent',
                  color: '#fff',
                  transition: 'background 0.2s'
                }}
              >
                Folders & Settings
              </button>
              <button
                type="button"
                onClick={() => setActiveTab('report')}
                style={{
                  padding: '6px 14px',
                  borderRadius: '4px',
                  border: 'none',
                  fontSize: '13px',
                  fontWeight: 600,
                  cursor: 'pointer',
                  background: activeTab === 'report' ? '#e50914' : 'transparent',
                  color: '#fff',
                  display: 'flex',
                  alignItems: 'center',
                  gap: '6px',
                  transition: 'background 0.2s'
                }}
              >
                <FileText size={14} />
                <span>Scan Report</span>
              </button>
            </div>
          </div>
          <button
            className="nfx-icon-btn"
            onClick={onClose}
            style={{ background: 'none', border: 'none', color: '#aaa', cursor: 'pointer', padding: '4px', display: 'flex', alignItems: 'center' }}
          >
            <X size={22} />
          </button>
        </div>

        {/* Tab 1: Settings Form */}
        {activeTab === 'settings' && (
          <form onSubmit={handleSubmit} style={{ display: 'flex', flexDirection: 'column', gap: '18px', overflowY: 'auto', paddingRight: '4px' }}>
            {/* Movie Folders */}
            <div>
              <label style={{ display: 'block', fontSize: '13px', fontWeight: 600, color: '#bbb', marginBottom: '6px' }}>
                Movie Folders (one per line)
              </label>
              <textarea
                rows={2}
                value={movieDirs}
                onChange={(e) => setMovieDirs(e.target.value)}
                placeholder="D:\Movies & Series\Movies"
                style={{
                  width: '100%',
                  background: '#242424',
                  border: '1px solid #444',
                  borderRadius: '4px',
                  color: '#fff',
                  padding: '8px 10px',
                  fontSize: '13px',
                  fontFamily: 'monospace'
                }}
              />
            </div>

            {/* TV Series Folders */}
            <div>
              <label style={{ display: 'block', fontSize: '13px', fontWeight: 600, color: '#bbb', marginBottom: '6px' }}>
                TV Series Folders (one per line)
              </label>
              <textarea
                rows={2}
                value={seriesDirs}
                onChange={(e) => setSeriesDirs(e.target.value)}
                placeholder="D:\Movies & Series\Series"
                style={{
                  width: '100%',
                  background: '#242424',
                  border: '1px solid #444',
                  borderRadius: '4px',
                  color: '#fff',
                  padding: '8px 10px',
                  fontSize: '13px',
                  fontFamily: 'monospace'
                }}
              />
            </div>

            {/* Anime Folders */}
            <div>
              <label style={{ display: 'block', fontSize: '13px', fontWeight: 600, color: '#e50914', marginBottom: '6px' }}>
                Anime Folders (one per line - scanned recursively)
              </label>
              <textarea
                rows={2}
                value={animeDirs}
                onChange={(e) => setAnimeDirs(e.target.value)}
                placeholder="D:\Movies & Series\Anime"
                style={{
                  width: '100%',
                  background: '#242424',
                  border: '1px solid #555',
                  borderRadius: '4px',
                  color: '#fff',
                  padding: '8px 10px',
                  fontSize: '13px',
                  fontFamily: 'monospace'
                }}
              />
            </div>

            {/* Library Scanning Section: 2 Rescan Buttons */}
            <div style={{
              padding: '16px',
              background: '#1c1c1c',
              borderRadius: '6px',
              border: '1px solid #333'
            }}>
              <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', flexWrap: 'wrap', gap: '12px' }}>
                <div>
                  <h3 style={{ fontSize: '14px', fontWeight: 700, margin: 0, color: '#fff' }}>Library Scanning</h3>
                  <p style={{ fontSize: '12px', color: '#888', margin: '4px 0 0' }}>
                    Rescan all folders or scan series & anime folders for newly added shows.
                  </p>
                </div>

                <div style={{ display: 'flex', gap: '10px', flexWrap: 'wrap' }}>
                  {/* Button 1: Rescan Current Library */}
                  <button
                    type="button"
                    onClick={handleTriggerRescanCurrent}
                    disabled={scanning}
                    style={{
                      display: 'flex',
                      alignItems: 'center',
                      gap: '7px',
                      padding: '8px 14px',
                      borderRadius: '4px',
                      border: '1px solid #555',
                      background: '#282828',
                      color: '#fff',
                      fontWeight: 600,
                      fontSize: '13px',
                      cursor: scanning ? 'not-allowed' : 'pointer',
                      opacity: scanning ? 0.6 : 1,
                      transition: 'all 0.2s'
                    }}
                    onMouseEnter={(e) => { if (!scanning) e.currentTarget.style.background = '#383838'; }}
                    onMouseLeave={(e) => { e.currentTarget.style.background = '#282828'; }}
                  >
                    <RefreshCw size={14} style={{ animation: scanning ? 'spin 1s linear infinite' : 'none' }} />
                    <span>Rescan current library</span>
                  </button>

                  {/* Button 2: Scan for New Shows */}
                  <button
                    type="button"
                    onClick={handleTriggerScanNewShows}
                    disabled={scanning}
                    style={{
                      display: 'flex',
                      alignItems: 'center',
                      gap: '7px',
                      padding: '8px 14px',
                      borderRadius: '4px',
                      border: '1px solid #e50914',
                      background: '#e50914',
                      color: '#fff',
                      fontWeight: 600,
                      fontSize: '13px',
                      cursor: scanning ? 'not-allowed' : 'pointer',
                      opacity: scanning ? 0.6 : 1,
                      transition: 'all 0.2s'
                    }}
                    onMouseEnter={(e) => { if (!scanning) e.currentTarget.style.background = '#f40612'; }}
                    onMouseLeave={(e) => { e.currentTarget.style.background = '#e50914'; }}
                  >
                    <Tv size={14} />
                    <span>Scan for new shows</span>
                  </button>
                </div>
              </div>

              {/* Cute Animated Live Scanning Progress Bar */}
              {(scanning || scanProgress) && (() => {
                const pct = Math.max(0, Math.min(100, scanProgress?.percent ?? 6));
                const phase = scanProgress?.phase || 'discovering';
                const isDone = !scanning && pct >= 100;
                const phaseTitle =
                  phase === 'complete' || isDone
                    ? 'All caught up!'
                    : phase === 'discovering'
                      ? 'Peeking into folders...'
                      : phase === 'fetching_details'
                        ? 'Grabbing posters & info...'
                        : phase === 'fetching_episodes'
                          ? 'Syncing episode details...'
                          : phase === 'scanning_anime'
                            ? 'Scanning anime...'
                            : 'Scanning shows...';
                const fileDisplay = scanProgress?.currentFile || scanStatus || 'Scanning files...';

                return (
                  <div className="cute-scan-card" style={{ marginTop: '14px' }}>
                    <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: '10px', marginBottom: '10px' }}>
                      <div style={{ display: 'flex', alignItems: 'center', gap: '9px', minWidth: 0 }}>
                        <span className={isDone ? 'cute-scan-done-pop' : 'cute-scan-bounce'} style={{ fontSize: '18px', lineHeight: 1 }}>
                          {isDone ? '✨' : '🍿'}
                        </span>
                        <span style={{ fontSize: '13px', fontWeight: 700, color: '#fff', letterSpacing: '0.01em' }}>
                          {phaseTitle}
                        </span>
                      </div>
                      <div style={{ display: 'flex', alignItems: 'center', gap: '8px', flexShrink: 0 }}>
                        {typeof scanProgress?.count === 'number' && typeof scanProgress?.total === 'number' && scanProgress.total > 0 && (
                          <span style={{ fontSize: '11px', color: '#aaa', fontWeight: 600 }}>
                            {scanProgress.count} / {scanProgress.total}
                          </span>
                        )}
                        <span
                          style={{
                            fontSize: '11px',
                            fontWeight: 800,
                            color: isDone ? '#46d369' : '#fff',
                            background: isDone ? 'rgba(70, 211, 105, 0.18)' : 'rgba(229, 9, 20, 0.25)',
                            border: `1px solid ${isDone ? 'rgba(70, 211, 105, 0.5)' : 'rgba(229, 9, 20, 0.6)'}`,
                            padding: '2px 8px',
                            borderRadius: '999px'
                          }}
                        >
                          {pct}%
                        </span>
                      </div>
                    </div>

                    <div className="cute-scan-track">
                      <div
                        className={`cute-scan-fill ${isDone ? 'is-complete' : ''}`}
                        style={{ width: `${pct}%` }}
                      >
                        {!isDone && <span className="cute-scan-sparkle" />}
                      </div>
                    </div>

                    <div
                      style={{
                        marginTop: '8px',
                        fontSize: '11.5px',
                        color: '#b3b3b3',
                        whiteSpace: 'nowrap',
                        overflow: 'hidden',
                        textOverflow: 'ellipsis'
                      }}
                      title={fileDisplay}
                    >
                      {fileDisplay}
                    </div>
                  </div>
                );
              })()}
            </div>

            {/* Thumbnail Cache Dir */}
            <div>
              <label style={{ display: 'block', fontSize: '13px', fontWeight: 600, color: '#bbb', marginBottom: '6px' }}>
                Thumbnail Cache Folder
              </label>
              <input
                type="text"
                value={thumbDir}
                onChange={(e) => setThumbDir(e.target.value)}
                style={{
                  width: '100%',
                  background: '#242424',
                  border: '1px solid #444',
                  borderRadius: '4px',
                  color: '#fff',
                  padding: '8px 10px',
                  fontSize: '13px'
                }}
              />
            </div>

            {/* External Player Command */}
            <div>
              <label style={{ display: 'block', fontSize: '13px', fontWeight: 600, color: '#bbb', marginBottom: '6px' }}>
                External Player Executable Name or Path
              </label>
              <input
                type="text"
                value={extPlayer}
                onChange={(e) => setExtPlayer(e.target.value)}
                placeholder="vlc or mpv or C:\Program Files\VideoLAN\VLC\vlc.exe"
                style={{
                  width: '100%',
                  background: '#242424',
                  border: '1px solid #444',
                  borderRadius: '4px',
                  color: '#fff',
                  padding: '8px 10px',
                  fontSize: '13px'
                }}
              />
            </div>

            {/* TMDB API Key */}
            <div>
              <label style={{ display: 'block', fontSize: '13px', fontWeight: 600, color: '#bbb', marginBottom: '6px' }}>
                Optional TMDB API Key (Fetches & caches metadata when online)
              </label>
              <input
                type="password"
                value={tmdbKey}
                onChange={(e) => setTmdbKey(e.target.value)}
                placeholder="Enter TMDB v3 API Key"
                style={{
                  width: '100%',
                  background: '#242424',
                  border: '1px solid #444',
                  borderRadius: '4px',
                  color: '#fff',
                  padding: '8px 10px',
                  fontSize: '13px'
                }}
              />
            </div>

            {/* Mini Player Shortcut */}
            <div>
              <label style={{ display: 'block', fontSize: '13px', fontWeight: 600, color: '#bbb', marginBottom: '6px' }}>
                Mini Player Global Shortcut (e.g. CommandOrControl+M, Alt+M)
              </label>
              <input
                type="text"
                value={miniShortcut}
                onChange={(e) => setMiniShortcut(e.target.value)}
                placeholder="CommandOrControl+M"
                style={{
                  width: '100%',
                  background: '#242424',
                  border: '1px solid #444',
                  borderRadius: '4px',
                  color: '#fff',
                  padding: '8px 10px',
                  fontSize: '13px'
                }}
              />
            </div>

            {/* Mini Player Size */}
            <div>
              <label style={{ display: 'block', fontSize: '13px', fontWeight: 600, color: '#bbb', marginBottom: '6px' }}>
                Mini Player Default Size
              </label>
              <select
                value={miniSize}
                onChange={(e) => setMiniSize(e.target.value as 'S' | 'M' | 'L')}
                style={{
                  width: '100%',
                  background: '#242424',
                  border: '1px solid #444',
                  borderRadius: '4px',
                  color: '#fff',
                  padding: '8px 10px',
                  fontSize: '13px',
                  cursor: 'pointer'
                }}
              >
                <option value="S">Small (360 × 202)</option>
                <option value="M">Medium (480 × 270)</option>
                <option value="L">Large (640 × 360)</option>
              </select>
            </div>

            {/* Playback Preferences */}
            <div style={{ display: 'flex', flexDirection: 'column', gap: '10px', marginTop: '4px' }}>
              <label style={{ display: 'flex', alignItems: 'center', gap: '10px', cursor: 'pointer', fontSize: '13px', color: '#ddd' }}>
                <input
                  type="checkbox"
                  checked={autoPlayNext}
                  onChange={(e) => setAutoPlayNext(e.target.checked)}
                  style={{ accentColor: '#e50914', width: '16px', height: '16px', cursor: 'pointer' }}
                />
                <span>Auto-play next episode when countdown finishes</span>
              </label>

              <label style={{ display: 'flex', alignItems: 'center', gap: '10px', cursor: 'pointer', fontSize: '13px', color: '#ddd' }}>
                <input
                  type="checkbox"
                  checked={openInExternal}
                  onChange={(e) => setOpenInExternal(e.target.checked)}
                  style={{ accentColor: '#e50914', width: '16px', height: '16px', cursor: 'pointer' }}
                />
                <span>Open videos directly in External Player (VLC / MPV)</span>
              </label>

              <label style={{ display: 'flex', alignItems: 'center', gap: '10px', cursor: 'pointer', fontSize: '13px', color: '#ddd' }}>
                <input
                  type="checkbox"
                  checked={discordRpcEnabled}
                  onChange={(e) => setDiscordRpcEnabled(e.target.checked)}
                  style={{ accentColor: '#5865F2', width: '16px', height: '16px', cursor: 'pointer' }}
                />
                <span>Enable Discord Rich Presence (Show Movie/Show, Season & Episode, Timeline, Poster, and NetFlixxy badge)</span>
              </label>

              {discordRpcEnabled && (
                <div style={{ marginTop: '4px', paddingLeft: '26px' }}>
                  <label style={{ display: 'block', fontSize: '11px', color: '#888', marginBottom: '4px' }}>
                    Discord Application ID (Optional):
                  </label>
                  <input
                    type="text"
                    value={discordClientId}
                    onChange={(e) => setDiscordClientId(e.target.value)}
                    placeholder="1392902149163319398 (Default NetFlixxy Profile)"
                    style={{
                      width: '100%',
                      maxWidth: '360px',
                      background: '#141414',
                      border: '1px solid #333',
                      borderRadius: '4px',
                      padding: '6px 10px',
                      color: '#fff',
                      fontSize: '12px',
                      outline: 'none'
                    }}
                  />
                </div>
              )}
            </div>

            {/* Phone Streaming Mode (Wi-Fi) */}
            <div style={{ marginTop: '16px', padding: '16px', background: '#1c1c1c', borderRadius: '6px', border: phoneModeEnabled ? '1px solid #e50914' : '1px solid #333', transition: 'border-color 0.2s' }}>
              <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', flexWrap: 'wrap', gap: '12px' }}>
                <div style={{ flex: 1, minWidth: '240px' }}>
                  <div style={{ display: 'flex', alignItems: 'center', gap: '8px' }}>
                    <Smartphone size={18} style={{ color: phoneModeEnabled ? '#e50914' : '#888' }} />
                    <h3 style={{ fontSize: '14px', fontWeight: 700, margin: 0, color: '#fff' }}>Phone Streaming Mode (Home Wi-Fi)</h3>
                    <span style={{
                      fontSize: '11px',
                      padding: '2px 8px',
                      borderRadius: '10px',
                      fontWeight: 600,
                      background: phoneModeEnabled ? 'rgba(70, 211, 105, 0.15)' : '#2c2c2c',
                      color: phoneModeEnabled ? '#46d369' : '#888',
                      border: phoneModeEnabled ? '1px solid #46d369' : '1px solid #444'
                    }}>
                      {phoneModeEnabled ? 'Active' : 'Off'}
                    </span>
                  </div>
                  <p style={{ fontSize: '12px', color: '#888', margin: '4px 0 0' }}>
                    Stream your offline movies and series directly to any phone or tablet on your home Wi-Fi via browser. No app required.
                  </p>
                </div>

                {/* Toggle switch */}
                <label style={{ position: 'relative', display: 'inline-block', width: '48px', height: '26px', cursor: 'pointer', flexShrink: 0 }}>
                  <input
                    type="checkbox"
                    checked={phoneModeEnabled}
                    disabled={isTogglingPhone}
                    onChange={(e) => handleTogglePhoneMode(e.target.checked)}
                    style={{ opacity: 0, width: 0, height: 0 }}
                  />
                  <span style={{
                    position: 'absolute',
                    cursor: 'pointer',
                    inset: 0,
                    backgroundColor: phoneModeEnabled ? '#e50914' : '#333',
                    borderRadius: '26px',
                    transition: '0.2s',
                    border: '1px solid #444'
                  }}>
                    <span style={{
                      position: 'absolute',
                      content: '""',
                      height: '18px',
                      width: '18px',
                      left: phoneModeEnabled ? '25px' : '3px',
                      bottom: '3px',
                      backgroundColor: '#fff',
                      borderRadius: '50%',
                      transition: '0.2s'
                    }} />
                  </span>
                </label>
              </div>

              {/* Phone Streaming Mode Details when Enabled */}
              {phoneModeEnabled && (
                <div style={{ marginTop: '14px', display: 'flex', flexDirection: 'column', gap: '12px' }}>
                  {/* URL Display Card */}
                  {phoneUrl && (
                    <div style={{
                      padding: '12px 14px',
                      background: '#242424',
                      borderRadius: '4px',
                      border: '1px solid #3a3a3a',
                      display: 'flex',
                      alignItems: 'center',
                      justifyContent: 'space-between',
                      gap: '12px',
                      flexWrap: 'wrap'
                    }}>
                      <div style={{ display: 'flex', alignItems: 'center', gap: '10px' }}>
                        <Wifi size={18} style={{ color: '#46d369' }} />
                        <div>
                          <div style={{ fontSize: '11px', color: '#aaa', textTransform: 'uppercase', letterSpacing: '0.5px' }}>
                            Open in phone browser:
                          </div>
                          <div style={{ fontSize: '15px', fontWeight: 700, color: '#fff', fontFamily: 'monospace', marginTop: '2px' }}>
                            {phoneUrl}
                          </div>
                          <div style={{ fontSize: '11px', color: '#888', marginTop: '2px' }}>
                            Adapter: <strong style={{ color: '#ccc' }}>{phoneAdapterName || 'Wi-Fi'}</strong> &bull; IP: <strong style={{ color: '#ccc' }}>{phoneIp || '10.120.62.211'}</strong>
                          </div>
                        </div>
                      </div>
                      <div style={{ display: 'flex', alignItems: 'center', gap: '8px' }}>
                        <button
                          type="button"
                          onClick={handleRefreshPhoneNetwork}
                          disabled={isRefreshingPhone}
                          title="Refresh network adapter"
                          style={{
                            display: 'flex',
                            alignItems: 'center',
                            gap: '5px',
                            padding: '6px 10px',
                            borderRadius: '4px',
                            border: '1px solid #555',
                            background: '#333',
                            color: '#ccc',
                            fontSize: '12px',
                            cursor: 'pointer'
                          }}
                        >
                          <RefreshCw size={13} className={isRefreshingPhone ? 'animate-spin' : ''} />
                          {isRefreshingPhone ? 'Refreshing...' : 'Refresh'}
                        </button>
                        <button
                          type="button"
                          onClick={handleCopyPhoneUrl}
                          style={{
                            display: 'flex',
                            alignItems: 'center',
                            gap: '6px',
                            padding: '6px 12px',
                            borderRadius: '4px',
                            border: '1px solid #555',
                            background: phoneCopied ? '#46d369' : '#333',
                            color: phoneCopied ? '#000' : '#fff',
                            fontSize: '12px',
                            fontWeight: 600,
                            cursor: 'pointer',
                            transition: 'all 0.2s'
                          }}
                        >
                          {phoneCopied ? <Check size={14} /> : <Copy size={14} />}
                          {phoneCopied ? 'Copied!' : 'Copy Link'}
                        </button>
                      </div>
                    </div>
                  )}

                  {/* Custom IP Override & PIN Controls */}
                  <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(220px, 1fr))', gap: '12px' }}>
                    <div>
                      <label style={{ display: 'block', fontSize: '12px', color: '#bbb', marginBottom: '4px', fontWeight: 600 }}>
                        Custom IP Override (Optional):
                      </label>
                      <input
                        type="text"
                        value={phoneCustomIp}
                        onChange={(e) => handleCustomIpChange(e.target.value)}
                        placeholder="e.g. 10.120.62.211"
                        style={{
                          width: '100%',
                          background: '#242424',
                          border: '1px solid #3a3a3a',
                          borderRadius: '4px',
                          padding: '7px 10px',
                          color: '#fff',
                          fontSize: '13px',
                          outline: 'none',
                          boxSizing: 'border-box'
                        }}
                      />
                      <span style={{ fontSize: '11px', color: '#777', display: 'block', marginTop: '2px' }}>
                        Type a different LAN IP if auto-pick picked the wrong adapter.
                      </span>
                    </div>

                    <div>
                      <label style={{ display: 'block', fontSize: '12px', color: '#bbb', marginBottom: '4px', fontWeight: 600 }}>
                        Phone Mode PIN:
                      </label>
                      <input
                        type="text"
                        value={phonePin}
                        onChange={(e) => handlePinChange(e.target.value)}
                        placeholder="1234"
                        maxLength={20}
                        style={{
                          width: '100%',
                          background: '#242424',
                          border: '1px solid #3a3a3a',
                          borderRadius: '4px',
                          padding: '7px 10px',
                          color: '#fff',
                          fontSize: '13px',
                          outline: 'none',
                          boxSizing: 'border-box'
                        }}
                      />
                      <span style={{ fontSize: '11px', color: '#777', display: 'block', marginTop: '2px' }}>
                        Required to authorize library rescanning from phone browser.
                      </span>
                    </div>
                  </div>
                </div>
              )}
            </div>

            {/* Software Updates */}
            <div style={{ marginTop: '16px', padding: '16px', background: '#1c1c1c', borderRadius: '6px', border: '1px solid #333' }}>
              <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', flexWrap: 'wrap', gap: '12px' }}>
                <div>
                  <div style={{ display: 'flex', alignItems: 'center', gap: '8px' }}>
                    <h3 style={{ fontSize: '14px', fontWeight: 700, margin: 0, color: '#fff' }}>Software Updates</h3>
                    <span style={{ fontSize: '11px', background: '#2c2c2c', padding: '2px 8px', borderRadius: '10px', color: '#aaa', border: '1px solid #444' }}>
                      v{appVersion}
                    </span>
                  </div>
                  <p style={{ fontSize: '12px', color: updateStatus.status === 'error' ? '#e50914' : updateStatus.status === 'downloaded' ? '#46d369' : '#888', margin: '4px 0 0' }}>
                    {updateStatus.status === 'idle' && 'Check GitHub Releases for new updates'}
                    {updateStatus.status === 'checking' && 'Checking for updates...'}
                    {updateStatus.status === 'available' && `New update v${updateStatus.version || ''} available! Downloading...`}
                    {updateStatus.status === 'downloading' && `Downloading update: ${updateStatus.percent || 0}%`}
                    {updateStatus.status === 'downloaded' && `Update v${updateStatus.version || ''} downloaded and ready to install!`}
                    {updateStatus.status === 'not-available' && 'You are already on the latest version.'}
                    {updateStatus.status === 'dev-mode' && (updateStatus.message || 'Development mode')}
                    {updateStatus.status === 'error' && (updateStatus.message || 'Update check failed')}
                  </p>
                </div>

                {updateStatus.status === 'downloaded' ? (
                  <button
                    type="button"
                    onClick={handleQuitAndInstall}
                    style={{
                      display: 'flex',
                      alignItems: 'center',
                      gap: '6px',
                      padding: '7px 14px',
                      borderRadius: '4px',
                      border: 'none',
                      background: '#46d369',
                      color: '#000',
                      fontWeight: 700,
                      fontSize: '13px',
                      cursor: 'pointer'
                    }}
                  >
                    <Download size={14} />
                    Restart & Update
                  </button>
                ) : (
                  <button
                    type="button"
                    onClick={handleCheckForUpdates}
                    disabled={isCheckingUpdate || updateStatus.status === 'downloading'}
                    style={{
                      display: 'flex',
                      alignItems: 'center',
                      gap: '6px',
                      padding: '7px 14px',
                      borderRadius: '4px',
                      border: '1px solid #555',
                      background: isCheckingUpdate ? '#333' : '#282828',
                      color: '#fff',
                      fontWeight: 600,
                      fontSize: '13px',
                      cursor: isCheckingUpdate ? 'wait' : 'pointer',
                      opacity: isCheckingUpdate ? 0.7 : 1
                    }}
                  >
                    <RefreshCw size={13} style={{ animation: isCheckingUpdate ? 'spin 1s linear infinite' : 'none' }} />
                    {isCheckingUpdate ? 'Checking...' : 'Check for Updates'}
                  </button>
                )}
              </div>

              {/* Progress bar when downloading */}
              {updateStatus.status === 'downloading' && (
                <div style={{ marginTop: '12px', background: '#333', height: '6px', borderRadius: '3px', overflow: 'hidden' }}>
                  <div
                    style={{
                      width: `${updateStatus.percent || 0}%`,
                      height: '100%',
                      background: '#e50914',
                      transition: 'width 0.2s ease'
                    }}
                  />
                </div>
              )}
            </div>

            {/* Actions */}
            <div style={{ display: 'flex', justifyContent: 'flex-end', gap: '12px', marginTop: '10px' }}>
              <button
                type="button"
                onClick={onClose}
                style={{
                  background: 'transparent',
                  border: '1px solid #555',
                  color: '#ddd',
                  padding: '8px 18px',
                  borderRadius: '4px',
                  cursor: 'pointer',
                  fontSize: '14px'
                }}
              >
                Cancel
              </button>
              <button
                type="submit"
                style={{
                  background: '#e50914',
                  border: 'none',
                  color: '#fff',
                  padding: '8px 22px',
                  borderRadius: '4px',
                  cursor: 'pointer',
                  fontSize: '14px',
                  fontWeight: 600,
                  display: 'flex',
                  alignItems: 'center',
                  gap: '6px'
                }}
              >
                <Save size={16} />
                <span>Save Settings</span>
              </button>
            </div>
          </form>
        )}

        {/* Tab 2: Scan Report */}
        {activeTab === 'report' && (
          <div style={{ display: 'flex', flexDirection: 'column', flex: 1, minHeight: 0, gap: '16px' }}>
            {/* Top Bar Summary & Actions */}
            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '12px' }}>
              <div style={{ display: 'flex', gap: '16px', alignItems: 'center' }}>
                <div style={{ background: '#1c361e', border: '1px solid #2e7d32', padding: '6px 14px', borderRadius: '6px', display: 'flex', alignItems: 'center', gap: '8px' }}>
                  <CheckCircle size={16} color="#4caf50" />
                  <span style={{ fontSize: '13px', color: '#c8e6c9', fontWeight: 600 }}>
                    Parsed Videos: <strong>{scanReport?.totalVideos || 0}</strong>
                  </span>
                </div>
                <div style={{ background: '#3b2219', border: '1px solid #b71c1c', padding: '6px 14px', borderRadius: '6px', display: 'flex', alignItems: 'center', gap: '8px' }}>
                  <AlertTriangle size={16} color="#ff5252" />
                  <span style={{ fontSize: '13px', color: '#ffcdd2', fontWeight: 600 }}>
                    Skipped Files: <strong>{scanReport?.totalSkipped || 0}</strong>
                  </span>
                </div>
                {scanReport?.generatedAt && (
                  <span style={{ fontSize: '12px', color: '#888' }}>
                    Scanned: {new Date(scanReport.generatedAt).toLocaleString()}
                  </span>
                )}
              </div>

              <div style={{ display: 'flex', gap: '10px' }}>
                <button
                  type="button"
                  onClick={loadReport}
                  title="Reload Report"
                  style={{
                    background: '#2a2a2a',
                    border: '1px solid #444',
                    color: '#ddd',
                    padding: '6px 12px',
                    borderRadius: '4px',
                    cursor: 'pointer',
                    display: 'flex',
                    alignItems: 'center',
                    gap: '6px',
                    fontSize: '13px'
                  }}
                >
                  <RefreshCw size={14} className={loadingReport ? 'animate-spin' : ''} />
                  <span>Refresh</span>
                </button>
                <button
                  type="button"
                  onClick={handleCopyReport}
                  style={{
                    background: copied ? '#2e7d32' : '#e50914',
                    border: 'none',
                    color: '#fff',
                    padding: '6px 14px',
                    borderRadius: '4px',
                    cursor: 'pointer',
                    display: 'flex',
                    alignItems: 'center',
                    gap: '6px',
                    fontSize: '13px',
                    fontWeight: 600
                  }}
                >
                  {copied ? <Check size={14} /> : <Copy size={14} />}
                  <span>{copied ? 'Copied Report!' : 'Copy Report'}</span>
                </button>
              </div>
            </div>

            {/* Filter and Switcher */}
            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: '12px' }}>
              <div style={{ display: 'flex', gap: '8px' }}>
                <button
                  type="button"
                  onClick={() => setReportTab('parsed')}
                  style={{
                    padding: '6px 12px',
                    borderRadius: '4px',
                    border: 'none',
                    fontSize: '12px',
                    fontWeight: 600,
                    cursor: 'pointer',
                    background: reportTab === 'parsed' ? '#333' : 'transparent',
                    color: reportTab === 'parsed' ? '#fff' : '#888'
                  }}
                >
                  Parsed Videos ({scanReport?.parsedFiles?.length || 0})
                </button>
                <button
                  type="button"
                  onClick={() => setReportTab('skipped')}
                  style={{
                    padding: '6px 12px',
                    borderRadius: '4px',
                    border: 'none',
                    fontSize: '12px',
                    fontWeight: 600,
                    cursor: 'pointer',
                    background: reportTab === 'skipped' ? '#333' : 'transparent',
                    color: reportTab === 'skipped' ? '#fff' : '#888'
                  }}
                >
                  Skipped Files ({scanReport?.skippedFiles?.length || 0})
                </button>
              </div>

              <input
                type="text"
                placeholder="Search file path or title..."
                value={reportFilter}
                onChange={(e) => setReportFilter(e.target.value)}
                style={{
                  background: '#222',
                  border: '1px solid #444',
                  borderRadius: '4px',
                  color: '#fff',
                  padding: '5px 10px',
                  fontSize: '12px',
                  width: '240px'
                }}
              />
            </div>

            {/* Report Content Table */}
            <div style={{ flex: 1, minHeight: '320px', maxHeight: '480px', overflowY: 'auto', background: '#191919', border: '1px solid #333', borderRadius: '6px' }}>
              {reportTab === 'parsed' ? (
                <table style={{ width: '100%', borderCollapse: 'collapse', fontSize: '12px' }}>
                  <thead>
                    <tr style={{ background: '#222', color: '#aaa', textAlign: 'left', position: 'sticky', top: 0 }}>
                      <th style={{ padding: '8px 12px', width: '80px' }}>Category</th>
                      <th style={{ padding: '8px 12px' }}>Title</th>
                      <th style={{ padding: '8px 12px', width: '90px' }}>Season/Ep</th>
                      <th style={{ padding: '8px 12px', width: '70px' }}>Res</th>
                      <th style={{ padding: '8px 12px', width: '130px' }}>Poster Source</th>
                      <th style={{ padding: '8px 12px', width: '120px' }}>Metadata Source</th>
                      <th style={{ padding: '8px 12px' }}>File Path</th>
                    </tr>
                  </thead>
                  <tbody>
                    {filteredParsed.length === 0 ? (
                      <tr>
                        <td colSpan={7} style={{ padding: '24px', textAlign: 'center', color: '#777' }}>
                          No parsed files found. Click "Rescan current library" in Folders & Settings to scan your library.
                        </td>
                      </tr>
                    ) : (
                      filteredParsed.map((item, index) => (
                        <tr key={index} style={{ borderBottom: '1px solid #282828', background: index % 2 === 0 ? '#191919' : '#1e1e1e' }}>
                          <td style={{ padding: '8px 12px' }}>
                            <span style={{
                              padding: '2px 6px',
                              borderRadius: '3px',
                              fontSize: '10px',
                              fontWeight: 700,
                              textTransform: 'uppercase',
                              background: item.category === 'anime' ? '#6200ea' : item.category === 'movie' ? '#00695c' : '#1565c0',
                              color: '#fff'
                            }}>
                              {item.category}
                            </span>
                          </td>
                          <td style={{ padding: '8px 12px', fontWeight: 600, color: '#fff' }}>{item.title}</td>
                          <td style={{ padding: '8px 12px', color: '#bbb' }}>
                            {item.season !== null ? `S${item.season} ` : ''}
                            {item.episode !== null ? `E${item.episode}` : '-'}
                          </td>
                          <td style={{ padding: '8px 12px', color: '#888' }}>{item.resolution || '-'}</td>
                          <td style={{ padding: '8px 12px', color: '#aaa', fontSize: '11px' }}>
                            <span style={{
                              display: 'inline-block',
                              padding: '1px 5px',
                              borderRadius: '3px',
                              background: '#282828',
                              color: item.posterSource?.startsWith('Local') ? '#4caf50' : item.posterSource && item.posterSource !== 'None' ? '#2196f3' : '#777'
                            }}>
                              {item.posterSource || 'None'}
                            </span>
                          </td>
                          <td style={{ padding: '8px 12px', color: '#aaa', fontSize: '11px' }}>
                            <span style={{
                              display: 'inline-block',
                              padding: '1px 5px',
                              borderRadius: '3px',
                              background: '#282828',
                              color: item.metadataSource === 'TMDB' || item.metadataSource === 'Cinemeta' ? '#00e676' : '#bbb'
                            }}>
                              {item.metadataSource || 'Local file'}
                            </span>
                          </td>
                          <td style={{ padding: '8px 12px', color: '#999', fontFamily: 'monospace', fontSize: '11px', wordBreak: 'break-all' }}>
                            {item.filePath}
                          </td>
                        </tr>
                      ))
                    )}
                  </tbody>
                </table>
              ) : (
                <table style={{ width: '100%', borderCollapse: 'collapse', fontSize: '12px' }}>
                  <thead>
                    <tr style={{ background: '#222', color: '#aaa', textAlign: 'left', position: 'sticky', top: 0 }}>
                      <th style={{ padding: '8px 12px', width: '220px' }}>Skip Reason</th>
                      <th style={{ padding: '8px 12px' }}>File Path</th>
                    </tr>
                  </thead>
                  <tbody>
                    {filteredSkipped.length === 0 ? (
                      <tr>
                        <td colSpan={2} style={{ padding: '24px', textAlign: 'center', color: '#777' }}>
                          No skipped files recorded.
                        </td>
                      </tr>
                    ) : (
                      filteredSkipped.map((item, index) => (
                        <tr key={index} style={{ borderBottom: '1px solid #282828', background: index % 2 === 0 ? '#191919' : '#1e1e1e' }}>
                          <td style={{ padding: '8px 12px', color: '#ff8a80', fontWeight: 600 }}>
                            {item.reason}
                          </td>
                          <td style={{ padding: '8px 12px', color: '#aaa', fontFamily: 'monospace', fontSize: '11px', wordBreak: 'break-all' }}>
                            {item.filePath}
                          </td>
                        </tr>
                      ))
                    )}
                  </tbody>
                </table>
              )}
            </div>
          </div>
        )}
      </div>
    </div>
  );
};
