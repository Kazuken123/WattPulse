export type ComponentCategory = 'compute' | 'display' | 'peripheral' | 'system';

export type AppCategoryId = 'game' | 'browser' | 'creative' | 'dev' | 'media' | 'system';

export type TelemetrySource = 'sensor' | 'usb-spec' | 'estimated' | 'custom';

export type CpuTempSource =
  | 'intel-msr'
  | 'amd-smn'
  | 'shm-intel-msr'
  | 'shm-amd-smn'
  | 'acpi-zone'
  | 'hwmon'
  | 'none';

export type GpuTempSource = 'nvml' | 'hwmon' | 'none';
export type GpuUtilSource = 'nvml' | 'pdh-matched' | 'drm' | 'unavailable';

export interface HardwareComponent {
  id: string;
  name: string;
  category: ComponentCategory;
  subType: string;
  connectionType: string;
  watts: number;
  baseWatts?: number;
  maxWatts: number;
  source: TelemetrySource;
  status: 'active' | 'idle' | 'standby' | 'disconnected';
  details: string;
  vidPid?: string;
  batteryPct?: number | null;
  overrideWatts?: number | null;
  enabled?: boolean;
}

export interface CustomAccessory {
  id: string;
  name: string;
  category: ComponentCategory;
  subType: string;
  watts: number;
  enabled: boolean;
  details: string;
}

export interface AppLiveMetric {
  appKey: string;
  name: string;
  exeName: string;
  exePath: string;
  watts: number;
  cpuWatts: number;
  gpuWatts: number;
  cpuPct: number;
  gpuPct: number;
  ramMb: number;
  isForeground: boolean;
  windowTitle: string;
  category?: AppCategoryId;
  iconBase64?: string;
}

export type PowerModeId = 'freedom' | 'balanced' | 'eco' | 'ultra';
export type AutoSaverAction = 'eco' | 'freeze';
export type DailyCapStrategy = 'adaptive' | 'even';
export type SmartPlugProvider = 'shelly' | 'tapo' | 'generic-http';

export interface SleepTrackingSettings {
  enabled: boolean;
  customPcSleepWatts?: number | null;
  calibratedPcSleepWatts?: number | null;
  externalMonitorStandbyWatts: number;
  otherStripWatts: number;
}

export interface SmartPlugSettings {
  enabled: boolean;
  provider: SmartPlugProvider;
  host: string;
  port?: number;
  username?: string;
  password?: string;
  jsonPowerPath?: string;
  jsonEnergyPath?: string;
  pollIntervalSec: number;
}

export interface BatteryTelemetry {
  present: boolean;
  acOnline: boolean;
  charging: boolean;
  percent?: number | null;
  dischargeWatts?: number | null;
  chargeWatts?: number | null;
  systemInputWatts?: number | null;
  remainingWh?: number | null;
}

export interface SmartPlugLiveStatus {
  enabled: boolean;
  connected: boolean;
  providerLabel: string;
  wallWatts: number | null;
  voltageV?: number | null;
  currentA?: number | null;
  residualWatts?: number | null;
  energyKwh?: number | null;
  energyCounterKind?: 'lifetime' | 'daily' | string | null;
  monthEnergyKwh?: number | null;
  lastUpdatedTs?: number;
  error?: string | null;
}

export interface BudgetSettings {
  enabled: boolean;
  monthlyGoalType: 'vnd' | 'kwh';
  monthlyGoalVnd: number;
  monthlyGoalKwh: number;
  dailyCapStrategy: DailyCapStrategy;
  dailyTimeCapEnabled: boolean;
  dailyTimeCapHours: number;
  autoEcoOnDailyCap: boolean;
  notifyEnabled: boolean;
  notifyDaily80: boolean;
  notifyDaily100: boolean;
  notifyTimeCap: boolean;
  notifyMonthlyAndTier: boolean;
  notifyWasteVampire: boolean;
  dismissedAlertIds?: string[];
}

