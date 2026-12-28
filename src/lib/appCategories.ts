import type { DisplayAppRow } from '../components/AppUsageList';
import { kwhToVnd } from './tariff';
import type {
  AppAccumulated,
  AppCategoryId,
  DayRecord,
  HourAppAccumulated,
} from '../types/telemetry';

export type { AppCategoryId };

export type AppHistoryScopeKind = 'hour' | 'today' | 'week' | 'month' | 'year';

export function resolveAppHistoryBuckets(params: {
  days: DayRecord[];
  scope: AppHistoryScopeKind;
  selectedDate: string | null;
  todayKey: string;
  curHour: number;
  weekStart: string;
  billingStartDateKey: string;
  currentYearPrefix: string;
}): {
  buckets: Array<Record<string, HourAppAccumulated | AppAccumulated>>;
  isViewingPastDay: boolean;
} {
  const {
    days,
    scope,
    selectedDate,
    todayKey,
    curHour,
    weekStart,
    billingStartDateKey,
    currentYearPrefix,
  } = params;

  const isViewingPastDay = selectedDate !== null && selectedDate !== todayKey;
  if (isViewingPastDay && selectedDate) {
    const rec = days.find((d) => d.date === selectedDate);
    return {
      buckets: [rec?.apps ?? {}],
      isViewingPastDay: true,
    };
  }

  if (scope === 'hour') {
    const today = days.find((d) => d.date === todayKey);
    return {
      buckets: [today?.hours[curHour]?.apps ?? {}],
      isViewingPastDay: false,
    };
  }

  const start =
    scope === 'year'
      ? currentYearPrefix
      : scope === 'month'
        ? billingStartDateKey
        : scope === 'week'
          ? weekStart
          : todayKey;

  return {
    buckets: days
      .filter((d) => d.date >= start && d.date <= todayKey)
      .map((d) => d.apps),
    isViewingPastDay: false,
  };
}

export interface AppWallReconciliation {
  wallKwh: number;
  wallCostVnd: number;
  visibleAppsKwh: number;
  visibleAppsCostVnd: number;
  hiddenBackgroundKwh: number;
  hiddenBackgroundCostVnd: number;
  allAppsKwh: number;
  allAppsCostVnd: number;
  /** Portion of measured CPU/GPU compute energy not attributed to live app dynamic load (silicon idle baseline + short-lived OS tasks). */
  unattributedComputeKwh: number;
  unattributedComputeCostVnd: number;
  /** Display + Peripherals + Motherboard/RAM/SSD/Cooling/PSU + Sleep standby energy. */
  hardwareOverheadKwh: number;
  hardwareOverheadCostVnd: number;
  overheadKwh: number;
  overheadCostVnd: number;
  appsSharePct: number;
  computeSharePct: number;
}

/**
 * Resolves the total PC wall energy (kWh) for the exact same time window selected
 * in Apps history (`hour`, `today`, `week`, `month`, `year`, or calendar past day).
 */
export function resolvePeriodWallKwh(params: {
  days: DayRecord[];
  scope: AppHistoryScopeKind;
  selectedDate: string | null;
  todayKey: string;
  curHour: number;
  weekStart: string;
  billingStartDateKey: string;
  currentYearPrefix: string;
  liveTodayKwh?: number;
  liveMonthKwh?: number;
}): number {
  const {
    days,
    scope,
    selectedDate,
    todayKey,
    curHour,
    weekStart,
    billingStartDateKey,
    currentYearPrefix,
    liveTodayKwh = 0,
    liveMonthKwh = 0,
  } = params;

  const isViewingPastDay = selectedDate !== null && selectedDate !== todayKey;
  if (isViewingPastDay && selectedDate) {
    return Math.max(0, days.find((d) => d.date === selectedDate)?.kwh ?? 0);
  }

  const todayRec = days.find((d) => d.date === todayKey);
  const liveExtraToday = Math.max(0, liveTodayKwh - (todayRec?.kwh ?? 0));

  if (scope === 'hour') {
    return Math.max(0, (todayRec?.hours[curHour]?.kwh ?? 0) + liveExtraToday);
  }
  if (scope === 'today') {
    return Math.max(todayRec?.kwh ?? 0, liveTodayKwh, 0);
  }

  const start =
    scope === 'year'
      ? currentYearPrefix
      : scope === 'month'
        ? billingStartDateKey
        : weekStart;

  const histSum = days
    .filter((d) => d.date >= start && d.date <= todayKey)
    .reduce((acc, d) => acc + Math.max(0, d.kwh), 0);

  if (scope === 'month') {
    return Math.max(histSum + liveExtraToday, liveMonthKwh, 0);
  }
  return Math.max(0, histSum + liveExtraToday);
}

/**
 * Resolves the total measured CPU+GPU compute energy (kWh) for the exact same time window
 * selected in Apps history so Apps reconciliation matches Overview's `CPU & GPU` readout 1:1.
 */
