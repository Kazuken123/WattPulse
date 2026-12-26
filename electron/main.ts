import {
  app,
  BrowserWindow,
  dialog,
  globalShortcut,
  ipcMain,
  Menu,
  nativeImage,
  Notification,
  screen,
  Tray,
} from 'electron';
import fs from 'fs';
import path from 'path';
import type { AppSettings, LiveSnapshot, PowerModeId } from '../src/types/telemetry';
import { POWER_MODES } from '../src/lib/powerModes';
import { PowerAutomationEngine, type NotificationSendOptions } from './automationEngine';
import { SensorBridge } from './sensorBridge';
import { runElevatedSrumExport } from './srumImporter';
import { EnergyStore } from './store';

const HUD_MIN_WIDTH = 340;
const HUD_MAX_WIDTH = 540;
const HUD_DEFAULT_WIDTH = 412;
const HUD_COMPACT_HEIGHT = 120;
const HUD_EXPANDED_HEIGHT = 232;
const HUD_MARGIN = 14;

function clampHudWidth(w?: number): number {
  const raw = Number.isFinite(w) ? Math.round(w!) : HUD_DEFAULT_WIDTH;
  const snapped = Math.round(raw / 4) * 4;
  return Math.max(HUD_MIN_WIDTH, Math.min(HUD_MAX_WIDTH, snapped));
}

function getHudSize(settings: AppSettings): { width: number; height: number } {
  return {
    width: clampHudWidth(settings.hudWidth),
    height: settings.hudExpanded ? HUD_EXPANDED_HEIGHT : HUD_COMPACT_HEIGHT,
  };
}

let mainWindow: BrowserWindow | null = null;
let hudWindow: BrowserWindow | null = null;
let tray: Tray | null = null;
let store: EnergyStore | null = null;
let sensor: SensorBridge | null = null;
let automation: PowerAutomationEngine | null = null;
let latestSnapshot: LiveSnapshot | null = null;
let isQuitting = false;
let tickCount = 0;
let autoBackfillTriggered = false;
let sensorExePath = '';
let altKeyDown = false;
let altHoverTimer: NodeJS.Timeout | null = null;
let topmostTimer: NodeJS.Timeout | null = null;
let currentIgnoreMouse = false;
let isDraggingHud = false;
let isHudAwake = false;
let dragStartCursor: { x: number; y: number } | null = null;
let dragStartPos: { x: number; y: number } | null = null;

const isAutoStartLaunch = process.argv.includes('--autostart');

// Ultra-low-power & low-RAM Electron flags:
// Eliminates the ~130MB 3D GPU compositor process + 180Hz DWM blur overhead so GPU stays at 0% idle!
app.disableHardwareAcceleration();
app.commandLine.appendSwitch('js-flags', '--max-old-space-size=80');
app.commandLine.appendSwitch('disable-http-cache');

// Prevent multiple instances
const gotLock = app.requestSingleInstanceLock();
if (!gotLock) {
  app.quit();
}

function resolveAsset(filename: string): string {
  const candidates = app.isPackaged
    ? [path.join(process.resourcesPath, filename)]
    : [
        path.join(app.getAppPath(), 'build', filename),
        path.join(process.cwd(), 'build', filename),
      ];
  for (const c of candidates) {
    if (fs.existsSync(c)) return c;
  }
  return candidates[0];
}

function loadRendererUrl(win: BrowserWindow, isHud = false): void {
  const devUrl = process.env.VITE_DEV_SERVER_URL;
  if (devUrl) {
    win.loadURL(isHud ? `${devUrl}/hud.html` : devUrl);
    return;
  }
  const htmlFile = path.join(app.getAppPath(), 'dist', isHud ? 'hud.html' : 'index.html');
  win.loadFile(htmlFile);
}

function makeSlimHudSnapshot(snap: LiveSnapshot, expanded: boolean): LiveSnapshot {
  return {
    ts: snap.ts,
    wallWatts: snap.wallWatts,
    dcInternalWatts: snap.dcInternalWatts,
    psuLossWatts: snap.psuLossWatts,
    psuEfficiency: snap.psuEfficiency,
    displayWatts: snap.displayWatts,
    peripheralWatts: snap.peripheralWatts,
    categoryWatts: snap.categoryWatts,
    cpuWatts: snap.cpuWatts,
    cpuSensorReal: snap.cpuSensorReal,
    cpuUtilPct: snap.cpuUtilPct,
    gpuWatts: snap.gpuWatts,
    gpuSensorReal: snap.gpuSensorReal,
    gpuUtilPct: snap.gpuUtilPct,
    gpuTempC: snap.gpuTempC,
    ramUsedGb: snap.ramUsedGb,
    ramTotalGb: snap.ramTotalGb,
    diskPct: snap.diskPct,
    userActive: snap.userActive,
    foregroundAppKey: snap.foregroundAppKey,
    foregroundTitle: '',
    components: [],
    apps: expanded && snap.apps.length > 0 ? [snap.apps[0]] : [],
    todayKwh: snap.todayKwh,
    todayCostVnd: snap.todayCostVnd,
    todayActiveSec: snap.todayActiveSec,
    monthKwh: snap.monthKwh,
    monthCostVnd: snap.monthCostVnd,
    monthActiveSec: snap.monthActiveSec,
    billingCycleLabel: snap.billingCycleLabel,
    currentRateVndPerKwh: snap.currentRateVndPerKwh,
    savings: snap.savings,
    automation: snap.automation
      ? {
          ...snap.automation,
          detectedWasteApps: [],
          activeAlerts: [],
          recentLogs: [],
        }
      : undefined,
    budget: snap.budget,
  };
}

