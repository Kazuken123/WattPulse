import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import {
  AUDIO_PEAK_THRESHOLD,
  DEFAULT_SLEEP_TO_SHUTDOWN_CAPABILITY,
  DEFAULT_STAGE_PROFILE_CONFIG,
  NONFORCED_SHUTDOWN_COMMAND_PREVIEW,
  VIDEO_DECODE_THRESHOLD_PCT,
  computeDerivedTimeline,
  normalizeIdlePolicy,
} from '../src/lib/idlePolicy';
import { DEFAULT_SETTINGS } from '../src/lib/tariff';
import type {
  AppMediaActivitySample,
  IdleAutomationLiveStatus,
  OrcaPowerStatus,
  KeepAwakeSchedule,
  LiveSnapshot,
  StageProfileConfig,
} from '../src/types/telemetry';
import {
  PowerBudgetView, mediaEvidence, scheduleErrors, stagePredecessor, stageToggleBlocked, stageTogglePatch, validIdleMinutes,
} from '../src/views/PowerBudgetView';

const sample: AppMediaActivitySample = {
  appKey: 'opera', name: 'Opera GX', audioActive: false, audioMuted: false, audioPeak: 0,
  windowVisible: true, gsmtcPlaying: false, gsmtcIsVideo: false,
  videoDecodePct: 0, isPresentationWindow: false,
};