export type IdleProfileId = 'default' | 'game' | 'render' | 'ai' | 'app-override';
export type IdleStageId =
  | 'active'
  | 'keeping_awake'
  | 'counting_to_monitor_off'
  | 'monitor_off_pending_confirm'
  | 'monitor_off_confirmed'
  | 'countdown_sleep'
  | 'sleeping'
  | 'countdown_shutdown'
  | 'completed_dry_run';
export type IdleNextAction = 'monitor_off' | 'sleep' | 'shutdown';
export type IdleBlockerKind =
  | 'oneshot'
  | 'schedule'
  | 'media_audio'
  | 'media_video'
  | 'presentation'
  | 'render_workload'
  | 'ai_workload'
  | 'ambiguous_workload'
  | 'unsaved_work'
  | 'capability'
  | 'windows_update'
  | 'windows_update_unavailable'
  | 'system_power_hold'
  | 'manual_cancel';

export interface StageProfileConfig {
  monitorOffEnabled: boolean;
  monitorOffMin: number;
  sleepEnabled: boolean;
  sleepAfterMin: number;
  shutdownEnabled: boolean;
  shutdownAfterMin: number;
}

export interface IdleProfileSet {
  default: StageProfileConfig;
  game: StageProfileConfig;
  render: StageProfileConfig;
  ai: StageProfileConfig;
}

export interface KeepAwakeAppRule {
  appKey: string;
  name: string;
  exeHint: string;
  enabled: boolean;
  allowAudio: boolean;
  allowVideo: boolean;
  allowPresentation: boolean;
}

export interface KeepAwakeSchedule {
  id: string;
  name: string;
  enabled: boolean;
  startTime: string; // "HH:mm"
  endTime: string; // "HH:mm"
  daysOfWeek: number[]; // 1=Mon..7=Sun
}

export interface AppStageOverride {
  appKey: string;
  name: string;
  enabled: boolean;
  profile: StageProfileConfig;
}

export interface IdleAutomationPolicy {
  enabled: boolean;
  useCustomPolicy: boolean;
  dryRun: boolean;
  keepSystemAwakeForCompute: boolean;
  keepSystemAwakeForOrca: boolean;
  protectUnsavedWork: boolean;
  blockOnAmbiguousWorkload: boolean;
  oneShotUntilMs: number | null;
  oneShotLabel: string | null;
  keepAwakeApps: KeepAwakeAppRule[];
  schedules: KeepAwakeSchedule[];
  profiles: IdleProfileSet;
  appOverrides: AppStageOverride[];
  unsavedWorkAppKeys: string[];
}

export interface ComputeProcessSample {
  pid: number;
  exeName: string;
  /** Nonzero Windows creation FILETIME encoded as 16 lowercase hexadecimal digits. */
  creationFiletime?: string | null;
  cpuPct: number;
  gpuComputePct: number;
  gpuEncodePct: number;
}

export interface AppMediaActivitySample {
  appKey: string;
  name: string;
  audioActive: boolean;
  audioPeak: number;
  audioMuted: boolean;
  gsmtcPlaying: boolean;
  gsmtcIsVideo: boolean;
  windowVisible: boolean;
  isPresentationWindow: boolean;
  videoDecodePct: number;
  videoDecodeAttributed?: boolean;
}

export interface IdleBlockerItem {
  kind: IdleBlockerKind;
  appKey?: string | null;
  labelVi: string;
  detailVi: string;
}

export interface DerivedStageTimeline {
  monitorOffAtMin: number | null;
  sleepAtMin: number | null;
  shutdownAtMin: number | null;
  relativeSummaryVi: string;
}

export interface PendingPowerCountdown {
  generation?: string | null;
  action: 'sleep' | 'shutdown';
  remainingSec: number;
  totalSec: number;
  canCancel: boolean;
  canSnooze: boolean;
  commandPreview: string;
}

export interface SleepToShutdownCapability {
  supported: boolean;
  code:
    | 'supported_s3_rtc'
    | 'unsupported_modern_standby_s0ix'
    | 'unsupported_no_s3'
    | 'unsupported_no_rtc_wake'
    | 'unsupported_wake_timers_disabled'
    | 'unsupported_platform'
    | string;
  reasonVi: string;
}