function getHudTopRightBounds(settings: AppSettings): { x: number; y: number; width: number; height: number } {
  const display = screen.getPrimaryDisplay();
  const wa = display.workArea;
  const size = getHudSize(settings);
  return {
    x: Math.round(wa.x + wa.width - size.width - HUD_MARGIN),
    y: Math.round(wa.y + HUD_MARGIN),
    width: size.width,
    height: size.height,
  };
}

function clampHudToDisplays(
  x: number,
  y: number,
  width: number,
  height: number
): { x: number; y: number } {
  const displays = screen.getAllDisplays();
  // Find display containing the HUD center (or nearest display if monitor layout changed)
  const cx = x + width / 2;
  const cy = y + height / 2;
  let best = screen.getPrimaryDisplay();
  let bestDist = Infinity;

  for (const d of displays) {
    const wa = d.workArea;
    const clampedX = Math.max(wa.x, Math.min(wa.x + wa.width, cx));
    const clampedY = Math.max(wa.y, Math.min(wa.y + wa.height, cy));
    const dist = Math.hypot(cx - clampedX, cy - clampedY);
    if (dist < bestDist) {
      bestDist = dist;
      best = d;
    }
  }

  const wa = best.workArea;
  return {
    x: Math.round(Math.max(wa.x, Math.min(wa.x + wa.width - width, x))),
    y: Math.round(Math.max(wa.y, Math.min(wa.y + wa.height - height, y))),
  };
}

function getInitialHudBounds(settings: AppSettings): { x: number; y: number; width: number; height: number } {
  const size = getHudSize(settings);
  if (
    settings.hudPosition &&
    Number.isFinite(settings.hudPosition.x) &&
    Number.isFinite(settings.hudPosition.y)
  ) {
    const pos = clampHudToDisplays(settings.hudPosition.x, settings.hudPosition.y, size.width, size.height);
    return { x: pos.x, y: pos.y, width: size.width, height: size.height };
  }
  return getHudTopRightBounds(settings);
}

/**
 * Locks Electron's min/max window size and applies explicit DIP bounds in one call.
 * Prevents the Windows fractional-DPI (125%/150%) frameless window growth bug during dragging.
 */
function applyLockedHudBounds(win: BrowserWindow, x: number, y: number, width: number, height: number): void {
  const w = Math.round(width);
  const h = Math.round(height);
  const clamped = clampHudToDisplays(x, y, w, h);
  win.setMinimumSize(w, h);
  win.setMaximumSize(w, h);
  win.setBounds({ x: clamped.x, y: clamped.y, width: w, height: h }, false);
}

function createMainWindow(): BrowserWindow {
  const iconPath = resolveAsset('icon.png');
  const settings = store!.getSettings();

  const win = new BrowserWindow({
    width: 1200,
    height: 820,
    minWidth: 960,
    minHeight: 660,
    show: false,
    frame: false,
    title: 'WattPulse — Giám Sát Điện Năng PC',
    icon: fs.existsSync(iconPath) ? iconPath : undefined,
    backgroundColor: settings.theme === 'light' ? '#F2F2F7' : '#09090B',
    webPreferences: {
      preload: path.join(__dirname, 'preload.js'),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: false,
    },
  });

  loadRendererUrl(win, false);

  win.once('ready-to-show', () => {
    win.show();
    sensor?.setCadenceMode('dashboard');
  });

  // Destroy heavy Dashboard Chromium renderer when closed to Tray (frees ~140+ MB RAM immediately!)
  win.on('closed', () => {
    mainWindow = null;
    sensor?.setCadenceMode('hud');
  });

  return win;
}

function syncLoginItem(enabled: boolean): void {
  if (!app.isPackaged) return;
  const launchPath = process.env.PORTABLE_EXECUTABLE_FILE || process.execPath;
  app.setLoginItemSettings({
    openAtLogin: enabled,
    path: launchPath,
    args: ['--autostart'],
  });
}

function setHudIgnoreMouse(ignore: boolean): void {
  if (!hudWindow || hudWindow.isDestroyed()) return;
  if (currentIgnoreMouse === ignore) return;
  currentIgnoreMouse = ignore;
  hudWindow.setIgnoreMouseEvents(ignore);
}

