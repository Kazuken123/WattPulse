export interface CanonicalAppIdentity {
  appKey: string;
  name: string;
  exeName: string;
  isGame?: boolean;
}

/**
 * Windows SRUM / OS aggregate buckets that are NOT real applications.
 * - "unknown": unattributed kernel/desktop power bucket
 * - "emi": Windows Energy Metering Interface aggregate telemetry row
 */
const IGNORED_NON_APP_KEYS = new Set([
  '',
  'unknown',
  'unknown.exe',
  'emi',
  'emi.exe',
  'none',
  'n/a',
  'idle',
  'system idle process',
]);

const KNOWN_APP_MAP: Record<string, CanonicalAppIdentity> = {
  // Games (Unreal/Unity/Engine executables -> real human-readable titles)
  'b1': {
    appKey: 'black-myth-wukong',
    name: 'Black Myth: Wukong',
    exeName: 'b1-Win64-Shipping.exe',
    isGame: true,
  },
  'b1-win64-shipping': {
    appKey: 'black-myth-wukong',
    name: 'Black Myth: Wukong',
    exeName: 'b1-Win64-Shipping.exe',
    isGame: true,
  },
  'black-myth-wukong': {
    appKey: 'black-myth-wukong',
    name: 'Black Myth: Wukong',
    exeName: 'b1-Win64-Shipping.exe',
    isGame: true,
  },
  'apk2': {
    appKey: 'demon-slayer-2',
    name: 'Demon Slayer: Hinokami Chronicles 2',
    exeName: 'APK2.exe',
    isGame: true,
  },
  'apk2-win64-shipping': {
    appKey: 'demon-slayer-2',
    name: 'Demon Slayer: Hinokami Chronicles 2',
    exeName: 'APK2-Win64-Shipping.exe',
    isGame: true,
  },
  'demon-slayer-2': {
    appKey: 'demon-slayer-2',
    name: 'Demon Slayer: Hinokami Chronicles 2',
    exeName: 'APK2.exe',
    isGame: true,
  },
  'zenlesszonezero': {
    appKey: 'zenless-zone-zero',
    name: 'Zenless Zone Zero',
    exeName: 'ZenlessZoneZero.exe',
    isGame: true,
  },
  'zenless-zone-zero': {
    appKey: 'zenless-zone-zero',
    name: 'Zenless Zone Zero',
    exeName: 'ZenlessZoneZero.exe',
    isGame: true,
  },
  'starrail': {
    appKey: 'honkai-star-rail',
    name: 'Honkai: Star Rail',
    exeName: 'StarRail.exe',
    isGame: true,
  },
  'honkai-star-rail': {
    appKey: 'honkai-star-rail',
    name: 'Honkai: Star Rail',
    exeName: 'StarRail.exe',
    isGame: true,
  },
  'genshinimpact': {
    appKey: 'genshin-impact',
    name: 'Genshin Impact',
    exeName: 'GenshinImpact.exe',
    isGame: true,
  },
  'yuanshen': {
    appKey: 'genshin-impact',
    name: 'Genshin Impact',
    exeName: 'GenshinImpact.exe',
    isGame: true,
  },
  'genshin-impact': {
    appKey: 'genshin-impact',
    name: 'Genshin Impact',
    exeName: 'GenshinImpact.exe',
    isGame: true,
  },
  'nsunsc': {
    appKey: 'naruto-storm-connections',
    name: 'Naruto x Boruto Storm Connections',
    exeName: 'NSUNSC.exe',
    isGame: true,
  },
  'naruto-storm-connections': {
    appKey: 'naruto-storm-connections',
    name: 'Naruto x Boruto Storm Connections',
    exeName: 'NSUNSC.exe',
    isGame: true,
  },
  'pcbs': {
    appKey: 'pcbs',
    name: 'PC Building Simulator',
    exeName: 'PCBS.exe',
    isGame: true,
  },
  'pcbs2': {
    appKey: 'pc-building-sim-2',
    name: 'PC Building Simulator 2',
    exeName: 'PCBS2.exe',
    isGame: true,
  },
  'pc-building-sim-2': {
    appKey: 'pc-building-sim-2',
    name: 'PC Building Simulator 2',
    exeName: 'PCBS2.exe',
    isGame: true,
  },
  'tlou-i': {
    appKey: 'tlou-i',
    name: 'The Last of Us Part I',
    exeName: 'tlou-i.exe',
    isGame: true,
  },
  'tlou-ii': {
    appKey: 'tlou-ii',
    name: 'The Last of Us Part II',
    exeName: 'tlou-ii.exe',
    isGame: true,
  },
  'forzahorizon6': {
    appKey: 'forza-horizon-6',
    name: 'Forza Horizon 6',
    exeName: 'ForzaHorizon6.exe',
    isGame: true,
  },
  'forzahorizon5': {
    appKey: 'forza-horizon-5',
    name: 'Forza Horizon 5',
    exeName: 'ForzaHorizon5.exe',
    isGame: true,
  },
  'bloodstrike': {
    appKey: 'blood-strike',
    name: 'Blood Strike',
    exeName: 'BloodStrike.exe',
    isGame: true,
  },
  'valorant-win64-shipping': {
    appKey: 'valorant',
    name: 'VALORANT',
    exeName: 'VALORANT-Win64-Shipping.exe',
    isGame: true,
  },
  'valorant': {
    appKey: 'valorant',
    name: 'VALORANT',
    exeName: 'VALORANT-Win64-Shipping.exe',
    isGame: true,
  },
  'league of legends': {
    appKey: 'league-of-legends',
    name: 'League of Legends',
    exeName: 'League of Legends.exe',
    isGame: true,
  },
  'cs2': {
    appKey: 'cs2',
    name: 'Counter-Strike 2',
    exeName: 'cs2.exe',
    isGame: true,
  },
  'cyberpunk2077': {
    appKey: 'cyberpunk-2077',
    name: 'Cyberpunk 2077',
    exeName: 'Cyberpunk2077.exe',
    isGame: true,
  },
  'eldenring': {
    appKey: 'elden-ring',
    name: 'Elden Ring',
    exeName: 'eldenring.exe',
    isGame: true,
  },
  'robloxplayerbeta': {
    appKey: 'roblox',
    name: 'Roblox Player',
    exeName: 'RobloxPlayerBeta.exe',
    isGame: true,
  },
  'robloxstudiobeta': {
    appKey: 'roblox-studio',
    name: 'Roblox Studio',
    exeName: 'RobloxStudioBeta.exe',
  },

  // Common Desktop Apps & System Groups
  'wattpulse': { appKey: 'wattpulse', name: 'WattPulse', exeName: 'WattPulse.exe' },
  'wattpulsesensor': { appKey: 'wattpulse', name: 'WattPulse', exeName: 'WattPulse.exe' },
  'chrome': { appKey: 'chrome', name: 'Google Chrome', exeName: 'chrome.exe' },
  'msedge': { appKey: 'msedge', name: 'Microsoft Edge', exeName: 'msedge.exe' },
  'msedgewebview2': { appKey: 'webview2-runtime', name: 'WebView2 Runtime', exeName: 'msedgewebview2.exe' },
  'firefox': { appKey: 'firefox', name: 'Mozilla Firefox', exeName: 'firefox.exe' },
  'opera': { appKey: 'opera', name: 'Opera GX', exeName: 'opera.exe' },
  'operagx': { appKey: 'opera', name: 'Opera GX', exeName: 'opera.exe' },
  'code': { appKey: 'vscode', name: 'Visual Studio Code', exeName: 'Code.exe' },
  'vscode': { appKey: 'vscode', name: 'Visual Studio Code', exeName: 'Code.exe' },
  'discord': { appKey: 'discord', name: 'Discord', exeName: 'Discord.exe' },
  'steam': { appKey: 'steam', name: 'Steam', exeName: 'steam.exe' },
  'steamwebhelper': { appKey: 'steam', name: 'Steam', exeName: 'steam.exe' },
  'webwallpaper64': { appKey: 'wallpaper-engine', name: 'Wallpaper Engine', exeName: 'webwallpaper64.exe' },
  'webwallpaper32': { appKey: 'wallpaper-engine', name: 'Wallpaper Engine', exeName: 'webwallpaper32.exe' },
  'wallpaper64': { appKey: 'wallpaper-engine', name: 'Wallpaper Engine', exeName: 'wallpaper64.exe' },
  'wallpaper32': { appKey: 'wallpaper-engine', name: 'Wallpaper Engine', exeName: 'wallpaper32.exe' },
  'wallpaper-engine': { appKey: 'wallpaper-engine', name: 'Wallpaper Engine', exeName: 'webwallpaper64.exe' },
  'antigravity': { appKey: 'antigravity', name: 'Antigravity', exeName: 'Antigravity.exe' },
  'zalo': { appKey: 'zalo', name: 'Zalo', exeName: 'Zalo.exe' },
  'explorer': { appKey: 'explorer', name: 'File Explorer', exeName: 'explorer.exe' },
  'msmpeng': { appKey: 'windows-defender', name: 'Windows Security', exeName: 'MsMpEng.exe' },
  'windows-defender': { appKey: 'windows-defender', name: 'Windows Security', exeName: 'MsMpEng.exe' },
  'hyphelper': { appKey: 'hoyoplay', name: 'HoYoPlay Launcher', exeName: 'HYPHelper.exe' },
  'hyp': { appKey: 'hoyoplay', name: 'HoYoPlay Launcher', exeName: 'HYP.exe' },
};

