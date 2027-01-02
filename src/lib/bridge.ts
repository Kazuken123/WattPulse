import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type {
  EnterpriseActionResult,
  EnterpriseEnrollRequest,
  EnterpriseUnenrollRequest,
} from '../types/enterprise';
import type {
  AppSettings,
  CalibrationRecord,
  HistoryPayload,
  HudPreviewId,
  IdleAutomationLiveStatus,
  LiveSnapshot,
  PowerModeId,
  SmartPlugSettings,
  TaskManagerSyncStatus,
  WakeScheduleStatus,
  WattPulseBridge,
} from '../types/telemetry';

function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

function subscribeEvent<T>(eventName: string, cb: (payload: T) => void): () => void {
  let disposed = false;
  let unlisten: (() => void) | undefined;

  listen<T>(eventName, (ev) => {
    if (!disposed) cb(ev.payload);
  })
    .then((fn) => {
      if (disposed) fn();
      else unlisten = fn;
    })
    .catch(() => {
      // ignore if outside Tauri
    });

  return () => {
    disposed = true;
    unlisten?.();
  };
}

export function createTauriBridge(): WattPulseBridge {
  return {
    getInitialState: () =>
      invoke<{
        settings: AppSettings;
        snapshot: LiveSnapshot | null;
        history: HistoryPayload;
      }>('get_initial_state'),

    onTick: (cb) => subscribeEvent<LiveSnapshot>('wattpulse:tick', cb),
    onHistoryUpdate: (cb) => subscribeEvent<HistoryPayload>('wattpulse:history', cb),
    onSettingsUpdate: (cb) => subscribeEvent<AppSettings>('wattpulse:settings', cb),

    updateSettings: (patch) => invoke<AppSettings>('update_settings', { patch }),
    syncTaskManagerQuick: () => invoke<TaskManagerSyncStatus>('sync_task_manager_quick'),
    syncTaskManagerSrum: () =>
      invoke<{ ok: boolean; status?: TaskManagerSyncStatus; error?: string }>('sync_task_manager_srum'),
    applyPowerMode: (mode: PowerModeId) =>
      invoke<{ ok: boolean; mode: PowerModeId }>('apply_power_mode', { mode }),
    mitigateApp: (appKey, action) =>
      invoke<{ ok: boolean; affected?: number }>('mitigate_app', { appKey, action }),
    toggleProtectApp: (appKey) => invoke<AppSettings>('toggle_protect_app', { appKey }),
    toggleBoostApp: (appKey) => invoke<AppSettings>('toggle_boost_app', { appKey }),
    testSmartPlug: (cfg: SmartPlugSettings) =>
      invoke<{
        ok: boolean;
        watts?: number;
        voltageV?: number;
        currentA?: number;
        providerLabel?: string;
        error?: string;
      }>('test_smart_plug', { cfg }),
    triggerMonitorOff: () => invoke<{ ok: boolean }>('trigger_monitor_off'),
    setKeepAwakeOneshot: (opts) =>
      invoke<AppSettings>('set_keep_awake_oneshot', {
        durationMin: opts.durationMin ?? null,
        untilMs: opts.untilMs ?? null,
        label: opts.label ?? null,
      }),
    cancelPowerCountdown: (generation: string) => invoke<{ ok: boolean }>('cancel_power_countdown', { generation }),
    cancelSleepShutdownTimer: (generation: string) => invoke<{ ok: boolean }>('cancel_sleep_shutdown_timer', { generation }),
    getWakeSchedule: () => invoke<WakeScheduleStatus>('get_wake_schedule'),
    updateWakeSchedule: (localTime, weekdays) => invoke<WakeScheduleStatus>('update_wake_schedule', { localTime, weekdays }),
    snoozePowerCountdown: (generation: string, minutes?: number) =>
      invoke<{ ok: boolean }>('snooze_power_countdown', { generation, minutes: minutes ?? 15 }),
    runIdleRuleDiagnostic: () =>
      invoke<IdleAutomationLiveStatus>('run_idle_rule_diagnostic'),
    readWindowsIdleTimers: () => invoke('read_windows_idle_timers'),
    openWindowsPowerSettings: () => invoke('open_windows_power_settings'),
    runBaselineCalibration: () =>
      invoke<{ ok: boolean; record?: CalibrationRecord; error?: string }>('run_baseline_calibration'),
    sendTestNotification: () => invoke<{ ok: boolean }>('send_test_notification'),
    dismissAlert: (alertId) => invoke<AppSettings>('dismiss_alert', { alertId }),
    restoreDismissedAlerts: () => invoke<AppSettings>('restore_dismissed_alerts'),
    openDashboard: () => invoke<void>('open_dashboard'),
    toggleHud: (visible?: boolean) => invoke<boolean>('toggle_hud', { visible: visible ?? null }),
    snapHudTopRight: () => invoke<void>('snap_hud_top_right'),
    hudDragStart: () => invoke<void>('hud_drag_start'),
    hudDragMove: () => Promise.resolve(),
    hudDragEnd: (moved: boolean) =>
      invoke<{ x: number; y: number } | null>('hud_drag_end', { moved }),
    setHudAwake: (awake: boolean) => invoke<void>('set_hud_awake', { awake }),
    setHudWidth: (width: number) => invoke<number>('set_hud_width', { width }),
    setHudClickThrough: (enabled: boolean) => invoke<void>('set_hud_click_through', { enabled }),
    setHudExpanded: (expanded: boolean) => invoke<void>('set_hud_expanded', { expanded }),
    previewHudScene: (scene: HudPreviewId) => invoke<{ ok: boolean }>('preview_hud_scene', { scene }),
    windowMinimize: () => invoke<void>('window_minimize'),
    windowMaximize: () => invoke<void>('window_maximize'),
    windowCloseToTray: () => invoke<void>('window_close_to_tray'),
    exportHistoryCsv: () => invoke<{ ok: boolean; path?: string }>('export_history_csv'),
    resetHistory: () => invoke<boolean>('reset_history'),
    setAppModePersonal: () => invoke<EnterpriseActionResult<AppSettings>>('set_app_mode_personal'),
    openModeSelector: () => invoke<EnterpriseActionResult<AppSettings>>('open_mode_selector'),
    setAppModeAdminPortal: (serverUrl?: string) =>
      invoke<EnterpriseActionResult<AppSettings>>('set_app_mode_admin_portal', {
        serverUrl: serverUrl ?? null,
      }),
    enterpriseEnroll: (req: EnterpriseEnrollRequest) =>
      invoke<EnterpriseActionResult<AppSettings>>('enterprise_enroll', { req }),
    enterpriseUnenroll: (req: EnterpriseUnenrollRequest) =>
      invoke<EnterpriseActionResult<AppSettings>>('enterprise_unenroll', { req }),
    enterpriseSyncNow: () => invoke<EnterpriseActionResult<AppSettings>>('enterprise_sync_now'),
  };
}

export function ensureWattPulseBridge(): void {
  if (typeof window === 'undefined') return;
  if (!window.wattpulse && isTauriRuntime()) {
    window.wattpulse = createTauriBridge();
  }
}
