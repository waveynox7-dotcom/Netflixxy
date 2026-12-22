const { contextBridge, ipcRenderer } = require('electron');

contextBridge.exposeInMainWorld('electronAPI', {
  getLibrary: () => ipcRenderer.invoke('library:get'),
  getScanReport: () => ipcRenderer.invoke('library:scanReport'),
  scanLibrary: (options) => ipcRenderer.invoke('library:scan', options),
  onScanProgress: (callback) => {
    const subscription = (_event, value) => callback(value);
    ipcRenderer.on('scan:progress', subscription);
    return () => ipcRenderer.removeListener('scan:progress', subscription);
  },
  getSettings: () => ipcRenderer.invoke('settings:get'),
  saveSettings: (settings) => ipcRenderer.invoke('settings:save', settings),
  getProgress: (filePath) => ipcRenderer.invoke('progress:get', filePath),
  getAllProgress: () => ipcRenderer.invoke('progress:getAll'),
  saveProgress: (filePath, data) => ipcRenderer.invoke('progress:save', filePath, data),
  onProgressUpdate: (callback) => {
    const subscription = (_event, data) => callback(data);
    ipcRenderer.on('progress:update', subscription);
    return () => ipcRenderer.removeListener('progress:update', subscription);
  },
  getWatchedShows: () => ipcRenderer.invoke('watched:getAll'),
  saveWatchedShow: (showData) => ipcRenderer.invoke('watched:save', showData),
  setWatchedRating: (id, rating) => ipcRenderer.invoke('watched:setRating', id, rating),
  removeWatchedShow: (id) => ipcRenderer.invoke('watched:remove', id),
  openInExternalPlayer: (filePath) => ipcRenderer.invoke('player:external', filePath),
  generateThumbnail: (filePath) => ipcRenderer.invoke('thumbnail:generate', filePath),
  getStreamUrl: (filePath, start = 0, audio = 0) =>
    `http://127.0.0.1:39281/stream?file=${encodeURIComponent(filePath)}${start > 0 ? `&start=${Math.floor(start)}` : ''}${audio > 0 ? `&audio=${audio}` : ''}`,
  getHlsUrl: (filePath, audio = 0, player = 'main') =>
    `http://127.0.0.1:39281/hls/playlist.m3u8?file=${encodeURIComponent(filePath)}${audio > 0 ? `&audio=${audio}` : ''}&player=${player}`,
  notifyPlaybackStatus: (status) => {
    try {
      fetch(`http://127.0.0.1:39281/playback-status?state=${status}`).catch(() => {});
      ipcRenderer.invoke('player:playbackStatus', status).catch(() => {});
    } catch {}
  },
  getThumbUrl: (filePath) => `http://127.0.0.1:39281/thumb?file=${encodeURIComponent(filePath)}`,
  getSubUrl: (filePath, stream = null, videoPath = null) =>
    `http://127.0.0.1:39281/sub?file=${encodeURIComponent(filePath)}${stream !== null && stream !== undefined ? `&stream=${stream}` : ''}${videoPath ? `&video=${encodeURIComponent(videoPath)}` : ''}`,
  openSubtitleFile: () => ipcRenderer.invoke('dialog:openSubtitleFile'),
  getSubtitlePref: (mediaKey) => ipcRenderer.invoke('subtitles:getPref', mediaKey),
  saveSubtitlePref: (mediaKey, pref) => ipcRenderer.invoke('subtitles:savePref', mediaKey, pref),
  getCustomSubtitles: (filePath) => ipcRenderer.invoke('subtitles:getCustomFiles', filePath),
  saveCustomSubtitles: (filePath, paths) => ipcRenderer.invoke('subtitles:saveCustomFiles', filePath, paths),
  getMediaInfo: (filePath) =>
    fetch(`http://127.0.0.1:39281/info?file=${encodeURIComponent(filePath)}`).then((r) => r.json()),
  
  // Hover preview frames API
  hasPreviewFrames: (videoId) => ipcRenderer.invoke('preview:hasFrames', videoId),
  getPreviewFrameUrl: (videoId, time) =>
    `http://127.0.0.1:39281/preview?id=${encodeURIComponent(videoId)}&time=${encodeURIComponent(time)}`,

  // Mini player IPC APIs
  openMiniPlayer: (data) => ipcRenderer.invoke('mini:open', data),
  closeMiniPlayer: (data) => ipcRenderer.invoke('mini:close', data),
  getMiniInitData: () => ipcRenderer.invoke('mini:getInitData'),
  windowMinimize: () => ipcRenderer.invoke('window:minimize'),
  windowToggleMaximize: () => ipcRenderer.invoke('window:toggleMaximize'),
  windowClose: () => ipcRenderer.invoke('window:close'),
  windowIsMaximized: () => ipcRenderer.invoke('window:isMaximized'),
  syncVolume: (volData) => ipcRenderer.invoke('volume:sync', volData),
  onVolumeUpdate: (callback) => {
    const subscription = (_event, data) => callback(data);
    ipcRenderer.on('volume:update', subscription);
    return () => ipcRenderer.removeListener('volume:update', subscription);
  },
  onMiniCloseResume: (callback) => {
    const subscription = (_event, data) => callback(data);
    ipcRenderer.on('mini:resumeMain', subscription);
    return () => ipcRenderer.removeListener('mini:resumeMain', subscription);
  },
  onGlobalToggleMini: (callback) => {
    const subscription = () => callback();
    ipcRenderer.on('mini:toggleGlobal', subscription);
    return () => ipcRenderer.removeListener('mini:toggleGlobal', subscription);
  },
  onRequestCloseMini: (callback) => {
    const subscription = () => callback();
    ipcRenderer.on('mini:requestClose', subscription);
    return () => ipcRenderer.removeListener('mini:requestClose', subscription);
  },

  // Auto-updater API
  checkForUpdates: () => ipcRenderer.invoke('updater:check'),
  downloadUpdate: () => ipcRenderer.invoke('updater:download'),
  quitAndInstallUpdate: () => ipcRenderer.invoke('updater:install'),
  getAppVersion: () => ipcRenderer.invoke('updater:version'),
  onUpdaterStatus: (callback) => {
    const subscription = (_event, data) => callback(data);
    ipcRenderer.on('updater:status', subscription);
    return () => ipcRenderer.removeListener('updater:status', subscription);
  },

  // Phone Streaming Mode API
  getPhoneModeStatus: () => ipcRenderer.invoke('phone-mode:get-status'),
  refreshPhoneMode: () => ipcRenderer.invoke('phone-mode:refresh'),
  togglePhoneMode: (enabled) => ipcRenderer.invoke('phone-mode:toggle', enabled),
  updatePhoneConfig: (data) => ipcRenderer.invoke('phone-mode:update-config', data),

  // Discord RPC API
  updateDiscordPresence: (data) => ipcRenderer.invoke('discord:updatePresence', data),
  setDiscordBrowsing: (data) => ipcRenderer.invoke('discord:setBrowsing', data),
  clearDiscordPresence: () => ipcRenderer.invoke('discord:clearPresence')
});