const WINDOWS_SYSTEM_EXES = new Set([
  'system',
  'system interrupts',
  'windows-system',
  'svchost',
  'dwm',
  'csrss',
  'audiodg',
  'runtimebroker',
  'searchhost',
  'shellexperiencehost',
  'startmenuexperiencehost',
  'systemsettings',
  'fontdrvhost',
  'smss',
  'wininit',
  'services',
  'lsass',
]);

export function isIgnoredNonApp(rawValue: string): boolean {
  const cleaned = (rawValue || '').trim().replace(/^"+|"+$/g, '').toLowerCase();
  if (!cleaned) return true;
  if (IGNORED_NON_APP_KEYS.has(cleaned)) return true;

  // Check basename if a full path was passed
  const segs = cleaned.split(/[\\/]/);
  const last = (segs[segs.length - 1] || '').replace(/\.exe$/i, '').trim();
  return IGNORED_NON_APP_KEYS.has(last);
}

function extractSteamFolderTitle(rawPath: string): string | null {
  const match = rawPath.match(/steamapps[\\/]common[\\/]([^\\/]+)/i);
  if (!match || !match[1]) return null;
  const folder = match[1].trim();
  if (!folder || folder.toLowerCase() === 'steamworks shared') return null;
  return folder.slice(0, 42);
}