export function resolvePeriodComputeKwh(params: {
  days: DayRecord[];
  scope: AppHistoryScopeKind;
  selectedDate: string | null;
  todayKey: string;
  curHour: number;
  weekStart: string;
  billingStartDateKey: string;
  currentYearPrefix: string;
  liveTodayKwh?: number;
  liveComputeShare?: number;
}): number {
  const {
    days,
    scope,
    selectedDate,
    todayKey,
    curHour,
    weekStart,
    billingStartDateKey,
    currentYearPrefix,
    liveTodayKwh = 0,
    liveComputeShare = 0,
  } = params;

  const isViewingPastDay = selectedDate !== null && selectedDate !== todayKey;
  if (isViewingPastDay && selectedDate) {
    return Math.max(0, days.find((d) => d.date === selectedDate)?.categoryKwh.compute ?? 0);
  }

  const todayRec = days.find((d) => d.date === todayKey);
  const liveExtraCompute =
    Math.max(0, liveTodayKwh - (todayRec?.kwh ?? 0)) *
    Math.max(0, Math.min(1, liveComputeShare));

  if (scope === 'hour') {
    return Math.max(0, (todayRec?.hours[curHour]?.categoryKwh.compute ?? 0) + liveExtraCompute);
  }
  if (scope === 'today') {
    return Math.max(0, (todayRec?.categoryKwh.compute ?? 0) + liveExtraCompute);
  }

  const start =
    scope === 'year'
      ? currentYearPrefix
      : scope === 'month'
        ? billingStartDateKey
        : weekStart;

  const histSum = days
    .filter((d) => d.date >= start && d.date <= todayKey)
    .reduce((acc, d) => acc + Math.max(0, d.categoryKwh.compute), 0);

  return Math.max(0, histSum + liveExtraCompute);
}

/**
 * Reconciles per-app attributed dynamic compute energy (CPU/GPU) against both
 * measured total CPU/GPU compute energy and total machine wall energy so:
 *   visibleApps + hiddenBackground + unattributedCompute + hardwareOverhead === wallKwh.
 */
export function computeAppWallReconciliation(params: {
  wallKwh: number;
  visibleAppsKwh: number;
  hiddenBackgroundKwh: number;
  effectiveRateVndPerKwh: number;
  computeKwh?: number;
}): AppWallReconciliation {
  const rate = Math.max(0, params.effectiveRateVndPerKwh);
  const visibleAppsKwh = Math.max(0, params.visibleAppsKwh);
  const hiddenBackgroundKwh = Math.max(0, params.hiddenBackgroundKwh);
  const allAppsKwh = visibleAppsKwh + hiddenBackgroundKwh;
  const wallKwh = Math.max(allAppsKwh, Math.max(0, params.wallKwh));

  const boundedComputeKwh =
    params.computeKwh !== undefined && Number.isFinite(params.computeKwh)
      ? Math.min(wallKwh, Math.max(allAppsKwh, Math.max(0, params.computeKwh)))
      : allAppsKwh;
  const unattributedComputeKwh = Math.max(0, boundedComputeKwh - allAppsKwh);
  const hardwareOverheadKwh = Math.max(0, wallKwh - boundedComputeKwh);
  const overheadKwh = unattributedComputeKwh + hardwareOverheadKwh;

  const visibleAppsCostVnd = kwhToVnd(visibleAppsKwh, rate);
  const hiddenBackgroundCostVnd = kwhToVnd(hiddenBackgroundKwh, rate);
  const allAppsCostVnd = visibleAppsCostVnd + hiddenBackgroundCostVnd;
  const wallCostVnd = kwhToVnd(wallKwh, rate);
  const unattributedComputeCostVnd = kwhToVnd(unattributedComputeKwh, rate);
  const hardwareOverheadCostVnd = Math.max(0, wallCostVnd - allAppsCostVnd - unattributedComputeCostVnd);
  const overheadCostVnd = Math.max(0, wallCostVnd - allAppsCostVnd);
  const appsSharePct =
    wallKwh > 1e-9 ? Math.min(100, Math.max(0, (allAppsKwh / wallKwh) * 100)) : 0;
  const computeSharePct =
    wallKwh > 1e-9 ? Math.min(100, Math.max(0, (boundedComputeKwh / wallKwh) * 100)) : 0;

  return {
    wallKwh,
    wallCostVnd,
    visibleAppsKwh,
    visibleAppsCostVnd,
    hiddenBackgroundKwh,
    hiddenBackgroundCostVnd,
    allAppsKwh,
    allAppsCostVnd,
    unattributedComputeKwh,
    unattributedComputeCostVnd,
    hardwareOverheadKwh,
    hardwareOverheadCostVnd,
    overheadKwh,
    overheadCostVnd,
    appsSharePct,
    computeSharePct,
  };
}

export type AppChartMetric = 'energy' | 'cost' | 'time';

const VALID_CATEGORY_IDS = new Set<AppCategoryId>([
  'game',
  'browser',
  'creative',
  'dev',
  'media',
  'system',
]);

export function isValidAppCategoryId(value: unknown): value is AppCategoryId {
  return typeof value === 'string' && VALID_CATEGORY_IDS.has(value as AppCategoryId);
}

export function mergeDetectedCategory(
  existing?: AppCategoryId,
  incoming?: AppCategoryId
): AppCategoryId | undefined {
  if (isValidAppCategoryId(incoming) && incoming !== 'system') return incoming;
  if (isValidAppCategoryId(existing) && existing !== 'system') return existing;
  if (isValidAppCategoryId(incoming)) return incoming;
  if (isValidAppCategoryId(existing)) return existing;
  return undefined;
}