function updateHudClickThroughForAlt(): void {
  if (!hudWindow || hudWindow.isDestroyed() || !store) return;
  if (isDraggingHud || isHudAwake) {
    setHudIgnoreMouse(false);
    return;
  }
  const s = store.getSettings();
  if (!s.hudClickThrough) {
    setHudIgnoreMouse(false);
    return;
  }
  if (!altKeyDown || !s.hudVisible) {
    setHudIgnoreMouse(true);
    return;
  }
  const pt = screen.getCursorScreenPoint();
  const b = hudWindow.getBounds();
  const margin = 12;
  const inside =
    pt.x >= b.x - margin &&
    pt.x <= b.x + b.width + margin &&
    pt.y >= b.y - margin &&
    pt.y <= b.y + b.height + margin;
  setHudIgnoreMouse(!inside);
}

function handleAltKeyChange(down: boolean): void {
  altKeyDown = down;
  if (down) {
    updateHudClickThroughForAlt();
    if (!altHoverTimer) {
      altHoverTimer = setInterval(updateHudClickThroughForAlt, 40);
    }
  } else {
    if (altHoverTimer) {
      clearInterval(altHoverTimer);
      altHoverTimer = null;
    }
    updateHudClickThroughForAlt();
  }
}

function createHudWindow(): BrowserWindow {
  const settings = store!.getSettings();
  const bounds = getInitialHudBounds(settings);

  const win = new BrowserWindow({
    x: bounds.x,
    y: bounds.y,
    width: bounds.width,
    height: bounds.height,
    minWidth: bounds.width,
    minHeight: bounds.height,
    maxWidth: bounds.width,
    maxHeight: bounds.height,
    frame: false,
    transparent: true,
    alwaysOnTop: true,
    skipTaskbar: true,
    resizable: false,
    minimizable: false,
    maximizable: false,
    fullscreenable: false,
    hasShadow: false,
    focusable: false,
    show: settings.hudVisible,
    backgroundColor: '#00000000',
    webPreferences: {
      preload: path.join(__dirname, 'preload.js'),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: false,
    },
  });

  applyLockedHudBounds(win, bounds.x, bounds.y, bounds.width, bounds.height);
  win.setAlwaysOnTop(true, 'screen-saver', 1);
  win.setVisibleOnAllWorkspaces(true, { visibleOnFullScreen: true });
  currentIgnoreMouse = false;
  if (settings.hudClickThrough) {
    currentIgnoreMouse = true;
    win.setIgnoreMouseEvents(true);
  }

  loadRendererUrl(win, true);

  win.on('closed', () => {
    hudWindow = null;
  });

  return win;
}

function applyHudSettings(settings: AppSettings): void {
  if (!hudWindow || hudWindow.isDestroyed()) return;

  const size = getHudSize(settings);
  const current = hudWindow.getBounds();
  const baseX = settings.hudPosition ? settings.hudPosition.x : current.x;
  const baseY = settings.hudPosition ? settings.hudPosition.y : current.y;
  applyLockedHudBounds(hudWindow, baseX, baseY, size.width, size.height);

  if (settings.hudClickThrough) {
    updateHudClickThroughForAlt();
  } else {
    setHudIgnoreMouse(false);
  }

  if (settings.hudVisible) {
    if (!hudWindow.isVisible()) hudWindow.showInactive();
    hudWindow.setAlwaysOnTop(true, 'screen-saver', 1);
  } else {
    hudWindow.hide();
  }
}

function snapHudTopRight(): void {
  if (!hudWindow || hudWindow.isDestroyed() || !store) return;
  const next = store.updateSettings({ hudPosition: null });
  const bounds = getHudTopRightBounds(next);
  applyLockedHudBounds(hudWindow, bounds.x, bounds.y, bounds.width, bounds.height);
  broadcastSettings(next);
}

function broadcastSettings(settings: AppSettings): void {
  if (mainWindow && !mainWindow.isDestroyed()) {
    mainWindow.webContents.send('wattpulse:settings', settings);
  }
  if (hudWindow && !hudWindow.isDestroyed()) {
    hudWindow.webContents.send('wattpulse:settings', settings);
  }
  rebuildTrayMenu();
}

function showDashboard(): void {
  if (!mainWindow || mainWindow.isDestroyed()) {
    mainWindow = createMainWindow();
  } else {
    if (mainWindow.isMinimized()) mainWindow.restore();
    mainWindow.show();
    mainWindow.focus();
  }
}

