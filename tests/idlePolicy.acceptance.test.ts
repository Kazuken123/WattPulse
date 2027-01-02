import { describe, expect, it } from 'vitest';
import {
  AUDIO_PEAK_THRESHOLD,
  DEFAULT_IDLE_AUTOMATION_POLICY,
  DEFAULT_IDLE_PROFILE_SET,
  DEFAULT_SLEEP_TO_SHUTDOWN_CAPABILITY,
  DEFAULT_SNOOZE_MIN,
  DEFAULT_STAGE_PROFILE_CONFIG,
  MAX_STAGE_MINUTES,
  MIN_STAGE_MINUTES,
  NONFORCED_SHUTDOWN_COMMAND_PREVIEW,
  SHUTDOWN_COUNTDOWN_SEC,
  SLEEP_COUNTDOWN_SEC,
  VIDEO_DECODE_THRESHOLD_PCT,
  clampStageMinutes,
  computeDerivedTimeline,
  describeIdlePolicyHeadlineVi,
  evaluateKeepAwakeUnion,
  evaluateSafetyDominance,
  formatCountdownMmSs,
  isAiWorkloadKey,
  isCrossMidnightSchedule,
  isScheduleActiveAt,
  isUnsavedWorkAppKey,
  normalizeIdlePolicy,
  parseHhmmMinutes,
  type KeepAwakeWindowEval,
} from '../src/lib/idlePolicy';
import { DEFAULT_POWER_AUTOMATION, POWER_MODES } from '../src/lib/powerModes';
import type {
  AppLiveMetric,
  AppMediaActivitySample,
  IdleAutomationLiveStatus,
  KeepAwakeAppRule,
  KeepAwakeSchedule,
  PowerAutomationSettings,
  SleepToShutdownCapability,
  StageProfileConfig,
} from '../src/types/telemetry';

const INACTIVE_KEEP_AWAKE_WINDOW: KeepAwakeWindowEval = {
  active: false,
  activeUntilMs: null,
  remainingSec: 0,
  matchedScheduleNames: [],
  oneshotActive: false,
  oneshotLabel: null,
};

const SUPPORTED_S3_CAPABILITY: SleepToShutdownCapability = {
  supported: true,
  code: 'supported_s3_rtc',
  reasonVi: 'Thiết bị hỗ trợ đánh thức RTC từ S3 cho chuỗi Ngủ → Tắt máy.',
};

const UNSUPPORTED_WAKE_SCHEDULER_CAPABILITY: SleepToShutdownCapability = {
  supported: false,
  code: 'unsupported_no_wake_scheduler',
  reasonVi:
    'Chưa có bộ lập lịch đánh thức phần cứng (wake timer) đang hoạt động cho chuỗi Ngủ → Tắt máy.',
};

function makeRule(
  appKey: string,
  name: string,
  overrides: Partial<KeepAwakeAppRule> = {}
): KeepAwakeAppRule {
  return {
    appKey,
    name,
    exeHint: `${appKey}.exe`,
    enabled: true,
    allowAudio: true,
    allowVideo: true,
    allowPresentation: true,
    ...overrides,
  };
}

function makeMediaSample(
  appKey: string,
  name: string,
  overrides: Partial<AppMediaActivitySample> = {}
): AppMediaActivitySample {
  return {
    appKey,
    name,
    audioActive: false,
    audioPeak: 0,
    audioMuted: false,
    gsmtcPlaying: false,
    gsmtcIsVideo: false,
    windowVisible: true,
    isPresentationWindow: false,
    videoDecodePct: 0,
    videoDecodeAttributed: true,
    ...overrides,
  };
}

function makeAppMetric(
  appKey: string,
  name: string,
  overrides: Partial<AppLiveMetric> = {}
): AppLiveMetric {
  return {
    appKey,
    name,
    exeName: `${appKey}.exe`,
    exePath: `C:\\Apps\\${appKey}.exe`,
    watts: 5,
    cpuWatts: 3,
    gpuWatts: 2,
    cpuPct: 4,
    gpuPct: 2,
    ramMb: 600,
    isForeground: false,
    windowTitle: name,
    ...overrides,
  };
}

function makeLiveStatus(
  overrides: Partial<IdleAutomationLiveStatus> = {}
): IdleAutomationLiveStatus {
  return {
    activeProfileId: 'default',
    activeProfileLabel: 'Mặc định',
    stage: 'active',
    effectiveDisplayIdleSec: 0,
    nextAction: null,
    secondsUntilNextAction: null,
    derivedTimeline: computeDerivedTimeline(DEFAULT_STAGE_PROFILE_CONFIG, false),
    displayBlockers: [],
    systemBlockers: [],
    pendingCountdown: null,
    sleepToShutdownCapability: DEFAULT_SLEEP_TO_SHUTDOWN_CAPABILITY,
    statusHeadlineVi: '',
    observedMediaApps: [],
    dryRunActive: false,
    systemKeepAwakeActive: false,
    lastDryRunEventVi: null,
    ...overrides,
  };
}

/**
 * WattPulse Plan v2 — Smart Display Keep-Awake & Staged Power Idle Acceptance Suite (AC-01..AC-15).
 *
 * Scope boundary note:
 * - Pure symmetric TypeScript contract (`src/lib/idlePolicy.ts`, `src/lib/powerModes.ts`) is verified
 *   directly here for schedule union, per-PID media attribution, safety dominance lattice, capability
 *   blocking, derived stage-relative timelines, countdown headlines, defaults, and legacy migration.
 * - Stateful OS-level FSM ticks, Win32 power request handles, display-off confirmation polling, and
 *   non-forced shutdown command execution are exercised in Track 2A's Rust `idle_policy.rs` /
 *   `automation.rs` unit suites.
 */