export function getCustomCategoryOverride(
  appKey: string,
  customAppCategories?: Record<string, AppCategoryId>
): AppCategoryId | undefined {
  if (!customAppCategories) return undefined;
  const direct = customAppCategories[appKey];
  if (isValidAppCategoryId(direct)) return direct;
  const norm = normalizeIdentifier(appKey);
  const byNorm = customAppCategories[norm];
  if (isValidAppCategoryId(byNorm)) return byNorm;
  return undefined;
}

export interface AppCategoryMeta {
  id: AppCategoryId;
  label: string;
  shortLabel: string;
  color: string;
  order: number;
}

export interface AppClassification {
  category: AppCategoryId;
  isBackgroundSystem: boolean;
}

export interface CategorySummary {
  id: AppCategoryId;
  meta: AppCategoryMeta;
  apps: DisplayAppRow[];
  appCount: number;
  kwh: number;
  costVnd: number;
  foregroundSec: number;
  backgroundSec: number;
  metricValue: number;
  sharePct: number;
  topApp: DisplayAppRow | null;
}

export interface DonutSlice {
  key: string;
  label: string;
  color: string;
  value: number;
  sharePct: number;
  kwh: number;
  costVnd: number;
  foregroundSec: number;
  appCount?: number;
  isOtherGroup?: boolean;
  categoryId?: AppCategoryId;
  appRow?: DisplayAppRow;
  startAngleDeg: number;
  endAngleDeg: number;
}

export interface AppCategoryBreakdown {
  categories: CategorySummary[];
  slices: DonutSlice[];
  totalMetricValue: number;
  totalKwh: number;
  totalCostVnd: number;
  totalForegroundSec: number;
  hiddenBackgroundCount: number;
  hiddenBackgroundKwh: number;
  visibleAppCount: number;
}

export interface CategoryDetailBreakdown {
  category: CategorySummary | null;
  apps: DisplayAppRow[];
  slices: DonutSlice[];
  totalMetricValue: number;
  totalKwh: number;
  totalCostVnd: number;
  totalForegroundSec: number;
  shareOfAllPct: number;
}

export const APP_CATEGORIES: Record<AppCategoryId, AppCategoryMeta> = {
  game: {
    id: 'game',
    label: 'Trò chơi',
    shortLabel: 'Trò chơi',
    color: 'var(--app-cat-game)',
    order: 0,
  },
  browser: {
    id: 'browser',
    label: 'Trình duyệt',
    shortLabel: 'Trình duyệt',
    color: 'var(--app-cat-browser)',
    order: 1,
  },
  creative: {
    id: 'creative',
    label: 'Sáng tạo & 3D',
    shortLabel: 'Sáng tạo',
    color: 'var(--app-cat-creative)',
    order: 2,
  },
  dev: {
    id: 'dev',
    label: 'Lập trình & AI',
    shortLabel: 'Lập trình & AI',
    color: 'var(--app-cat-dev)',
    order: 3,
  },
  media: {
    id: 'media',
    label: 'Giao tiếp & Media',
    shortLabel: 'Media',
    color: 'var(--app-cat-media)',
    order: 4,
  },
  system: {
    id: 'system',
    label: 'Hệ thống & Tiện ích',
    shortLabel: 'Hệ thống',
    color: 'var(--app-cat-system)',
    order: 5,
  },
};

export const APP_CATEGORY_LIST: AppCategoryMeta[] = Object.values(APP_CATEGORIES).sort(
  (a, b) => a.order - b.order
);

export const DETAIL_SLICE_COLORS = [
  'var(--app-cat-game)',
  'var(--app-cat-browser)',
  'var(--app-cat-creative)',
  'var(--app-cat-dev)',
  'var(--app-cat-media)',
  'var(--bar-peripheral)',
  'var(--bar-compute)',
] as const;

const OTHER_SLICE_COLOR = 'var(--app-cat-other)';

const DISPLAY_NAME_OVERRIDES: Record<string, string> = {
  'tlou-i': 'The Last of Us Part I',
  'tlou-ii': 'The Last of Us Part II',
  'pcbs': 'PC Building Simulator',
  'pcbs2': 'PC Building Simulator 2',
  'pc-building-sim-2': 'PC Building Simulator 2',
};

const GAME_KEYS = new Set([
  'black-myth-wukong',
  'b1',
  'b1-win64-shipping',
  'demon-slayer-2',
  'apk2',
  'apk2-win64-shipping',
  'zenless-zone-zero',
  'zenlesszonezero',
  'honkai-star-rail',
  'starrail',
  'genshin-impact',
  'genshinimpact',
  'yuanshen',
  'wuthering-waves',
  'naruto-storm-connections',
  'nsunsc',
  'pc-building-sim-2',
  'pcbs2',
  'pcbs',
  'tlou-i',
  'tlou-ii',
  'forza-horizon-6',
  'forzahorizon6',
  'forza-horizon-5',
  'forzahorizon5',
  'forzahorizon4',
  'blood-strike',
  'bloodstrike',
  'valorant',
  'valorant-win64-shipping',
  'league-of-legends',
  'league of legends',
  'cs2',
  'csgo',
  'dota2',
  'cyberpunk-2077',
  'cyberpunk2077',
  'elden-ring',
  'eldenring',
  'roblox',
  'robloxplayerbeta',
  'project lightning',
  'minecraft',
  'javaw',
  'fortniteclient-win64-shipping',
  'r5apex',
  'pubg',
  'tslgame',
  'gta5',
  'gtav',
  'rdr2',
  'witcher3',
  'bg3',
  'bg3_dx11',
  'palworld',
  'helldivers2',
  'overwatch',
  'sekiro',
  'darksoulsiii',
  'armoredcore6',
  'destiny2',
  'warframe.x64',
  'pathofexile',
  'diablo iv',
  'wow',
  'ffxiv_dx11',
  'hades',
  'hades2',
  'hollow_knight',
  'stardew valley',
  'terraria',
  'osu!',
  'naraka',
  'deadlock',
  'marvel-win64-shipping',
  'fc24',
  'fc25',
  'fifa23',
  're4',
  'monsterhunterworld',
  'monsterhunterwilds',
  'godofwar',
  'spider-man',
  'ghostoftsushima',
  'cyberpunk',
]);