function rebuildTrayMenu(): void {
  if (!tray || !store) return;
  const s = store.getSettings();
  const liveText = latestSnapshot
    ? `${latestSnapshot.wallWatts.toFixed(1)} W · Hôm nay ${Math.round(latestSnapshot.todayCostVnd).toLocaleString('vi-VN')} ₫ · ${latestSnapshot.billingCycleLabel}: ${Math.round(latestSnapshot.monthCostVnd).toLocaleString('vi-VN')} ₫`
    : 'Đang đọc cảm biến...';

  const modeSubmenu = POWER_MODES.map((m) => ({
    label: `${m.name} — ${m.windowsPlanLabel} (${m.refreshLabel})`,
    type: 'radio' as const,
    checked: s.powerAutomation.activeMode === m.id,
    click: () => {
      const next = store!.updateSettings({
        powerAutomation: { ...store!.getSettings().powerAutomation, activeMode: m.id },
      });
      automation?.applyMode(m.id, next).catch(() => {});
      broadcastSettings(next);
    },
  }));

  const menu = Menu.buildFromTemplate([
    { label: `WattPulse — ${liveText}`, enabled: false },
    { type: 'separator' },
    { label: 'Mở bảng điều khiển', click: () => showDashboard() },
    { label: 'Chế độ tiết kiệm điện', submenu: modeSubmenu },
    {
      label: 'Tắt màn hình ngay (~57 W)',
      click: () => {
        automation?.triggerMonitorOff().catch(() => {});
      },
    },
    { type: 'separator' },
    {
      label: 'Hiện góc phải màn hình (Ctrl+Shift+W)',
      type: 'checkbox',
      checked: s.hudVisible,
      click: () => {
        const next = store!.updateSettings({ hudVisible: !s.hudVisible });
        applyHudSettings(next);
        broadcastSettings(next);
      },
    },
    {
      label: 'Đưa HUD về góc phải trên',
      click: () => snapHudTopRight(),
    },
    {
      label: 'Xuyên chuột qua HUD (giữ Alt + Nhấn để mở)',
      type: 'checkbox',
      checked: s.hudClickThrough,
      click: () => {
        const next = store!.updateSettings({ hudClickThrough: !s.hudClickThrough });
        applyHudSettings(next);
        broadcastSettings(next);
      },
    },
    { type: 'separator' },
    {
      label: 'Khởi động cùng Windows (chỉ hiện HUD)',
      type: 'checkbox',
      checked: s.launchAtStartup,
      click: () => {
        const enabled = !s.launchAtStartup;
        const next = store!.updateSettings({ launchAtStartup: enabled });
        syncLoginItem(enabled);
        broadcastSettings(next);
      },
    },
    { type: 'separator' },
    {
      label: 'Thoát WattPulse',
      click: () => {
        isQuitting = true;
        app.quit();
      },
    },
  ]);
  tray.setContextMenu(menu);
}

function createTray(): void {
  const iconPath = resolveAsset('icon.png');
  const img = fs.existsSync(iconPath)
    ? nativeImage.createFromPath(iconPath).resize({ width: 16, height: 16 })
    : nativeImage.createEmpty();

  tray = new Tray(img);
  tray.setToolTip('WattPulse — Giám sát điện năng PC');
  tray.on('double-click', () => showDashboard());
  rebuildTrayMenu();
}

function getBaselineProfile() {
  return {
    wallWatts: latestSnapshot?.wallWatts ?? 145,
    categoryWatts: latestSnapshot?.categoryWatts ?? {
      compute: 55,
      display: 52,
      peripheral: 7,
      system: 31,
    },
  };
}

async function runQuickTaskManagerSync() {
  if (!store || !sensorExePath) {
    return {
      lastSyncTs: Date.now(),
      mode: 'quick' as const,
      sessionsImported: 0,
      daysImported: 0,
      appsImported: 0,
      message: 'Không tìm thấy mô-đun cảm biến Windows.',
    };
  }
  const backfill = await SensorBridge.runHistoryBackfill(sensorExePath, 35);
  if (!backfill) {
    return {
      lastSyncTs: Date.now(),
      mode: 'quick' as const,
      sessionsImported: 0,
      daysImported: 0,
      appsImported: 0,
      message: 'Không đọc được lịch sử Windows Event Log.',
    };
  }
  const status = store.applyWindowsBackfill(backfill, getBaselineProfile());
  if (mainWindow && !mainWindow.isDestroyed()) {
    mainWindow.webContents.send('wattpulse:history', store.getHistoryPayload());
  }
  return status;
}

