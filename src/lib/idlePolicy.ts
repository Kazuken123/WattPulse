import type {
  AppLiveMetric,
  AppMediaActivitySample,
  AppStageOverride,
  DerivedStageTimeline,
  IdleAutomationLiveStatus,
  IdleAutomationPolicy,
  IdleBlockerItem,
  IdleProfileSet,
  KeepAwakeAppRule,
  KeepAwakeSchedule,
  PowerAutomationSettings,
  SleepToShutdownCapability,
  StageProfileConfig,
} from '../types/telemetry';

export const MIN_STAGE_MINUTES = 1;
export const MAX_STAGE_MINUTES = 1440;
export const SLEEP_COUNTDOWN_SEC = 60;
export const SHUTDOWN_COUNTDOWN_SEC = 120;
export const DEFAULT_SNOOZE_MIN = 15;
export const AUDIO_PEAK_THRESHOLD = 0.0005;
export const VIDEO_DECODE_THRESHOLD_PCT = 3.0;
export const NONFORCED_SHUTDOWN_COMMAND_PREVIEW = 'shutdown.exe /s /t 0';

export const DEFAULT_STAGE_PROFILE_CONFIG: StageProfileConfig = {
  monitorOffEnabled: true,
  monitorOffMin: 15,
  sleepEnabled: false,
  sleepAfterMin: 20,
  shutdownEnabled: false,
  shutdownAfterMin: 30,
};

export const DEFAULT_IDLE_PROFILE_SET: IdleProfileSet = {
  default: {
    monitorOffEnabled: true,
    monitorOffMin: 15,
    sleepEnabled: false,
    sleepAfterMin: 20,
    shutdownEnabled: false,
    shutdownAfterMin: 30,
  },
  game: {
    monitorOffEnabled: true,
    monitorOffMin: 10,
    sleepEnabled: false,
    sleepAfterMin: 30,
    shutdownEnabled: false,
    shutdownAfterMin: 45,
  },
  render: {
    monitorOffEnabled: true,
    monitorOffMin: 10,
    sleepEnabled: false,
    sleepAfterMin: 30,
    shutdownEnabled: false,
    shutdownAfterMin: 60,
  },
  ai: {
    monitorOffEnabled: true,
    monitorOffMin: 10,
    sleepEnabled: false,
    sleepAfterMin: 30,
    shutdownEnabled: false,
    shutdownAfterMin: 60,
  },
};

export const DEFAULT_IDLE_AUTOMATION_POLICY: IdleAutomationPolicy = {
  enabled: true,
  useCustomPolicy: false,
  dryRun: false,
  keepSystemAwakeForCompute: false,
  keepSystemAwakeForOrca: false,
  protectUnsavedWork: true,
  blockOnAmbiguousWorkload: true,
  oneShotUntilMs: null,
  oneShotLabel: null,
  keepAwakeApps: [],
  schedules: [],
  profiles: {
    default: { ...DEFAULT_IDLE_PROFILE_SET.default },
    game: { ...DEFAULT_IDLE_PROFILE_SET.game },
    render: { ...DEFAULT_IDLE_PROFILE_SET.render },
    ai: { ...DEFAULT_IDLE_PROFILE_SET.ai },
  },
  appOverrides: [],
  unsavedWorkAppKeys: [],
};

export const DEFAULT_SLEEP_TO_SHUTDOWN_CAPABILITY: SleepToShutdownCapability = {
  supported: false,
  code: 'unsupported_platform',
  reasonVi: 'Chưa kiểm tra khả năng hẹn giờ đánh thức từ Ngủ sang Tắt máy trên thiết bị này.',
};

export interface KeepAwakeWindowEval {
  active: boolean;
  activeUntilMs: number | null;
  remainingSec: number;
  matchedScheduleNames: string[];
  oneshotActive: boolean;
  oneshotLabel: string | null;
}