const GAME_NON_GAME_EXCLUSIONS = new Set([
  'steam',
  'steamwebhelper',
  'hoyoplay',
  'hyphelper',
  'hyp',
  'epicgameslauncher',
  'riotclientservices',
  'riotclientux',
  'battle.net',
  'eadesktop',
  'ubisoftconnect',
  'gog galaxy',
  'microsoft.gamingapp',
  'microsoft.gamingservices',
  'microsoft.xboxgamingoverlay',
  'gameoverlayui',
  'gameoverlayui64',
  'gameinputrawinputproxy',
  'robloxcrashhandler',
  'robloxstudiobeta',
  'roblox-studio',
  'zfgamebrowser',
]);

const BROWSER_KEYS = new Set([
  'chrome',
  'msedge',
  'firefox',
  'opera',
  'operagx',
  'brave',
  'vivaldi',
  'arc',
  'zen',
  'waterfox',
  'coccoc',
  'browser',
  'tor',
  'chromium',
  'floorp',
  'librewolf',
  'thorium',
]);

const CREATIVE_KEYS = new Set([
  'roblox-studio',
  'robloxstudiobeta',
  'blender',
  'davinci-resolve',
  'resolve',
  'premiere',
  'adobe premiere pro',
  'after-effects',
  'afterfx',
  'obs',
  'obs64',
  'obs32',
  'capcut',
  'handbrake',
  'handbrakecli',
  'ffmpeg',
  'photoshop',
  'lightroom',
  'illustrator',
  'indesign',
  'mediaencoder',
  'adobe media encoder',
  'unity',
  'unreal-editor',
  'unrealeditor',
  'ue4editor',
  'godot',
  'figma',
  'canva',
  'cinema 4d',
  'maya',
  '3dsmax',
  'houdini',
  'substance painter',
  'filmora',
  'vegas190',
  'vegas200',
  'vegas210',
  'shotcut',
  'kdenlive',
  'gimp',
  'inkscape',
  'krita',
  'aseprite',
  'clipstudiopaint',
  'audacity',
  'fl64',
  'ableton live',
  'topaz video ai',
  'paintdotnet',
  'mspaint',
]);

const DEV_AI_KEYS = new Set([
  'antigravity',
  'vscode',
  'code',
  'code - insiders',
  'cursor',
  'windsurf',
  'openai.codex',
  'codex',
  'codex-computer-use-swift',
  'chatgpt',
  'claude',
  'gemini',
  'ollama',
  'lm studio',
  'python',
  'pythonw',
  'node',
  'deno',
  'bun',
  'rustc',
  'cargo',
  'rustup',
  'rustup-init',
  'git',
  'gh',
  'powershell',
  'pwsh',
  'windowsterminal',
  'wt',
  'wsl',
  'docker',
  'docker desktop',
  'language_server',
  'luatools',
  'uv',
  'devenv',
  'msbuild',
  'clang',
  'clangd',
  'gcc',
  'go',
  'java',
  'dotnet',
  'idea64',
  'pycharm64',
  'webstorm64',
  'rider64',
  'clion64',
  'goland64',
  'datagrip64',
  'studio64',
  'sublime_text',
  'notepad++',
  'nvim',
  'postman',
  'insomnia',
  'dbeaver',
  'pgadmin4',
  'notion',
  'obsidian',
  'winword',
  'excel',
  'powerpnt',
  'onenote',
  'acrobat',
  'foxitpdfreader',
  'soffice',
]);

const MEDIA_CHAT_KEYS = new Set([
  'discord',
  'zalo',
  'telegram',
  'messenger',
  'slack',
  'teams',
  'ms-teams',
  'zoom',
  'skype',
  'whatsapp',
  'viber',
  'signal',
  'line',
  'spotify',
  'itunes',
  'applemusic',
  'foobar2000',
  'aimp',
  'vlc',
  'mpv',
  'potplayer',
  'potplayermini64',
  'potplayermini',
  'mpc-hc',
  'mpc-hc64',
  'mpc-be',
  'mpc-be64',
  'microsoft.media.player',
  'video.ui',
  'kmplayer',
  'kodi',
  'plex',
  'jellyfinmediaplayer',
  'netflix',
  'twitch',
  'tiktok',
  'soundcloud',
]);