function registerIpc(): void {
  ipcMain.handle('wattpulse:get-initial-state', (e) => {
    const isFromHud = hudWindow && !hudWindow.isDestroyed() && e.sender === hudWindow.webContents;
    if (isFromHud) {
      return {
        settings: store!.getSettings(),
        snapshot: latestSnapshot ? makeSlimHudSnapshot(latestSnapshot, store!.getSettings().hudExpanded) : null,
        history: { days: [], recentMinutes: [], appIcons: {} },
      };
    }
    return {
      settings: store!.getSettings(),
      snapshot: latestSnapshot,
      history: store!.getHistoryPayload(),
    };
  });

  ipcMain.handle('wattpulse:sync-taskmgr-quick', async () => {
    return await runQuickTaskManagerSync();
  });

  ipcMain.handle('wattpulse:sync-taskmgr-srum', async () => {
    if (!store) return { ok: false, error: 'Hệ thống lưu trữ chưa sẵn sàng.' };
    // Run quick Event Log sync first so daily power-on windows exist cleanly
    await runQuickTaskManagerSync();
    const res = await runElevatedSrumExport();
    if (!res.ok || !res.parsed) {
      return { ok: false, error: res.error || 'Không xuất được dữ liệu SRUM.' };
    }
    const status = store.applySrumRecords(res.parsed, getBaselineProfile());
    if (mainWindow && !mainWindow.isDestroyed()) {
      mainWindow.webContents.send('wattpulse:history', store.getHistoryPayload());
    }
    return { ok: true, status };
  });

  ipcMain.handle('wattpulse:update-settings', (_e, patch: Partial<AppSettings>) => {
    const next = store!.updateSettings(patch);
    if (patch.launchAtStartup !== undefined) {
      syncLoginItem(next.launchAtStartup);
    }
    applyHudSettings(next);
    broadcastSettings(next);
    return next;
  });

  ipcMain.handle('wattpulse:apply-power-mode', async (_e, mode: PowerModeId) => {
    if (!store || !automation) return { ok: false, mode };
    const next = store.updateSettings({
      powerAutomation: { ...store.getSettings().powerAutomation, activeMode: mode },
    });
    const res = await automation.applyMode(mode, next);
    broadcastSettings(next);
    return res;
  });

  ipcMain.handle(
    'wattpulse:mitigate-app',
    async (_e, appKey: string, action: 'eco' | 'freeze' | 'restore') => {
      if (!automation) return { ok: false };
      const liveApp = latestSnapshot?.apps.find((a) => a.appKey.toLowerCase() === appKey.toLowerCase());
      return await automation.mitigateApp(appKey, action, liveApp?.watts ?? 15, liveApp?.name ?? appKey);
    }
  );

  ipcMain.handle('wattpulse:toggle-protect-app', (_e, appKey: string) => {
    const s = store!.getSettings();
    const low = appKey.toLowerCase();
    const exists = s.powerAutomation.protectedAppKeys.some((k) => k.toLowerCase() === low);
    const nextList = exists
      ? s.powerAutomation.protectedAppKeys.filter((k) => k.toLowerCase() !== low)
      : [...s.powerAutomation.protectedAppKeys, low];
    const next = store!.updateSettings({
      powerAutomation: { ...s.powerAutomation, protectedAppKeys: nextList },
    });
    broadcastSettings(next);
    return next;
  });

  ipcMain.handle('wattpulse:monitor-off', async () => {
    if (!automation) return { ok: false };
    return await automation.triggerMonitorOff();
  });

  ipcMain.handle('wattpulse:run-baseline-calibration', async () => {
    if (!automation || !store) return { ok: false, error: 'Hệ thống chưa sẵn sàng.' };
    const res = await automation.runBaselineCalibration(
      store.getSettings(),
      store.getBaselineProfile(),
      () => {
        store?.markBaselineProfileDirty();
        store?.flush();
        if (mainWindow && !mainWindow.isDestroyed() && store) {
          mainWindow.webContents.send('wattpulse:history', store.getHistoryPayload());
        }
      }
    );
    return res;
  });

  ipcMain.handle('wattpulse:test-notification', () => {
    if (!automation) return { ok: false };
    return automation.sendTestNotification(store?.getSettings());
  });

  ipcMain.handle('wattpulse:dismiss-alert', (_e, alertId: string) => {
    return persistAndDismissAlert(alertId);
  });

  ipcMain.handle('wattpulse:restore-dismissed-alerts', () => {
    automation?.restoreDismissedAlerts();
    const s = store!.getSettings();
    const next = store!.updateSettings({
      budget: { ...s.budget, dismissedAlertIds: [] },
    });
    broadcastSettings(next);
    return next;
  });

  ipcMain.handle('wattpulse:open-dashboard', () => {
    showDashboard();
  });

  ipcMain.handle('wattpulse:toggle-hud', (_e, visible?: boolean) => {
    const cur = store!.getSettings().hudVisible;
    const next = store!.updateSettings({ hudVisible: visible !== undefined ? visible : !cur });
    applyHudSettings(next);
    broadcastSettings(next);
    return next.hudVisible;
  });

  ipcMain.handle('wattpulse:snap-hud', () => {
    snapHudTopRight();
  });

  ipcMain.handle('wattpulse:hud-drag-start', () => {
    if (!hudWindow || hudWindow.isDestroyed() || !store) return;
    isDraggingHud = true;
    setHudIgnoreMouse(false);
    dragStartCursor = screen.getCursorScreenPoint();
    const b = hudWindow.getBounds();
    dragStartPos = { x: b.x, y: b.y };
  });

  ipcMain.handle('wattpulse:hud-drag-move', () => {
    if (!isDraggingHud || !hudWindow || hudWindow.isDestroyed() || !store || !dragStartCursor || !dragStartPos) {
      return;
    }
    const cur = screen.getCursorScreenPoint();
    const dx = cur.x - dragStartCursor.x;
    const dy = cur.y - dragStartCursor.y;
    const size = getHudSize(store.getSettings());
    // ALWAYS pass explicit locked width & height (never setPosition) to prevent Windows DPI size drift!
    applyLockedHudBounds(hudWindow, dragStartPos.x + dx, dragStartPos.y + dy, size.width, size.height);
  });

  ipcMain.handle('wattpulse:hud-drag-end', (_e, savePosition: boolean) => {
    isDraggingHud = false;
    dragStartCursor = null;
    dragStartPos = null;
    if (!hudWindow || hudWindow.isDestroyed() || !store) return null;

    let savedPos: { x: number; y: number } | null = null;
    if (savePosition) {
      const size = getHudSize(store.getSettings());
      const b = hudWindow.getBounds();
      const clamped = clampHudToDisplays(b.x, b.y, size.width, size.height);
      applyLockedHudBounds(hudWindow, clamped.x, clamped.y, size.width, size.height);
      savedPos = clamped;
      const next = store.updateSettings({ hudPosition: clamped });
      broadcastSettings(next);
    }
    updateHudClickThroughForAlt();
    return savedPos;
  });

  ipcMain.handle('wattpulse:hud-set-awake', (_e, awake: boolean) => {
    isHudAwake = Boolean(awake);
    updateHudClickThroughForAlt();
  });

  ipcMain.handle('wattpulse:hud-set-width', (_e, width: number) => {
    if (!store) return HUD_DEFAULT_WIDTH;
    const clampedW = clampHudWidth(width);
    const prev = store.getSettings();
    const size = { width: clampedW, height: prev.hudExpanded ? HUD_EXPANDED_HEIGHT : HUD_COMPACT_HEIGHT };
    let nextPos = prev.hudPosition ?? null;

    if (hudWindow && !hudWindow.isDestroyed()) {
      const b = hudWindow.getBounds();
      // Keep right edge anchored if HUD is sitting on the right half of the display; otherwise anchor left edge
      const disp = screen.getDisplayMatching(b);
      const isRightHalf = b.x + b.width / 2 > disp.workArea.x + disp.workArea.width / 2;
      const targetX = isRightHalf ? b.x + (clampHudWidth(prev.hudWidth) - clampedW) : b.x;
      const clampedPos = clampHudToDisplays(targetX, b.y, size.width, size.height);
      applyLockedHudBounds(hudWindow, clampedPos.x, clampedPos.y, size.width, size.height);
      if (prev.hudPosition) nextPos = clampedPos;
    }

    const next = store.updateSettings({ hudWidth: clampedW, hudPosition: nextPos });
    broadcastSettings(next);
    return clampedW;
  });

  ipcMain.handle('wattpulse:hud-click-through', (_e, enabled: boolean) => {
    const next = store!.updateSettings({ hudClickThrough: enabled });
    applyHudSettings(next);
    broadcastSettings(next);
  });

  ipcMain.handle('wattpulse:hud-expanded', (_e, expanded: boolean) => {
    const next = store!.updateSettings({ hudExpanded: expanded });
    applyHudSettings(next);
    broadcastSettings(next);
  });

  ipcMain.handle('wattpulse:win-minimize', () => {
    mainWindow?.minimize();
  });

  ipcMain.handle('wattpulse:win-maximize', () => {
    if (!mainWindow) return;
    if (mainWindow.isMaximized()) mainWindow.unmaximize();
    else mainWindow.maximize();
  });

  ipcMain.handle('wattpulse:win-close-tray', () => {
    // Destroy Dashboard window cleanly to free ~140MB RAM while HUD & sensor keep running in Tray
    mainWindow?.close();
  });

  ipcMain.handle('wattpulse:export-csv', async () => {
    if (!store) return { ok: false };
    const res = await dialog.showSaveDialog(mainWindow ?? undefined!, {
      title: 'Xuất lịch sử tiêu thụ điện WattPulse (CSV)',
      defaultPath: `WattPulse-LichSuDien-${new Date().toISOString().slice(0, 10)}.csv`,
      filters: [{ name: 'CSV Spreadsheet', extensions: ['csv'] }],
    });
    if (res.canceled || !res.filePath) return { ok: false };
    store.exportCsv(res.filePath);
    return { ok: true, path: res.filePath };
  });

  ipcMain.handle('wattpulse:reset-history', () => {
    store?.resetHistory();
    const history = store!.getHistoryPayload();
    if (mainWindow && !mainWindow.isDestroyed()) {
      mainWindow.webContents.send('wattpulse:history', history);
    }
    return true;
  });
}