/**
 * Resolves any raw SRUM AppId, Windows path, process name, or existing history appKey
 * into a clean, canonical identity. Returns null for non-app telemetry buckets (Unknown, EMI, Idle).
 */
export function canonicalizeAppIdentity(
  rawIdentifier: string,
  fallbackName?: string,
  fallbackExe?: string
): CanonicalAppIdentity | null {
  if (isIgnoredNonApp(rawIdentifier)) return null;

  const cleaned = (rawIdentifier || '').trim().replace(/^"+|"+$/g, '');
  const lowRaw = cleaned.toLowerCase();

  if (WINDOWS_SYSTEM_EXES.has(lowRaw)) {
    return { appKey: 'windows-system', name: 'Hệ thống Windows', exeName: fallbackExe || 'System' };
  }

  // Extract executable filename from \Device\HarddiskVolume3\...\app.exe or C:\...\app.exe
  const slashParts = cleaned.split(/[\\/]/);
  let lastSeg = slashParts[slashParts.length - 1] || cleaned;

  // Handle UWP package names like Microsoft.WindowsStore_8wekyb3d8bbwe!App
  if (lastSeg.includes('!')) {
    lastSeg = lastSeg.split('!')[0];
  }
  if (lastSeg.includes('_') && !lastSeg.toLowerCase().endsWith('.exe')) {
    lastSeg = lastSeg.split('_')[0];
  }

  const base = lastSeg.replace(/\.exe$/i, '').trim();
  if (!base || isIgnoredNonApp(base)) return null;
  const low = base.toLowerCase();

  if (WINDOWS_SYSTEM_EXES.has(low)) {
    return { appKey: 'windows-system', name: 'Hệ thống Windows', exeName: `${base}.exe` };
  }

  const known = KNOWN_APP_MAP[low];
  if (known) {
    return { ...known };
  }

  // Generic Steam folder title fallback (e.g. Unreal *-Win64-Shipping.exe inside steamapps\common\<GameName>)
  const steamTitle = extractSteamFolderTitle(cleaned);
  if (steamTitle) {
    const slug = steamTitle.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '') || low;
    return {
      appKey: slug,
      name: steamTitle,
      exeName: lastSeg.toLowerCase().endsWith('.exe') ? lastSeg : `${base}.exe`,
      isGame: true,
    };
  }

  // Generic Unreal shipping suffix cleanup (e.g. SomeGame-Win64-Shipping -> SomeGame)
  const strippedUnreal = base.replace(/-(win64|win32)-shipping$/i, '').trim();
  const displayBase =
    fallbackName && fallbackName.trim() && !isIgnoredNonApp(fallbackName) && fallbackName.toLowerCase() !== low
      ? fallbackName.trim()
      : strippedUnreal.length > 1
        ? strippedUnreal[0].toUpperCase() + strippedUnreal.slice(1)
        : base;

  return {
    appKey: strippedUnreal.toLowerCase() || low,
    name: displayBase.slice(0, 42),
    exeName: fallbackExe || (lastSeg.toLowerCase().endsWith('.exe') ? lastSeg : `${base}.exe`),
  };
}