const USER_UTILITY_KEYS = new Set([
  'steam',
  'steamwebhelper',
  'hoyoplay',
  'hyphelper',
  'hyp',
  'epicgameslauncher',
  'riotclientservices',
  'riotclientux',
  'battle.net',
  'eadesktop',
  'ubisoftconnect',
  'gog galaxy',
  'microsoft.gamingapp',
  'wallpaper-engine',
  'wattpulse',
  'explorer',
  'cloudflare warp',
  'translucenttb',
  '28017charlesmilette.translucenttb',
  'evkey32',
  'evkey64',
  'unikeynt',
  'taskmgr',
  'snippingtool',
  'powertoys',
  'everything',
  '7za',
  '7zfm',
  'winrar',
  'keyboardsplitter',
  'orca',
  'asrpolychromergb',
  'ultraviewer_desktop',
  'anydesk',
  'teamviewer',
  'parsec',
  'moonlight',
  'calculatorapp',
  'notepad',
  'mspaint',
  'msiafterburner',
  'hwinfo64',
  'cpuz',
  'gpuz',
]);

const BACKGROUND_SYSTEM_EXACT = new Set([
  'windows-system',
  'windows-defender',
  'webview2-runtime',
  'msedgewebview2',
  'conhost',
  'cmd',
  'sc',
  'task',
  'setup',
  'winlogon',
  'userinit',
  'wermgr',
  'mobsync',
  'slui',
  'sdbinst',
  'wlanext',
  'lsaiso',
  'ngciso',
  'sppextcomobj',
  'appidcertstorecheck',
  'nvcontainer',
  'nvdisplay.container',
  'nvidia overlay',
  'nvsphelper64',
  'nvngx_update',
  'esrv_svc',
  'esrv',
  'memcompression',
  'memory compression',
  'mousocoreworker',
  'rtkauduservice64',
  'rtkauduservice',
  'wmiprvse',
  'taskhostw',
  'logonui',
  'searchindexer',
  'searchprotocolhost',
  'searchhost',
  'searchapp',
  'sursvc',
  'collector_service',
  'microsoft.gamingservices',
  'microsoft.xboxgamingoverlay',
  'gameoverlayui',
  'gameoverlayui64',
  'gameinputrawinputproxy',
  'robloxcrashhandler',
  'zfgamebrowser',
  'tiworker',
  'trustedinstaller',
  'rundll32',
  'sppsvc',
  'vssvc',
  'usoclient',
  'wuaucltcore',
  'wuauclt',
  'mpcmdrun',
  'nissrv',
  'mpsigstub',
  'ctfmon',
  'tabtip',
  'shellhost',
  'textinputhost',
  'crossdeviceresume',
  'ngen',
  'tasklist',
  'winsat',
  'compattelrunner',
  'filecoauth',
  'secure system',
  'warp-svc',
  'microsoftedgeupdate',
  'updater',
  'srtasks',
  'windows.immersivecontrolpanel',
  'systemsettings',
  'runtimebroker',
  'dwm',
  'csrss',
  'audiodg',
  'lsass',
  'services',
  'smss',
  'wininit',
  'fontdrvhost',
  'dllhost',
  'sihost',
  'smartscreen',
  'wudfhost',
  'spoolsv',
  'dashost',
  'registry',
  'msiexec',
  'werfault',
  'consent',
  'backgroundtaskhost',
  'applicationframehost',
  'lockapp',
  'widgetservice',
  'widgets',
  'phoneexperiencehost',
  'yourphone',
  'onedrive.sync.service',
  'opera_gx_splash',
  'oawrapper',
  'ravcpl64',
  'gamebarpresencewriter',
  'geminiapplauncher',
]);

const BACKGROUND_SYSTEM_PREFIXES = [
  'svchost',
  'microsoftwindows.',
  'microsoft.windows.',
  'microsoft.',
  'windows.',
  'nvcontainer',
  'nvdisplay.',
  'nvsphelper',
  'nvngx',
  'rtkaudu',
  'rtk',
  'ravcpl',
  'intelcphecisvc',
  'igfx',
  'amdrsserv',
  'radeonsoftware',
  'wmi',
  'searchfilter',
  'securityhealth',
  'defender',
  'gameinput',
  'gamebar',
  'xbox',
  'gamingservices',
  'usocore',
  'mousocore',
  'wuauclt',
  'mpdefender',
  'antimalware',
  'telemetry',
];

const BACKGROUND_SYSTEM_SUFFIXES = [
  '_service',
  'service',
  'service64',
  'service32',
  '_svc',
  'svc',
  'svc64',
  'broker',
  'helper',
  'host',
  'hostw',
  'crashhandler',
  'crashhandler64',
  'crashpadhandler',
  'updater',
  'installer',
  'daemon',
  '_agent',
  'agent',
  'runtime',
  'wrapper',
  'presencewriter',
  'telemetry',
];

function normalizeIdentifier(raw: string): string {
  return (raw || '')
    .trim()
    .toLowerCase()
    .replace(/\.exe$/i, '');
}

export function getAppDisplayName(
  app: Pick<DisplayAppRow, 'appKey' | 'name' | 'exeName'>
): string {
  const key = normalizeIdentifier(app.appKey);
  if (DISPLAY_NAME_OVERRIDES[key]) return DISPLAY_NAME_OVERRIDES[key];
  const exe = normalizeIdentifier(app.exeName);
  if (DISPLAY_NAME_OVERRIDES[exe]) return DISPLAY_NAME_OVERRIDES[exe];
  return app.name;
}