function escapeXml(text: string): string {
  return (text || '')
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&apos;');
}

function persistAndDismissAlert(alertId: string): AppSettings {
  const cleanId = (alertId || '').trim();
  automation?.dismissAlert(cleanId);
  const s = store!.getSettings();
  if (!cleanId || cleanId === 'test-alert') {
    return s;
  }
  const existing = Array.isArray(s.budget.dismissedAlertIds) ? s.budget.dismissedAlertIds : [];
  if (existing.includes(cleanId)) return s;
  const next = store!.updateSettings({
    budget: { ...s.budget, dismissedAlertIds: [...existing, cleanId] },
  });
  broadcastSettings(next);
  return next;
}

function handleProtocolUrl(rawUrl: string): void {
  try {
    const trimmed = (rawUrl || '').trim();
    if (!trimmed.toLowerCase().startsWith('wattpulse://')) return;
    const withoutScheme = trimmed.slice('wattpulse://'.length);
    if (withoutScheme.toLowerCase().startsWith('dismiss/')) {
      const encodedId = withoutScheme.slice('dismiss/'.length).replace(/\/+$/, '');
      const alertId = decodeURIComponent(encodedId);
      if (store && alertId) {
        persistAndDismissAlert(alertId);
      }
      return;
    }
    if (withoutScheme.toLowerCase().startsWith('open')) {
      showDashboard();
    }
  } catch {
    // ignore malformed protocol URL
  }
}