export interface IdleAutomationLiveStatus {
  activeProfileId: IdleProfileId;
  activeProfileLabel: string;
  stage: IdleStageId;
  effectiveDisplayIdleSec: number;
  nextAction: IdleNextAction | null;
  secondsUntilNextAction: number | null;
  derivedTimeline: DerivedStageTimeline;
  displayBlockers: IdleBlockerItem[];
  systemBlockers: IdleBlockerItem[];
  pendingCountdown: PendingPowerCountdown | null;
  sleepToShutdownCapability: SleepToShutdownCapability;
  sleepShutdownTimer?: {
    state: 'armed' | 'verifying' | 'grace' | 'checking' | 'cancelled' | 'error' | 'requested';
    messageVi: string;
    canCancel: boolean;
    generation?: string | null;
    deadlineTs: number | null;
    remainingSec: number | null;
  };
  statusHeadlineVi: string;
  observedMediaApps: AppMediaActivitySample[];
  dryRunActive: boolean;
  systemKeepAwakeActive: boolean;
  orcaPowerStatus?: OrcaPowerStatus;
  lastDryRunEventVi?: string | null;
}

export type OrcaPowerStatus = 'off' | 'starting' | 'idle' | 'holding' | 'battery' | 'unavailable' | 'requestFailed';

interface WindowsIdleTimeouts {
  displaySec: number | null;
  normalSleepSec: number | null;
  unattendedSleepSec: number | null;
}

export interface WindowsIdleTimers {
  scheme: string | null;
  pluggedIn: boolean | null;
  ac: WindowsIdleTimeouts;
  dc: WindowsIdleTimeouts;
  acSystemRequired: boolean | null;
}

export interface PowerAutomationSettings {
  activeMode: PowerModeId;
  allowRefreshRateSwitch: boolean;
  autoGameBoost: boolean;
  autoBoostRender?: boolean;
  autoBoostVideo?: boolean;
  customBoostAppKeys?: string[];
  autoSaverEnabled: boolean;
  autoSaverAction: AutoSaverAction;
  autoMonitorOffEnabled: boolean;
  autoSleepInUltra: boolean;
  protectedAppKeys: string[];
  idlePolicy?: IdleAutomationPolicy;
}

export interface DetectedWasteApp {
  appKey: string;
  name: string;
  exeName: string;
  liveWatts: number;
  monthlyVndImpact: number;
  sustainedSec: number;
  mitigation: 'none' | 'eco' | 'frozen';
  isProtected: boolean;
  iconBase64?: string;
}

export interface AutomationLogItem {
  ts: number;
  kind: 'mode' | 'saver' | 'budget' | 'display';
  message: string;
}

export type WorkloadBucketId =
  | 'afk-idle'
  | 'desktop-light'
  | 'game-menu-idle'
  | 'game-medium'
  | 'game-heavy';

export interface WorkloadBucketStats {
  avgWallWatts: number;
  avgCpuWatts: number;
  avgGpuWatts: number;
  avgDisplayWatts: number;
  avgCpuUtil: number;
  avgGpuUtil: number;
  samples: number;
  lastUpdatedTs: number;
}

export interface CalibrationRecord {
  ts: number;
  bucketId: WorkloadBucketId;
  bucketLabel: string;
  appKey: string;
  appName: string;
  freedomWatts: number;
  setupWatts: number;
  savedWatts: number;
  setupMode: PowerModeId;
  freedomHz: number;
  setupHz: number;
}

export interface BaselineProfileState {
  setupStartedDateKey?: string | null;
  buckets: Partial<Record<WorkloadBucketId, WorkloadBucketStats>>;
  setupBuckets: Partial<Record<WorkloadBucketId, WorkloadBucketStats>>;
  appBuckets: Record<string, WorkloadBucketStats>;
  lastCalibration?: CalibrationRecord | null;
}