function classifyAppHeuristic(
  app: Pick<DisplayAppRow, 'appKey' | 'name' | 'exeName'>
): AppClassification {
  const key = normalizeIdentifier(app.appKey);
  const exe = normalizeIdentifier(app.exeName);
  const name = (app.name || '').trim().toLowerCase();

  // Check explicit non-game exclusions first (launchers, overlays, engines)
  if (!GAME_NON_GAME_EXCLUSIONS.has(key) && !GAME_NON_GAME_EXCLUSIONS.has(exe)) {
    if (
      GAME_KEYS.has(key) ||
      GAME_KEYS.has(exe) ||
      exe.endsWith('-win64-shipping') ||
      exe.endsWith('-win32-shipping') ||
      key.endsWith('-win64-shipping') ||
      key.endsWith('-win32-shipping')
    ) {
      return { category: 'game', isBackgroundSystem: false };
    }
  }

  if (BROWSER_KEYS.has(key) || BROWSER_KEYS.has(exe)) {
    return { category: 'browser', isBackgroundSystem: false };
  }

  if (CREATIVE_KEYS.has(key) || CREATIVE_KEYS.has(exe)) {
    return { category: 'creative', isBackgroundSystem: false };
  }

  if (
    DEV_AI_KEYS.has(key) ||
    DEV_AI_KEYS.has(exe) ||
    key.startsWith('language_server') ||
    key.startsWith('codex')
  ) {
    return { category: 'dev', isBackgroundSystem: false };
  }

  if (MEDIA_CHAT_KEYS.has(key) || MEDIA_CHAT_KEYS.has(exe)) {
    return { category: 'media', isBackgroundSystem: false };
  }

  if (USER_UTILITY_KEYS.has(key) || USER_UTILITY_KEYS.has(exe)) {
    return { category: 'system', isBackgroundSystem: false };
  }

  const isBg =
    BACKGROUND_SYSTEM_EXACT.has(key) ||
    BACKGROUND_SYSTEM_EXACT.has(exe) ||
    BACKGROUND_SYSTEM_PREFIXES.some((p) => key.startsWith(p) || exe.startsWith(p)) ||
    BACKGROUND_SYSTEM_SUFFIXES.some((s) => key.endsWith(s) || exe.endsWith(s)) ||
    name.startsWith('microsoft® windows®') ||
    name.startsWith('svchost.exe');

  return { category: 'system', isBackgroundSystem: isBg };
}

export function classifyApp(
  app: Pick<DisplayAppRow, 'appKey' | 'name' | 'exeName'> & { category?: AppCategoryId },
  customAppCategories?: Record<string, AppCategoryId>
): AppClassification {
  // 1. User manual override always wins and is never hidden as a background OS service
  const manualOverride = getCustomCategoryOverride(app.appKey, customAppCategories);
  if (manualOverride) {
    return { category: manualOverride, isBackgroundSystem: false };
  }

  // 2. Backend-detected category (Unity/Unreal/store folder/PE metadata/fullscreen GPU behavior)
  const heuristic = classifyAppHeuristic(app);
  if (isValidAppCategoryId(app.category)) {
    if (app.category !== 'system') {
      return { category: app.category, isBackgroundSystem: false };
    }
    if (heuristic.category !== 'system') {
      return heuristic;
    }
    return { category: 'system', isBackgroundSystem: heuristic.isBackgroundSystem };
  }

  // 3. Fallback static frontend heuristics for historical records
  return heuristic;
}

export function getAppMetricValue(
  app: Pick<DisplayAppRow, 'kwh' | 'costVnd' | 'foregroundSec'>,
  metric: AppChartMetric
): number {
  if (metric === 'cost') return Math.max(0, app.costVnd);
  if (metric === 'time') return Math.max(0, app.foregroundSec);
  return Math.max(0, app.kwh);
}

function assignSliceAngles(slices: Omit<DonutSlice, 'startAngleDeg' | 'endAngleDeg'>[]): DonutSlice[] {
  const total = slices.reduce((acc, s) => acc + s.value, 0);
  if (total <= 0) return [];
  let cursor = 0;
  return slices.map((s, idx) => {
    const startAngleDeg = cursor;
    const isLast = idx === slices.length - 1;
    const sweep = isLast ? Math.max(0, 360 - cursor) : (s.value / total) * 360;
    cursor += sweep;
    return {
      ...s,
      startAngleDeg,
      endAngleDeg: Math.min(360, startAngleDeg + sweep),
    };
  });
}

function filterAndNormalizeApps(
  apps: DisplayAppRow[],
  hideBackgroundSystem: boolean,
  customAppCategories?: Record<string, AppCategoryId>
): {
  visible: Array<{ row: DisplayAppRow; classification: AppClassification }>;
  hiddenBackgroundCount: number;
  hiddenBackgroundKwh: number;
} {
  const visible: Array<{ row: DisplayAppRow; classification: AppClassification }> = [];
  let hiddenBackgroundCount = 0;
  let hiddenBackgroundKwh = 0;

  for (const raw of apps) {
    const classification = classifyApp(raw, customAppCategories);
    if (hideBackgroundSystem && classification.isBackgroundSystem) {
      hiddenBackgroundCount += 1;
      hiddenBackgroundKwh += raw.kwh;
      continue;
    }
    const displayName = getAppDisplayName(raw);
    const row = displayName === raw.name ? raw : { ...raw, name: displayName };
    visible.push({ row, classification });
  }

  return { visible, hiddenBackgroundCount, hiddenBackgroundKwh };
}

