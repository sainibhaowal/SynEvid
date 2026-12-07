const { contextBridge, ipcRenderer } = require('electron');

// Hardened Preload Bridge - Phase 8
// Exposes SynEvid API to renderer process
contextBridge.exposeInMainWorld('synevidAPI', {
  // Daemon connection
  getStatus: () => ipcRenderer.invoke('daemon:status'),
  getCapabilities: () => ipcRenderer.invoke('daemon:capabilities'),
  getDaemonToken: () => ipcRenderer.sendSync('daemon:token-sync'),

  // Repository operations
  listRepos: () => ipcRenderer.invoke('repo:list'),
  addRepo: (path) => ipcRenderer.invoke('repo:add', path),
  removeRepo: (repoId) => ipcRenderer.invoke('repo:remove', repoId),

  // Baseline
  createBaseline: (options = {}) => ipcRenderer.invoke('baseline:create', options),
  getBaselines: (repoId) => ipcRenderer.invoke('baseline:list', repoId),

  // Impact analysis
  getEgoNetwork: (symbol, options = {}) => ipcRenderer.invoke('impact:ego', symbol, options),
  getBlastRadius: (symbol, options = {}) => ipcRenderer.invoke('impact:blast', symbol, options),

  // Verification
  getAnalyticsReport: (format = 'json') => ipcRenderer.invoke('verify:report', format),
  verify: (options = {}) => ipcRenderer.invoke('verify:run', options),

  // Session
  createSession: (actor, kind) => ipcRenderer.invoke('session:create', actor, kind),
  getSessions: () => ipcRenderer.invoke('session:list'),
  getSession: (sessionId) => ipcRenderer.invoke('session:get', sessionId),

  // Git
  gitStatus: () => ipcRenderer.invoke('git:status'),
  gitGalaxy: (limit) => ipcRenderer.invoke('git:galaxy', limit),
  gitTimeTravel: (at) => ipcRenderer.invoke('git:time-travel', at),

  // Catalog
  catalogScan: (root) => ipcRenderer.invoke('catalog:scan', root),
  blastRadiusCatalog: (component) => ipcRenderer.invoke('catalog:blast', component),

  // Temporal
  temporalReplay: (options) => ipcRenderer.invoke('temporal:replay', options),
  lineage: (options) => ipcRenderer.invoke('temporal:lineage', options),
  cochange: (options) => ipcRenderer.invoke('temporal:cochange', options),

  // Contracts
  contractDiff: (from, to, protocol) => ipcRenderer.invoke('contract:diff', from, to, protocol),

  // State management
  onStateChange: (callback) => {
    const listener = (_event, state) => callback(state);
    ipcRenderer.on('state:change', listener);
    return () => ipcRenderer.removeListener('state:change', listener);
  },
  getState: () => ipcRenderer.invoke('state:get'),

  // Events
  onEvent: (callback) => {
    const listener = (_event, event) => callback(event);
    ipcRenderer.on('event:new', listener);
    return () => ipcRenderer.removeListener('event:new', listener);
  },

  // Dialog
  openDirectory: () => ipcRenderer.invoke('dialog:openDirectory'),

  // Window controls
  minimizeWindow: () => ipcRenderer.send('window:minimize'),
  maximizeWindow: () => ipcRenderer.send('window:maximize'),
  closeWindow: () => ipcRenderer.send('window:close'),

  // Frame meter
  startFrameMeter: () => ipcRenderer.invoke('frame-meter:start'),
  getFrameMeterStats: () => ipcRenderer.invoke('frame-meter:stats'),
  stopFrameMeter: () => ipcRenderer.invoke('frame-meter:stop'),
  markNextPresentedFrame: () => ipcRenderer.sendSync('frame-meter:mark-sync'),
});

// Also expose as synevidDesktop for backwards compatibility
contextBridge.exposeInMainWorld('synevidDesktop', {
  isDesktop: true,
  platform: process.platform,
  openDirectory: () => ipcRenderer.invoke('dialog:openDirectory'),
  minimizeWindow: () => ipcRenderer.send('window:minimize'),
  maximizeWindow: () => ipcRenderer.send('window:maximize'),
  closeWindow: () => ipcRenderer.send('window:close'),
  getDaemonStatus: () => ipcRenderer.invoke('daemon:status'),
  getDaemonToken: () => ipcRenderer.sendSync('daemon:token-sync'),
  startFrameMeter: () => ipcRenderer.invoke('frame-meter:start'),
  getFrameMeterStats: () => ipcRenderer.invoke('frame-meter:stats'),
  stopFrameMeter: () => ipcRenderer.invoke('frame-meter:stop'),
  markNextPresentedFrame: () => ipcRenderer.sendSync('frame-meter:mark-sync'),
});