export interface SafetyDominanceInput {
  profile: StageProfileConfig;
  keepAwakeWindow: KeepAwakeWindowEval;
  keepAwakeApps: KeepAwakeAppRule[];
  mediaActivity: AppMediaActivitySample[];
  presentationModeActive: boolean;
  foregroundAppKey: string;
  apps: AppLiveMetric[];
  gpuVideoEncodePct: number;
  protectUnsavedWork: boolean;
  blockOnAmbiguousWorkload: boolean;
  unsavedWorkAppKeys?: string[];
  ambiguousWorkloadActive?: boolean;
  ambiguousWorkloadLabel?: string | null;
  ambiguousWorkloadKeys?: string[];
  manualMonitorOffLatched?: boolean;
  sleepToShutdownCapability: SleepToShutdownCapability;
}

export interface SafetyDominanceResult {
  allowMonitorOff: boolean;
  allowSleep: boolean;
  allowShutdown: boolean;
  freezeBlockedAppKeys: string[];
  displayBlockers: IdleBlockerItem[];
  systemBlockers: IdleBlockerItem[];
}

const AI_WORKLOAD_KEYS = new Set([
  'ollama',
  'ollama_llama_server',
  'llama-server',
  'lm-studio',
  'lm studio',
  'comfyui',
  'koboldcpp',
  'text-generation-webui',
  'automatic1111',
  'stable-diffusion',
  'whisper',
  'vllm',
  'sglang',
  'tritonserver',
]);

const HEADLESS_RENDER_OR_AI_KEYS = new Set([
  'ffmpeg',
  'handbrakecli',
  'handbrake',
  'mediaencoder',
  'adobe media encoder',
]);

const RENDER_CREATIVE_KEYS = new Set([
  'adobe premiere pro',
  'premiere',
  'afterfx',
  'after-effects',
  'resolve',
  'davinci-resolve',
  'blender',
  'obs64',
  'obs32',
  'obs',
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
  'unrealeditor',
  'unreal-editor',
  'ue4editor',
  'godot',
  'robloxstudiobeta',
  'roblox-studio',
  'gimp',
  'krita',
]);

const KNOWN_GAME_KEYS = new Set([
  'black-myth-wukong',
  'b1-win64-shipping',
  'zenless-zone-zero',
  'zenlesszonezero',
  'honkai-star-rail',
  'starrail',
  'genshin-impact',
  'genshinimpact',
  'valorant',
  'league-of-legends',
  'cs2',
  'cyberpunk-2077',
  'elden-ring',
  'roblox',
  'wuthering-waves',
]);

const BUILTIN_UNSAVED_WORK_KEYS = new Set([
  'winword',
  'excel',
  'powerpnt',
  'notepad',
  'notepad++',
  'vscode',
  'antigravity',
  'cursor',
  'windsurf',
  'photoshop',
  'premiere',
  'after-effects',
  'davinci-resolve',
  'blender',
  'unity',
  'unreal-editor',
  'obsidian',
  'soffice',
  'gimp',
  'krita',
  'figma',
  'canva',
  'audacity',
  'illustrator',
  'indesign',
  'roblox-studio',
]);

export function clampStageMinutes(min: number): number {
  if (!Number.isFinite(min)) return MIN_STAGE_MINUTES;
  return Math.max(MIN_STAGE_MINUTES, Math.min(MAX_STAGE_MINUTES, Math.round(min)));
}

export function parseHhmmMinutes(hhmm: string): number | null {
  const trimmed = hhmm.trim();
  if (!/^\d{2}:\d{2}$/.test(trimmed)) return null;
  const hh = Number(trimmed.slice(0, 2));
  const mm = Number(trimmed.slice(3, 5));
  if (!Number.isInteger(hh) || !Number.isInteger(mm) || hh < 0 || hh >= 24 || mm < 0 || mm >= 60) {
    return null;
  }
  return hh * 60 + mm;
}