export type SavingsCalibrationSource =
  | 'at-baseline'
  | 'app-bucket-calibrated'
  | 'bucket-calibrated'
  | 'sensor-component';

export interface LiveSavingsSummary {
  savedWattsNow: number;
  baselineWallWattsNow: number;
  modeAndHzWattsNow: number;
  appMitigationWattsNow: number;
  monitorOffWattsNow: number;
  currentBucketId: WorkloadBucketId;
  currentBucketLabel: string;
  calibrationSource: SavingsCalibrationSource;
  calibratedBucketCount: number;
  todaySavedKwh: number;
  todaySavedVnd: number;
  todayBaselineKwh: number;
  todayBaselineVnd: number;
  todaySavedModeKwh: number;
  todaySavedAppKwh: number;
  todaySavedMonitorKwh: number;
  monthSavedKwh: number;
  monthSavedVnd: number;
  monthBaselineKwh: number;
  monthBaselineVnd: number;
  monthSavedPct: number;
  calibrating?: boolean;
  calibrationStepLabel?: string;
}

export interface ActiveAlertItem {
  id: string;
  title: string;
  body: string;
  severity: 'warning' | 'critical';
  reminderIntervalMin: number;
  lastSentTs: number;
  nextRemindTs: number;
  sendCount: number;
}

export type HudSceneId = 'standard' | 'game' | 'render' | 'video';
/** Editing shares the render layout but has its own animated preview. */
export type HudPreviewId = HudSceneId | 'edit' | PowerModeId;

export interface AutomationLiveState {
  activeMode: PowerModeId;
  effectiveMode: PowerModeId; // may temporarily be 'freedom' during autoGameBoost/Render/Video
  gameBoostActive: boolean;
  boostReason?: string | null;
  hudScene?: HudSceneId | null;
  hudSceneAppName?: string | null;
  hudPreviewId?: HudPreviewId | null;
  activePowerPlan: 'high' | 'balanced' | 'saver';
  currentRefreshHz: number;
  supportedRefreshRates: number[];
  throttledAppKeys: string[];
  frozenAppKeys: string[];
  detectedWasteApps: DetectedWasteApp[];
  activeAlerts?: ActiveAlertItem[];
  estimatedSavedWhToday: number;
  estimatedSavedVndToday: number;
  afkWasteWhToday: number;
  afkWasteVndToday: number;
  recentLogs: AutomationLogItem[];
  idleStatus?: IdleAutomationLiveStatus | null;
}

export interface BudgetProgressSummary {
  enabled: boolean;
  monthlyGoalVnd: number;
  monthlyGoalKwh: number;
  monthSpentVnd: number;
  monthSpentKwh: number;
  monthPct: number;
  dailyCapVnd: number;
  dailyCapKwh: number;
  todaySpentVnd: number;
  todaySpentKwh: number;
  todayPct: number;
  dailyTimeCapSec: number;
  todayActiveSec: number;
  todayTimePct: number;
  status: 'safe' | 'warning' | 'exceeded';
  nextTierLabel: string | null;
  kwhToNextTier: number | null;
  nextTierRateVnd: number | null;
}

export interface RawSensorTick {
  computeProcesses?: ComputeProcessSample[];
  ts: number;
  cpuWatts: number;
  cpuSensorReal: boolean;
  cpuUtilPct: number;
  cpuTempC?: number;
  cpuTempSource?: CpuTempSource;
  cpuTempAgeMs?: number;
  gpuWatts: number;
  gpuSensorReal: boolean;
  gpuUtilPct: number;
  gpuUtilSource?: GpuUtilSource;
  gpuTempC: number;
  gpuTempSource?: GpuTempSource;
  ramWatts: number;
  ramUsedGb: number;
  ramTotalGb: number;
  diskPct: number;
  dcInternalWatts: number;
  displayWatts: number;
  idleSec: number;
  userActive: boolean;
  foregroundAppKey: string;
  foregroundTitle: string;
  isFullscreenApp?: boolean;
  activePowerPlan?: 'high' | 'balanced' | 'saver';
  currentRefreshHz?: number;
  supportedRefreshRates?: number[];
  battery?: BatteryTelemetry | null;
  displayOffConfirmed?: boolean;
  presentationModeActive?: boolean;
  mediaActivity?: AppMediaActivitySample[];
  sleepToShutdownCapability?: SleepToShutdownCapability | null;
  components: HardwareComponent[];
  apps: AppLiveMetric[];
}

