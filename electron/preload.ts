import { contextBridge, ipcRenderer } from 'electron';
import type { AppSettings, HistoryPayload, LiveSnapshot, WattPulseBridge } from '../src/types/telemetry';

const api: WattPulseBridge = {
  getInitialState: () => ipcRenderer.invoke('wattpulse:get-initial-state'),
  onTick: (cb: (snapshot: LiveSnapshot) => void) => {
    const handler = (_event: Electron.IpcRendererEvent, data: LiveSnapshot) => cb(data);
    ipcRenderer.on('wattpulse:tick', handler);
    return () => ipcRenderer.removeListener('wattpulse:tick', handler);
  },
  onHistoryUpdate: (cb: (history: HistoryPayload) => void) => {
    const handler = (_event: Electron.IpcRendererEvent, data: HistoryPayload) => cb(data);
    ipcRenderer.on('wattpulse:history', handler);
    return () => ipcRenderer.removeListener('wattpulse:history', handler);
  },
  onSettingsUpdate: (cb: (settings: AppSettings) => void) => {
    const handler = (_event: Electron.IpcRendererEvent, data: AppSettings) => cb(data);
    ipcRenderer.on('wattpulse:settings', handler);
    return () => ipcRenderer.removeListener('wattpulse:settings', handler);
  },
  updateSettings: (patch: Partial<AppSettings>) => ipcRenderer.invoke('wattpulse:update-settings', patch),
  syncTaskManagerQuick: () => ipcRenderer.invoke('wattpulse:sync-taskmgr-quick'),
  syncTaskManagerSrum: () => ipcRenderer.invoke('wattpulse:sync-taskmgr-srum'),
  applyPowerMode: (mode) => ipcRenderer.invoke('wattpulse:apply-power-mode', mode),
  mitigateApp: (appKey, action) => ipcRenderer.invoke('wattpulse:mitigate-app', appKey, action),
  toggleProtectApp: (appKey) => ipcRenderer.invoke('wattpulse:toggle-protect-app', appKey),
  triggerMonitorOff: () => ipcRenderer.invoke('wattpulse:monitor-off'),
  runBaselineCalibration: () => ipcRenderer.invoke('wattpulse:run-baseline-calibration'),
  sendTestNotification: () => ipcRenderer.invoke('wattpulse:test-notification'),
  dismissAlert: (alertId: string) => ipcRenderer.invoke('wattpulse:dismiss-alert', alertId),
  restoreDismissedAlerts: () => ipcRenderer.invoke('wattpulse:restore-dismissed-alerts'),
  openDashboard: () => ipcRenderer.invoke('wattpulse:open-dashboard'),
  toggleHud: (visible?: boolean) => ipcRenderer.invoke('wattpulse:toggle-hud', visible),
  snapHudTopRight: () => ipcRenderer.invoke('wattpulse:snap-hud'),
  hudDragStart: () => ipcRenderer.invoke('wattpulse:hud-drag-start'),
  hudDragMove: () => ipcRenderer.invoke('wattpulse:hud-drag-move'),
  hudDragEnd: (savePosition: boolean) => ipcRenderer.invoke('wattpulse:hud-drag-end', savePosition),
  setHudAwake: (awake: boolean) => ipcRenderer.invoke('wattpulse:hud-set-awake', awake),
  setHudWidth: (width: number) => ipcRenderer.invoke('wattpulse:hud-set-width', width),
  setHudClickThrough: (enabled: boolean) => ipcRenderer.invoke('wattpulse:hud-click-through', enabled),
  setHudExpanded: (expanded: boolean) => ipcRenderer.invoke('wattpulse:hud-expanded', expanded),
  windowMinimize: () => ipcRenderer.invoke('wattpulse:win-minimize'),
  windowMaximize: () => ipcRenderer.invoke('wattpulse:win-maximize'),
  windowCloseToTray: () => ipcRenderer.invoke('wattpulse:win-close-tray'),
  exportHistoryCsv: () => ipcRenderer.invoke('wattpulse:export-csv'),
  resetHistory: () => ipcRenderer.invoke('wattpulse:reset-history'),
};

contextBridge.exposeInMainWorld('wattpulse', api);