export function isCrossMidnightSchedule(startTime: string, endTime: string): boolean {
  const start = parseHhmmMinutes(startTime);
  const end = parseHhmmMinutes(endTime);
  if (start === null || end === null) return false;
  return start > end;
}

function prevIsoWeekday(w: number): number {
  if (w === 1) return 7;
  if (w >= 2 && w <= 7) return w - 1;
  return 7;
}

export function formatCountdownMmSs(seconds: number): string {
  const safe = Math.max(0, Math.floor(Number.isFinite(seconds) ? seconds : 0));
  const mins = Math.floor(safe / 60);
  const secs = safe % 60;
  return `${String(mins).padStart(2, '0')}:${String(secs).padStart(2, '0')}`;
}

function formatHhMmLocal(epochMs: number): string {
  const d = new Date(epochMs);
  if (Number.isNaN(d.getTime())) return '--:--';
  return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`;
}

export function isScheduleActiveAt(
  schedule: KeepAwakeSchedule,
  weekdayIso: number,
  secOfDay: number
): number | null {
  if (!schedule.enabled || !schedule.daysOfWeek.length || weekdayIso < 1 || weekdayIso > 7) {
    return null;
  }
  const startMin = parseHhmmMinutes(schedule.startTime);
  const endMin = parseHhmmMinutes(schedule.endTime);
  if (startMin === null || endMin === null || startMin === endMin) {
    return null;
  }
  const sec = Math.max(0, Math.min(86399, Math.floor(secOfDay)));
  const startSec = startMin * 60;
  const endSec = endMin * 60;

  if (startSec < endSec) {
    if (schedule.daysOfWeek.includes(weekdayIso) && sec >= startSec && sec < endSec) {
      return endSec - sec;
    }
    return null;
  }
  const prevDay = prevIsoWeekday(weekdayIso);
  if (schedule.daysOfWeek.includes(weekdayIso) && sec >= startSec) {
    return 86400 - sec + endSec;
  }
  if (schedule.daysOfWeek.includes(prevDay) && sec < endSec) {
    return endSec - sec;
  }
  return null;
}

export function evaluateKeepAwakeUnion(
  schedules: KeepAwakeSchedule[],
  oneShotUntilMs: number | null | undefined,
  oneShotLabel: string | null | undefined,
  nowMs: number,
  weekdayIso: number,
  secOfDay: number
): KeepAwakeWindowEval {
  const intervals: Array<{ start: number; end: number; name: string; isOneshot: boolean }> = [];
  const secNow = Math.max(0, Math.min(86399, Math.floor(secOfDay)));
  const wd0 = weekdayIso >= 1 && weekdayIso <= 7 ? Math.floor(weekdayIso) : 1;

  for (const sched of schedules) {
    if (!sched.enabled || !sched.daysOfWeek.length) continue;
    const startMin = parseHhmmMinutes(sched.startTime);
    const endMin = parseHhmmMinutes(sched.endTime);
    if (startMin === null || endMin === null || startMin === endMin) continue;

    const durSec =
      endMin > startMin ? (endMin - startMin) * 60 : (1440 - startMin + endMin) * 60;
    const label = sched.name.trim() || `${sched.startTime}–${sched.endTime}`;

    for (let dayOffset = -1; dayOffset <= 2; dayOffset++) {
      const wd = (((wd0 - 1 + dayOffset) % 7) + 7) % 7 + 1;
      if (sched.daysOfWeek.includes(wd)) {
        const startRel = dayOffset * 86400 + startMin * 60 - secNow;
        const endRel = startRel + durSec;
        if (endRel > 0) {
          intervals.push({ start: startRel, end: endRel, name: label, isOneshot: false });
        }
      }
    }
  }

  let oneshotActive = false;
  const cleanLabel = oneShotLabel?.trim() || null;
  if (typeof oneShotUntilMs === 'number' && Number.isFinite(oneShotUntilMs) && oneShotUntilMs > nowMs) {
    oneshotActive = true;
    const remSec = Math.max(1, Math.ceil((oneShotUntilMs - nowMs) / 1000));
    intervals.push({
      start: 0,
      end: remSec,
      name: cleanLabel || 'Giữ sáng nhanh',
      isOneshot: true,
    });
  }

  if (!intervals.length) {
    return {
      active: false,
      activeUntilMs: null,
      remainingSec: 0,
      matchedScheduleNames: [],
      oneshotActive: false,
      oneshotLabel: null,
    };
  }

  intervals.sort((a, b) => a.start - b.start || b.end - a.end);

  let curStart = intervals[0].start;
  let curEnd = intervals[0].end;
  let curNames: string[] = intervals[0].isOneshot ? [] : [intervals[0].name];

  const finishCheck = (s: number, e: number, names: string[]): KeepAwakeWindowEval | null => {
    if (s <= 0 && e > 0) {
      return {
        active: true,
        activeUntilMs: nowMs + e * 1000,
        remainingSec: e,
        matchedScheduleNames: Array.from(new Set(names)),
        oneshotActive,
        oneshotLabel: oneshotActive ? cleanLabel : null,
      };
    }
    return null;
  };

  for (let i = 1; i < intervals.length; i++) {
    const item = intervals[i];
    if (item.start <= curEnd) {
      curEnd = Math.max(curEnd, item.end);
      if (!item.isOneshot) curNames.push(item.name);
    } else {
      const hit = finishCheck(curStart, curEnd, curNames);
      if (hit) return hit;
      curStart = item.start;
      curEnd = item.end;
      curNames = item.isOneshot ? [] : [item.name];
    }
  }

  return (
    finishCheck(curStart, curEnd, curNames) ?? {
      active: false,
      activeUntilMs: null,
      remainingSec: 0,
      matchedScheduleNames: [],
      oneshotActive: false,
      oneshotLabel: null,
    }
  );
}

export function computeDerivedTimeline(
  profile: StageProfileConfig,
  sleepToShutdownSupported: boolean
): DerivedStageTimeline {
  const tMon = clampStageMinutes(profile.monitorOffMin);
  const tSlp = clampStageMinutes(profile.sleepAfterMin);
  const tShd = clampStageMinutes(profile.shutdownAfterMin);

  const monitorOffAtMin = profile.monitorOffEnabled ? tMon : null;
  const sleepAtMin = profile.sleepEnabled ? (monitorOffAtMin ?? 0) + tSlp : null;
  const blockedChain = profile.sleepEnabled && profile.shutdownEnabled && !sleepToShutdownSupported;
  const shutdownAtMin =
    profile.shutdownEnabled && !blockedChain
      ? (sleepAtMin ?? monitorOffAtMin ?? 0) + tShd
      : null;

  const parts: string[] = [];
  if (monitorOffAtMin !== null) {
    parts.push(`Tắt màn hình sau ${monitorOffAtMin} phút`);
  }
  if (sleepAtMin !== null) {
    parts.push(
      monitorOffAtMin !== null
        ? `Ngủ sau +${tSlp} phút (tổng ${sleepAtMin} phút)`
        : `Ngủ sau ${sleepAtMin} phút`
    );
  }
  if (shutdownAtMin !== null) {
    parts.push(
      sleepAtMin !== null || monitorOffAtMin !== null
        ? `Tắt máy sau +${tShd} phút (tổng ${shutdownAtMin} phút)`
        : `Tắt máy sau ${shutdownAtMin} phút`
    );
  } else if (blockedChain) {
    parts.push(
      'Không thể bật Ngủ → Tắt máy trên máy này (hãy tắt Ngủ để dùng Bỏ qua Ngủ → Tắt máy)'
    );
  }

  return {
    monitorOffAtMin,
    sleepAtMin,
    shutdownAtMin,
    relativeSummaryVi:
      parts.length > 0 ? parts.join(' → ') : 'Không tự động tắt màn hình, ngủ hoặc tắt máy.',
  };
}

export function isAiWorkloadKey(appKey: string): boolean {
  return AI_WORKLOAD_KEYS.has((appKey || '').trim().toLowerCase());
}

export function isUnsavedWorkAppKey(appKey: string, extraKeys: string[] = []): boolean {
  const low = (appKey || '').trim().toLowerCase();
  if (!low) return false;
  if (BUILTIN_UNSAVED_WORK_KEYS.has(low)) return true;
  return extraKeys.some((k) => k.trim().toLowerCase() === low);
}

function isAppGame(appKey: string, apps: AppLiveMetric[]): boolean {
  const low = (appKey || '').trim().toLowerCase();
  const metric = apps.find((a) => a.appKey.toLowerCase() === low);
  if (metric?.category === 'game') return true;
  return KNOWN_GAME_KEYS.has(low);
}

function isActiveRenderMetric(app: AppLiveMetric): boolean {
  const low = app.appKey.toLowerCase();
  const isRender = app.category === 'creative' || RENDER_CREATIVE_KEYS.has(low);
  return isRender && (app.cpuPct >= 8 || app.gpuPct >= 8 || app.watts >= 12);
}

function isActiveAiMetric(app: AppLiveMetric): boolean {
  const low = app.appKey.toLowerCase();
  if (isAiWorkloadKey(low)) return true;
  if (low === 'python' || low === 'pythonw') {
    return app.gpuPct >= 8 || app.cpuPct >= 12 || app.watts >= 15 || app.ramMb >= 1500;
  }
  return false;
}

const AMBIGUOUS_JOB_KEYS = new Set([
  'python', 'pythonw', 'blender', 'davinci-resolve', 'resolve', 'premiere',
  'adobe premiere pro', 'after-effects', 'afterfx', 'cinema4d', 'maya', '3dsmax',
  'obs', 'obs64', 'obs32',
]);

export function evaluateSafetyDominance(input: SafetyDominanceInput): SafetyDominanceResult {
  const displayBlockers: IdleBlockerItem[] = [];
  const systemBlockers: IdleBlockerItem[] = [];
  const freezeBlockedSet = new Set<string>();

  if (!input.manualMonitorOffLatched) {
    if (input.keepAwakeWindow.oneshotActive) {
      const lbl = input.keepAwakeWindow.oneshotLabel || 'Giữ sáng nhanh';
      const untilTxt = input.keepAwakeWindow.activeUntilMs
        ? formatHhMmLocal(input.keepAwakeWindow.activeUntilMs)
        : '--:--';
      displayBlockers.push({
        kind: 'oneshot',
        labelVi: lbl,
        detailVi: `Giữ sáng nhanh đến ${untilTxt}`,
      });
    }

    if (input.keepAwakeWindow.matchedScheduleNames.length > 0) {
      const names = input.keepAwakeWindow.matchedScheduleNames.join(', ');
      const untilTxt = input.keepAwakeWindow.activeUntilMs
        ? formatHhMmLocal(input.keepAwakeWindow.activeUntilMs)
        : '--:--';
      displayBlockers.push({
        kind: 'schedule',
        labelVi: names,
        detailVi: `Trong lịch giữ sáng đến ${untilTxt}`,
      });
    }

    for (const sample of input.mediaActivity) {
      const lowKey = sample.appKey.trim().toLowerCase();
      const isGame = isAppGame(lowKey, input.apps);
      const rule = input.keepAwakeApps.find(
        (r) => r.appKey.trim().toLowerCase() === lowKey
      );
      if (rule) {
        if (!rule.enabled) continue;
        const displayName = rule.name.trim() || sample.name.trim() || sample.appKey.trim();
        if (rule.allowPresentation && !isGame && sample.windowVisible && sample.isPresentationWindow) {
          const shellCorroborated = input.presentationModeActive && input.foregroundAppKey.toLowerCase() === lowKey;
          displayBlockers.push({
            kind: 'presentation',
            appKey: lowKey,
            labelVi: displayName,
            detailVi: `${displayName} đang trình chiếu${shellCorroborated ? ' · Windows đã xác nhận chế độ trình chiếu' : ''}`,
          });
        } else if (
          rule.allowAudio &&
          sample.audioActive &&
          !sample.audioMuted &&
          sample.audioPeak > AUDIO_PEAK_THRESHOLD
        ) {
          displayBlockers.push({
            kind: 'media_audio',
            appKey: lowKey,
            labelVi: displayName,
            detailVi: `${displayName} đang phát âm thanh`,
          });
        } else if (
          rule.allowVideo &&
          sample.windowVisible &&
          ((sample.gsmtcPlaying && sample.gsmtcIsVideo) ||
            (Boolean(sample.videoDecodeAttributed) &&
              sample.videoDecodePct >= VIDEO_DECODE_THRESHOLD_PCT))
        ) {
          displayBlockers.push({
            kind: 'media_video',
            appKey: lowKey,
            labelVi: displayName,
            detailVi: `${displayName} đang phát video`,
          });
        }
      } else if (!isGame && sample.windowVisible && sample.isPresentationWindow) {
        const displayName = sample.name.trim() || sample.appKey.trim();
        displayBlockers.push({
          kind: 'presentation',
          appKey: lowKey,
          labelVi: displayName,
          detailVi: `${displayName} đang trình chiếu`,
        });
      }
    }

  }

  let workloadBlock = false;
  let sawLiveWorkload = false;

  for (const app of input.apps) {
    const lowKey = app.appKey.toLowerCase();
    if (isActiveAiMetric(app)) {
      sawLiveWorkload = true;
      workloadBlock = true;
      freezeBlockedSet.add(lowKey);
      systemBlockers.push({
        kind: 'ai_workload',
        appKey: lowKey,
        labelVi: app.name,
        detailVi: `${app.name} đang chạy tác vụ AI`,
      });
    } else if (isActiveRenderMetric(app)) {
      sawLiveWorkload = true;
      workloadBlock = true;
      freezeBlockedSet.add(lowKey);
      systemBlockers.push({
        kind: 'render_workload',
        appKey: lowKey,
        labelVi: app.name,
        detailVi: `${app.name} đang render / xử lý đồ họa`,
      });
    } else {
      const headless = HEADLESS_RENDER_OR_AI_KEYS.has(lowKey);
      const ambiguousJob = AMBIGUOUS_JOB_KEYS.has(lowKey);
      if (headless || ambiguousJob || app.category === 'creative' || RENDER_CREATIVE_KEYS.has(lowKey)) {
        freezeBlockedSet.add(lowKey);
      }
      if (headless || (input.blockOnAmbiguousWorkload && ambiguousJob)) {
        workloadBlock = true;
        systemBlockers.push({
          kind: 'ambiguous_workload',
          appKey: lowKey,
          labelVi: app.name,
          detailVi: `Chưa xác nhận ${app.name} đã hoàn tất tác vụ Render / AI`,
        });
      }
    }
  }

  if (!sawLiveWorkload && input.gpuVideoEncodePct >= 10) {
    workloadBlock = true;
    systemBlockers.push({
      kind: 'render_workload',
      labelVi: 'Mã hóa video',
      detailVi: `GPU Video Encode đang ở ${Math.round(input.gpuVideoEncodePct)}%`,
    });
  }

  if (input.blockOnAmbiguousWorkload && input.ambiguousWorkloadActive) {
    workloadBlock = true;
    for (const k of input.ambiguousWorkloadKeys ?? []) {
      freezeBlockedSet.add(k.toLowerCase());
    }
    const lbl = input.ambiguousWorkloadLabel?.trim() || 'Render / AI';
    systemBlockers.push({
      kind: 'ambiguous_workload',
      appKey: input.ambiguousWorkloadKeys?.[0]?.toLowerCase() ?? null,
      labelVi: lbl,
      detailVi: `Đang giữ an toàn 120 giây sau tác vụ ${lbl}`,
    });
  }

  let unsavedBlock = false;
  if (input.protectUnsavedWork) {
    for (const app of input.apps) {
      const lowKey = app.appKey.toLowerCase();
      if (isUnsavedWorkAppKey(lowKey, input.unsavedWorkAppKeys)) {
        unsavedBlock = true;
        systemBlockers.push({
          kind: 'unsaved_work',
          appKey: lowKey,
          labelVi: app.name,
          detailVi: `${app.name} có thể chứa dữ liệu chưa lưu`,
        });
      }
    }
  }

  const capBlock =
    input.profile.sleepEnabled &&
    input.profile.shutdownEnabled &&
    !input.sleepToShutdownCapability.supported;
  if (capBlock) {
    systemBlockers.push({
      kind: 'capability',
      labelVi: 'Giới hạn Ngủ → Tắt máy',
      detailVi: input.sleepToShutdownCapability.reasonVi,
    });
  }

  return {
    allowMonitorOff: Boolean(input.manualMonitorOffLatched) || displayBlockers.length === 0,
    allowSleep: !workloadBlock,
    allowShutdown: !workloadBlock && !unsavedBlock && !capBlock,
    freezeBlockedAppKeys: Array.from(freezeBlockedSet).sort(),
    displayBlockers,
    systemBlockers,
  };
}

function normalizeStageProfile(
  raw: Partial<StageProfileConfig> | undefined,
  fallback: StageProfileConfig
): StageProfileConfig {
  return {
    monitorOffEnabled: raw?.monitorOffEnabled ?? fallback.monitorOffEnabled,
    monitorOffMin: clampStageMinutes(raw?.monitorOffMin ?? fallback.monitorOffMin),
    sleepEnabled: raw?.sleepEnabled ?? fallback.sleepEnabled,
    sleepAfterMin: clampStageMinutes(raw?.sleepAfterMin ?? fallback.sleepAfterMin),
    shutdownEnabled: raw?.shutdownEnabled ?? fallback.shutdownEnabled,
    shutdownAfterMin: clampStageMinutes(raw?.shutdownAfterMin ?? fallback.shutdownAfterMin),
  };
}

type PersistedIdlePolicy = Omit<Partial<IdleAutomationPolicy>, 'keepAwakeApps'> & {
  keepAwakeApps?: Partial<KeepAwakeAppRule>[] | null;
};

// Match the native settings-load contract: malformed media rules are not
// evidence of consent. Missing or explicit null/empty stays unconfigured.
function isPersistedMediaRule(rule: unknown): rule is KeepAwakeAppRule {
  if (!rule || typeof rule !== 'object' || Array.isArray(rule)) return false;
  const candidate = rule as Record<string, unknown>;
  return typeof candidate.appKey === 'string' && candidate.appKey.trim().length > 0 &&
    ['name', 'exeHint'].every(key => !(key in candidate) || typeof candidate[key] === 'string') &&
    ['enabled', 'allowAudio', 'allowVideo', 'allowPresentation'].every(key =>
      !(key in candidate) || typeof candidate[key] === 'boolean');
}

export function normalizeKeepAwakeApps(value: unknown): KeepAwakeAppRule[] {
  if (!Array.isArray(value) || !value.every(isPersistedMediaRule)) return [];
  return value.map(r => ({
    appKey: r.appKey,
    name: r.name ?? r.appKey,
    exeHint: r.exeHint ?? '',
    enabled: r.enabled === true,
    allowAudio: r.allowAudio === true,
    allowVideo: r.allowVideo === true,
    allowPresentation: r.allowPresentation === true,
  }));
}

export function normalizeIdlePolicy(
  raw?: PersistedIdlePolicy | null,
  legacy?: Partial<PowerAutomationSettings>
): IdleAutomationPolicy {
  const legacyDefaultMon =
    legacy?.activeMode === 'eco' ? 5 : legacy?.activeMode === 'ultra' ? 3 : 15;
  const legacyMonEnabled =
    legacy?.activeMode === 'freedom' ? false : (legacy?.autoMonitorOffEnabled ?? true);
  const defaultProfileBase: StageProfileConfig = {
    ...DEFAULT_IDLE_PROFILE_SET.default,
    monitorOffEnabled: legacyMonEnabled,
    monitorOffMin: legacyDefaultMon,
    sleepEnabled: false,
    shutdownEnabled: false,
  };

  const keepAwakeApps = normalizeKeepAwakeApps(raw?.keepAwakeApps);

  const schedules: KeepAwakeSchedule[] = Array.isArray(raw?.schedules)
    ? raw!.schedules.map((s) => ({
        id: s.id ?? '',
        name: s.name ?? '',
        enabled: s.enabled ?? true,
        startTime: s.startTime ?? '19:00',
        endTime: s.endTime ?? '21:30',
        daysOfWeek: Array.isArray(s.daysOfWeek) ? s.daysOfWeek : [1, 2, 3, 4, 5, 6, 7],
      }))
    : [];

  const appOverrides: AppStageOverride[] = Array.isArray(raw?.appOverrides)
    ? raw!.appOverrides.map((o) => ({
        appKey: o.appKey ?? '',
        name: o.name ?? o.appKey ?? '',
        enabled: o.enabled ?? true,
        profile: normalizeStageProfile(o.profile, DEFAULT_STAGE_PROFILE_CONFIG),
      }))
    : [];

  return {
    enabled: raw?.enabled ?? true,
    useCustomPolicy: raw?.useCustomPolicy ?? false,
    dryRun: raw?.dryRun ?? false,
    keepSystemAwakeForCompute: raw?.keepSystemAwakeForCompute ?? false,
    keepSystemAwakeForOrca: raw?.keepSystemAwakeForOrca ?? false,
    protectUnsavedWork: raw?.protectUnsavedWork ?? true,
    blockOnAmbiguousWorkload: raw?.blockOnAmbiguousWorkload ?? true,
    oneShotUntilMs: raw?.oneShotUntilMs ?? null,
    oneShotLabel: raw?.oneShotLabel ?? null,
    keepAwakeApps,
    schedules,
    profiles: {
      default: normalizeStageProfile(raw?.profiles?.default, defaultProfileBase),
      game: normalizeStageProfile(raw?.profiles?.game, DEFAULT_IDLE_PROFILE_SET.game),
      render: normalizeStageProfile(raw?.profiles?.render, DEFAULT_IDLE_PROFILE_SET.render),
      ai: normalizeStageProfile(raw?.profiles?.ai, DEFAULT_IDLE_PROFILE_SET.ai),
    },
    appOverrides,
    unsavedWorkAppKeys: Array.isArray(raw?.unsavedWorkAppKeys) ? raw!.unsavedWorkAppKeys : [],
  };
}

export function describeIdlePolicyHeadlineVi(status: IdleAutomationLiveStatus): string {
  if (status.statusHeadlineVi?.trim()) {
    return status.statusHeadlineVi;
  }
  if (status.pendingCountdown) {
    const label = status.pendingCountdown.action === 'shutdown' ? 'Tắt máy' : 'Ngủ';
    return `Chuẩn bị ${label} sau ${formatCountdownMmSs(status.pendingCountdown.remainingSec)}`;
  }
  if (status.displayBlockers.length > 0) {
    return `Đang giữ sáng · ${status.displayBlockers[0].detailVi}`;
  }
  if (status.nextAction === 'monitor_off' && status.secondsUntilNextAction !== null) {
    return `Màn hình sẽ tắt sau ${formatCountdownMmSs(status.secondsUntilNextAction)}`;
  }
  return 'Đang dùng máy';
}