describe('Idle policy presentation', () => {
  it('only labels attributed, visible decode or actual per-app media signals', () => {
    const decode = { ...sample, videoDecodePct: VIDEO_DECODE_THRESHOLD_PCT };
    expect(mediaEvidence({ ...decode, videoDecodePct: 99 })).toBe('Chưa ghi nhận phát');
    expect(mediaEvidence({ ...decode, videoDecodeAttributed: false })).toBe('Chưa ghi nhận phát');
    expect(mediaEvidence({ ...decode, videoDecodeAttributed: true })).toBe('Đang giải mã video');
    expect(mediaEvidence({ ...decode, videoDecodeAttributed: true, windowVisible: false })).toBe('Thu nhỏ / Không phát');
    expect(mediaEvidence({ ...sample, gsmtcIsVideo: true })).toBe('Chưa ghi nhận phát');
    expect(mediaEvidence({ ...sample, gsmtcIsVideo: true, gsmtcPlaying: true })).toBe('Video GSMTC');
    expect(mediaEvidence({ ...sample, gsmtcPlaying: true, windowVisible: false })).toBe('Thu nhỏ / Không phát');
    expect(mediaEvidence({ ...sample, isPresentationWindow: true })).toBe('Đang trình chiếu');
  });

  it('requires active, unmuted, above-threshold audio even for a minimized player', () => {
    const audio = { ...sample, windowVisible: false, audioActive: true, audioPeak: AUDIO_PEAK_THRESHOLD };
    expect(mediaEvidence(audio)).not.toContain('âm thanh');
    expect(mediaEvidence({ ...audio, audioPeak: 1, audioMuted: true }))
      .toBe('Có tín hiệu âm thanh · đầu ra tắt tiếng hoặc chưa xác nhận');
    expect(mediaEvidence({ ...audio, audioPeak: 1, audioActive: false })).not.toContain('âm thanh');
    expect(mediaEvidence({ ...audio, audioPeak: 1 })).toBe('Đang phát âm thanh');
  });

  it('validates minutes before calling the clamping shared helper', () => {
    for (const value of ['1', '7', '37', '1440']) expect(validIdleMinutes(value)).toBe(true);
    for (const value of ['', ' ', '0', '-1', '1.5', '1e2', '7p', '1441']) expect(validIdleMinutes(value)).toBe(false);
  });

  it('keeps named overnight blocks, rejects incomplete, empty and zero-duration schedules', () => {
    const block: KeepAwakeSchedule = {
      id: 'study', name: 'Chép bài', enabled: true, startTime: '22:30', endTime: '01:30', daysOfWeek: [7],
    };
    expect(scheduleErrors(block)).toEqual({ name: '', time: '', days: '' });
    expect(scheduleErrors({ ...block, endTime: '' }).time).toBeTruthy();
    expect(scheduleErrors({ ...block, name: ' ', daysOfWeek: [], endTime: '22:30' })).toEqual({
      name: 'Nhập tên lịch.', days: 'Chọn ít nhất một ngày.', time: 'Giờ kết thúc phải khác giờ bắt đầu.',
    });
  });

  it('names the previous enabled stage in each of the eight configurations', () => {
    for (const monitorOffEnabled of [false, true]) {
      for (const sleepEnabled of [false, true]) {
        for (const shutdownEnabled of [false, true]) {
          const config = { ...DEFAULT_STAGE_PROFILE_CONFIG, monitorOffEnabled, sleepEnabled, shutdownEnabled };
          expect(stagePredecessor('monitorOffEnabled', config)).toBe('');
          expect(stagePredecessor('sleepEnabled', config)).toBe(monitorOffEnabled ? 'khi tắt màn hình' : '');
          expect(stagePredecessor('shutdownEnabled', config)).toBe(
            sleepEnabled ? 'khi ngủ' : monitorOffEnabled ? 'khi tắt màn hình' : '');
        }
      }
    }
  });

  it('blocks both activation orders, allows switching off a saved incompatible pair', () => {
    const sleep = { ...DEFAULT_STAGE_PROFILE_CONFIG, sleepEnabled: true };
    const shutdown = { ...DEFAULT_STAGE_PROFILE_CONFIG, shutdownEnabled: true };
    const both = { ...sleep, shutdownEnabled: true };
    expect(stageToggleBlocked('shutdownEnabled', sleep, false)).toBe(true);
    expect(stageToggleBlocked('sleepEnabled', shutdown, false)).toBe(true);
    expect(stageToggleBlocked('shutdownEnabled', sleep, true)).toBe(false);
    expect(stageToggleBlocked('sleepEnabled', shutdown, true)).toBe(false);
    for (const flag of ['sleepEnabled', 'shutdownEnabled', 'monitorOffEnabled'] as const) {
      expect(stageToggleBlocked(flag, both, false)).toBe(false);
    }
  });

  it.each([
    { flag: 'sleepEnabled', minutes: 'sleepAfterMin', other: 'shutdownEnabled' },
    { flag: 'shutdownEnabled', minutes: 'shutdownAfterMin', other: 'sleepEnabled' },
  ] as const)('recovers invalid minutes when the shortcut disables $flag', (stage) => {
    const saved = DEFAULT_STAGE_PROFILE_CONFIG;
    for (const otherEnabled of [false, true]) {
      const current = { ...saved, [stage.flag]: true, [stage.other]: otherEnabled, [stage.minutes]: '1441' };
      expect(stageTogglePatch(stage, false, current, saved)).toEqual({
        [stage.flag]: false,
        [stage.minutes]: saved[stage.minutes],
      });
      expect(stageTogglePatch(stage, false, { ...current, [stage.minutes]: '35' }, saved)).toEqual({
        [stage.flag]: false,
        [stage.minutes]: '35',
      });
    }
  });
});