import type {
  EnterpriseActionResult,
  EnterpriseEnrollRequest,
  EnterpriseSettings,
  EnterpriseUnenrollRequest,
} from './enterprise';

export interface CategoryWatts {
  compute: number;
  display: number;
  peripheral: number;
  system: number;
}

export interface ThermalSample {
  ts: number;
  cpuC: number | null;
  gpuC: number | null;
}

export interface ThermalHistory {
  samples: ThermalSample[];
  cpuSource: CpuTempSource;
  gpuSource: GpuTempSource;
}

export interface LiveSnapshot {
  thermalHistory?: ThermalHistory;
  ts: number;
  wallWatts: number;
  dcInternalWatts: number;
  psuLossWatts: number;
  psuEfficiency: number;
  displayWatts: number;
  peripheralWatts: number;
  categoryWatts: CategoryWatts;
  cpuWatts: number;
  cpuSensorReal: boolean;
  cpuUtilPct: number;
  cpuTempC?: number;
  cpuTempSource?: CpuTempSource;
  cpuTempAgeMs?: number;
  gpuWatts: number;
  gpuSensorReal: boolean;
  gpuUtilPct: number;
  gpuUtilSource?: GpuUtilSource;
  gpuTempC: number;
  gpuTempSource?: GpuTempSource;
  ramUsedGb: number;
  ramTotalGb: number;
  diskPct: number;
  userActive: boolean;
  foregroundAppKey: string;
  foregroundTitle: string;
  components: HardwareComponent[];
  apps: AppLiveMetric[];
  todayKwh: number;
  todayCostVnd: number;
  todayActiveSec: number;
  todaySleepSec?: number | null;
  todaySleepKwh?: number | null;
  monthKwh: number;
  monthCostVnd: number;
  monthActiveSec: number;
  monthSleepSec?: number | null;
  monthSleepKwh?: number | null;
  billingCycleLabel: string;
  currentRateVndPerKwh: number;
  savings?: LiveSavingsSummary;
  automation?: AutomationLiveState;
  budget?: BudgetProgressSummary;
  smartPlug?: SmartPlugLiveStatus | null;
  battery?: BatteryTelemetry | null;
}

export type HistoryDataSource = 'live' | 'windows-eventlog' | 'srum-taskmgr' | 'mixed';

export interface HourAppAccumulated {
  appKey: string;
  name: string;
  exeName: string;
  kwh: number;
  foregroundSec: number;
  backgroundSec: number;
  peakWatts: number;
  cpuKwh: number;
  gpuKwh: number;
  category?: AppCategoryId;
  source?: HistoryDataSource;
}

export interface HourBucket {
  hour: number; // 0..23
  kwh: number;
  activeSec: number;
  samples: number;
  sumWatts: number;
  peakWatts: number;
  categoryKwh: CategoryWatts;
  apps?: Record<string, HourAppAccumulated>;
  source?: HistoryDataSource;
  liveSec?: number;
  backfilledSec?: number;
  sleepSec?: number;
  sleepKwh?: number;
}

export interface AppAccumulated {
  appKey: string;
  name: string;
  exeName: string;
  kwh: number;
  foregroundSec: number;
  backgroundSec: number;
  peakWatts: number;
  sumWatts: number;
  samples: number;
  cpuKwh: number;
  gpuKwh: number;
  category?: AppCategoryId;
  source?: HistoryDataSource;
}