function showWindowsDismissibleToast(
  iconPath: string,
  title: string,
  body: string,
  opts?: NotificationSendOptions
): void {
  if (!Notification.isSupported()) return;

  const alertId = opts?.alertId || '';
  const repeatMin = opts?.reminderIntervalMin ?? 30;
  const modeLabel = opts?.modeLabel ? ` · Chế độ ${opts.modeLabel}` : '';
  const iconExists = fs.existsSync(iconPath);
  const iconFileUrl = iconExists ? `file:///${iconPath.replace(/\\/g, '/')}` : '';

  if (process.platform === 'win32' && alertId) {
    const dismissUri = `wattpulse://dismiss/${encodeURIComponent(alertId)}`;
    const openUri = 'wattpulse://open';
    const logoXml = iconFileUrl
      ? `<image placement="appLogoOverride" src="${escapeXml(iconFileUrl)}" />`
      : '';
    const toastXml = [
      `<toast launch="${escapeXml(openUri)}" activationType="protocol">`,
      '  <visual>',
      '    <binding template="ToastGeneric">',
      logoXml ? `      ${logoXml}` : '',
      `      <text>${escapeXml(title)}</text>`,
      `      <text>${escapeXml(body)}</text>`,
      `      <text placement="attribution">${escapeXml(`Nhắc lại mỗi ${repeatMin} phút nếu chưa bấm Dismiss${modeLabel}`)}</text>`,
      '    </binding>',
      '  </visual>',
      '  <actions>',
      `    <action content="Dismiss (Không nhắc nữa)" arguments="${escapeXml(dismissUri)}" activationType="protocol" />`,
      `    <action content="Mở WattPulse" arguments="${escapeXml(openUri)}" activationType="protocol" />`,
      '  </actions>',
      '</toast>',
    ]
      .filter(Boolean)
      .join('\n');

    try {
      const n = new Notification({ toastXml });
      n.on('failed', () => {
        // Fallback to standard toast if custom XML is rejected by host policy
        const fallback = new Notification({
          title,
          body,
          icon: iconExists ? iconPath : undefined,
        });
        fallback.on('click', () => showDashboard());
        fallback.show();
      });
      n.show();
      return;
    } catch {
      // fall through to standard notification
    }
  }

  const n = new Notification({
    title,
    body,
    icon: iconExists ? iconPath : undefined,
    silent: false,
  });
  n.on('click', () => showDashboard());
  n.show();
}

app.setAppUserModelId('com.wattpulse.pcenergy');

// Register custom wattpulse:// protocol in HKCU (no Admin required) so native Windows Toast "Dismiss" buttons route cleanly back to WattPulse!
if (process.platform === 'win32') {
  try {
    if (process.defaultApp && process.argv.length >= 2) {
      app.setAsDefaultProtocolClient('wattpulse', process.execPath, [path.resolve(process.argv[1])]);
    } else {
      app.setAsDefaultProtocolClient('wattpulse');
    }
  } catch {
    // ignore protocol registration issues
  }
}

app.on('second-instance', (_event, commandLine) => {
  const protoArg = commandLine.find((a) => a.toLowerCase().startsWith('wattpulse://'));
  if (protoArg) {
    handleProtocolUrl(protoArg);
    return;
  }
  showDashboard();
});