function renderView(action?: 'sleep' | 'shutdown', editor?: {
  profile: StageProfileConfig; supported: boolean; custom?: boolean;
}, orcaPowerStatus?: OrcaPowerStatus, timer?: IdleAutomationLiveStatus['sleepShutdownTimer']) {
  const idlePolicy = normalizeIdlePolicy({ useCustomPolicy: editor?.custom ?? Boolean(action), dryRun: !orcaPowerStatus,
    keepSystemAwakeForOrca: Boolean(orcaPowerStatus) });
  if (editor) idlePolicy.profiles.game = editor.profile;
  const seconds = action === 'sleep' ? 60 : 120;
  const idleStatus: IdleAutomationLiveStatus = {
    activeProfileId: 'game', activeProfileLabel: 'Game', stage: action === 'sleep' ? 'countdown_sleep' : 'countdown_shutdown',
    effectiveDisplayIdleSec: 420, secondsUntilNextAction: seconds, nextAction: action ?? null,
    derivedTimeline: computeDerivedTimeline(idlePolicy.profiles.game, false),
    displayBlockers: [], systemBlockers: [], observedMediaApps: [], statusHeadlineVi: '',
    sleepToShutdownCapability: {
      ...DEFAULT_SLEEP_TO_SHUTDOWN_CAPABILITY, supported: editor?.supported ?? false,
    }, dryRunActive: true, systemKeepAwakeActive: false,
    orcaPowerStatus,
    sleepShutdownTimer: timer,
    pendingCountdown: action ? {
      generation: '1234567890123456789', action, totalSec: seconds, remainingSec: seconds, canCancel: true, canSnooze: true,
      commandPreview: action === 'shutdown' ? NONFORCED_SHUTDOWN_COMMAND_PREVIEW : '',
    } : null,
  };
  const snapshot: LiveSnapshot | null = action || editor || orcaPowerStatus || timer ? {
    automation: {
      idleStatus, recentLogs: [], activeMode: 'balanced', effectiveMode: 'balanced', gameBoostActive: false,
      activePowerPlan: 'balanced', currentRefreshHz: 60, supportedRefreshRates: [], throttledAppKeys: [],
      frozenAppKeys: [], detectedWasteApps: [], estimatedSavedWhToday: 0, estimatedSavedVndToday: 0,
      afkWasteWhToday: 0, afkWasteVndToday: 0,
    },
    ts: 0, wallWatts: 0, dcInternalWatts: 0, psuLossWatts: 0, psuEfficiency: 0.9,
    displayWatts: 0, peripheralWatts: 0, categoryWatts: { compute: 0, display: 0, peripheral: 0, system: 0 },
    cpuWatts: 0, cpuSensorReal: false, cpuUtilPct: 0, gpuWatts: 0, gpuSensorReal: false, gpuUtilPct: 0,
    gpuTempC: 0, ramUsedGb: 0, ramTotalGb: 0, diskPct: 0, userActive: false, foregroundAppKey: '',
    foregroundTitle: '', components: [], apps: [], monthActiveSec: 0, billingCycleLabel: '', currentRateVndPerKwh: 0,
    todayKwh: 0, todayCostVnd: 0, todayActiveSec: 0, monthKwh: 0, monthCostVnd: 0,
  } : null;
  return renderToStaticMarkup(createElement(PowerBudgetView, {
    snapshot, settings: { ...DEFAULT_SETTINGS, powerAutomation: { ...DEFAULT_SETTINGS.powerAutomation, idlePolicy } },
    history: { days: [], recentMinutes: [], appIcons: {} }, onUpdateSettings: () => {},
    focusIntent: editor ? { target: 'idle-profile', nonce: 1 } : undefined,
  }));
}