export interface DayRecord {
  date: string; // YYYY-MM-DD (local)
  kwh: number;
  activeSec: number;
  totalTrackedSec: number;
  samples: number;
  sumWatts: number;
  peakWatts: number;
  categoryKwh: CategoryWatts;
  hours: HourBucket[];
  apps: Record<string, AppAccumulated>;
  savedKwh?: number;
  savedModeKwh?: number;
  savedAppKwh?: number;
  savedMonitorKwh?: number;
  sleepSec?: number;
  sleepKwh?: number;
  source?: HistoryDataSource;
}

export interface WindowsBackfillDay {
  date: string;
  hourActiveSec: number[];
}

export interface TaskManagerProcessItem {
  appKey: string;
  name: string;
  exeName: string;
  cpuSec: number;
  runtimeSec: number;
  ramMb: number;
}

export interface WindowsBackfillPayload {
  generatedAt: number;
  currentSessionStartMs: number;
  sessionCount: number;
  days: WindowsBackfillDay[];
  taskManagerProcesses: TaskManagerProcessItem[];
  appIcons: Record<string, string>;
}

export interface TaskManagerSyncStatus {
  lastSyncTs: number;
  mode: 'quick' | 'srum';
  sessionsImported: number;
  daysImported: number;
  appsImported: number;
  message: string;
}

export interface MinutePoint {
  ts: number;
  label: string; // HH:mm
  watts: number;
  kwh: number;
  categoryWatts: CategoryWatts;
}

export type TariffMode = 'evn-5-tier' | 'evn-6-tier' | 'fixed';

export interface TariffTier {
  label: string;
  upToKwh: number | null; // null = infinity
  priceVnd: number;
}

export interface HudPosition {
  x: number;
  y: number;
}

export interface AppSettings {
  tariffMode: TariffMode;
  fixedRateVnd: number;
  vatPercent: number;
  householdBaselineKwh: number; // existing household monthly kWh before PC
  billingStartDay: number; // 1..28, defaults to 1 (ngày 1 mỗi tháng)
  assumedDailyHoursForForecast: number; // fallback before 24h of data collected
  psuEfficiency: number; // e.g. 0.90 for 80 Plus Gold
  psuRatedWatts?: number; // e.g. 650W PSU for load-dependent 80+ efficiency curve
  smartPlug?: SmartPlugSettings;
  sleepTracking?: SleepTrackingSettings;
  theme: 'dark' | 'light';
  hudVisible: boolean;
  hudExpanded: boolean;
  hudClickThrough: boolean;
  hudOpacity: number; // active opacity when clicked (0.75..1.0)
  hudIdleOpacity: number; // dimmed transparent opacity when idle (0.15..0.75)
  hudWidth: number; // user-controlled HUD width in DIP (340..540)
  hudPosition?: HudPosition | null; // saved user drag position; null = default top-right
  launchAtStartup: boolean;
  powerAutomation: PowerAutomationSettings;
  budget: BudgetSettings;
  componentOverrides: Record<string, { watts?: number | null; enabled?: boolean }>;
  customAccessories: CustomAccessory[];
  customAppCategories?: Record<string, AppCategoryId>;
  enterprise?: EnterpriseSettings;
}

export interface HistoryPayload {
  days: DayRecord[]; // sorted ascending by date
  recentMinutes: MinutePoint[]; // last 60 minutes live
  appIcons: Record<string, string>; // appKey -> data:image/png;base64,...
  baselineProfile?: BaselineProfileState;
  taskManagerSync?: TaskManagerSyncStatus | null;
}

export interface WakeScheduleStatus {
  state: 'off' | 'armed' | 'limited' | 'elapsed' | 'unconfirmed' | 'unavailable';
  dueTs: number | null;
  messageVi: string;
  canArm: boolean;
  canDisable: boolean;
  recurringUntilTs: number | null;
}