app.whenReady().then(() => {
  const dataDir = path.join(app.getPath('userData'), 'data');
  store = new EnergyStore(dataDir);
  sensorExePath = SensorBridge.resolveSensorExe(app.isPackaged, process.resourcesPath, app.getAppPath());

  const iconPath = resolveAsset('icon.png');
  automation = new PowerAutomationEngine(
    sensorExePath,
    {
      send: (title: string, body: string, opts?: NotificationSendOptions) => {
        showWindowsDismissibleToast(iconPath, title, body, opts);
      },
    },
    (autoMode) => {
      if (!store) return;
      const next = store.updateSettings({
        powerAutomation: { ...store.getSettings().powerAutomation, activeMode: autoMode },
      });
      broadcastSettings(next);
    }
  );

  registerIpc();
  createTray();
  hudWindow = createHudWindow();

  // At Windows startup (--autostart), show ONLY the top-right HUD; open Dashboard only when user clicks HUD or Tray.
  if (!isAutoStartLaunch) {
    mainWindow = createMainWindow();
  }

  // Ensure Windows Startup registration matches user preference cleanly
  syncLoginItem(store.getSettings().launchAtStartup);

  // Periodically re-assert topmost Z-order over borderless fullscreen games / apps without ever stealing focus
  topmostTimer = setInterval(() => {
    if (!isDraggingHud && hudWindow && !hudWindow.isDestroyed() && store?.getSettings().hudVisible) {
      hudWindow.setAlwaysOnTop(true, 'screen-saver', 1);
    }
  }, 4000);

  screen.on('display-metrics-changed', () => {
    if (!hudWindow || hudWindow.isDestroyed() || !store) return;
    const s = store.getSettings();
    const bounds = getInitialHudBounds(s);
    applyLockedHudBounds(hudWindow, bounds.x, bounds.y, bounds.width, bounds.height);
  });

  globalShortcut.register('CommandOrControl+Shift+W', () => {
    if (!store) return;
    const next = store.updateSettings({ hudVisible: !store.getSettings().hudVisible });
    applyHudSettings(next);
    broadcastSettings(next);
  });

  sensor = new SensorBridge(
    sensorExePath,
    (rawTick) => {
      if (!store) return;
      const snap = store.ingestTick(rawTick);
      const historyIcons = store.getHistoryPayload().appIcons;
      if (automation) {
        const autoRes = automation.processTick(
          rawTick,
          snap,
          store.getSettings(),
          historyIcons,
          store.getBaselineProfile()
        );
        if (autoRes.baselineMutated) {
          store.markBaselineProfileDirty();
        }
        const liveSavings = store.recordSavingsTick(
          autoRes.savingsEval,
          autoRes.dtSec,
          rawTick.ts || Date.now(),
          autoRes.calibrating,
          autoRes.calibrationStepLabel
        );
        // Keep automation card counters perfectly aligned with persisted counterfactual savings
        autoRes.automation.estimatedSavedWhToday = Math.round(liveSavings.todaySavedKwh * 1000 * 10) / 10;
        autoRes.automation.estimatedSavedVndToday = Math.round(liveSavings.todaySavedVnd);
        snap.savings = liveSavings;
        snap.automation = autoRes.automation;
        snap.budget = autoRes.budget;
      }
      latestSnapshot = snap;
      tickCount += 1;

      if (!autoBackfillTriggered && tickCount >= 2) {
        autoBackfillTriggered = true;
        runQuickTaskManagerSync().catch(() => {});
      }

      if (mainWindow && !mainWindow.isDestroyed() && mainWindow.isVisible() && !mainWindow.isMinimized()) {
        mainWindow.webContents.send('wattpulse:tick', snap);
      }
      if (hudWindow && !hudWindow.isDestroyed() && hudWindow.isVisible()) {
        hudWindow.webContents.send('wattpulse:tick', makeSlimHudSnapshot(snap, store.getSettings().hudExpanded));
      }

      // Push updated history buckets every 4 ticks to keep charts smoothly current
      if (tickCount === 1 || tickCount % 4 === 0) {
        if (mainWindow && !mainWindow.isDestroyed() && mainWindow.isVisible() && !mainWindow.isMinimized()) {
          mainWindow.webContents.send('wattpulse:history', store.getHistoryPayload());
        }
        if (tray) {
          tray.setToolTip(
            `WattPulse · ${snap.wallWatts.toFixed(1)} W · Hôm nay ${snap.todayKwh.toFixed(2)} kWh (${Math.round(snap.todayCostVnd).toLocaleString('vi-VN')} ₫) · ${snap.billingCycleLabel}: ${snap.monthKwh.toFixed(2)} kWh (${Math.round(snap.monthCostVnd).toLocaleString('vi-VN')} ₫)`
          );
          if (tickCount % 16 === 0) rebuildTrayMenu();
        }
      }
    },
    (err) => {
      console.error('[SensorBridge]', err);
    },
    (down) => {
      handleAltKeyChange(down);
    }
  );
  sensor.start();
});

app.on('before-quit', () => {
  isQuitting = true;
  if (altHoverTimer) clearInterval(altHoverTimer);
  if (topmostTimer) clearInterval(topmostTimer);
  globalShortcut.unregisterAll();
  // Always resume any frozen/eco-throttled user apps cleanly before exit!
  automation?.restoreAllMitigatedApps().catch(() => {});
  sensor?.stop();
  store?.flush();
});

app.on('window-all-closed', () => {
  // Stay alive in tray on Windows until explicit exit
  if (isQuitting) app.quit();
});