describe('PowerBudgetView idle section', () => {
  it('renders one-time and recurring wake choices with safe initial controls', () => {
    const html = renderView();
    expect(html).toContain('Lịch đánh thức máy');
    const disabledButtons = html.match(/<button[^>]*disabled=""[^>]*>[\s\S]*?<\/button>/g) ?? [];
    for (const label of ['Một lần', 'Hằng ngày', 'Chọn ngày']) {
      expect(disabledButtons.some((button) => button.includes(label))).toBe(true);
    }
    expect(html).toContain('Lịch lặp lưu các lần đánh thức trong 30 ngày tới.');
    expect(html).toContain('Lịch không tự gia hạn.');
    expect(html).toContain('Gỡ bản MSI hoặc xóa tệp Portable có thể để lại lịch đánh thức đến khi hết hạn.');
    expect(html).toContain('Chưa hỗ trợ đánh thức sau một khoảng ngủ.');
    expect(html).toContain('Windows giữ lịch khi WattPulse đã thoát.');
    expect(html).toMatch(/<input[^>]*type="datetime-local"[^>]*disabled=""/);
    expect(html).toMatch(/<button[^>]*type="submit"[^>]*disabled="">Đặt lịch/);
  });

  it('keeps legacy controls and reset explanation available before the first tick', () => {
    const html = renderView();
    expect(html).toContain('Tự tắt màn hình');
    expect(html).toContain('Mặc định · 15 phút');
    expect(html).toContain('Đang chờ dữ liệu…');
    expect(html).toContain('bộ đếm sẽ bắt đầu lại từ đầu');
    const switches = html.match(/<button[^>]*role="switch"[^>]*>[\s\S]*?<\/button>/g) ?? [];
    const computeSwitch = switches.find(button => button.includes('Giữ máy thức khi xử lý cục bộ'));
    expect(computeSwitch).toContain('aria-checked="false"');
    expect(html).not.toContain('Giữ máy thức khi Orca đang chạy tác vụ');
    expect(html).not.toContain('Hoãn 15 phút');
  });

  it('shows native Orca protection and the direct Windows sleep settings entry point', () => {
    const html = renderView(undefined, undefined, 'holding');
    expect(html).toContain('Giữ máy thức khi Orca đang chạy tác vụ');
    expect(html).toContain('Windows đã nhận yêu cầu giữ máy thức');
    expect(html).toContain('Mở cài đặt nguồn Windows');
    expect(html).toContain('WattPulse tạm dừng các bước Ngủ và Tắt máy');
  });

  it.each(['sleep', 'shutdown'] as const)('shows a %s warning and both actions before the mode grid', (action) => {
    const html = renderView(action);
    const title = action === 'sleep' ? 'Chuẩn bị chuyển sang Ngủ' : 'Chuẩn bị tắt máy an toàn';
    expect(html).toContain('Diễn tập · ' + title);
    expect(html.indexOf(title)).toBeLessThan(html.indexOf('Chế độ nguồn'));
    expect(html).toContain('role="timer" aria-live="off"');
    expect(html).toContain('role="alert"');
    expect(html).toContain('>Hủy<');
    expect(html).toContain('>Hoãn 15 phút<');
    expect(html).not.toContain('Tự tắt màn hình');
    expect(html).toContain('Hồ sơ nghỉ · Game');
  });
});

describe('Transient sleep shutdown status', () => {
  it('offers independent cancellation in grace and shows the native arm error', () => {
    const grace = renderView(undefined, undefined, undefined, {
      state: 'grace', messageVi: 'Đã xác nhận lần đánh thức.', canCancel: true,
      generation: '13835058055282163714', deadlineTs: null, remainingSec: 113,
    });
    expect(grace).toContain('Đã xác nhận lần đánh thức.');
    expect(grace).toContain('>Hủy hẹn giờ<');
    expect(grace).toContain('113</strong> giây');
    expect(grace).not.toContain('>Hoãn 15 phút<');
    const unscoped = renderView(undefined, undefined, undefined, {
      state: 'grace', messageVi: 'Đã xác nhận lần đánh thức.', canCancel: true,
      deadlineTs: null, remainingSec: 113,
    });
    expect(unscoped).not.toContain('>Hủy hẹn giờ<');
    const error = renderView(undefined, undefined, undefined, {
      state: 'error', messageVi: 'Windows từ chối đặt hẹn giờ đánh thức.', canCancel: false,
      deadlineTs: null, remainingSec: null,
    });
    expect(error).toMatch(/role="alert"[^>]*>Windows từ chối đặt hẹn giờ đánh thức/);
    expect(error).not.toContain('>Hủy hẹn giờ<');
  });
});

const stageControls = [
  { flag: 'monitorOffEnabled', name: 'Tắt màn hình' },
  { flag: 'sleepEnabled', name: 'Ngủ' },
  { flag: 'shutdownEnabled', name: 'Tắt máy' },
] as const;
const stageCases = Array.from({ length: 8 }, (_, mask) => [false, true].map((supported) => ({ mask, supported }))).flat();

