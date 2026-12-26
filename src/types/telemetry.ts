export type ComponentCategory = 'compute' | 'display' | 'peripheral' | 'system';

export type AppCategoryId = 'game' | 'browser' | 'creative' | 'dev' | 'media' | 'system';

export type TelemetrySource = 'sensor' | 'usb-spec' | 'estimated' | 'custom';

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

export interface SmartPlugSettings {
  enabled: boolean;
  provider: SmartPlugProvider;
  host: string;
  port?: number;
  username?: string;
  password?: string;
  jsonPowerPath?: string;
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
}

export interface SmartPlugLiveStatus {
  enabled: boolean;
  connected: boolean;
  providerLabel: string;
  wallWatts: number | null;
  voltageV?: number | null;
  currentA?: number | null;
  residualWatts?: number | null;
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
  ts: number;
  cpuWatts: number;
  cpuSensorReal: boolean;
  cpuUtilPct: number;
  cpuTempC?: number;
  gpuWatts: number;
  gpuSensorReal: boolean;
  gpuUtilPct: number;
  gpuTempC: number;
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

export interface LiveSnapshot {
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
  gpuWatts: number;
  gpuSensorReal: boolean;
  gpuUtilPct: number;
  gpuTempC: number;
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
  monthKwh: number;
  monthCostVnd: number;
  monthActiveSec: number;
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