export function buildCategoryBreakdown(
  apps: DisplayAppRow[],
  options: {
    metric: AppChartMetric;
    hideBackgroundSystem: boolean;
    customAppCategories?: Record<string, AppCategoryId>;
  }
): AppCategoryBreakdown {
  const { metric, hideBackgroundSystem, customAppCategories } = options;
  const { visible, hiddenBackgroundCount, hiddenBackgroundKwh } = filterAndNormalizeApps(
    apps,
    hideBackgroundSystem,
    customAppCategories
  );

  const grouped = new Map<AppCategoryId, DisplayAppRow[]>();
  let totalKwh = 0;
  let totalCostVnd = 0;
  let totalForegroundSec = 0;

  for (const { row, classification } of visible) {
    totalKwh += row.kwh;
    totalCostVnd += row.costVnd;
    totalForegroundSec += row.foregroundSec;

    const bucket = grouped.get(classification.category);
    if (bucket) {
      bucket.push(row);
    } else {
      grouped.set(classification.category, [row]);
    }
  }

  const rawCategories: CategorySummary[] = [];
  for (const [id, list] of grouped.entries()) {
    const sortedApps = [...list].sort(
      (a, b) =>
        getAppMetricValue(b, metric) - getAppMetricValue(a, metric) ||
        b.kwh - a.kwh ||
        a.name.localeCompare(b.name, 'vi')
    );
    const kwh = sortedApps.reduce((acc, a) => acc + a.kwh, 0);
    const costVnd = sortedApps.reduce((acc, a) => acc + a.costVnd, 0);
    const foregroundSec = sortedApps.reduce((acc, a) => acc + a.foregroundSec, 0);
    const backgroundSec = sortedApps.reduce((acc, a) => acc + a.backgroundSec, 0);
    const metricValue =
      metric === 'cost' ? costVnd : metric === 'time' ? foregroundSec : kwh;

    if (metricValue <= 0) continue;

    rawCategories.push({
      id,
      meta: APP_CATEGORIES[id],
      apps: sortedApps,
      appCount: sortedApps.length,
      kwh,
      costVnd,
      foregroundSec,
      backgroundSec,
      metricValue,
      sharePct: 0,
      topApp: sortedApps[0] ?? null,
    });
  }

  rawCategories.sort(
    (a, b) => b.metricValue - a.metricValue || a.meta.order - b.meta.order
  );

  const totalMetricValue = rawCategories.reduce((acc, c) => acc + c.metricValue, 0);
  const categories = rawCategories.map((c) => ({
    ...c,
    sharePct: totalMetricValue > 0 ? (c.metricValue / totalMetricValue) * 100 : 0,
  }));

  const slices = assignSliceAngles(
    categories.map((c) => ({
      key: c.id,
      label: c.meta.label,
      color: c.meta.color,
      value: c.metricValue,
      sharePct: c.sharePct,
      kwh: c.kwh,
      costVnd: c.costVnd,
      foregroundSec: c.foregroundSec,
      appCount: c.appCount,
      categoryId: c.id,
    }))
  );

  return {
    categories,
    slices,
    totalMetricValue,
    totalKwh,
    totalCostVnd,
    totalForegroundSec,
    hiddenBackgroundCount,
    hiddenBackgroundKwh,
    visibleAppCount: visible.length,
  };
}

export function buildCategoryDetailBreakdown(
  apps: DisplayAppRow[],
  options: {
    categoryId: AppCategoryId;
    metric: AppChartMetric;
    hideBackgroundSystem: boolean;
    customAppCategories?: Record<string, AppCategoryId>;
    maxNamedSlices?: number;
  }
): CategoryDetailBreakdown {
  const {
    categoryId,
    metric,
    hideBackgroundSystem,
    customAppCategories,
    maxNamedSlices = 6,
  } = options;
  const overview = buildCategoryBreakdown(apps, {
    metric,
    hideBackgroundSystem,
    customAppCategories,
  });
  const category = overview.categories.find((c) => c.id === categoryId) ?? null;

  if (!category) {
    return {
      category: null,
      apps: [],
      slices: [],
      totalMetricValue: 0,
      totalKwh: 0,
      totalCostVnd: 0,
      totalForegroundSec: 0,
      shareOfAllPct: 0,
    };
  }

  const activeApps = category.apps.filter((a) => getAppMetricValue(a, metric) > 0);
  const totalMetricValue = activeApps.reduce(
    (acc, a) => acc + getAppMetricValue(a, metric),
    0
  );

  const head = activeApps.slice(0, maxNamedSlices);
  const tail = activeApps.slice(maxNamedSlices);

  const rawSlices: Omit<DonutSlice, 'startAngleDeg' | 'endAngleDeg'>[] = head.map((app, i) => {
    const val = getAppMetricValue(app, metric);
    return {
      key: app.appKey,
      label: app.name,
      color: DETAIL_SLICE_COLORS[i % DETAIL_SLICE_COLORS.length],
      value: val,
      sharePct: totalMetricValue > 0 ? (val / totalMetricValue) * 100 : 0,
      kwh: app.kwh,
      costVnd: app.costVnd,
      foregroundSec: app.foregroundSec,
      appRow: app,
    };
  });

  if (tail.length > 0) {
    const tailVal = tail.reduce((acc, a) => acc + getAppMetricValue(a, metric), 0);
    const tailKwh = tail.reduce((acc, a) => acc + a.kwh, 0);
    const tailCost = tail.reduce((acc, a) => acc + a.costVnd, 0);
    const tailFg = tail.reduce((acc, a) => acc + a.foregroundSec, 0);
    if (tailVal > 0) {
      rawSlices.push({
        key: '__other__',
        label: `${tail.length} ứng dụng khác`,
        color: OTHER_SLICE_COLOR,
        value: tailVal,
        sharePct: totalMetricValue > 0 ? (tailVal / totalMetricValue) * 100 : 0,
        kwh: tailKwh,
        costVnd: tailCost,
        foregroundSec: tailFg,
        appCount: tail.length,
        isOtherGroup: true,
      });
    }
  }

  return {
    category,
    apps: category.apps,
    slices: assignSliceAngles(rawSlices),
    totalMetricValue,
    totalKwh: category.kwh,
    totalCostVnd: category.costVnd,
    totalForegroundSec: category.foregroundSec,
    shareOfAllPct: category.sharePct,
  };
}