describe('Profile editor opened with the idle-profile focus intent', () => {
  it.each(stageCases)('renders mask $mask with sleep-to-shutdown support $supported', ({ mask, supported }) => {
    const profile = {
      ...DEFAULT_STAGE_PROFILE_CONFIG,
      monitorOffEnabled: Boolean(mask & 1),
      sleepEnabled: Boolean(mask & 2),
      shutdownEnabled: Boolean(mask & 4),
    };
    const html = renderView(undefined, { profile, supported, custom: true });
    const editor = html.split('data-idle-profile-editor=')[1];
    const form = editor.slice(editor.indexOf('<form'), editor.indexOf('</form>'));
    expect(form).toBeTruthy();
    expect(form).not.toContain('Áp dụng ngay');
    expect(editor.indexOf('Áp dụng ngay')).toBeGreaterThan(editor.indexOf('</form>'));
    expect(html).toMatch(/aria-expanded="true"[^>]*>[^]*?<span[^>]*>Chỉnh hồ sơ<\/span>/);
    expect(html).toContain('>Đang dùng<');
    for (const { flag, name } of stageControls) {
      const row = form.split(`data-stage="${flag}"`)[1].split('data-stage=')[0].split('</label>');
      const [heading, controls] = row;
      const blocked = stageToggleBlocked(flag, profile, supported);
      expect(heading).toContain(`role="switch" aria-checked="${profile[flag]}"`);
      expect(heading).toContain(`aria-label="Bật bước ${name}${blocked ? ' · Bị chặn,' : '"'}`);
      const labelFor = heading.match(/for="([^"]+)"/)?.[1];
      const input = controls.match(/<input[^>]+>/)?.[0];
      const presets = controls.match(/<button[^>]+aria-haspopup="dialog"[^>]*>/)?.[0];
      expect(labelFor).toBeTruthy();
      expect(input).toContain(`id="${labelFor}"`);
      expect(input).toContain('inputMode="numeric"');
      expect(input).toContain(`aria-describedby="${labelFor}-unit ${labelFor}-context"`);
      expect(input?.includes(' disabled=""')).toBe(!profile[flag]);
      expect(presets).toContain(`aria-label="Chọn nhanh số phút · ${name}"`);
      expect(presets?.includes(' disabled=""')).toBe(!profile[flag]);
      expect(controls).toContain(`id="${labelFor}-unit"`);
      if (blocked) expect(controls).toContain(`Bị chặn · tắt ${flag === 'sleepEnabled' ? 'Tắt máy' : 'Ngủ'} để dùng`);
      else if (!profile[flag]) expect(controls).toContain('Đang tắt');
    }

    const timeline = form.split('<section aria-label="Trình tự dự kiến"')[1];
    expect(timeline).toContain('min-h-36');
    expect(timeline).toContain('Mốc 0 phút');
    expect(timeline).toContain('Mỗi bước chỉ bắt đầu khi bước trước đã được xác nhận.');
    if (!mask) expect(timeline).toContain('Hồ sơ này không có bước tự động.');
    if (profile.monitorOffEnabled && profile.sleepEnabled) expect(timeline).toContain('Tổng ');
    expect(timeline.includes('Ngủ · Bỏ qua')).toBe(!profile.sleepEnabled && profile.shutdownEnabled);
    expect(timeline.includes('Bị chặn · cần tắt Ngủ')).toBe(!supported && profile.sleepEnabled && profile.shutdownEnabled);
    if (!supported && profile.sleepEnabled && profile.shutdownEnabled) {
      expect(form).toContain('Tắt bước Ngủ để giữ Tắt máy');
      expect(form).toContain('Tắt bước Tắt máy để giữ Ngủ');
    } else if (!supported && profile.sleepEnabled) {
      expect(form).toContain('Tắt bước Ngủ để mở khóa Tắt máy');
    } else if (!supported && profile.shutdownEnabled) {
      expect(form).toContain('Tắt bước Tắt máy để mở khóa Ngủ');
    }
  });
});