export interface WattPulseBridge {
  getInitialState: () => Promise<{
    settings: AppSettings;
    snapshot: LiveSnapshot | null;
    history: HistoryPayload;
  }>;
  onTick: (cb: (snapshot: LiveSnapshot) => void) => () => void;
  onHistoryUpdate: (cb: (history: HistoryPayload) => void) => () => void;
  onSettingsUpdate: (cb: (settings: AppSettings) => void) => () => void;
  updateSettings: (patch: Partial<AppSettings>) => Promise<AppSettings>;
  syncTaskManagerQuick: () => Promise<TaskManagerSyncStatus>;
  syncTaskManagerSrum: () => Promise<{ ok: boolean; status?: TaskManagerSyncStatus; error?: string }>;
  applyPowerMode: (mode: PowerModeId) => Promise<{ ok: boolean; mode: PowerModeId }>;
  mitigateApp: (appKey: string, action: 'eco' | 'freeze' | 'restore') => Promise<{ ok: boolean; affected?: number }>;
  toggleProtectApp: (appKey: string) => Promise<AppSettings>;
  toggleBoostApp?: (appKey: string) => Promise<AppSettings>;
  testSmartPlug?: (cfg: SmartPlugSettings) => Promise<{
    ok: boolean;
    watts?: number;
    voltageV?: number;
    currentA?: number;
    providerLabel?: string;
    error?: string;
  }>;
  triggerMonitorOff: () => Promise<{ ok: boolean }>;
  setKeepAwakeOneshot?: (opts: {
    durationMin?: number | null;
    untilMs?: number | null;
    label?: string | null;
  }) => Promise<AppSettings>;
  cancelPowerCountdown?: (generation: string) => Promise<{ ok: boolean }>;
  cancelSleepShutdownTimer?: (generation: string) => Promise<{ ok: boolean }>;
  getWakeSchedule?: () => Promise<WakeScheduleStatus>;
  updateWakeSchedule?: (localTime: string | null, weekdays?: number) => Promise<WakeScheduleStatus>;
  snoozePowerCountdown?: (generation: string, minutes?: number) => Promise<{ ok: boolean }>;
  runIdleRuleDiagnostic?: () => Promise<IdleAutomationLiveStatus>;
  readWindowsIdleTimers?: () => Promise<WindowsIdleTimers | null>;
  openWindowsPowerSettings?: () => Promise<boolean>;
  runBaselineCalibration: () => Promise<{ ok: boolean; record?: CalibrationRecord; error?: string }>;
  sendTestNotification: () => Promise<{ ok: boolean }>;
  dismissAlert: (alertId: string) => Promise<AppSettings>;
  restoreDismissedAlerts: () => Promise<AppSettings>;
  openDashboard: () => Promise<void>;
  toggleHud: (visible?: boolean) => Promise<boolean>;
  snapHudTopRight: () => Promise<void>;
  hudDragStart: () => Promise<void>;
  hudDragMove: () => Promise<void>;
  hudDragEnd: (savePosition: boolean) => Promise<{ x: number; y: number } | null>;
  setHudAwake: (awake: boolean) => Promise<void>;
  setHudWidth: (width: number) => Promise<number>;
  setHudClickThrough: (enabled: boolean) => Promise<void>;
  setHudExpanded: (expanded: boolean) => Promise<void>;
  previewHudScene?: (scene: HudPreviewId) => Promise<{ ok: boolean }>;
  windowMinimize: () => Promise<void>;
  windowMaximize: () => Promise<void>;
  windowCloseToTray: () => Promise<void>;
  exportHistoryCsv: () => Promise<{ ok: boolean; path?: string }>;
  resetHistory: () => Promise<boolean>;
  setAppModePersonal?: () => Promise<EnterpriseActionResult<AppSettings>>;
  openModeSelector?: () => Promise<EnterpriseActionResult<AppSettings>>;
  setAppModeAdminPortal?: (serverUrl?: string) => Promise<EnterpriseActionResult<AppSettings>>;
  enterpriseEnroll?: (req: EnterpriseEnrollRequest) => Promise<EnterpriseActionResult<AppSettings>>;
  enterpriseUnenroll?: (req: EnterpriseUnenrollRequest) => Promise<EnterpriseActionResult<AppSettings>>;
  enterpriseSyncNow?: () => Promise<EnterpriseActionResult<AppSettings>>;
}

declare global {
  interface Window {
    wattpulse?: WattPulseBridge;
  }
}