function polarToCartesian(cx: number, cy: number, radius: number, angleDeg: number) {
  const rad = ((angleDeg - 90) * Math.PI) / 180;
  return {
    x: cx + radius * Math.cos(rad),
    y: cy + radius * Math.sin(rad),
  };
}

function fmtCoord(n: number): string {
  return Number.isFinite(n) ? n.toFixed(2) : '0';
}

/**
 * Generates a crisp SVG path for an annular donut sector (angles clockwise from 12 o'clock).
 * Handles full 360-degree single-slice rings safely using two 180-degree arcs per perimeter.
 */
export function describeDonutArcPath(
  cx: number,
  cy: number,
  outerR: number,
  innerR: number,
  startAngleDeg: number,
  endAngleDeg: number
): string {
  const sweep = endAngleDeg - startAngleDeg;
  if (!Number.isFinite(sweep) || sweep <= 0.01 || outerR <= innerR || innerR < 0) {
    return '';
  }

  if (sweep >= 359.5) {
    const oTop = `${fmtCoord(cx)} ${fmtCoord(cy - outerR)}`;
    const oBot = `${fmtCoord(cx)} ${fmtCoord(cy + outerR)}`;
    const iTop = `${fmtCoord(cx)} ${fmtCoord(cy - innerR)}`;
    const iBot = `${fmtCoord(cx)} ${fmtCoord(cy + innerR)}`;
    const oR = fmtCoord(outerR);
    const iR = fmtCoord(innerR);
    return [
      `M ${oTop}`,
      `A ${oR} ${oR} 0 1 1 ${oBot}`,
      `A ${oR} ${oR} 0 1 1 ${oTop}`,
      'Z',
      `M ${iTop}`,
      `A ${iR} ${iR} 0 1 0 ${iBot}`,
      `A ${iR} ${iR} 0 1 0 ${iTop}`,
      'Z',
    ].join(' ');
  }

  const outerStart = polarToCartesian(cx, cy, outerR, startAngleDeg);
  const outerEnd = polarToCartesian(cx, cy, outerR, endAngleDeg);
  const innerEnd = polarToCartesian(cx, cy, innerR, endAngleDeg);
  const innerStart = polarToCartesian(cx, cy, innerR, startAngleDeg);
  const largeArc = sweep > 180 ? 1 : 0;
  const oR = fmtCoord(outerR);
  const iR = fmtCoord(innerR);

  return [
    `M ${fmtCoord(outerStart.x)} ${fmtCoord(outerStart.y)}`,
    `A ${oR} ${oR} 0 ${largeArc} 1 ${fmtCoord(outerEnd.x)} ${fmtCoord(outerEnd.y)}`,
    `L ${fmtCoord(innerEnd.x)} ${fmtCoord(innerEnd.y)}`,
    `A ${iR} ${iR} 0 ${largeArc} 0 ${fmtCoord(innerStart.x)} ${fmtCoord(innerStart.y)}`,
    'Z',
  ].join(' ');
}

export const DONUT_CENTER = 130;
export const DONUT_BASE_OUTER_R = 104;
export const DONUT_BASE_INNER_R = 68;

/**
 * Computes the SVG path for a donut slice at a given hover expansion progress `t`
 * (0 = resting, 1 = hovered, may slightly overshoot >1 or <0 during spring motion).
 */
export function computeExpandedDonutSlicePath(params: {
  startAngleDeg: number;
  endAngleDeg: number;
  sliceCount: number;
  expandProgress: number;
}): string {
  const { startAngleDeg, endAngleDeg, sliceCount, expandProgress } = params;
  const rawSweep = endAngleDeg - startAngleDeg;
  if (!Number.isFinite(rawSweep) || rawSweep <= 0.01) return '';

  const gap = sliceCount > 1 ? Math.min(0.9, rawSweep * 0.22) : 0;
  const start = startAngleDeg + gap;
  const end = endAngleDeg - gap;
  const t = Number.isFinite(expandProgress) ? Math.max(-0.2, Math.min(1.35, expandProgress)) : 0;

  const outerR = DONUT_BASE_OUTER_R + t * 8.5;
  const innerR = DONUT_BASE_INNER_R - t * 2.2;
  const midRad = ((((start + end) / 2) - 90) * Math.PI) / 180;
  // Only translate along bisector when sweep <= 180° so edges pull outward cleanly without overlapping neighbors
  const pop = rawSweep <= 180 ? t * 3.5 : 0;
  const cx = DONUT_CENTER + Math.cos(midRad) * pop;
  const cy = DONUT_CENTER + Math.sin(midRad) * pop;

  return describeDonutArcPath(cx, cy, outerR, innerR, start, end);
}