describe('WattPulse Plan v2 — Idle Policy Acceptance Criteria (AC-01..AC-15)', () => {
  it('AC-01: Keep-awake schedules & one-shot timer union cleanly across daytime, cross-midnight, and boundaries', () => {
    expect(parseHhmmMinutes('19:00')).toBe(1140);
    expect(parseHhmmMinutes('24:00')).toBeNull();
    expect(parseHhmmMinutes('9:30')).toBeNull();
    expect(isCrossMidnightSchedule('22:30', '01:30')).toBe(true);
    expect(isCrossMidnightSchedule('19:00', '21:30')).toBe(false);

    const nightStudy: KeepAwakeSchedule = {
      id: 'night-1',
      name: 'Học khuya',
      enabled: true,
      startTime: '22:30',
      endTime: '01:30',
      daysOfWeek: [1], // Monday night -> Tuesday 01:30
    };

    // Monday 23:00 -> active, 9000s remaining
    expect(isScheduleActiveAt(nightStudy, 1, 23 * 3600)).toBe(9000);
    // Tuesday 01:00 -> active via Monday's cross-midnight tail, 1800s remaining
    expect(isScheduleActiveAt(nightStudy, 2, 1 * 3600)).toBe(1800);
    // Tuesday 01:30 exact boundary -> inactive
    expect(isScheduleActiveAt(nightStudy, 2, 1 * 3600 + 1800)).toBeNull();
    // Wednesday 01:00 -> inactive because Tuesday (2) was not in daysOfWeek
    expect(isScheduleActiveAt(nightStudy, 3, 1 * 3600)).toBeNull();

    // Overlapping schedules (19:00-21:00 + 20:30-21:30) + 1h one-shot at 19:30 -> union lasts until 21:30 (7200s)
    const nowMs = 1_700_000_000_000;
    const union = evaluateKeepAwakeUnion(
      [
        {
          id: 's1',
          name: 'Ca 1',
          enabled: true,
          startTime: '19:00',
          endTime: '21:00',
          daysOfWeek: [1],
        },
        {
          id: 's2',
          name: 'Ca 2',
          enabled: true,
          startTime: '20:30',
          endTime: '21:30',
          daysOfWeek: [1],
        },
      ],
      nowMs + 3_600_000,
      'Chép bài',
      nowMs,
      1,
      19 * 3600 + 1800
    );

    expect(union.active).toBe(true);
    expect(union.oneshotActive).toBe(true);
    expect(union.oneshotLabel).toBe('Chép bài');
    expect(union.remainingSec).toBe(7200);
    expect(union.activeUntilMs).toBe(nowMs + 7_200_000);
    expect(union.matchedScheduleNames).toEqual(['Ca 1', 'Ca 2']);
  });

  it('legacy mitigation lists never imply media consent; null and malformed rules fail closed', () => {
    const legacyLists = [
      DEFAULT_POWER_AUTOMATION.protectedAppKeys,
      ['opera', 'chrome'],
      ['operagx', 'spotify', 'vlc'],
    ];
    for (const protectedAppKeys of legacyLists) {
      const legacy = { protectedAppKeys, activeMode: 'eco' as const, autoMonitorOffEnabled: false };
      for (const raw of [undefined, null, { keepAwakeApps: null }, { keepAwakeApps: [] }]) {
        const policy = normalizeIdlePolicy(raw, legacy);
        expect(policy.keepAwakeApps).toEqual([]);
        expect(policy.profiles.default.monitorOffEnabled).toBe(false);
      }
      for (const raw of [false, [], { keepAwakeApps: {} }, { keepAwakeApps: [null] },
        { keepAwakeApps: [{ appKey: 'opera', enabled: 'false' }] }]) {
        const policy = normalizeIdlePolicy(raw as Parameters<typeof normalizeIdlePolicy>[0], legacy);
        expect(policy.keepAwakeApps).toEqual([]);
        expect(policy.profiles.default.monitorOffEnabled).toBe(false);
      }
      const disabled = makeRule('opera', 'Opera GX', { enabled: false });
      expect(normalizeIdlePolicy({ enabled: false, keepAwakeApps: [disabled] }, legacy).keepAwakeApps).toEqual([disabled]);
      const nullDisabled = normalizeIdlePolicy({ enabled: false, useCustomPolicy: true,
        profiles: { ...DEFAULT_IDLE_PROFILE_SET, default: { ...DEFAULT_IDLE_PROFILE_SET.default, monitorOffMin: 7 } },
        keepAwakeApps: null }, legacy);
      expect(nullDisabled.enabled).toBe(false);
      expect(nullDisabled.profiles.default.monitorOffMin).toBe(7);
      expect(nullDisabled.keepAwakeApps).toEqual([]);
    }

    const legacy = { protectedAppKeys: ['opera'] };
    const partialRule = (rule: Partial<KeepAwakeAppRule>) =>
      normalizeIdlePolicy({ keepAwakeApps: [{ appKey: 'opera', ...rule }] }, legacy).keepAwakeApps[0];
    const flags = (rule: KeepAwakeAppRule) =>
      [rule.enabled, rule.allowAudio, rule.allowVideo, rule.allowPresentation];
    expect(flags(partialRule({}))).toEqual([false, false, false, false]);
    expect(flags(partialRule({ allowAudio: false }))).toEqual([false, false, false, false]);
    expect(flags(partialRule({ enabled: true }))).toEqual([true, false, false, false]);
    expect(flags(partialRule({ enabled: true, allowAudio: true }))).toEqual([true, true, false, false]);
    expect(flags(partialRule({ enabled: false, allowVideo: true }))).toEqual([false, false, true, false]);
    expect(flags(partialRule({ allowVideo: true }))).toEqual([false, false, true, false]);
    const audio = makeMediaSample('opera', 'Opera GX', { audioActive: true, audioPeak: 0.04 });
    const mutedVideo = makeMediaSample('opera', 'Opera GX', { audioMuted: true, gsmtcPlaying: true, gsmtcIsVideo: true });
    const gpuVideo = makeMediaSample('opera', 'Opera GX', { audioMuted: true, videoDecodePct: 9, videoDecodeAttributed: true });
    const explicitRules = normalizeIdlePolicy({ keepAwakeApps: [makeRule('opera', 'Opera GX')] }, legacy).keepAwakeApps;
    const blockers = (mediaActivity: AppMediaActivitySample[], rules = explicitRules) =>
      evaluateSafetyDominance({
        profile: DEFAULT_STAGE_PROFILE_CONFIG,
        keepAwakeWindow: INACTIVE_KEEP_AWAKE_WINDOW,
        keepAwakeApps: rules,
        mediaActivity,
        presentationModeActive: false,
        foregroundAppKey: 'opera',
        apps: [],
        gpuVideoEncodePct: 0,
        protectUnsavedWork: true,
        blockOnAmbiguousWorkload: true,
        sleepToShutdownCapability: SUPPORTED_S3_CAPABILITY,
      }).displayBlockers.map(blocker => blocker.kind);
    expect(blockers([audio], normalizeIdlePolicy(undefined, legacy).keepAwakeApps)).toEqual([]);
    expect(blockers([audio], [partialRule({})])).toEqual([]);
    expect(blockers([mutedVideo], [partialRule({ allowAudio: false })])).toEqual([]);
    expect(blockers([mutedVideo], [partialRule({ enabled: true })])).toEqual([]);
    expect(blockers([audio], [partialRule({ enabled: true, allowAudio: true })])).toEqual(['media_audio']);
    expect(blockers([mutedVideo], [partialRule({ enabled: true, allowAudio: true })])).toEqual([]);
    expect(blockers([mutedVideo], [partialRule({ enabled: false, allowVideo: true })])).toEqual([]);
    expect(blockers([audio])).toEqual(['media_audio']);
    expect(blockers([mutedVideo])).toEqual(['media_video']);
    expect(blockers([gpuVideo])).toEqual(['media_video']);
    expect(blockers([makeMediaSample('opera', 'Opera GX')])).toEqual([]);
    expect(blockers([makeMediaSample('opera', 'Opera GX', { gsmtcPlaying: true, gsmtcIsVideo: false, audioMuted: true })])).toEqual([]);
    expect(blockers([makeMediaSample('opera', 'Opera GX', { videoDecodePct: 20, videoDecodeAttributed: false })])).toEqual([]);
    expect(blockers([makeMediaSample('opera', 'Opera GX'), makeMediaSample('unselected-player', 'Other', { videoDecodePct: 20, videoDecodeAttributed: true })])).toEqual([]);
  });

  it('AC-02: Per-app audio keep-awake holds display for unmuted active audio even when minimized, and releases when muted/silent', () => {
    const spotifyRule = makeRule('spotify', 'Spotify', {
      allowAudio: true,
      allowVideo: false,
      allowPresentation: false,
    });

    // Minimized Spotify playing unmuted audio above AUDIO_PEAK_THRESHOLD -> keeps display awake
    const playingMinimized = evaluateSafetyDominance({
      profile: DEFAULT_STAGE_PROFILE_CONFIG,
      keepAwakeWindow: INACTIVE_KEEP_AWAKE_WINDOW,
      keepAwakeApps: [spotifyRule],
      mediaActivity: [
        makeMediaSample('spotify', 'Spotify', {
          audioActive: true,
          audioPeak: 0.25,
          audioMuted: false,
          windowVisible: false,
        }),
      ],
      presentationModeActive: false,
      foregroundAppKey: 'explorer',
      apps: [],
      gpuVideoEncodePct: 0,
      protectUnsavedWork: true,
      blockOnAmbiguousWorkload: true,
      sleepToShutdownCapability: SUPPORTED_S3_CAPABILITY,
    });
    expect(playingMinimized.allowMonitorOff).toBe(false);
    expect(playingMinimized.displayBlockers.map((b) => b.kind)).toEqual(['media_audio']);

    // Muted or sub-threshold peak -> allows monitor off
    const muted = evaluateSafetyDominance({
      profile: DEFAULT_STAGE_PROFILE_CONFIG,
      keepAwakeWindow: INACTIVE_KEEP_AWAKE_WINDOW,
      keepAwakeApps: [spotifyRule],
      mediaActivity: [
        makeMediaSample('spotify', 'Spotify', {
          audioActive: true,
          audioPeak: 0.25,
          audioMuted: true,
          windowVisible: false,
        }),
        makeMediaSample('spotify', 'Spotify', {
          audioActive: true,
          audioPeak: AUDIO_PEAK_THRESHOLD * 0.5,
          audioMuted: false,
          windowVisible: false,
        }),
      ],
      presentationModeActive: false,
      foregroundAppKey: 'explorer',
      apps: [],
      gpuVideoEncodePct: 0,
      protectUnsavedWork: true,
      blockOnAmbiguousWorkload: true,
      sleepToShutdownCapability: SUPPORTED_S3_CAPABILITY,
    });
    expect(muted.allowMonitorOff).toBe(true);
    expect(muted.displayBlockers).toHaveLength(0);
  });

  it('AC-03: Visible muted video keeps display awake ONLY via GSMTC playback or genuine per-PID attributed video decode', () => {
    const operaRule = makeRule('operagx', 'Opera GX');

    // 1. Visible muted GSMTC video playback -> allowMonitorOff: false
    const gsmtcVisible = evaluateSafetyDominance({
      profile: DEFAULT_STAGE_PROFILE_CONFIG,
      keepAwakeWindow: INACTIVE_KEEP_AWAKE_WINDOW,
      keepAwakeApps: [operaRule],
      mediaActivity: [
        makeMediaSample('operagx', 'Opera GX', {
          audioMuted: true,
          gsmtcPlaying: true,
          gsmtcIsVideo: true,
          windowVisible: true,
          videoDecodePct: 0,
          videoDecodeAttributed: false,
        }),
      ],
      presentationModeActive: false,
      foregroundAppKey: 'operagx',
      apps: [],
      gpuVideoEncodePct: 0,
      protectUnsavedWork: true,
      blockOnAmbiguousWorkload: true,
      sleepToShutdownCapability: SUPPORTED_S3_CAPABILITY,
    });
    expect(gsmtcVisible.allowMonitorOff).toBe(false);
    expect(gsmtcVisible.displayBlockers[0]?.kind).toBe('media_video');

    // 2. Genuine per-PID attributed video decode on selected Opera GX (12%, attributed: true) -> allowMonitorOff: false
    const attributedDecode = evaluateSafetyDominance({
      profile: DEFAULT_STAGE_PROFILE_CONFIG,
      keepAwakeWindow: INACTIVE_KEEP_AWAKE_WINDOW,
      keepAwakeApps: [operaRule],
      mediaActivity: [
        makeMediaSample('operagx', 'Opera GX', {
          audioMuted: true,
          gsmtcPlaying: false,
          windowVisible: true,
          videoDecodePct: 12,
          videoDecodeAttributed: true,
        }),
      ],
      presentationModeActive: false,
      foregroundAppKey: 'operagx',
      apps: [],
      gpuVideoEncodePct: 0,
      protectUnsavedWork: true,
      blockOnAmbiguousWorkload: true,
      sleepToShutdownCapability: SUPPORTED_S3_CAPABILITY,
    });
    expect(VIDEO_DECODE_THRESHOLD_PCT).toBe(3.0);
    expect(attributedDecode.allowMonitorOff).toBe(false);
    expect(attributedDecode.displayBlockers.map((b) => b.kind)).toEqual(['media_video']);
  });

  it('AC-04: Counterexample isolation — unattributed GPU decode or unselected background VLC decode NEVER blocks monitor off for idle selected Opera GX', () => {
    const operaRule = makeRule('operagx', 'Opera GX');

    // Selected Opera GX is idle in foreground (even if system-wide unattributed decode reports 25% with videoDecodeAttributed: false)
    // while unselected VLC has genuine 30% attributed video decode -> allowMonitorOff MUST be true!
    const unattributedAndUnselectedVlc = evaluateSafetyDominance({
      profile: DEFAULT_STAGE_PROFILE_CONFIG,
      keepAwakeWindow: INACTIVE_KEEP_AWAKE_WINDOW,
      keepAwakeApps: [operaRule],
      mediaActivity: [
        makeMediaSample('operagx', 'Opera GX', {
          windowVisible: true,
          gsmtcPlaying: false,
          videoDecodePct: 25,
          videoDecodeAttributed: false,
        }),
        makeMediaSample('vlc', 'VLC media player', {
          audioMuted: true,
          gsmtcPlaying: true,
          gsmtcIsVideo: true,
          windowVisible: true,
          videoDecodePct: 30,
          videoDecodeAttributed: true,
        }),
      ],
      presentationModeActive: false,
      foregroundAppKey: 'operagx',
      apps: [],
      gpuVideoEncodePct: 0,
      protectUnsavedWork: true,
      blockOnAmbiguousWorkload: true,
      sleepToShutdownCapability: SUPPORTED_S3_CAPABILITY,
    });
    expect(unattributedAndUnselectedVlc.allowMonitorOff).toBe(true);
    expect(unattributedAndUnselectedVlc.displayBlockers).toHaveLength(0);

    // Minimized muted video on selected Opera GX (even with attributed decode + GSMTC) -> allowMonitorOff: true
    const minimizedMutedVideo = evaluateSafetyDominance({
      profile: DEFAULT_STAGE_PROFILE_CONFIG,
      keepAwakeWindow: INACTIVE_KEEP_AWAKE_WINDOW,
      keepAwakeApps: [operaRule],
      mediaActivity: [
        makeMediaSample('operagx', 'Opera GX', {
          audioMuted: true,
          gsmtcPlaying: true,
          gsmtcIsVideo: true,
          windowVisible: false,
          videoDecodePct: 14,
          videoDecodeAttributed: true,
        }),
      ],
      presentationModeActive: false,
      foregroundAppKey: 'explorer',
      apps: [],
      gpuVideoEncodePct: 0,
      protectUnsavedWork: true,
      blockOnAmbiguousWorkload: true,
      sleepToShutdownCapability: SUPPORTED_S3_CAPABILITY,
    });
    expect(minimizedMutedVideo.allowMonitorOff).toBe(true);
    expect(minimizedMutedVideo.displayBlockers).toHaveLength(0);
  });

  it('AC-05: Presentation slideshow keeps display awake, whereas static F11 browser fullscreen or fullscreen game AFK does NOT falsely block monitor off', () => {
    const browserRules = [makeRule('chrome', 'Google Chrome'), makeRule('operagx', 'Opera GX')];

    // Counterexample: Chrome & Opera GX in static F11 fullscreen (isPresentationWindow: false, presentationModeActive: false)
    // must allow normal monitor off when no media is playing.
    const staticF11Browser = evaluateSafetyDominance({
      profile: DEFAULT_STAGE_PROFILE_CONFIG,
      keepAwakeWindow: INACTIVE_KEEP_AWAKE_WINDOW,
      keepAwakeApps: browserRules,
      mediaActivity: [
        makeMediaSample('chrome', 'Google Chrome', {
          windowVisible: true,
          isPresentationWindow: false,
          videoDecodePct: 0,
          videoDecodeAttributed: true,
        }),
        makeMediaSample('operagx', 'Opera GX', {
          windowVisible: true,
          isPresentationWindow: false,
          videoDecodePct: 0,
          videoDecodeAttributed: false,
        }),
      ],
      presentationModeActive: false,
      foregroundAppKey: 'chrome',
      apps: [makeAppMetric('chrome', 'Google Chrome', { isForeground: true, category: 'browser' })],
      gpuVideoEncodePct: 0,
      protectUnsavedWork: true,
      blockOnAmbiguousWorkload: true,
      sleepToShutdownCapability: SUPPORTED_S3_CAPABILITY,
    });
    expect(staticF11Browser.allowMonitorOff).toBe(true);
    expect(staticF11Browser.displayBlockers).toHaveLength(0);

    // Genuine PowerPoint slideshow window -> keeps display awake even without explicit app rule
    const pptSlideshow = evaluateSafetyDominance({
      profile: DEFAULT_STAGE_PROFILE_CONFIG,
      keepAwakeWindow: INACTIVE_KEEP_AWAKE_WINDOW,
      keepAwakeApps: [],
      mediaActivity: [
        makeMediaSample('powerpnt', 'PowerPoint', {
          isPresentationWindow: true,
        }),
      ],
      presentationModeActive: true,
      foregroundAppKey: 'powerpnt',
      apps: [makeAppMetric('powerpnt', 'PowerPoint', { isForeground: true })],
      gpuVideoEncodePct: 0,
      protectUnsavedWork: true,
      blockOnAmbiguousWorkload: true,
      sleepToShutdownCapability: SUPPORTED_S3_CAPABILITY,
    });
    expect(pptSlideshow.allowMonitorOff).toBe(false);
    expect(pptSlideshow.displayBlockers.map((b) => b.kind)).toEqual(['presentation']);

    // Fullscreen game AFK with OS presentationModeActive=true -> game exclusion lets monitor turn off to save power
    const gameFullscreenAfk = evaluateSafetyDominance({
      profile: DEFAULT_IDLE_PROFILE_SET.game,
      keepAwakeWindow: INACTIVE_KEEP_AWAKE_WINDOW,
      keepAwakeApps: [],
      mediaActivity: [],
      presentationModeActive: true,
      foregroundAppKey: 'valorant',
      apps: [makeAppMetric('valorant', 'VALORANT', { isForeground: true, category: 'game' })],
      gpuVideoEncodePct: 0,
      protectUnsavedWork: true,
      blockOnAmbiguousWorkload: true,
      sleepToShutdownCapability: SUPPORTED_S3_CAPABILITY,
    });
    expect(gameFullscreenAfk.allowMonitorOff).toBe(true);
  });

  it('AC-06: Reset semantics & manual monitor-off latch — manual off overrides active schedule/media display blockers cleanly', () => {
    // Note: Stateful post-blocker anchor reset (effectiveDisplayIdleSec -> 0, full T_off countdown restart)
    // is formally proved in Z3 Idle Theorem 2 and tick-tested in Rust `idle_policy::tests::reset_semantics_restart_full_countdown_after_blocker_clears`.
    // Here we verify the symmetric TS contract for manualMonitorOffLatched overriding all display blockers
    // and headline formatting of full reset countdowns.
    const spotifyRule = makeRule('spotify', 'Spotify');
    const activeWindow: KeepAwakeWindowEval = {
      active: true,
      activeUntilMs: 1_700_003_600_000,
      remainingSec: 3600,
      matchedScheduleNames: ['Học tối'],
      oneshotActive: true,
      oneshotLabel: 'Giữ sáng 1 giờ',
    };

    const latched = evaluateSafetyDominance({
      profile: DEFAULT_STAGE_PROFILE_CONFIG,
      keepAwakeWindow: activeWindow,
      keepAwakeApps: [spotifyRule],
      mediaActivity: [
        makeMediaSample('spotify', 'Spotify', {
          audioActive: true,
          audioPeak: 0.3,
          audioMuted: false,
          windowVisible: false,
        }),
      ],
      presentationModeActive: true,
      foregroundAppKey: 'powerpnt',
      apps: [],
      gpuVideoEncodePct: 0,
      protectUnsavedWork: true,
      blockOnAmbiguousWorkload: true,
      manualMonitorOffLatched: true,
      sleepToShutdownCapability: SUPPORTED_S3_CAPABILITY,
    });

    expect(latched.allowMonitorOff).toBe(true);
    expect(latched.displayBlockers).toHaveLength(0);

    const resetStatus = makeLiveStatus({
      stage: 'counting_to_monitor_off',
      effectiveDisplayIdleSec: 0,
      nextAction: 'monitor_off',
      secondsUntilNextAction: 7 * 60,
    });
    expect(describeIdlePolicyHeadlineVi(resetStatus)).toBe('Màn hình sẽ tắt sau 07:00');
  });

  it('AC-07: Stage-relative timeline derivation — MonitorOff -> Sleep -> Shutdown and MonitorOffDisabled chains', () => {
    expect(clampStageMinutes(0)).toBe(MIN_STAGE_MINUTES);
    expect(clampStageMinutes(2500)).toBe(MAX_STAGE_MINUTES);
    expect(clampStageMinutes(Number.NaN)).toBe(MIN_STAGE_MINUTES);

    const fullChain = computeDerivedTimeline(
      {
        monitorOffEnabled: true,
        monitorOffMin: 10,
        sleepEnabled: true,
        sleepAfterMin: 20,
        shutdownEnabled: true,
        shutdownAfterMin: 30,
      },
      true
    );
    expect(fullChain).toEqual({
      monitorOffAtMin: 10,
      sleepAtMin: 30,
      shutdownAtMin: 60,
      relativeSummaryVi:
        'Tắt màn hình sau 10 phút → Ngủ sau +20 phút (tổng 30 phút) → Tắt máy sau +30 phút (tổng 60 phút)',
    });

    const monitorDisabledSleepOnly = computeDerivedTimeline(
      {
        monitorOffEnabled: false,
        monitorOffMin: 15,
        sleepEnabled: true,
        sleepAfterMin: 20,
        shutdownEnabled: false,
        shutdownAfterMin: 30,
      },
      false
    );
    expect(monitorDisabledSleepOnly).toEqual({
      monitorOffAtMin: null,
      sleepAtMin: 20,
      shutdownAtMin: null,
      relativeSummaryVi: 'Ngủ sau 20 phút',
    });

    const allOff = computeDerivedTimeline(
      {
        monitorOffEnabled: false,
        monitorOffMin: 15,
        sleepEnabled: false,
        sleepAfterMin: 20,
        shutdownEnabled: false,
        shutdownAfterMin: 30,
      },
      false
    );
    expect(allOff.relativeSummaryVi).toBe('Không tự động tắt màn hình, ngủ hoặc tắt máy.');
  });

  it('AC-08: Skip-Sleep -> Shutdown (7m monitor off -> +30m shutdown = 37m) works identically on both S3 and S0ix systems', () => {
    const skipSleepProfile: StageProfileConfig = {
      monitorOffEnabled: true,
      monitorOffMin: 7,
      sleepEnabled: false,
      sleepAfterMin: 20,
      shutdownEnabled: true,
      shutdownAfterMin: 30,
    };

    const onS3 = computeDerivedTimeline(skipSleepProfile, true);
    const onS0ix = computeDerivedTimeline(skipSleepProfile, false);
    expect(onS3.monitorOffAtMin).toBe(7);
    expect(onS3.sleepAtMin).toBeNull();
    expect(onS3.shutdownAtMin).toBe(37);
    expect(onS0ix).toEqual(onS3);

    const safetyOnS0ix = evaluateSafetyDominance({
      profile: skipSleepProfile,
      keepAwakeWindow: INACTIVE_KEEP_AWAKE_WINDOW,
      keepAwakeApps: [],
      mediaActivity: [],
      presentationModeActive: false,
      foregroundAppKey: 'explorer',
      apps: [],
      gpuVideoEncodePct: 0,
      protectUnsavedWork: true,
      blockOnAmbiguousWorkload: true,
      sleepToShutdownCapability: UNSUPPORTED_WAKE_SCHEDULER_CAPABILITY,
    });
    expect(safetyOnS0ix.allowShutdown).toBe(true);
    expect(safetyOnS0ix.systemBlockers).toHaveLength(0);
  });

  it('AC-09: Multi-app Render & AI workload dominance blocks Sleep, Shutdown, and Freeze while still allowing MonitorOff', () => {
    expect(isAiWorkloadKey('ollama')).toBe(true);
    expect(isAiWorkloadKey('ComfyUI')).toBe(true);

    // Foreground Game AFK + Background Blender Render + Background Ollama AI
    const res = evaluateSafetyDominance({
      profile: {
        monitorOffEnabled: true,
        monitorOffMin: 10,
        sleepEnabled: true,
        sleepAfterMin: 20,
        shutdownEnabled: true,
        shutdownAfterMin: 30,
      },
      keepAwakeWindow: INACTIVE_KEEP_AWAKE_WINDOW,
      keepAwakeApps: [],
      mediaActivity: [],
      presentationModeActive: false,
      foregroundAppKey: 'valorant',
      apps: [
        makeAppMetric('valorant', 'VALORANT', {
          isForeground: true,
          category: 'game',
          watts: 40,
          cpuPct: 20,
          gpuPct: 30,
        }),
        makeAppMetric('blender', 'Blender', {
          isForeground: false,
          category: 'creative',
          watts: 85,
          cpuPct: 50,
          gpuPct: 72,
        }),
        makeAppMetric('ollama', 'Ollama', {
          isForeground: false,
          category: 'dev',
          watts: 55,
          cpuPct: 25,
          gpuPct: 60,
        }),
      ],
      gpuVideoEncodePct: 0,
      protectUnsavedWork: false,
      blockOnAmbiguousWorkload: true,
      sleepToShutdownCapability: SUPPORTED_S3_CAPABILITY,
    });

    expect(res.allowMonitorOff).toBe(true);
    expect(res.allowSleep).toBe(false);
    expect(res.allowShutdown).toBe(false);
    expect(res.freezeBlockedAppKeys).toEqual(['blender', 'ollama']);
    expect(res.systemBlockers.map((b) => b.kind)).toEqual(['render_workload', 'ai_workload']);
  });

  it('AC-10: Ambiguous post-workload hold window & GPU video encode >= 10% conservatively block Sleep and Shutdown', () => {
    // 1. GPU Video Encode spike (e.g. NVENC / QuickSync hardware encode without catalog app match)
    const nvencActive = evaluateSafetyDominance({
      profile: {
        monitorOffEnabled: true,
        monitorOffMin: 10,
        sleepEnabled: true,
        sleepAfterMin: 20,
        shutdownEnabled: true,
        shutdownAfterMin: 30,
      },
      keepAwakeWindow: INACTIVE_KEEP_AWAKE_WINDOW,
      keepAwakeApps: [],
      mediaActivity: [],
      presentationModeActive: false,
      foregroundAppKey: 'explorer',
      apps: [],
      gpuVideoEncodePct: 14.4,
      protectUnsavedWork: false,
      blockOnAmbiguousWorkload: true,
      sleepToShutdownCapability: SUPPORTED_S3_CAPABILITY,
    });
    expect(nvencActive.allowMonitorOff).toBe(true);
    expect(nvencActive.allowSleep).toBe(false);
    expect(nvencActive.allowShutdown).toBe(false);
    expect(nvencActive.systemBlockers[0]?.kind).toBe('render_workload');

    // 2. 120-second post-workload safety hold (ambiguousWorkloadActive) + idle ffmpeg freeze protection
    const holdActive = evaluateSafetyDominance({
      profile: {
        monitorOffEnabled: true,
        monitorOffMin: 10,
        sleepEnabled: true,
        sleepAfterMin: 20,
        shutdownEnabled: true,
        shutdownAfterMin: 30,
      },
      keepAwakeWindow: INACTIVE_KEEP_AWAKE_WINDOW,
      keepAwakeApps: [],
      mediaActivity: [],
      presentationModeActive: false,
      foregroundAppKey: 'explorer',
      apps: [makeAppMetric('ffmpeg', 'FFmpeg', { watts: 0.5, cpuPct: 0.2, gpuPct: 0 })],
      gpuVideoEncodePct: 0,
      protectUnsavedWork: false,
      blockOnAmbiguousWorkload: true,
      ambiguousWorkloadActive: true,
      ambiguousWorkloadLabel: 'Blender',
      ambiguousWorkloadKeys: ['blender'],
      sleepToShutdownCapability: SUPPORTED_S3_CAPABILITY,
    });
    expect(holdActive.allowMonitorOff).toBe(true);
    expect(holdActive.allowSleep).toBe(false);
    expect(holdActive.allowShutdown).toBe(false);
    expect(holdActive.freezeBlockedAppKeys).toEqual(['blender', 'ffmpeg']);
    expect(holdActive.systemBlockers[0]?.kind).toBe('ambiguous_workload');
  });

  it('AC-11: Unsaved-work protection blocks ONLY Shutdown while allowing MonitorOff and non-destructive Sleep', () => {
    expect(isUnsavedWorkAppKey('vscode')).toBe(true);
    expect(isUnsavedWorkAppKey('custom-cad', ['Custom-CAD'])).toBe(true);
    expect(isUnsavedWorkAppKey('spotify')).toBe(false);

    const unsavedProtected = evaluateSafetyDominance({
      profile: {
        monitorOffEnabled: true,
        monitorOffMin: 10,
        sleepEnabled: true,
        sleepAfterMin: 20,
        shutdownEnabled: true,
        shutdownAfterMin: 30,
      },
      keepAwakeWindow: INACTIVE_KEEP_AWAKE_WINDOW,
      keepAwakeApps: [],
      mediaActivity: [],
      presentationModeActive: false,
      foregroundAppKey: 'vscode',
      apps: [
        makeAppMetric('vscode', 'Visual Studio Code', { isForeground: true, category: 'dev' }),
        makeAppMetric('custom-cad', 'Custom CAD', { category: 'dev' }),
      ],
      gpuVideoEncodePct: 0,
      protectUnsavedWork: true,
      blockOnAmbiguousWorkload: true,
      unsavedWorkAppKeys: ['custom-cad'],
      sleepToShutdownCapability: SUPPORTED_S3_CAPABILITY,
    });

    expect(unsavedProtected.allowMonitorOff).toBe(true);
    expect(unsavedProtected.allowSleep).toBe(true);
    expect(unsavedProtected.allowShutdown).toBe(false);
    expect(unsavedProtected.systemBlockers.map((b) => b.appKey)).toEqual(['vscode', 'custom-cad']);
  });

  it('AC-12: Pre-Sleep (60s) & pre-Shutdown (120s) cancellable/snoozable countdown contract & non-forced shutdown preview', () => {
    // Note: Cancel episode latching & +15m snooze deadline shifting on live ticks are tested in
    // Rust `idle_policy::tests::snooze_shifts_deadline_by_exact_15_minutes_and_cancel_latches_episode`
    // and Track 2A `automation.rs`. Here we verify the symmetric TS constants, mm:ss formatter,
    // non-forced `shutdown.exe /s /t 0` (NEVER `/f`), and Vietnamese countdown headlines.
    expect(SLEEP_COUNTDOWN_SEC).toBe(60);
    expect(SHUTDOWN_COUNTDOWN_SEC).toBe(120);
    expect(DEFAULT_SNOOZE_MIN).toBe(15);
    expect(NONFORCED_SHUTDOWN_COMMAND_PREVIEW).toBe('shutdown.exe /s /t 0');
    expect(NONFORCED_SHUTDOWN_COMMAND_PREVIEW.includes('/f')).toBe(false);

    expect(formatCountdownMmSs(120)).toBe('02:00');
    expect(formatCountdownMmSs(65.9)).toBe('01:05');
    expect(formatCountdownMmSs(-5)).toBe('00:00');

    const shutdownCdStatus = makeLiveStatus({
      stage: 'countdown_shutdown',
      nextAction: 'shutdown',
      secondsUntilNextAction: 95,
      pendingCountdown: {
        action: 'shutdown',
        remainingSec: 95,
        totalSec: SHUTDOWN_COUNTDOWN_SEC,
        canCancel: true,
        canSnooze: true,
        commandPreview: NONFORCED_SHUTDOWN_COMMAND_PREVIEW,
      },
    });
    expect(describeIdlePolicyHeadlineVi(shutdownCdStatus)).toBe('Chuẩn bị Tắt máy sau 01:35');

    const sleepCdStatus = makeLiveStatus({
      stage: 'countdown_sleep',
      nextAction: 'sleep',
      secondsUntilNextAction: 45,
      pendingCountdown: {
        action: 'sleep',
        remainingSec: 45,
        totalSec: SLEEP_COUNTDOWN_SEC,
        canCancel: true,
        canSnooze: true,
        commandPreview: 'SetSuspendState (Sleep)',
      },
    });
    expect(describeIdlePolicyHeadlineVi(sleepCdStatus)).toBe('Chuẩn bị Ngủ sau 00:45');
  });

  it('AC-13: Dry-run & rule diagnostic headline contract preserves explicit Vietnamese status & blocker attribution', () => {
    const dryRunDone = makeLiveStatus({
      stage: 'completed_dry_run',
      dryRunActive: true,
      statusHeadlineVi: 'Diễn tập (Dry-run): sẽ chạy shutdown.exe /s /t 0',
      lastDryRunEventVi: 'Diễn tập (Dry-run): sẽ chạy shutdown.exe /s /t 0',
    });
    expect(describeIdlePolicyHeadlineVi(dryRunDone)).toBe(
      'Diễn tập (Dry-run): sẽ chạy shutdown.exe /s /t 0'
    );

    const keepingAwakeStatus = makeLiveStatus({
      stage: 'keeping_awake',
      displayBlockers: [
        {
          kind: 'media_video',
          appKey: 'operagx',
          labelVi: 'Opera GX',
          detailVi: 'Opera GX đang phát video',
        },
      ],
    });
    expect(describeIdlePolicyHeadlineVi(keepingAwakeStatus)).toBe(
      'Đang giữ sáng · Opera GX đang phát video'
    );
  });

  it('AC-14: Capability honesty — Sleep -> Shutdown is blocked with shutdownAtMin: null whenever no active wake scheduler exists (no fake RtcWake claim)', () => {
    // Default capability before/without an active hardware wake timer scheduler MUST be supported: false
    expect(DEFAULT_SLEEP_TO_SHUTDOWN_CAPABILITY.supported).toBe(false);

    const sleepThenShutdownProfile: StageProfileConfig = {
      monitorOffEnabled: true,
      monitorOffMin: 10,
      sleepEnabled: true,
      sleepAfterMin: 20,
      shutdownEnabled: true,
      shutdownAfterMin: 30,
    };

    // Counterexample (d): When wake scheduler is unavailable (S0ix Modern Standby, disabled wake timers,
    // or no active RtcWake timer scheduled), shutdownAtMin MUST be null and allowShutdown MUST be false.
    const blockedTimeline = computeDerivedTimeline(sleepThenShutdownProfile, false);
    expect(blockedTimeline.monitorOffAtMin).toBe(10);
    expect(blockedTimeline.sleepAtMin).toBe(30);
    expect(blockedTimeline.shutdownAtMin).toBeNull();
    expect(blockedTimeline.relativeSummaryVi).toContain('Không thể bật Ngủ → Tắt máy');

    const blockedSafety = evaluateSafetyDominance({
      profile: sleepThenShutdownProfile,
      keepAwakeWindow: INACTIVE_KEEP_AWAKE_WINDOW,
      keepAwakeApps: [],
      mediaActivity: [],
      presentationModeActive: false,
      foregroundAppKey: 'explorer',
      apps: [],
      gpuVideoEncodePct: 0,
      protectUnsavedWork: false,
      blockOnAmbiguousWorkload: true,
      sleepToShutdownCapability: UNSUPPORTED_WAKE_SCHEDULER_CAPABILITY,
    });
    expect(blockedSafety.allowMonitorOff).toBe(true);
    expect(blockedSafety.allowSleep).toBe(true);
    expect(blockedSafety.allowShutdown).toBe(false);
    expect(blockedSafety.systemBlockers.map((b) => b.kind)).toEqual(['capability']);
  });

  it('AC-15: Backward-compatible legacy migration preserves mode monitor-off defaults, keeps Sleep/Shutdown off by default, and retains keepAwakeApps by persistent appKey', () => {
    expect(DEFAULT_IDLE_AUTOMATION_POLICY.profiles.default.sleepEnabled).toBe(false);
    expect(DEFAULT_IDLE_AUTOMATION_POLICY.profiles.default.shutdownEnabled).toBe(false);
    expect(DEFAULT_POWER_AUTOMATION.idlePolicy?.profiles.default.sleepEnabled).toBe(false);
    expect(DEFAULT_POWER_AUTOMATION.idlePolicy?.profiles.default.shutdownEnabled).toBe(false);

    // Legacy upgrade matrix without `idlePolicy`: balanced=15, eco=5, ultra=3, freedom=off
    const legacyModes: Array<{
      mode: PowerAutomationSettings['activeMode'];
      expectedEnabled: boolean;
      expectedMin: number;
    }> = [
      { mode: 'balanced', expectedEnabled: true, expectedMin: 15 },
      { mode: 'eco', expectedEnabled: true, expectedMin: 5 },
      { mode: 'ultra', expectedEnabled: true, expectedMin: 3 },
      { mode: 'freedom', expectedEnabled: false, expectedMin: 15 },
    ];

    for (const item of legacyModes) {
      const migrated = normalizeIdlePolicy(undefined, {
        activeMode: item.mode,
        autoMonitorOffEnabled: true,
      });
      expect(migrated.useCustomPolicy).toBe(false);
      expect(migrated.profiles.default.monitorOffEnabled).toBe(item.expectedEnabled);
      expect(migrated.profiles.default.monitorOffMin).toBe(item.expectedMin);
      expect(migrated.profiles.default.sleepEnabled).toBe(false);
      expect(migrated.profiles.default.shutdownEnabled).toBe(false);

      const modeDef = POWER_MODES.find((m) => m.id === item.mode)!;
      if (modeDef.afkMonitorOffMin !== null) {
        expect(migrated.profiles.default.monitorOffMin).toBe(modeDef.afkMonitorOffMin);
      }
    }

    // Legacy autoMonitorOffEnabled: false is honored during migration
    const disabledMon = normalizeIdlePolicy(null, {
      activeMode: 'balanced',
      autoMonitorOffEnabled: false,
    });
    expect(disabledMon.profiles.default.monitorOffEnabled).toBe(false);

    // Persistent `appKey` rules survive partial config normalization with safe boolean defaults
    const withRules = normalizeIdlePolicy(
      {
        useCustomPolicy: true,
        keepAwakeApps: [
          {
            appKey: 'operagx',
            name: 'Opera GX',
            exeHint: 'opera.exe',
            enabled: true,
            allowAudio: true,
            allowVideo: true,
            allowPresentation: false,
          },
          {
            appKey: 'spotify',
            name: 'Spotify',
            exeHint: 'Spotify.exe',
            enabled: true,
            allowAudio: true,
            allowVideo: false,
            allowPresentation: false,
          },
        ],
      },
      { activeMode: 'eco', autoMonitorOffEnabled: true }
    );

    expect(withRules.useCustomPolicy).toBe(true);
    expect(withRules.profiles.default.sleepEnabled).toBe(false);
    expect(withRules.profiles.default.shutdownEnabled).toBe(false);
    expect(withRules.keepAwakeApps.map((r) => r.appKey)).toEqual(['operagx', 'spotify']);
    expect(withRules.keepAwakeApps[0]?.allowPresentation).toBe(false);
    expect(withRules.keepAwakeApps[1]?.allowVideo).toBe(false);
  });
});
