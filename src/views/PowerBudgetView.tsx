import { createContext, useContext, useEffect, useId, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { useReducedMotion } from 'motion/react';
import type {
  AppLiveMetric,
  AppMediaActivitySample,
  AppSettings,
  AppStageOverride,
  BudgetSettings,
  HistoryPayload,
  IdleAutomationLiveStatus,
  IdleAutomationPolicy,
  IdleProfileSet,
  KeepAwakeAppRule,
  KeepAwakeSchedule,
  LiveSnapshot,
  OrcaPowerStatus,
  PowerAutomationSettings,
  PowerModeId,
  SleepToShutdownCapability,
  StageProfileConfig,
  WindowsIdleTimers,
} from '../types/telemetry';
import { canonicalizeAppIdentity, type CanonicalAppIdentity } from '../lib/appCatalog';
import {
  AUDIO_PEAK_THRESHOLD,
  DEFAULT_SLEEP_TO_SHUTDOWN_CAPABILITY,
  DEFAULT_SNOOZE_MIN,
  DEFAULT_STAGE_PROFILE_CONFIG,
  MAX_STAGE_MINUTES,
  MIN_STAGE_MINUTES,
  NONFORCED_SHUTDOWN_COMMAND_PREVIEW,
  VIDEO_DECODE_THRESHOLD_PCT,
  computeDerivedTimeline,
  describeIdlePolicyHeadlineVi,
  formatCountdownMmSs,
  isCrossMidnightSchedule,
  normalizeIdlePolicy,
  parseHhmmMinutes,
} from '../lib/idlePolicy';
import {
  DEFAULT_BUDGET_SETTINGS,
  DEFAULT_POWER_AUTOMATION,
  POWER_MODES,
  computeBudgetProgress,
  estimateMonthlyVndForWatts,
  getPowerModeProfile,
  isAppProtected,
  resolveModeTargetHz,
} from '../lib/powerModes';
import { getCurrentBillingCycle } from '../lib/tariff';
import { getHudMascot } from '../lib/hudMascot';
import { ActivityArt, ActivityIcon } from '../components/ActivityArt';
import { formatDurationVi, formatKwh, formatVnd, formatWatts } from '../lib/format';
import { SavingsComparisonCard } from '../components/SavingsComparisonCard';
import { WakeScheduleCard } from '../components/WakeScheduleCard';
import { KeepAwakeTimetable, getTimetableColor } from '../components/KeepAwakeTimetable';
import {
  TIMETABLE_PRESETS,
  computeWeeklyKeepAwakeMinutes,
  createDraftFromPreset,
  createDraftFromTimetableSlot,
  createQuickDraftSchedule,
  formatTimetableDurationVi,
  type IsoWeekday,
} from '../lib/keepAwakeTimetable';
import {
  AppIcon,
  Button,
  ChoiceChip,
  Collapsible,
  Popover,
  ProgressBar,
  SegmentedControl,
  Select,
  SurfaceCard,
  Switch,
  TextInput,
  UiIcon,
  UiScope,
  type BuiltinIconName,
} from '../ui';

export type PowerNavigationFocus = 'keep-awake-schedule' | 'idle-profile';

export interface PowerFocusIntent {
  target: PowerNavigationFocus;
  nonce: number;
}

interface PowerBudgetViewProps {
  snapshot: LiveSnapshot | null;
  history: HistoryPayload;
  settings: AppSettings;
  onUpdateSettings: (patch: Partial<AppSettings>) => void;
  focusIntent?: PowerFocusIntent | null;
  onConsumeFocusIntent?: () => void;
}

type LiveIdle = IdleAutomationLiveStatus | null | undefined;
type UpdateIdle = (patch: Partial<IdleAutomationPolicy>) => Promise<boolean>;
type ProfileId = keyof IdleProfileSet;

// Portals render above the sticky rail. Close both picker types while emergency controls are visible.
const WarningActive = createContext(false);
const noteClass = 'text-[12px] leading-relaxed text-[var(--text-secondary)]';
const errorClass = 'text-[12px] font-medium text-[var(--accent-danger)]';
const chipClass = 'min-h-10 min-w-10';
const dividerClass = 'border-t border-[var(--border-hairline)] pt-3';
const buttonRow = 'flex flex-wrap items-center gap-2';
const idleVars = {
  borderStrong: 'var(--text-tertiary)',
  switchTrackOff: 'color-mix(in srgb, var(--text-tertiary) 78%, var(--bg-canvas))',
  switchTrackOn: 'color-mix(in srgb, var(--primary-fill) 84%, var(--ui-switch-thumb))',
};
const profiles: { value: ProfileId; label: string }[] = [
  { value: 'default', label: 'Mặc định' }, { value: 'game', label: 'Game' },
  { value: 'render', label: 'Render' }, { value: 'ai', label: 'AI' },
];

function timeRemaining(seconds: number) {
  return seconds >= 3600
    ? `${String(Math.floor(seconds / 3600)).padStart(2, '0')}:${formatCountdownMmSs(seconds % 3600)}`
    : formatCountdownMmSs(seconds);
}

function SleepShutdownTimer({ timer }: { timer: NonNullable<IdleAutomationLiveStatus['sleepShutdownTimer']> }) {
  const [pending, setPending] = useState(false);
  const [failure, setFailure] = useState('');
  const cancel = async () => {
    if (!timer.generation) return;
    setPending(true);
    setFailure('');
    try {
      const result = await window.wattpulse?.cancelSleepShutdownTimer?.(timer.generation);
      if (!result?.ok) setFailure('WattPulse chưa xác nhận đã hủy hẹn giờ.');
    } catch {
      setFailure('Không gửi được yêu cầu hủy hẹn giờ. Hãy thao tác chuột hoặc bàn phím.');
    } finally {
      setPending(false);
    }
  };
  return (
    <div className="col-span-full flex flex-wrap items-center justify-between gap-2 border-t border-[var(--border-hairline)] pt-2">
      <div>
        <p role={timer.state === 'error' ? 'alert' : 'status'}>{timer.messageVi}</p>
        {timer.remainingSec != null && <p role="timer" aria-live="off" className={noteClass}>
          Còn <strong className="font-mono-num">{timer.remainingSec}</strong> giây
        </p>}
        {timer.state === 'armed' && timer.deadlineTs != null && <p className={noteClass}>
          Hẹn đánh thức lúc {new Date(timer.deadlineTs).toLocaleString('vi-VN')}
        </p>}
        {failure && timer.canCancel && <p role="alert" className={errorClass}>{failure}</p>}
      </div>
      {timer.canCancel && timer.generation && <Button variant="primary" loading={pending} disabled={pending} onClick={cancel}>Hủy hẹn giờ</Button>}
    </div>
  );
}

function IdleStatusRail({ live, onInspect }: { live: LiveIdle; onInspect: () => void }) {
  const pending = live?.pendingCountdown;
  const action = pending?.action;
  const [busy, setBusy] = useState<'cancel' | 'snooze' | null>(null);
  const [message, setMessage] = useState('');
  const [failure, setFailure] = useState('');
  const [announcement, setAnnouncement] = useState('');
  const rail = useRef<HTMLDivElement>(null);
  const activeRequest = useRef(0);
  const title = action === 'shutdown' ? 'Chuẩn bị tắt máy an toàn' : 'Chuẩn bị chuyển sang Ngủ';
  const urgent = !!pending && pending.remainingSec <= 10;
  const warningTitle = (live?.dryRunActive ? 'Diễn tập · ' : '') + title;
  const remaining = pending?.remainingSec;
  const lastAlert = useRef('');
  const liveHeadline = live ? describeIdlePolicyHeadlineVi(live) : 'Đang chờ dữ liệu…';
  const firstBlock = live?.systemBlockers[0];
  const firstDisplay = live?.displayBlockers[0];
  const confirmedOff = live?.stage === 'monitor_off_confirmed' && live.derivedTimeline.monitorOffAtMin !== null;
  let summary = liveHeadline;
  if (firstDisplay?.kind === 'schedule' && live?.stage === 'keeping_awake') {
    summary = `${liveHeadline} · ${firstDisplay.labelVi}`;
  } else if (confirmedOff && firstBlock && !liveHeadline.includes('Màn hình đã tắt')) {
    summary = `Màn hình đã tắt · ${liveHeadline}`;
  }
  const reason = firstBlock && live?.stage !== 'monitor_off_confirmed'
    ? ` · ${firstBlock.detailVi}` : '';

  // Announce a warning only on entry and at ten seconds. The native engine owns time and actions.
  useEffect(() => {
    const key = action ? `${warningTitle}-${urgent}` : '';
    if (lastAlert.current === key) return;
    lastAlert.current = key;
    setAnnouncement(action ? `${warningTitle}. Còn ${remaining} giây.` : '');
  }, [action, warningTitle, urgent, remaining]);

  useEffect(() => {
    if (!action) {
      setFailure('');
      return;
    }
    activeRequest.current++;
    setBusy(null);
    setMessage('');
    setFailure('');
  }, [action, pending?.generation]);
  useEffect(() => {
    if (!message) return;
    const timeout = window.setTimeout(() => setMessage(''), 5000);
    return () => window.clearTimeout(timeout);
  }, [message]);

  const respond = async (choice: 'cancel' | 'snooze') => {
    if (!pending?.generation || busy || message) return;
    const request = ++activeRequest.current;
    setBusy(choice);
    setFailure('');
    try {
      const result = choice === 'cancel'
        ? await window.wattpulse?.cancelPowerCountdown?.(pending.generation)
        : await window.wattpulse?.snoozePowerCountdown?.(pending.generation, DEFAULT_SNOOZE_MIN);
      if (request !== activeRequest.current) return;
      if (!result?.ok) {
        setFailure('Lệnh chưa được xác nhận. Hãy thao tác chuột hoặc bàn phím ngay.');
        return;
      }
      setMessage(choice === 'cancel' ? 'Đã hủy cho lần không thao tác này' : 'Đã hoãn 15 phút');
      rail.current?.focus({ preventScroll: true });
    } catch {
      if (request === activeRequest.current) setFailure('Không thể gửi lệnh. Hãy thao tác chuột hoặc bàn phím ngay.');
    } finally {
      if (request === activeRequest.current) setBusy(null);
    }
  };

  return (
    <div ref={rail} tabIndex={-1} role="region" aria-label="Trạng thái tự động nghỉ"
      className={`grid min-h-[64px] items-center gap-3 rounded-[var(--ui-radius-sm)] border px-3 py-2 min-[720px]:grid-cols-[minmax(0,1fr)_auto] ${pending
        ? 'sticky top-0 z-20 border-[var(--accent-warn)] bg-[var(--accent-warn-soft)]'
        : 'border-[var(--border-hairline)] bg-[var(--bg-elevated)]'}`}>
      <span className="sr-only" role="alert" aria-atomic="true">{announcement}</span>
      <span className="sr-only" role="status" aria-atomic="true">
        {message || (!pending && summary.replace(/\d+:\d+(?::\d+)?/g, '') + reason)}
      </span>
      <div className="flex items-center gap-3 [overflow-wrap:anywhere]">
        <UiIcon name={pending ? 'enterprise.warning' : firstDisplay ? 'theme.light' : 'hw.monitor'}
          size={20} color={pending ? 'var(--accent-warn)' : 'var(--accent-energy)'} />
        <div>
          <div className="font-semibold">
            {pending ? warningTitle : <>{live?.dryRunActive && 'Diễn tập · '}{summary}</>}
          </div>
          {pending
            ? <span role="timer" aria-live="off">{message || (pending.remainingSec > 0
              ? <>Còn <strong className="font-mono-num">{pending.remainingSec}</strong> giây</>
              : 'Đang xác nhận trạng thái…')}</span>
            : <div className={noteClass}>{message || (live ? `Hồ sơ ${live.activeProfileLabel}${reason}` : 'Giữ sáng & tự động nghỉ')}</div>}
          {failure && <div role="alert" className={errorClass}>{failure}</div>}
        </div>
      </div>
      {pending ? (
        <div className={buttonRow}>
          <Button className="min-h-10!" variant="primary" disabled={!pending.generation || !pending.canCancel || !!busy || !!message}
            loading={busy === 'cancel'} onClick={() => respond('cancel')}>Hủy</Button>
          <Button className="min-h-10!" vars={idleVars} disabled={!pending.generation || !pending.canSnooze || !!busy || !!message}
            loading={busy === 'snooze'} onClick={() => respond('snooze')}>Hoãn 15 phút</Button>
        </div>
      ) : <Button variant="ghost" leadingIcon="sliders" onClick={onInspect}>Xem quy tắc</Button>}
      {live?.sleepShutdownTimer && <SleepShutdownTimer timer={live.sleepShutdownTimer} />}
    </div>
  );
}

function IdleDisclosure({ title, icon, children, open, onToggle, triggerRef, summary }: {
  title: string;
  icon: BuiltinIconName;
  children: ReactNode;
  open?: boolean;
  onToggle?: () => void;
  triggerRef?: React.RefObject<HTMLButtonElement | null>;
  summary?: ReactNode;
}) {
  const [expanded, setExpanded] = useState(false);
  const shown = open ?? expanded;
  const id = useId();
  const reduced = useReducedMotion();
  return (
    <div className={dividerClass}>
      <h3>
        <Button ref={triggerRef} variant="ghost" size="sm" leadingIcon={icon} aria-expanded={shown} aria-controls={id}
          onClick={onToggle ?? (() => setExpanded(!shown))} motionPreset={reduced ? 'none' : 'snappy'}
          className="min-h-10! w-full justify-start! whitespace-normal! text-left text-[var(--text-primary)]!">
          <span className="text-[13px] font-semibold">{title}</span>
          {summary && <span className={`ml-auto text-right ${noteClass}`}>{summary}</span>}
          <UiIcon name="caret.down" size={14} rotate={shown ? 180 : 0} className={summary ? '' : 'ml-auto'} />
        </Button>
      </h3>
      <div id={id} inert={!shown}>
        <Collapsible open={shown} motionPreset={reduced ? 'none' : 'smooth'}>
          <div className="space-y-3 p-1 pt-3">{children}</div>
        </Collapsible>
      </div>
    </div>
  );
}

export function validIdleMinutes(value: string) {
  return /^\d+$/.test(value) && Number(value) >= MIN_STAGE_MINUTES && Number(value) <= MAX_STAGE_MINUTES;
}

const minutesError = 'Nhập số phút nguyên từ 1 đến 1440.';

function QuickAwake({ policy, onPatch }: { policy: IdleAutomationPolicy; onPatch: UpdateIdle }) {
  const [custom, setCustom] = useState(false);
  const [kind, setKind] = useState<'minutes' | 'clock'>('minutes');
  const [value, setValue] = useState('45');
  const [time, setTime] = useState('');
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState('');
  const [now, setNow] = useState(Date.now);
  const input = useRef<HTMLInputElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const id = useId();
  const expiry = policy.oneShotUntilMs;
  const running = !!expiry && expiry > now;
  const invalid = kind === 'minutes' ? !validIdleMinutes(value) : parseHhmmMinutes(time) === null;
  const reduced = useReducedMotion();

  useEffect(() => {
    if (!expiry) return;
    const refresh = () => setNow(Date.now());
    refresh();
    if (expiry <= Date.now()) return;
    const timer = window.setInterval(() => {
      if (!document.hidden) refresh();
      if (Date.now() >= expiry) window.clearInterval(timer);
    }, 1000);
    document.addEventListener('visibilitychange', refresh);
    return () => {
      window.clearInterval(timer);
      document.removeEventListener('visibilitychange', refresh);
    };
  }, [expiry]);

  const change = async (durationMin: number | null, untilMs: number | null = null) => {
    if (busy) return;
    setBusy(true);
    setFailure('');
    const label = durationMin === 0 ? null : 'Giữ sáng nhanh';
    try {
      if (window.wattpulse) {
        if (!window.wattpulse.setKeepAwakeOneshot) {
          setFailure('Phiên bản này chưa hỗ trợ giữ sáng nhanh.');
          return;
        }
        // Native updates flow through onSettingsUpdate. Never replay a stale settings object.
        await window.wattpulse.setKeepAwakeOneshot({ durationMin, untilMs, label });
      } else {
        onPatch({ oneShotUntilMs: durationMin === 0 ? null : untilMs ?? Date.now() + Number(durationMin) * 60000,
          oneShotLabel: label });
      }
      setCustom(false);
    } catch {
      setFailure('Không thể cập nhật giữ sáng nhanh. Hãy thử lại.');
    } finally {
      setBusy(false);
    }
  };

  const nextClockTime = () => {
    const current = Date.now();
    const until = new Date(current);
    until.setHours(0, parseHhmmMinutes(time) ?? 0, 0, 0);
    if (until.getTime() <= current) until.setDate(until.getDate() + 1);
    return until;
  };
  return (
    <div className="space-y-2">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 className="text-[16px] font-semibold">Giữ sáng &amp; tự động nghỉ</h2>
        <div className={buttonRow} role="group" aria-label="Giữ sáng nhanh">
          <span className={`inline-flex items-center gap-1.5 ${noteClass}`}><UiIcon name="metric.time" size={15} />Giữ sáng nhanh</span>
          {running ? <>
            <span role="timer" aria-live="off" className="font-mono-num font-semibold">{timeRemaining(Math.ceil((expiry - now) / 1000))}</span>
            <Button aria-label="Tắt giữ sáng nhanh" disabled={busy} onClick={() => change(0)}>Tắt</Button>
          </> : <>
            {[30, 60, 120].map((min, i) => (
              <ChoiceChip key={min} size="sm" disabled={busy || !policy.enabled} onClick={() => change(min)}>
                {['30 phút', '1 giờ', '2 giờ'][i]}
              </ChoiceChip>
            ))}
            <Button ref={trigger} variant="ghost" disabled={busy || !policy.enabled} aria-expanded={custom} aria-controls={id}
              onClick={() => setCustom(!custom)}>Tùy chỉnh</Button>
          </>}
        </div>
      </div>
      <div id={id}>
        <Collapsible open={custom && !running && policy.enabled} motionPreset={reduced ? 'none' : 'smooth'}>
          <form noValidate className="space-y-2 p-1" onSubmit={(e) => {
            e.preventDefault();
            if (invalid) return input.current?.focus();
            if (kind === 'minutes') void change(Number(value));
            else void change(null, nextClockTime().getTime());
          }} onKeyDown={(e) => {
            if (e.key === 'Escape') { setCustom(false); trigger.current?.focus(); }
          }}>
            <div className={`${buttonRow} justify-end`}>
              <div role="group" aria-label="Kiểu giữ sáng nhanh">
                <SegmentedControl<'minutes' | 'clock'> value={kind} size="sm" onChange={setKind}
                  options={[{ value: 'minutes', label: 'Số phút' }, { value: 'clock', label: 'Đến giờ' }]} />
              </div>
              <div className={kind === 'minutes' ? 'w-[82px]' : 'w-[140px]'}>
                <TextInput key={kind} ref={input} size="sm" className="font-mono-num" invalid={invalid}
                  aria-describedby={invalid ? id + '-error' : undefined}
                  {...(kind === 'minutes' ? { inputMode: 'numeric', 'aria-label': 'Số phút giữ sáng', value }
                    : { type: 'time', step: 60, 'aria-label': 'Giữ sáng đến giờ', value: time })}
                  onChange={(e) => (kind === 'minutes' ? setValue : setTime)(e.target.value)} />
              </div>
              {kind === 'minutes' ? 'phút' : !invalid && nextClockTime().toDateString() !== new Date().toDateString() && 'ngày mai'}
              <Button type="submit" variant="primary" loading={busy}>Bắt đầu</Button>
            </div>
            {invalid && <p id={id + '-error'} className={`text-right ${errorClass}`}>{kind === 'minutes' ? minutesError : 'Chọn giờ kết thúc.'}</p>}
          </form>
        </Collapsible>
      </div>
      {failure && <p role="alert" className={errorClass}>{failure}</p>}
    </div>
  );
}

const stages = [
  { flag: 'monitorOffEnabled', minutes: 'monitorOffMin', at: 'monitorOffAtMin', name: 'Tắt màn hình' },
  { flag: 'sleepEnabled', minutes: 'sleepAfterMin', at: 'sleepAtMin', name: 'Ngủ' },
  { flag: 'shutdownEnabled', minutes: 'shutdownAfterMin', at: 'shutdownAtMin', name: 'Tắt máy' },
] as const;
type Stage = typeof stages[number];
type ProfileDraft = Pick<StageProfileConfig, Stage['flag']> & Record<Stage['minutes'], number | string>;

function stageConfig(draft: ProfileDraft): StageProfileConfig {
  return {
    ...draft,
    monitorOffMin: Number(draft.monitorOffMin),
    sleepAfterMin: Number(draft.sleepAfterMin),
    shutdownAfterMin: Number(draft.shutdownAfterMin),
  };
}

export function stagePredecessor(stage: Stage['flag'], profile: ProfileDraft) {
  if (stage === 'shutdownEnabled' && profile.sleepEnabled) return 'khi ngủ';
  if (stage !== 'monitorOffEnabled' && profile.monitorOffEnabled) return 'khi tắt màn hình';
  return '';
}

export function stageToggleBlocked(stage: Stage['flag'], profile: ProfileDraft, supported: boolean) {
  if (profile[stage] || supported) return false;
  return (stage === 'sleepEnabled' && profile.shutdownEnabled)
    || (stage === 'shutdownEnabled' && profile.sleepEnabled);
}

function StageTimeline({ config, supported, invalid }: {
  config: StageProfileConfig; supported: boolean; invalid: boolean;
}) {
  const timeline = computeDerivedTimeline(config, supported);
  const skipSleep = !config.sleepEnabled && config.shutdownEnabled;
  const blocked = config.sleepEnabled && config.shutdownEnabled && !supported;
  const first = stages.find(({ at }) => timeline[at] !== null)?.at;
  const nodeClass = 'rounded-[var(--ui-radius-sm)] border border-[var(--border-hairline)] px-2 py-1.5';
  return (
    <section aria-label="Trình tự dự kiến"
      className="min-h-36 space-y-2 rounded-[var(--ui-radius-sm)] border border-[var(--border-hairline)] bg-[var(--bg-subtle)] p-3">
      <div className={buttonRow}>
        <h4 className="text-[13px] font-semibold">Trình tự dự kiến</h4>
        {skipSleep && <span className="rounded-full bg-[var(--bg-hover)] px-2 py-0.5 text-[12px]">Bỏ qua Ngủ</span>}
        {blocked && <span className={stageWarningClass}>Ngủ → Tắt máy bị chặn</span>}
      </div>
      {invalid && <p className={noteClass}>Bản nháp có lỗi. Đang hiển thị cấu hình đã lưu.</p>}
      {config.sleepEnabled && config.shutdownEnabled && supported && (
        <p className={noteClass}>Mốc Tắt máy là giờ hẹn đánh thức. Sau khi xác nhận lần thức, WattPulse chờ 120 giây và kiểm tra an toàn trước khi yêu cầu tắt máy.</p>
      )}
      <p className="sr-only">{skipSleep && 'Bỏ qua bước Ngủ. '}{timeline.relativeSummaryVi}</p>
      <ol aria-hidden="true" className="flex flex-wrap items-center gap-2 text-[12px]">
        <li className={nodeClass}>
          <span className="block font-medium">Không thao tác</span>
          <span className={noteClass}>Mốc 0 phút</span>
        </li>
        {stages.map(({ name, minutes, at }) => {
          const total = timeline[at];
          if (at === 'sleepAtMin' && skipSleep) {
            return <li key={at} className={`${nodeClass} border-dashed text-[var(--text-secondary)]`}>Ngủ · Bỏ qua</li>;
          }
          if (at === 'shutdownAtMin' && blocked) {
            return (
              <li key={at} className={`${nodeClass} border-[var(--accent-warn)]/40 bg-[var(--accent-warn-soft)] text-[var(--accent-warn)]`}>
                <span className="block font-medium">{name}</span>Bị chặn · cần tắt Ngủ
              </li>
            );
          }
          if (total === null) return null;
          return (
            <li key={at} className="flex flex-wrap items-center gap-2">
              <span className="inline-flex items-center gap-1 whitespace-nowrap font-medium text-[var(--accent-energy)]">
                <span className="font-mono-num">{at !== first && '+'}{config[minutes]}</span> phút
                <UiIcon name="arrow.right" size={14} />
              </span>
              <span className={nodeClass}>
                <span className="block font-medium">{name}</span>
                <span className={noteClass}>{at === first ? 'Mốc' : 'Tổng'} <span className="font-mono-num">{total}</span> phút</span>
              </span>
            </li>
          );
        })}
        {!first && <li className={noteClass}>Hồ sơ này không có bước tự động.</li>}
      </ol>
      <p className={noteClass}>Các mốc là dự kiến. Mỗi bước chỉ bắt đầu khi bước trước đã được xác nhận.</p>
    </section>
  );
}

const minutePresets = [5, 10, 15, 30, 60];

function MinutePresets({ name, currentValue, disabled, onPick }: {
  name: string; currentValue: number; disabled: boolean; onPick: (min: number) => void;
}) {
  const [open, setOpen] = useState(false);
  const [focused, setFocused] = useState(0);
  const warning = useContext(WarningActive);
  const unavailable = disabled || warning;
  const anchor = useRef<HTMLButtonElement>(null);
  const choices = useRef<(HTMLButtonElement | null)[]>([]);
  const id = useId();
  const expanded = open && !unavailable;
  useEffect(() => {
    if (unavailable) setOpen(false);
    if (!expanded) return;
    // Wait for the portaled surface to install its outside-focus boundary.
    const frame = requestAnimationFrame(() => choices.current[focused]?.focus({ preventScroll: true }));
    return () => cancelAnimationFrame(frame);
  }, [expanded, focused, unavailable]);
  const close = (restore?: boolean) => {
    setOpen(false);
    if (restore) anchor.current?.focus({ preventScroll: true });
  };
  return (
    <>
      <Button ref={anchor} variant="subtle" size="icon" className="h-9 w-9 min-h-9 min-w-9 justify-self-center"
        disabled={unavailable} aria-label={`Chọn nhanh số phút · ${name}`}
        aria-haspopup="dialog" aria-expanded={expanded} aria-controls={expanded ? id : undefined}
        onClick={() => {
          if (!open) setFocused(Math.max(0, minutePresets.indexOf(currentValue)));
          setOpen(!open);
        }}
        title="Chọn nhanh số phút"><UiIcon name="caret.down" size={14} /></Button>
      <Popover open={expanded} id={id} role="dialog" ariaLabel={`Chọn nhanh (phút) · ${name}`}
        anchorRef={anchor} onClose={close} estimatedHeight={80} width={270} align="right">
        <p className={`px-1 pt-1 ${noteClass}`}>Chọn nhanh (phút)</p>
        <div className="flex flex-wrap justify-center gap-1 p-1" onKeyDown={(event) => {
          const last = minutePresets.length - 1;
          let next: number;
          switch (event.key) {
            case 'ArrowLeft': next = focused === 0 ? last : focused - 1; break;
            case 'ArrowRight': next = focused === last ? 0 : focused + 1; break;
            case 'Home': next = 0; break;
            case 'End': next = last; break;
            default: return;
          }
          event.preventDefault();
          setFocused(next);
        }}>
          {minutePresets.map((min, index) => (
            <ChoiceChip key={min} ref={(node) => { choices.current[index] = node; }} className={chipClass}
              aria-label={`${min} phút`} active={currentValue === min} tabIndex={focused === index ? 0 : -1}
              onFocus={() => setFocused(index)}
              onClick={() => { onPick(min); close(true); }}>{min}</ChoiceChip>
          ))}
        </div>
      </Popover>
    </>
  );
}

const stageWarningClass = 'inline-block rounded-full bg-[var(--accent-warn-soft)] px-2 py-0.5 text-[12px] font-medium text-[var(--accent-warn)]';

export function stageTogglePatch(stage: Pick<Stage, 'flag' | 'minutes'>, enabled: boolean, current: ProfileDraft, saved: StageProfileConfig) {
  const { flag, minutes } = stage;
  return { [flag]: enabled, [minutes]: validIdleMinutes(String(current[minutes])) ? current[minutes] : saved[minutes] };
}

function useSwitchButtonFocus(scope: React.RefObject<HTMLElement | null>) {
  useLayoutEffect(() => {
    // Motion gives the decorative tap target its own tab stop. The enclosing switch owns keyboard focus.
    scope.current?.querySelectorAll('[role="switch"] [aria-hidden="true"][tabindex]').forEach((track) => {
      track.removeAttribute('tabindex');
    });
  });
}

function StageEditor({ saved, draft, onDraft, onApply, capability, saveError, applyPending }: {
  saved: StageProfileConfig;
  draft?: ProfileDraft;
  onDraft: (draft?: ProfileDraft) => void;
  onApply: (profile: StageProfileConfig) => Promise<boolean>;
  capability: SleepToShutdownCapability;
  saveError?: string;
  applyPending?: boolean;
}) {
  const id = useId();
  const form = useRef<HTMLFormElement>(null);
  useSwitchButtonFocus(form);
  const [saving, setSaving] = useState(false);
  const [releasedStage, setReleasedStage] = useState<Stage | null>(null);
  const current = draft ?? saved;
  const invalid = stages.some(({ minutes }) => !validIdleMinutes(String(current[minutes])));
  const conflict = current.sleepEnabled && current.shutdownEnabled && !capability.supported;
  const showCapability = !capability.supported && (current.sleepEnabled || current.shutdownEnabled);
  const preview = invalid ? saved : stageConfig(current);
  const set = (patch: Partial<ProfileDraft>) => {
    setReleasedStage(null);
    onDraft({ ...current, ...patch });
  };
  useLayoutEffect(() => {
    if (releasedStage) {
      form.current?.querySelector<HTMLButtonElement>(`[data-stage="${releasedStage.flag}"] [role="switch"]`)?.focus();
    }
  }, [releasedStage]);

  return (
    <form ref={form} noValidate className="min-w-0 space-y-3" onSubmit={async (event) => {
      event.preventDefault();
      if (saving || applyPending) return;
      if (invalid) {
        event.currentTarget.querySelector<HTMLInputElement>('input[aria-invalid="true"]')?.focus();
        return;
      }
      if (!draft || conflict) return;
      setSaving(true);
      try {
        if (await onApply(preview)) {
          setReleasedStage(null);
          onDraft();
        }
      } finally {
        setSaving(false);
      }
    }}>
      <div className="@container divide-y divide-[var(--border-hairline)]">
        {stages.map((stage) => {
          const { name, flag, minutes } = stage;
          const enabled = current[flag];
          const blocked = stageToggleBlocked(flag, current, capability.supported);
          const blocker = flag === 'shutdownEnabled' ? 'Ngủ' : 'Tắt máy';
          const previous = stagePredecessor(flag, current);
          const skipSleep = flag === 'shutdownEnabled' && !current.sleepEnabled && enabled;
          const inputId = id + minutes;
          const bad = !validIdleMinutes(String(current[minutes]));
          return (
            <div key={flag} data-stage={flag}
              className="grid grid-cols-[40px_minmax(0,1fr)] items-center gap-x-2 gap-y-2 py-2 @[440px]:grid-cols-[40px_minmax(0,1fr)_76px_36px_40px]">
              <Switch size="sm" className="min-h-10 min-w-10 justify-center rounded-[var(--ui-radius-sm)]! disabled:cursor-not-allowed disabled:opacity-100!"
                checked={enabled} disabled={blocked || saving}
                ariaLabel={blocked ? `Bật bước ${name} · Bị chặn, tắt ${blocker} để dùng` : `Bật bước ${name}`}
                onChange={(value) => set(stageTogglePatch(stage, value, current, saved))} />
              <div className="min-w-0">
                <label htmlFor={inputId}
                  className={`block text-[13px] font-medium ${enabled ? 'text-[var(--text-primary)]' : 'text-[var(--text-secondary)]'}`}>
                  {name}
                </label>
                <div id={inputId + '-context'} className={noteClass}>
                  {skipSleep && 'Bỏ qua Ngủ · '}{previous ? `Sau ${previous}` : 'Sau khi không thao tác'}
                  {!enabled && !blocked && ' · Đang tắt'}
                  {blocked && <> <span className={stageWarningClass}>Bị chặn · tắt {blocker} để dùng</span></>}
                </div>
              </div>
              <div className="col-start-2 flex items-center gap-2 @[440px]:contents">
                <TextInput id={inputId} type="text" size="sm" inputMode="numeric" pattern="[0-9]+"
                  className="h-9 w-[76px]! shrink-0 font-mono-num text-right disabled:border-[var(--border-hairline)] disabled:bg-[var(--bg-subtle)] disabled:text-[var(--text-tertiary)] disabled:cursor-not-allowed"
                  disabled={!enabled || saving} value={current[minutes]} invalid={bad}
                  aria-describedby={`${inputId}-unit ${inputId}-context${bad ? ` ${inputId}-error` : ''}`}
                  onChange={(event) => set({ [minutes]: event.target.value })}
                  onKeyDown={(event) => {
                    if (event.key === 'Escape') {
                      event.preventDefault();
                      set({ [minutes]: saved[minutes] });
                    } else if (event.key === 'ArrowUp' || event.key === 'ArrowDown') {
                      event.preventDefault();
                      const step = (event.key === 'ArrowUp' ? 1 : -1) * (event.shiftKey ? 5 : 1);
                      const base = bad ? saved[minutes] : Number(current[minutes]);
                      set({ [minutes]: Math.max(MIN_STAGE_MINUTES, Math.min(MAX_STAGE_MINUTES, base + step)) });
                    }
                  }} />
                <span id={inputId + '-unit'} className={`w-9 shrink-0 ${noteClass}`}>phút</span>
                <MinutePresets name={name} currentValue={Number(current[minutes])} disabled={!enabled || saving}
                  onPick={(min) => set({ [minutes]: min })} />
              </div>
              {bad && <p id={inputId + '-error'} role="alert" className={`col-start-2 col-end-[-1] ${errorClass}`}>{minutesError}</p>}
            </div>
          );
        })}
      </div>
      {showCapability && (
        <div className="space-y-2 rounded-[var(--ui-radius-sm)] border border-[var(--accent-warn)]/40 bg-[var(--accent-warn-soft)] p-3">
          <p className="flex items-start gap-2 text-[12px]">
            <UiIcon name="enterprise.warning" color="var(--accent-warn)" />
            <span>Không thể bật đồng thời Ngủ và Tắt máy. {capability.reasonVi}</span>
          </p>
          <div className={buttonRow}>
            {stages.slice(1).map((stage) => {
              if (!current[stage.flag]) return null;
              const other = stage.flag === 'sleepEnabled' ? stages[2] : stages[1];
              return (
                <Button key={stage.flag} className="max-w-full whitespace-normal!" disabled={saving}
                  onClick={() => {
                    set(stageTogglePatch(stage, false, current, saved));
                    setReleasedStage(other);
                  }}>
                  Tắt bước {stage.name} để {conflict ? 'giữ' : 'mở khóa'} {other.name}
                </Button>
              );
            })}
          </div>
          {!conflict && <p className={noteClass}>Sau khi tắt {current.sleepEnabled ? 'Ngủ, bật bước Tắt máy' : 'Tắt máy, bật bước Ngủ'} ở trên rồi nhấn Áp dụng.</p>}
        </div>
      )}
      <p role="status" className={releasedStage ? noteClass : 'sr-only'}>
        {releasedStage && (current[releasedStage.flag]
          ? `Đã giữ bước ${releasedStage.name} trong bản nháp. Nhấn Áp dụng để lưu.`
          : `Đã mở khóa bước ${releasedStage.name} trong bản nháp. Bật bước này nếu muốn dùng, rồi nhấn Áp dụng.`)}
      </p>
      <StageTimeline config={preview} supported={capability.supported} invalid={invalid} />
      {draft && <div className={`${buttonRow} justify-end`}>
        <span className={`mr-auto ${noteClass}`}>Chưa áp dụng thay đổi</span>
        <Button variant="ghost" disabled={saving} onClick={() => { setReleasedStage(null); onDraft(); }}>Bỏ thay đổi</Button>
        <Button variant="primary" disabled={conflict || applyPending} loading={saving} type="submit">Áp dụng</Button>
      </div>}
      {saveError && <p role="alert" className={errorClass}>{saveError}</p>}
    </form>
  );
}

function GuardSwitches({ policy, onPatch }: { policy: IdleAutomationPolicy; onPatch: UpdateIdle }) {
  const panel = useRef<HTMLDivElement>(null);
  useSwitchButtonFocus(panel);
  return (
    <div ref={panel} className="min-w-0 space-y-3 rounded-[var(--ui-radius-sm)] border border-[var(--border-hairline)] bg-[var(--bg-subtle)] p-3.5">
      <div className={buttonRow}>
        <h4 className="flex items-center gap-1.5 font-semibold"><UiIcon name="shield" />Bảo vệ cho mọi hồ sơ</h4>
        <span className="rounded-full bg-[var(--accent-energy-soft)] px-2 py-0.5 text-[12px] text-[var(--accent-energy)]">Áp dụng ngay</span>
      </div>
      <Switch size="sm" label="Bảo vệ tiến trình Render / AI"
        description="Bật để bảo vệ thêm các tác vụ có thể đang chạy. Tác vụ đã phát hiện và tiến trình Render / AI chuyên dụng luôn được bảo vệ."
        checked={policy.blockOnAmbiguousWorkload} onChange={(blockOnAmbiguousWorkload) => onPatch({ blockOnAmbiguousWorkload })} />
      <Switch size="sm" label="Chặn tự tắt máy khi còn ứng dụng làm việc đang mở"
        description="Giúp tránh mất dữ liệu chưa lưu."
        checked={policy.protectUnsavedWork} onChange={(protectUnsavedWork) => onPatch({ protectUnsavedWork })} />
      <p className={noteClass}>Màn hình vẫn có thể tắt. Khi tác vụ kết thúc, máy sẽ chờ đủ thời gian của bước tiếp theo.</p>
    </div>
  );
}

const weekdays = ['Thứ Hai', 'Thứ Ba', 'Thứ Tư', 'Thứ Năm', 'Thứ Sáu', 'Thứ Bảy', 'Chủ nhật'];
const dayLabel = (iso: number) => iso === 7 ? 'CN' : `T${iso + 1}`;

export function scheduleErrors(schedule: KeepAwakeSchedule) {
  return {
    name: !schedule.name.trim() ? 'Nhập tên lịch.' : '',
    time: parseHhmmMinutes(schedule.startTime) === null || parseHhmmMinutes(schedule.endTime) === null
      ? 'Chọn giờ bắt đầu và kết thúc.'
      : schedule.startTime === schedule.endTime ? 'Giờ kết thúc phải khác giờ bắt đầu.' : '',
    days: !schedule.daysOfWeek.length ? 'Chọn ít nhất một ngày.' : '',
  };
}

function OvernightBadge() {
  return <span className="rounded-full bg-[var(--accent-energy-soft)] px-2 py-0.5 text-[12px] text-[var(--accent-energy)]">Qua đêm</span>;
}

function Schedules({
  items,
  policyEnabled,
  autoOpenDraftNonce,
  onChange,
}: {
  items: KeepAwakeSchedule[];
  policyEnabled: boolean;
  autoOpenDraftNonce?: number;
  onChange: (items: KeepAwakeSchedule[]) => void;
}) {
  const [draft, setDraft] = useState<KeepAwakeSchedule | null>(() =>
    autoOpenDraftNonce && autoOpenDraftNonce > 0 ? createQuickDraftSchedule() : null
  );
  const [deleting, setDeleting] = useState<string | null>(null);
  const [submitted, setSubmitted] = useState(false);
  const [focusNameNonce, setFocusNameNonce] = useState(() =>
    autoOpenDraftNonce && autoOpenDraftNonce > 0 ? 1 : 0
  );
  const trigger = useRef<HTMLButtonElement | null>(null);
  const add = useRef<HTMLButtonElement>(null);
  const nameInputRef = useRef<HTMLInputElement>(null);
  const lastHandledAutoNonce = useRef(autoOpenDraftNonce ?? 0);
  const id = useId();
  const errors = draft && submitted ? scheduleErrors(draft) : null;
  const isEditingExisting = Boolean(draft && items.some((s) => s.id === draft.id));

  const openDraft = (button: HTMLButtonElement | null, item: KeepAwakeSchedule) => {
    trigger.current = button;
    setDeleting(null);
    setSubmitted(false);
    setDraft(item);
    setFocusNameNonce((n) => n + 1);
  };

  useEffect(() => {
    if (!autoOpenDraftNonce || autoOpenDraftNonce === lastHandledAutoNonce.current) return;
    lastHandledAutoNonce.current = autoOpenDraftNonce;
    setDeleting(null);
    setSubmitted(false);
    setDraft((prev) => prev ?? createQuickDraftSchedule());
    setFocusNameNonce((n) => n + 1);
  }, [autoOpenDraftNonce]);

  useEffect(() => {
    if (!draft || focusNameNonce === 0) return;
    const raf = requestAnimationFrame(() => {
      nameInputRef.current?.focus({ preventScroll: true });
    });
    const timer = window.setTimeout(() => {
      if (document.activeElement !== nameInputRef.current) {
        nameInputRef.current?.focus({ preventScroll: true });
      }
    }, 120);
    return () => {
      cancelAnimationFrame(raf);
      window.clearTimeout(timer);
    };
  }, [draft, focusNameNonce]);

  const close = () => {
    setDraft(null);
    setSubmitted(false);
    // Sửa and Thêm khung giờ are disabled until React commits the closed form.
    requestAnimationFrame(() => trigger.current?.focus());
  };
  const commit = (item: KeepAwakeSchedule) => {
    onChange(items.some((s) => s.id === item.id)
      ? items.map((s) => s.id === item.id ? item : s)
      : [...items, item]);
  };
  return (
    <div className="space-y-3">
      {draft ? (
        <form
          className="space-y-3 rounded-[var(--ui-radius-sm)] border border-[var(--accent-energy)]/45 bg-[var(--bg-elevated)] p-3"
          noValidate
          onKeyDown={(e) => { if (e.key === 'Escape') close(); }}
          onSubmit={(e) => {
            e.preventDefault();
            setSubmitted(true);
            const bad = scheduleErrors(draft);
            if (bad.name || bad.time || bad.days) {
              const form = e.currentTarget;
              requestAnimationFrame(() => form.querySelector<HTMLElement>('input[aria-invalid="true"], fieldset[aria-invalid="true"] button')?.focus());
              return;
            }
            commit({ ...draft, name: draft.name.trim() });
            close();
          }}
        >
          <div className="flex flex-wrap items-center justify-between gap-2">
            <span className="text-[13px] font-semibold text-[var(--text-primary)]">
              {isEditingExisting ? 'Chỉnh sửa lịch giữ sáng' : 'Thêm khung giờ giữ sáng'}
            </span>
            {!isEditingExisting && (
              <div className="flex flex-wrap items-center gap-1.5">
                <span className="text-[11px] text-[var(--text-tertiary)]">Mẫu nhanh:</span>
                {TIMETABLE_PRESETS.map((preset) => (
                  <ChoiceChip
                    key={preset.id}
                    size="sm"
                    onClick={() => {
                      setDraft({
                        ...draft,
                        name: preset.name,
                        startTime: preset.startTime,
                        endTime: preset.endTime,
                        daysOfWeek: [...preset.daysOfWeek],
                      });
                      setSubmitted(false);
                    }}
                  >
                    {preset.label}
                  </ChoiceChip>
                ))}
              </div>
            )}
          </div>
          <div className="flex flex-wrap items-end gap-3">
            <label className="min-w-0 flex-1 basis-44 space-y-1">
              <span className={noteClass}>Tên lịch</span>
              <TextInput
                ref={nameInputRef}
                size="sm"
                autoFocus
                placeholder="Học bài, tải game, làm việc…"
                value={draft.name}
                invalid={!!errors?.name}
                aria-describedby={errors?.name ? id + '-name' : undefined}
                onChange={(e) => setDraft({ ...draft, name: e.target.value })}
              />
            </label>
            {(['startTime', 'endTime'] as const).map((field) => (
              <label className="w-[138px] space-y-1" key={field}>
                <span className={noteClass}>{field === 'startTime' ? 'Từ' : 'Đến'}</span>
                <TextInput type="time" size="sm" step={60} className="font-mono-num" value={draft[field]}
                  invalid={!!errors?.time} aria-describedby={errors?.time ? id + '-time' : undefined}
                  onChange={(e) => setDraft({ ...draft, [field]: e.target.value })} />
              </label>
            ))}
            <Switch size="sm" className="min-h-10" labelPosition="right" label="Bật lịch"
              checked={draft.enabled} onChange={(enabled) => setDraft({ ...draft, enabled })} />
          </div>
          {errors?.name && <p id={id + '-name'} className={errorClass}>{errors.name}</p>}
          {errors?.time && <p id={id + '-time'} className={errorClass}>{errors.time}</p>}
          <fieldset aria-invalid={!!errors?.days} aria-describedby={errors?.days ? id + '-days' : undefined}>
            <legend className={`mb-1 ${noteClass}`}>Ngày bắt đầu</legend>
            <div className={buttonRow}>
              {weekdays.map((name, index) => {
                const day = index + 1;
                const active = draft.daysOfWeek.includes(day);
                return (
                  <ChoiceChip key={day} className={`${chipClass} ${active ? 'underline underline-offset-4' : ''}`}
                    aria-label={`${dayLabel(day)} · ${name}`} active={active}
                    onClick={() => setDraft({ ...draft, daysOfWeek: active
                      ? draft.daysOfWeek.filter((d) => d !== day)
                      : [...draft.daysOfWeek, day].sort() })}>{dayLabel(day)}</ChoiceChip>
                );
              })}
              {isCrossMidnightSchedule(draft.startTime, draft.endTime) && <>
                <OvernightBadge /><span className={noteClass}>Lịch kết thúc vào ngày hôm sau.</span>
              </>}
            </div>
            {errors?.days && <p id={id + '-days'} role="alert" className={errorClass}>{errors.days}</p>}
          </fieldset>
          <div className={buttonRow}>
            <Button type="submit" variant="primary">Lưu lịch</Button>
            <Button onClick={close} variant="ghost">Hủy</Button>
          </div>
        </form>
      ) : (
        <div className="flex flex-wrap items-center gap-2">
          <Button
            ref={add}
            leadingIcon="plus"
            variant="subtle"
            size="sm"
            onClick={(e) => openDraft(e.currentTarget, createQuickDraftSchedule())}
          >
            Thêm khung giờ
          </Button>
          {TIMETABLE_PRESETS.map((preset) => (
            <ChoiceChip
              key={preset.id}
              size="sm"
              leadingIcon="plus"
              onClick={(e) => openDraft(e.currentTarget, createDraftFromPreset(preset))}
            >
              {preset.label}
            </ChoiceChip>
          ))}
        </div>
      )}

      <KeepAwakeTimetable
        schedules={items}
        draft={draft}
        policyEnabled={policyEnabled}
        onSelectSchedule={(item, el) => openDraft(el, item)}
        onSelectEmptySlot={(dayIso: IsoWeekday, startHour: number, el: HTMLButtonElement) =>
          openDraft(el, createDraftFromTimetableSlot(dayIso, startHour, 2))
        }
      />

      {!items.length && !draft && (
        <p className={noteClass}>Chưa có lịch giữ sáng. Nhấn trực tiếp lên một ô trống trong thời khóa biểu hoặc chọn mẫu nhanh ở trên để thêm.</p>
      )}
      {items.length > 0 && (
        <div className="divide-y divide-[var(--border-hairline)] border-t border-[var(--border-hairline)] pt-1">
          {items.map((item, idx) => {
            const palette = getTimetableColor(idx);
            return (
              <div key={item.id} className="flex flex-wrap items-center justify-between gap-2 py-2">
                <div className="min-w-0 flex-1 space-y-1">
                  <div className={buttonRow}>
                    <span
                      aria-hidden="true"
                      className="inline-block h-2.5 w-2.5 shrink-0 rounded-full"
                      style={{ backgroundColor: palette.dot, opacity: item.enabled ? 1 : 0.4 }}
                    />
                    <span className={`font-medium [overflow-wrap:anywhere] ${item.enabled ? '' : 'text-[var(--text-secondary)]'}`}>
                      {item.name}
                    </span>
                    <span className="font-mono-num">{item.startTime}–{item.endTime}</span>
                    {isCrossMidnightSchedule(item.startTime, item.endTime) && <OvernightBadge />}
                  </div>
                  <div className={noteClass}>{item.daysOfWeek.map(dayLabel).join(' · ')}</div>
                </div>
                {deleting === item.id ? (
                  <div className={buttonRow}>
                    <span className="[overflow-wrap:anywhere]">Xóa lịch {item.name}?</span>
                    <Button autoFocus onClick={() => { setDeleting(null); requestAnimationFrame(() => document.getElementById(id + item.id)?.focus()); }}>Giữ lại</Button>
                    <Button variant="danger" onClick={() => {
                      onChange(items.filter((s) => s.id !== item.id));
                      setDeleting(null);
                      add.current?.focus();
                    }}>Xóa</Button>
                  </div>
                ) : (
                  <div className={buttonRow}>
                    <Switch size="sm" className={chipClass} ariaLabel={`Bật lịch ${item.name}`}
                      disabled={draft?.id === item.id} checked={item.enabled} onChange={(enabled) => commit({ ...item, enabled })} />
                    <Button disabled={!!draft} aria-label={`Sửa lịch ${item.name}`} onClick={(e) => openDraft(e.currentTarget, item)}>Sửa</Button>
                    <Button id={id + item.id} disabled={!!draft} variant="ghost" size="icon" aria-label={`Xóa lịch ${item.name}`}
                      onClick={() => setDeleting(item.id)}><UiIcon name="trash" /></Button>
                  </div>
                )}
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}

const catalog: [string, string][] = [
  ['opera', 'Opera GX'], ['spotify', 'Spotify'], ['chrome', 'Google Chrome'], ['msedge', 'Microsoft Edge'],
  ['vlc', 'VLC'], ['powerpnt', 'PowerPoint'], ['soffice', 'LibreOffice'],
];

type AppSources = {
  apps: AppLiveMetric[];
  icons: HistoryPayload['appIcons'];
};

export function mediaEvidence(sample: AppMediaActivitySample) {
  const signals: string[] = [];
  if (sample.audioActive && sample.audioPeak > AUDIO_PEAK_THRESHOLD) {
    signals.push(sample.audioMuted ? 'Có tín hiệu âm thanh · đầu ra tắt tiếng hoặc chưa xác nhận' : 'Đang phát âm thanh');
  }
  if (sample.windowVisible && sample.gsmtcPlaying && sample.gsmtcIsVideo) {
    signals.push('Video GSMTC');
  } else if (sample.windowVisible && sample.videoDecodeAttributed && sample.videoDecodePct >= VIDEO_DECODE_THRESHOLD_PCT) {
    signals.push('Đang giải mã video');
  } else if (sample.windowVisible && sample.gsmtcPlaying) {
    signals.push('Đang phát · chưa xác nhận video');
  }
  if (sample.windowVisible && sample.isPresentationWindow) signals.push('Đang trình chiếu');
  return signals.join(' · ') || (sample.windowVisible ? 'Chưa ghi nhận phát' : 'Thu nhỏ / Không phát');
}

function appChoices(apps: AppLiveMetric[]) {
  const choices = new Map<string, CanonicalAppIdentity>();
  for (const app of apps) {
    const appKey = app.appKey.trim().toLowerCase();
    if (!appKey || ['windows-system', 'wattpulse', 'explorer'].includes(appKey)) continue;
    choices.set(appKey, { appKey, name: app.name, exeName: app.exeName });
  }
  for (const [appKey, name] of catalog) {
    if (!choices.has(appKey)) choices.set(appKey, { appKey, name, exeName: appKey + '.exe' });
  }
  return choices;
}

function AppPicker({ apps, icons, used, onAdd, label }: AppSources & {
  used: string[];
  onAdd: (choice: CanonicalAppIdentity) => void;
  label: string;
}) {
  const [key, setKey] = useState('');
  const [custom, setCustom] = useState('');
  // Freeze ordering while navigating the list, even when the next telemetry tick reshuffles apps.
  const [frozen, setFrozen] = useState<ReturnType<typeof appChoices> | null>(null);
  const choices = frozen ?? appChoices(apps);
  const [picked, setPicked] = useState<CanonicalAppIdentity>();
  if (picked && !choices.has(picked.appKey) && !frozen) choices.set(picked.appKey, picked);
  const id = useId();
  const reduced = useReducedMotion();
  const warning = useContext(WarningActive);
  const isCustom = key === ':custom';
  const normalized = isCustom && !/[\\/:*?"<>|]/.test(custom)
    ? canonicalizeAppIdentity(custom) : null;
  const app = isCustom && normalized?.appKey
    ? choices.get(custom.trim().toLowerCase()) ?? choices.get(normalized.appKey) ?? normalized
    : picked;
  const error = app?.appKey && used.some((k) => k.toLowerCase() === app.appKey)
    ? 'Ứng dụng này đã có quy tắc.'
    : isCustom && (!app?.appKey || ['windows-system', 'wattpulse', 'explorer'].includes(app.appKey))
      ? 'Nhập mã ứng dụng hoặc tên tệp .exe, không nhập đường dẫn.' : '';
  const images = new Map(apps.map((a) => [a.appKey.toLowerCase(), a.iconBase64]));
  return (
    <div className="space-y-1.5">
      <div className={buttonRow}>
        <div className="w-[252px] max-w-full" onFocus={() => setFrozen(choices)} onBlur={() => setFrozen(null)}>
          <Select<string> key={String(warning)} disabled={warning} className="w-full" size="sm" ariaLabel="Chọn ứng dụng" maxHeight={280}
            motionPreset={reduced ? 'none' : 'snappy'} value={key}
            options={[
              { value: '', label: 'Chọn ứng dụng…' },
              ...Array.from(choices.values(), (a) => ({
                value: a.appKey, label: a.name,
                icon: <AppIcon size="sm" src={icons[a.appKey] ?? images.get(a.appKey)} />,
              })),
              { value: ':custom', label: 'Nhập tên tệp .exe', icon: 'plus' },
            ]}
            onChange={(value) => { setKey(value); setPicked(choices.get(value)); setCustom(''); }} />
        </div>
        {isCustom && <div className="w-[220px] max-w-full">
          <TextInput size="sm" placeholder="Ví dụ: player.exe" aria-label="Mã ứng dụng hoặc tên tệp .exe"
            value={custom} invalid={!!custom && !!error} aria-describedby={error && custom ? id : undefined}
            onChange={(e) => setCustom(e.target.value)} />
        </div>}
        <Button leadingIcon="plus" disabled={!app?.appKey || !!error} onClick={() => {
          if (!app || error) return;
          onAdd(app);
          setKey('');
          setPicked(undefined);
          setCustom('');
        }}>{label}</Button>
      </div>
      {error && (!isCustom || custom) && <p id={id} role="status" className={errorClass}>{error}</p>}
    </div>
  );
}

const triggers = [
  ['allowAudio', 'Âm thanh'], ['allowVideo', 'Video'], ['allowPresentation', 'Trình chiếu'],
] as const;

function AppRules({ apps, icons, rules, live, onChange }: AppSources & {
  rules: KeepAwakeAppRule[];
  live: LiveIdle;
  onChange: (rules: KeepAwakeAppRule[]) => void;
}) {
  const [invalidKey, setInvalidKey] = useState('');
  const add = ({ appKey, name, exeName }: CanonicalAppIdentity) => {
    const presentation = ['powerpnt', 'soffice'].includes(appKey);
    onChange([...rules, {
      appKey, name, exeHint: exeName, enabled: true,
      allowAudio: !presentation, allowVideo: !presentation && appKey !== 'spotify', allowPresentation: presentation,
    }]);
  };
  return (
    <>
      <p className={noteClass}>Chọn tín hiệu giữ sáng cho từng ứng dụng. Các quy tắc này độc lập với bảo vệ khỏi giảm tải.</p>
      <p className={noteClass}>Video tắt tiếng giải mã bằng phần mềm cần tín hiệu xác nhận từ ứng dụng. Nếu chưa được nhận diện, dùng Giữ sáng nhanh hoặc đặt lịch giữ sáng.</p>
      <AppPicker apps={apps} icons={icons} used={rules.map((r) => r.appKey)} onAdd={add} label="Thêm ứng dụng" />
      {!rules.length && <p className={noteClass}>Chưa có ứng dụng giữ sáng.</p>}
      <div className="divide-y divide-[var(--border-hairline)]">
        {rules.map((rule) => {
          const key = rule.appKey.toLowerCase();
          const app = apps.find((a) => a.appKey.toLowerCase() === key);
          const sample = live?.observedMediaApps.find((s) => s.appKey.toLowerCase() === key);
          const blocking = rule.enabled && live?.displayBlockers.some((b) => b.appKey?.toLowerCase() === key);
          const update = (next: KeepAwakeAppRule) => {
            if (next.enabled && !triggers.some(([flag]) => next[flag])) {
              setInvalidKey(key);
              return;
            }
            setInvalidKey('');
            onChange(rules.map((r) => r === rule ? next : r));
          };
          return (
            <div key={key} className="space-y-1 py-2.5">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex min-w-0 flex-1 basis-48 items-center gap-2">
                  <AppIcon src={icons[key] ?? app?.iconBase64} size="sm" />
                  <div className="space-y-1 [overflow-wrap:anywhere]">
                    <div className="font-medium">{rule.name || key}</div>
                    <span className={`inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-[12px] ${blocking
                      ? 'bg-[var(--accent-cost-soft)] text-[var(--accent-cost)]'
                      : 'bg-[var(--bg-subtle)] text-[var(--text-secondary)]'}`}>
                      {blocking && <UiIcon name="check.circle" size={13} />}
                      {blocking && 'Giữ sáng · '}{sample ? mediaEvidence(sample) : app || !live ? 'Chưa có dữ liệu' : 'Chưa chạy'}
                    </span>
                  </div>
                </div>
                <div role="group" aria-label={`Giữ sáng khi dùng ${rule.name}`} className={buttonRow}>
                  {triggers.map(([flag, label]) => (
                    <ChoiceChip key={flag} size="sm" active={rule[flag]} leadingIcon={rule[flag] ? 'check' : 'plus'}
                      onClick={() => update({ ...rule, [flag]: !rule[flag] })}>{label}</ChoiceChip>
                  ))}
                  <Switch size="sm" ariaLabel={`Giữ sáng với ${rule.name}`} className={chipClass}
                    checked={rule.enabled} onChange={(enabled) => update({ ...rule, enabled })} />
                  <Button size="icon" variant="ghost" aria-label={`Xóa quy tắc ${rule.name}`}
                    onClick={() => onChange(rules.filter((r) => r !== rule))}><UiIcon name="trash" /></Button>
                </div>
              </div>
              {invalidKey === key && <p role="alert" className={errorClass}>Chọn ít nhất một điều kiện hoặc tắt quy tắc.</p>}
            </div>
          );
        })}
      </div>
    </>
  );
}

function AppOverrides({ apps, icons, items, capability, onChange }: AppSources & {
  items: AppStageOverride[];
  capability: SleepToShutdownCapability;
  onChange: (overrides: AppStageOverride[]) => Promise<boolean>;
}) {
  const [edit, setEdit] = useState('');
  const [drafts, setDrafts] = useState<Map<string, ProfileDraft>>(new Map());
  const [saving, setSaving] = useState(false);
  const pending = useRef(false);
  const saveOverrides = async (overrides: AppStageOverride[]) => {
    if (pending.current) return false;
    pending.current = true;
    setSaving(true);
    try {
      return await onChange(overrides);
    } finally {
      pending.current = false;
      setSaving(false);
    }
  };
  const changeDraft = (key: string, draft?: ProfileDraft) => setDrafts((previous) => {
    if (!draft && previous.get(key) !== drafts.get(key)) return previous;
    const next = new Map(previous);
    if (draft) next.set(key, draft);
    else next.delete(key);
    return next;
  });
  return (
    <IdleDisclosure title="Ghi đè theo ứng dụng" icon="sliders" summary={items.length + ' quy tắc'}>
      <p className={noteClass}>Quy tắc riêng được ưu tiên trước hồ sơ và chế độ nguồn. Bảo vệ tác vụ vẫn có hiệu lực.</p>
      <AppPicker apps={apps} icons={icons} used={items.map((item) => item.appKey)}
        label="Thêm ghi đè" onAdd={async ({ appKey, name }) => {
          // A new override is inert until the user explicitly applies it.
          if (!await saveOverrides([...items, { appKey, name, enabled: false, profile: { ...DEFAULT_STAGE_PROFILE_CONFIG } }])) return;
          setEdit(appKey);
          changeDraft(appKey, { ...DEFAULT_STAGE_PROFILE_CONFIG });
        }} />
      {items.map((item) => {
        const update = (patch: Partial<AppStageOverride>) => saveOverrides(items.map((o) => o === item ? { ...item, ...patch } : o));
        const conflict = item.profile.sleepEnabled && item.profile.shutdownEnabled && !capability.supported;
        return (
          <div key={item.appKey} className="space-y-2">
            <div className={buttonRow}>
              <AppIcon size="sm" src={icons[item.appKey] ?? apps.find((a) => a.appKey === item.appKey)?.iconBase64} />
              <span className="mr-auto font-medium [overflow-wrap:anywhere]">{item.name}</span>
              <Switch size="sm" className={chipClass} ariaLabel={`Bật ghi đè ${item.name}`}
                disabled={saving || (conflict && !item.enabled)} checked={item.enabled} onChange={(enabled) => update({ enabled })} />
              <Button aria-expanded={edit === item.appKey} aria-label={`Chỉnh ghi đè ${item.name}`}
                onClick={() => setEdit(edit === item.appKey ? '' : item.appKey)}>Chỉnh</Button>
              <Button variant="ghost" disabled={saving} aria-label={`Dùng lại hồ sơ cho ${item.name}`} onClick={async () => {
                if (await saveOverrides(items.filter((o) => o !== item))) changeDraft(item.appKey);
              }}>Dùng lại hồ sơ</Button>
            </div>
            {conflict && <p className={noteClass}>{capability.reasonVi}</p>}
            {edit === item.appKey && <>
              {!item.enabled && <p className={noteClass}>Áp dụng sẽ bật ghi đè cho {item.name}.</p>}
              <StageEditor saved={item.profile} draft={drafts.get(item.appKey)} applyPending={saving}
                onDraft={(draft) => changeDraft(item.appKey, draft)} capability={capability}
                onApply={(profile) => update({ profile, enabled: true })} />
            </>}
          </div>
        );
      })}
    </IdleDisclosure>
  );
}

function IdleDiagnostics({ policy, live, onPatch }: { policy: IdleAutomationPolicy; live: LiveIdle; onPatch: UpdateIdle }) {
  const [confirm, setConfirm] = useState(false);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState('');
  const [result, setResult] = useState<{ time: string; status: IdleAutomationLiveStatus }>();
  const inspect = async () => {
    setBusy(true);
    setFailure('');
    try {
      const status = await window.wattpulse?.runIdleRuleDiagnostic?.();
      if (!status) {
        setFailure('Chẩn đoán chưa khả dụng trong phiên này.');
        return;
      }
      setResult({ time: new Date().toLocaleTimeString('vi-VN'), status });
    } catch {
      setFailure('Không thể chẩn đoán quy tắc. Hãy thử lại.');
    } finally {
      setBusy(false);
    }
  };
  const unavailable = 'Chưa có dữ liệu';
  const capability = live?.sleepToShutdownCapability;
  const pending = live?.pendingCountdown;
  const action = pending?.action ?? live?.nextAction;
  const actions = { monitor_off: 'Tắt màn hình', sleep: 'Ngủ', shutdown: 'Tắt máy' };
  const blockerList = (list: IdleAutomationLiveStatus['systemBlockers'] | undefined) =>
    list ? list.map((b) => b.detailVi).join(' · ') || 'Không có' : unavailable;
  const rows: [string, ReactNode][] = [
    ['Hồ sơ áp dụng', live?.activeProfileLabel ?? unavailable],
    ['Không thao tác (hiệu dụng)', live ? `${live.effectiveDisplayIdleSec} giây` : unavailable],
    ['Tay cầm', 'Trên Windows, thao tác XInput được tính vào thời gian không thao tác. Không hiển thị trạng thái kết nối riêng.'],
    ['Màn hình', live ? describeIdlePolicyHeadlineVi(live) : unavailable],
    ['Âm thanh / Video / Trình chiếu', live?.observedMediaApps.length
      ? live.observedMediaApps.map((sample) => <div key={sample.appKey}>{sample.name} · {mediaEvidence(sample)}</div>) : unavailable],
    ['Lịch đang chạy', live ? live.displayBlockers.filter((b) => b.kind === 'schedule').map((b) => b.labelVi).join(' · ') || 'Không có' : unavailable],
    ['Lý do giữ sáng', blockerList(live?.displayBlockers)],
    ['Lý do hoãn Ngủ / Tắt máy', blockerList(live?.systemBlockers)],
    ['Ngủ và hẹn giờ đánh thức', capability
      ? (capability.code === 'supported_s3_rtc' ? 'S3 · ' : capability.code === 'unsupported_modern_standby_s0ix' ? 'S0ix · ' : '') + capability.reasonVi
      : unavailable],
    ['Bước tiếp theo', action ? actions[action] : live ? 'Không có' : unavailable],
  ];
  if (action === 'shutdown') rows.push(['Lệnh dự kiến', <code className="font-mono-num select-text">{NONFORCED_SHUTDOWN_COMMAND_PREVIEW}</code>]);
  if (live?.lastDryRunEventVi) rows.push(['Diễn tập gần nhất', live.lastDryRunEventVi]);
  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <Switch label="Chế độ diễn tập" description="Không phát lệnh Ngủ hoặc Tắt máy thật." labelPosition="right"
          checked={policy.dryRun} onChange={(enabled) => enabled ? onPatch({ dryRun: true }) : setConfirm(true)} />
        <Button loading={busy} onClick={inspect} leadingIcon="pulse">Thử quy tắc</Button>
      </div>
      {confirm && policy.dryRun && (
        <div className={buttonRow}>
          <span>Tắt diễn tập? Các bước Ngủ và Tắt máy đã bật có thể chạy thật.</span>
          <Button onClick={() => setConfirm(false)}>Giữ diễn tập</Button>
          <Button variant="danger" onClick={() => { setConfirm(false); onPatch({ dryRun: false }); }}>Tắt diễn tập</Button>
        </div>
      )}
      {failure && <p role="alert" className={errorClass}>{failure}</p>}
      {result && <p role="status" className={noteClass}>Kết quả lúc {result.time} · {result.status.activeProfileLabel} · {describeIdlePolicyHeadlineVi(result.status)}</p>}
      <dl className="grid grid-cols-1 gap-x-4 gap-y-2 text-[12px] min-[720px]:grid-cols-[minmax(9rem,0.4fr)_minmax(0,1fr)]">
        {rows.map(([name, value]) => (
          <div className="contents" key={name}>
            <dt className="text-[var(--text-secondary)]">{name}</dt>
            <dd className="[overflow-wrap:anywhere]">{value}</dd>
          </div>
        ))}
      </dl>
    </>
  );
}

const orcaPowerLabels: Record<OrcaPowerStatus, string> = {
  off: 'Đang tắt',
  starting: 'Đang xác nhận hoạt động của Orca…',
  idle: 'Chưa thấy lượt chạy đủ điều kiện',
  holding: 'Windows đã nhận yêu cầu giữ máy thức',
  battery: 'Tạm dừng khi dùng pin hoặc chưa xác nhận nguồn điện',
  unavailable: 'Chưa đọc được Orca cục bộ. Windows tiếp tục dùng bộ hẹn giờ của gói điện.',
  requestFailed: 'Windows chưa chấp nhận yêu cầu giữ máy thức',
};

function OrcaPowerSettings({ policy, live, onPatch, activePowerPlan }: {
  policy: IdleAutomationPolicy; live: LiveIdle; onPatch: UpdateIdle; activePowerPlan?: string;
}) {
  const [timers, setTimers] = useState<WindowsIdleTimers | null>(null);
  const [settingsError, setSettingsError] = useState(false);
  const status = live?.orcaPowerStatus;
  const enabled = policy.keepSystemAwakeForOrca;
  const supported = status !== undefined;
  useEffect(() => {
    const read = window.wattpulse?.readWindowsIdleTimers;
    if (!supported || !enabled || !read) return;
    setTimers(null);
    let cancelled = false;
    let inFlight = false;
    const refresh = async () => {
      if (inFlight || document.hidden) return;
      inFlight = true;
      const next = await read().catch(() => null);
      inFlight = false;
      if (!cancelled) setTimers(next);
    };
    void refresh();
    const interval = window.setInterval(refresh, 8_000);
    window.addEventListener('focus', refresh);
    return () => {
      cancelled = true;
      window.clearInterval(interval);
      window.removeEventListener('focus', refresh);
    };
  }, [supported, enabled, activePowerPlan]);
  if (!supported) return null;
  const timeout = (seconds: number | null) => seconds === null ? 'Không đọc được' : seconds === 0 ? 'Không bao giờ' : formatDurationVi(seconds);
  const openSettings = async () => {
    const opened = await window.wattpulse?.openWindowsPowerSettings?.().catch(() => false);
    setSettingsError(!opened);
  };
  return (
    <div className="space-y-1.5">
      <Switch size="sm" className="min-h-10" label="Giữ máy thức khi Orca đang chạy tác vụ" labelPosition="right"
        checked={enabled} onChange={(keepSystemAwakeForOrca) => onPatch({ keepSystemAwakeForOrca })} />
      <p className={noteClass}>Khi cắm điện, bảo vệ lượt Codex và Antigravity trong Orca cục bộ, kể cả lúc chờ API. Màn hình vẫn có thể tắt. Lượt chạy cần cập nhật trạng thái trong vòng 15 phút.</p>
      <p className={noteClass}>Khi bật, Windows quản lý việc tự ngủ. WattPulse tạm dừng các bước Ngủ và Tắt máy trong hồ sơ. Tắt tùy chọn này để dùng lại các bước đã lưu.</p>
      {enabled && <>
        <p role="status" className={noteClass}>{!policy.enabled || policy.dryRun ? 'Bật tự động nghỉ và thoát chế độ diễn tập để bảo vệ tác vụ.' : orcaPowerLabels[status]}</p>
        {timers ? (
          <div className={noteClass}>
            <p>Gói điện đang dùng · {timers.scheme || 'Không đọc được'}</p>
            <dl className="grid grid-cols-[minmax(0,1fr)_auto] gap-x-3 gap-y-1">
              <dt>Tắt màn hình · Cắm điện</dt><dd>{timeout(timers.ac.displaySec)}</dd>
              <dt>Ngủ thông thường · Cắm điện</dt><dd>{timeout(timers.ac.normalSleepSec)}</dd>
              <dt>Ngủ lại sau lần đánh thức tự động · Cắm điện</dt><dd>{timeout(timers.ac.unattendedSleepSec)}</dd>
            </dl>
            {timers.ac.normalSleepSec === 0 && <p>Chọn thời gian ngủ khi cắm điện trong Windows để máy tự ngủ sau khi nghỉ. Gói điện này đang đặt Không bao giờ.</p>}
            {timers.acSystemRequired === false && <p>Gói điện đang dùng có thể bỏ qua yêu cầu giữ máy thức.</p>}
          </div>
        ) : <p className={noteClass}>Chưa đọc được bộ hẹn giờ Windows.</p>}
        <Button onClick={openSettings}>Mở cài đặt nguồn Windows</Button>
        {settingsError && <p role="alert" className={errorClass}>Không mở được Cài đặt nguồn Windows.</p>}
      </>}
    </div>
  );
}

function IdlePolicySection({
  policy,
  live,
  activePowerPlan,
  capability,
  apps,
  icons,
  onPatch,
  saveError,
  sectionRef,
  editorRef,
  editorOpen,
  onToggleEditor,
  schedulesRef,
  schedulesOpen,
  onToggleSchedules,
  scheduleAutoDraftNonce,
}: AppSources & {
  policy: IdleAutomationPolicy;
  live: LiveIdle;
  activePowerPlan?: string;
  capability: SleepToShutdownCapability;
  onPatch: UpdateIdle;
  saveError: string;
  sectionRef: React.RefObject<HTMLDivElement | null>;
  editorRef: React.RefObject<HTMLButtonElement | null>;
  editorOpen: boolean;
  onToggleEditor: () => void;
  schedulesRef: React.RefObject<HTMLButtonElement | null>;
  schedulesOpen: boolean;
  onToggleSchedules: () => void;
  scheduleAutoDraftNonce: number;
}) {
  const [selected, setSelected] = useState<ProfileId | null>(null);
  const [drafts, setDrafts] = useState<Partial<Record<ProfileId, ProfileDraft>>>({});
  const [savedCustom, setSavedCustom] = useState(false);
  const [savingProfile, setSavingProfile] = useState(false);
  const reduced = useReducedMotion();
  const active = live?.activeProfileId;
  const editing = selected ?? (active && active !== 'app-override' ? active : 'default');
  useEffect(() => {
    // Opening via the top rail also pins the editor while the active workload changes.
    if (editorOpen && !selected) setSelected(editing);
  }, [editorOpen, selected, editing]);
  const windowsManagesSleep = policy.keepSystemAwakeForOrca && live?.orcaPowerStatus !== undefined;
  const unsupported = (config: StageProfileConfig) => !windowsManagesSleep && !capability.supported && config.sleepEnabled && config.shutdownEnabled;
  const profileConflicts = profiles.filter(({ value }) => unsupported(policy.profiles[value])).map((p) => p.label);
  const overrideConflicts = policy.appOverrides.filter((o) => o.enabled && unsupported(o.profile)).map((o) => o.name);
  const conflicts = [...profileConflicts, ...overrideConflicts];
  const dirty = Object.values(drafts).some(Boolean);
  const weeklySummary = computeWeeklyKeepAwakeMinutes(policy.schedules);
  const scheduleSummaryText =
    weeklySummary.totalScheduleCount === 0
      ? '0 khung giờ · TKB tuần'
      : weeklySummary.totalUniqueMinutes > 0
        ? `${weeklySummary.totalScheduleCount} khung giờ · ${formatTimetableDurationVi(weeklySummary.totalUniqueMinutes)}/tuần`
        : `${weeklySummary.totalScheduleCount} khung giờ`;
  const enableCustom = (useCustomPolicy: boolean) => {
    setSavedCustom(false);
    onPatch({ useCustomPolicy });
  };
  return (
    <div ref={sectionRef} className="scroll-mt-4">
    <SurfaceCard padding="md" className="min-w-0">
      <WarningActive value={!!live?.pendingCountdown}>
        <UiScope vars={idleVars} className="space-y-3">
          <QuickAwake policy={policy} onPatch={onPatch} />
          {capability.code === 'unsupported_display_off_confirmation' && !policy.dryRun && (
            <p role="status" className={noteClass}>{capability.reasonVi}</p>
          )}
          <div className="flex flex-wrap items-center gap-x-6 gap-y-1">
            <Switch size="sm" className="min-h-10" label="Bật tự động nghỉ" labelPosition="right"
              checked={policy.enabled} onChange={(enabled) => onPatch({ enabled })}
              disabled={!policy.enabled && (overrideConflicts.length > 0 || (policy.useCustomPolicy && profileConflicts.length > 0))} />
            <Switch size="sm" className="min-h-10" label="Dùng hồ sơ tùy chỉnh" labelPosition="right"
              checked={policy.useCustomPolicy} onChange={enableCustom} disabled={!policy.useCustomPolicy && profileConflicts.length > 0} />
            <span className={`ml-auto inline-flex items-center gap-1.5 [overflow-wrap:anywhere] ${noteClass}`}>
              {policy.enabled && live && <UiIcon name="check.circle" color="var(--accent-cost)" size={15} />}
              {!policy.enabled ? 'Tự động nghỉ đang tắt' : live ? `Hồ sơ đang dùng · ${live.activeProfileLabel}` : 'Đang chờ dữ liệu…'}
            </span>
          </div>
          {!policy.enabled && <p className={noteClass}>Bật tự động nghỉ để dùng bộ đếm và các quy tắc giữ sáng.</p>}
          <div>
            <Switch size="sm" className="min-h-10" label="Giữ máy thức khi xử lý cục bộ" labelPosition="right"
              checked={policy.keepSystemAwakeForCompute}
              onChange={(keepSystemAwakeForCompute) => onPatch({ keepSystemAwakeForCompute })} />
            <p className={noteClass}>Trên Windows, tính năng này trì hoãn chế độ ngủ do không thao tác khi phát hiện một số tác vụ AI hoặc render đang xử lý trên máy. Màn hình vẫn có thể tắt. Tính năng chỉ chạy khi bật tự động nghỉ và tắt chế độ diễn tập.</p>
            {policy.enabled && !policy.dryRun && policy.keepSystemAwakeForCompute && live?.systemKeepAwakeActive &&
              <p className={noteClass}>WattPulse đang yêu cầu Windows giữ máy thức.</p>}
          </div>
          <OrcaPowerSettings policy={policy} live={live} onPatch={onPatch} activePowerPlan={activePowerPlan} />
          {!!conflicts.length && <p role="status" className={errorClass}>
            Không thể kết hợp Ngủ và Tắt máy · {conflicts.join(', ')}. {capability.reasonVi}
          </p>}
          {savedCustom && !policy.useCustomPolicy && <div role="status" className={buttonRow}>
            <span>Hồ sơ đã lưu chưa được áp dụng. Bật Dùng hồ sơ tùy chỉnh để sử dụng.</span>
            <Button disabled={!!profileConflicts.length} onClick={() => enableCustom(true)}>Bật hồ sơ tùy chỉnh</Button>
          </div>}
          <IdleDisclosure title="Chỉnh hồ sơ" icon="sliders" open={editorOpen} triggerRef={editorRef} onToggle={onToggleEditor}
            summary={dirty ? 'Chưa áp dụng thay đổi' : !editorOpen && policy.enabled ? live?.derivedTimeline.relativeSummaryVi : undefined}>
            <div className={buttonRow}>
              <span className={noteClass}>Hồ sơ đang chỉnh</span>
              <div role="group" aria-label="Chỉnh hồ sơ">
                <SegmentedControl<ProfileId> id="idle-profile" size="sm" value={editing} onChange={setSelected}
                  motionPreset={reduced ? 'none' : 'smooth'}
                  options={profiles.map((p) => ({
                    ...p,
                    icon: drafts[p.value] ? <>
                      <span aria-hidden="true" className="size-1.5 shrink-0 rounded-full bg-[var(--accent-warn)]" />
                      <span className="sr-only">Chưa áp dụng</span>
                    </> : undefined,
                  }))} />
              </div>
              {policy.enabled && policy.useCustomPolicy && active === editing && (
                <span className="rounded-full bg-[var(--accent-cost-soft)] px-2 py-0.5 text-[12px] text-[var(--accent-cost)]">Đang dùng</span>
              )}
            </div>
            {!policy.useCustomPolicy && <p className={noteClass}>Bật Dùng hồ sơ tùy chỉnh để sử dụng các bước đã lưu.</p>}
            <div data-idle-profile-editor className="grid grid-cols-1 items-start gap-6 min-[1230px]:grid-cols-[minmax(0,1.2fr)_minmax(0,1fr)]">
              <StageEditor key={editing} saved={policy.profiles[editing]} capability={capability}
                draft={drafts[editing]} saveError={saveError} applyPending={savingProfile}
                onDraft={(draft) => setDrafts((previous) => {
                  if (!draft && previous[editing] !== drafts[editing]) return previous;
                  return { ...previous, [editing]: draft };
                })}
                onApply={async (config) => {
                  const targetProfile = editing;
                  setSavingProfile(true);
                  try {
                    const ok = await onPatch({ profiles: { ...policy.profiles, [targetProfile]: config } });
                    if (ok) setSavedCustom(!policy.useCustomPolicy);
                    return ok;
                  } finally {
                    setSavingProfile(false);
                  }
                }} />
              <GuardSwitches policy={policy} onPatch={onPatch} />
            </div>
            <AppOverrides apps={apps} icons={icons} items={policy.appOverrides} capability={capability}
              onChange={(appOverrides) => onPatch({ appOverrides })} />
          </IdleDisclosure>
          {!editorOpen && saveError && <p role="alert" className={errorClass}>{saveError}</p>}
          <p className={noteClass}>Khi video, nhạc, trình chiếu hoặc khung giờ giữ sáng kết thúc, bộ đếm sẽ bắt đầu lại từ đầu. Màn hình sẽ không tắt đột ngột.</p>
          <IdleDisclosure
            title="Lịch giữ sáng · TKB tuần"
            icon="timeframe.daily"
            open={schedulesOpen}
            triggerRef={schedulesRef}
            onToggle={onToggleSchedules}
            summary={scheduleSummaryText}
          >
            <Schedules
              items={policy.schedules}
              policyEnabled={policy.enabled}
              autoOpenDraftNonce={scheduleAutoDraftNonce}
              onChange={(schedules) => onPatch({ schedules })}
            />
          </IdleDisclosure>
          <IdleDisclosure title="Ứng dụng giữ sáng" icon="nav.apps" summary={policy.keepAwakeApps.length + ' ứng dụng'}>
            <AppRules apps={apps} icons={icons} rules={policy.keepAwakeApps} live={live} onChange={(keepAwakeApps) => onPatch({ keepAwakeApps })} />
          </IdleDisclosure>
          <IdleDisclosure title="Chẩn đoán quy tắc & diễn tập" icon="pulse"
            summary={live?.dryRunActive ? 'Đang diễn tập' : policy.dryRun ? 'Chờ xác nhận diễn tập' : 'Xem tín hiệu'}>
            <IdleDiagnostics policy={policy} live={live} onPatch={onPatch} />
          </IdleDisclosure>
        </UiScope>
      </WarningActive>
    </SurfaceCard>
    </div>
  );
}

function ProgressRow({ label, value, detail, percentage }: {
  label: string;
  value: string;
  detail?: string;
  percentage: number | null;
}) {
  const pct = percentage ?? 0;
  const color = pct >= 100 ? 'var(--accent-danger)' : pct >= 80 ? 'var(--accent-warn)' : 'var(--accent-energy)';
  return (
    <div className="space-y-1.5">
      <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
        <span className="font-medium">{label}</span>
        <span className="font-mono-num">
          {value}
          {percentage !== null && <strong style={{ color }} className="ml-3">{Math.round(pct)}%</strong>}
        </span>
      </div>
      {percentage !== null && <ProgressBar value={pct} color={color} size="sm" />}
      {detail && <div className="text-[12px] text-[var(--text-secondary)]">{detail}</div>}
    </div>
  );
}

export function PowerBudgetView({
  snapshot,
  history,
  settings,
  onUpdateSettings,
  focusIntent,
  onConsumeFocusIntent,
}: PowerBudgetViewProps) {
  const [applyingMode, setApplyingMode] = useState<PowerModeId | null>(null);
  const [busyApp, setBusyApp] = useState<string | null>(null);
  const [modeError, setModeError] = useState('');
  const [idleSaveError, setIdleSaveError] = useState('');
  const [appError, setAppError] = useState('');
  const [alertFeedback, setAlertFeedback] = useState('');
  const [alertBusy, setAlertBusy] = useState(false);
  const [priorityAppsOpen, setPriorityAppsOpen] = useState(false);
  const [editorOpen, setEditorOpen] = useState(() => focusIntent?.target === 'idle-profile');
  const [schedulesOpen, setSchedulesOpen] = useState(() => focusIntent?.target === 'keep-awake-schedule');
  const [scheduleAutoDraftNonce, setScheduleAutoDraftNonce] = useState(() =>
    focusIntent?.target === 'keep-awake-schedule' ? focusIntent.nonce : 0
  );
  const idleSectionRef = useRef<HTMLDivElement>(null);
  const editorRef = useRef<HTMLButtonElement>(null);
  const schedulesRef = useRef<HTMLButtonElement>(null);
  const inspectProfile = () => {
    setEditorOpen(true);
    requestAnimationFrame(() => {
      editorRef.current?.focus({ preventScroll: true });
      editorRef.current?.scrollIntoView({ block: 'center' });
    });
  };

  useEffect(() => {
    if (!focusIntent) return;
    if (focusIntent.target === 'keep-awake-schedule') {
      setSchedulesOpen(true);
      setScheduleAutoDraftNonce(focusIntent.nonce);
      const raf = requestAnimationFrame(() => {
        (idleSectionRef.current ?? schedulesRef.current)?.scrollIntoView({
          behavior: 'smooth',
          block: 'start',
        });
      });
      onConsumeFocusIntent?.();
      return () => cancelAnimationFrame(raf);
    }
    if (focusIntent.target === 'idle-profile') {
      setEditorOpen(true);
      const raf = requestAnimationFrame(() => {
        (idleSectionRef.current ?? editorRef.current)?.scrollIntoView({
          behavior: 'smooth',
          block: 'start',
        });
        const stageInput = idleSectionRef.current?.querySelector<HTMLInputElement>(
          '[data-idle-profile-editor] input[inputmode="numeric"]:not(:disabled)'
        );
        (stageInput ?? editorRef.current)?.focus({ preventScroll: true });
        onConsumeFocusIntent?.();
      });
      return () => cancelAnimationFrame(raf);
    }
  }, [focusIntent, onConsumeFocusIntent]);

  const pa = settings.powerAutomation ?? DEFAULT_POWER_AUTOMATION;
  const budgetCfg = settings.budget ?? DEFAULT_BUDGET_SETTINGS;
  const auto = snapshot?.automation;
  const idlePolicy = normalizeIdlePolicy(pa.idlePolicy, pa);
  const liveIdle = auto?.idleStatus;
  const capability = liveIdle?.sleepToShutdownCapability ?? DEFAULT_SLEEP_TO_SHUTDOWN_CAPABILITY;
  const billingCycle = getCurrentBillingCycle(new Date(), settings.billingStartDay);
  const budget = snapshot?.budget ?? computeBudgetProgress({
    monthSpentKwh: snapshot?.monthKwh ?? 0,
    monthSpentVnd: snapshot?.monthCostVnd ?? 0,
    todaySpentKwh: snapshot?.todayKwh ?? 0,
    todaySpentVnd: snapshot?.todayCostVnd ?? 0,
    todayActiveSec: snapshot?.todayActiveSec ?? 0,
    settings,
  });

  const updatePowerAuto = (patch: Partial<PowerAutomationSettings>) => {
    onUpdateSettings({ powerAutomation: { ...pa, ...patch } });
  };
  const updateIdlePolicy = async (patch: Partial<IdleAutomationPolicy>): Promise<boolean> => {
    setIdleSaveError('');
    const bridge = window.wattpulse;
    try {
      if (bridge) {
        // The native settings handler deep-merges patches and publishes the saved settings.
        await bridge.updateSettings({ powerAutomation: { idlePolicy: patch } } as Partial<AppSettings>);
      } else {
        await updatePowerAuto({ idlePolicy: { ...idlePolicy, ...patch } });
      }
      return true;
    } catch {
      setIdleSaveError('Không lưu được quy tắc tự động nghỉ. Vui lòng thử lại.');
      return false;
    }
  };
  const updateBudget = (patch: Partial<BudgetSettings>) => {
    onUpdateSettings({ budget: { ...budgetCfg, ...patch } });
  };

  const handleSelectMode = async (mode: PowerModeId) => {
    setApplyingMode(mode);
    setModeError('');
    try {
      // The native command both applies the plan and emits the updated settings.
      if (!window.wattpulse) return updatePowerAuto({ activeMode: mode });
      const result = await window.wattpulse.applyPowerMode(mode);
      if (!result.ok) setModeError('Không thể áp dụng chế độ đã chọn.');
    } catch {
      setModeError('Không thể đổi chế độ nguồn. Hãy thử lại.');
    } finally {
      setApplyingMode(null);
    }
  };

  const turnOffMonitor = async () => {
    setModeError('');
    try {
      const result = await window.wattpulse?.triggerMonitorOff();
      if (!result?.ok) setModeError('Không thể tắt màn hình lúc này.');
    } catch {
      setModeError('Không thể tắt màn hình lúc này.');
    }
  };

  const handleApp = async (appKey: string, action: 'eco' | 'freeze' | 'restore' | 'protect') => {
    setBusyApp(appKey);
    setAppError('');
    try {
      if (action === 'protect') {
        if (!await window.wattpulse?.toggleProtectApp(appKey)) setAppError('Không thể đổi trạng thái bảo vệ.');
      } else {
        const result = await window.wattpulse?.mitigateApp(appKey, action);
        if (!result?.ok) setAppError('Không thể điều chỉnh ứng dụng. Kiểm tra xem ứng dụng còn chạy không.');
      }
    } catch {
      setAppError('Không thể áp dụng thay đổi cho ứng dụng này.');
    } finally {
      setBusyApp(null);
    }
  };

  const handleAlert = async (action: 'test' | 'dismiss' | 'restore', id?: string) => {
    setAlertBusy(true);
    setAlertFeedback('');
    try {
      if (action === 'test') {
        const result = await window.wattpulse?.sendTestNotification();
        setAlertFeedback(result?.ok ? 'Đã gửi thông báo thử.' : 'Không thể gửi thông báo thử.');
      } else if (action === 'restore') {
        const saved = await window.wattpulse?.restoreDismissedAlerts();
        setAlertFeedback(saved ? 'Đã bật lại các cảnh báo.' : 'Không thể bật lại cảnh báo.');
      } else if (id) {
        const saved = await window.wattpulse?.dismissAlert(id);
        setAlertFeedback(saved ? 'Đã tắt lời nhắc.' : 'Không thể tắt lời nhắc.');
      }
    } catch {
      setAlertFeedback('Không thể cập nhật thông báo. Hãy thử lại.');
    } finally {
      setAlertBusy(false);
    }
  };

  const wasteApps = auto?.detectedWasteApps ?? [];
  const activeAlerts = auto?.activeAlerts ?? [];
  const dismissedAlertCount = budgetCfg.dismissedAlertIds?.length ?? 0;
  const supportedRates = auto?.supportedRefreshRates?.filter((rate) => rate >= 48) ?? [];
  const maxHz = supportedRates.length ? Math.max(...supportedRates) : null;
  const effectiveMode: PowerModeId = auto?.effectiveMode ?? pa.activeMode;
  const isAutoBoosted = Boolean(auto?.gameBoostActive) && effectiveMode !== pa.activeMode;
  const boostBadgeLabel = auto?.boostReason ? `Auto-Boost · ${auto.boostReason}` : 'Auto-Boost';
  const profile = getPowerModeProfile(pa.activeMode);
  const useKwh = budgetCfg.monthlyGoalType === 'kwh';
  const customBoostKeys = pa.customBoostAppKeys ?? [];
  const runningApps = new Map((snapshot?.apps ?? [])
    .filter((app) => !['windows-system', 'wattpulse', 'explorer'].includes(app.appKey))
    .map((app) => [app.appKey.toLowerCase(), app.name]));
  // Pinned apps must stay removable when closed or outside the top eight.
  const boostKeys = new Set([...Array.from(runningApps.keys()).slice(0, 8), ...customBoostKeys.map((k) => k.toLowerCase())]);
  const boostKeyList = Array.from(boostKeys);
  const pinnedBoostCount = boostKeyList.filter((key) =>
    customBoostKeys.some((k) => k.toLowerCase() === key)
  ).length;
  const shouldCollapseBoostApps = boostKeyList.length > 5;

  const handleToggleBoostApp = (key: string, pinned: boolean) => {
    const next = pinned
      ? customBoostKeys.filter((k) => k.toLowerCase() !== key)
      : [...customBoostKeys, key];
    updatePowerAuto({ customBoostAppKeys: next });
  };

  return (
    <div className="space-y-5 pb-6 text-[13px] [&_button]:scroll-mt-28 [&_input]:scroll-mt-28">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h1 className="text-[24px] font-semibold tracking-tight">Tiết kiệm & hạn mức</h1>
        <div className="flex flex-wrap items-center gap-3">
          {auto && (
            <div className="flex flex-wrap items-center gap-2 text-[12px] text-[var(--text-secondary)]">
              {auto.gameBoostActive && (
                <span
                  className="inline-flex items-center gap-1 rounded-full bg-[var(--accent-energy-soft)] px-2.5 py-0.5 text-[11.5px] font-semibold text-[var(--accent-energy)] whitespace-nowrap"
                  title={`Đang tạm chuyển sang ${getPowerModeProfile(effectiveMode).name} (${boostBadgeLabel})`}
                >
                  <UiIcon name="mode.freedom" size={12} weight="fill" />
                  {boostBadgeLabel}
                </span>
              )}
              <span className="whitespace-nowrap">
                {{ high: 'High Performance', saver: 'Power Saver', balanced: 'Balanced' }[auto.activePowerPlan]}
                {auto.currentRefreshHz > 0 && ` · ${auto.currentRefreshHz} Hz`}
              </span>
            </div>
          )}
          <Button
            variant="secondary"
            size="sm"
            leadingIcon="hw.monitor"
            onClick={turnOffMonitor}
            title={`Tắt màn hình và giữ máy chạy${snapshot && snapshot.displayWatts > 5 ? ` (khoảng ${formatWatts(snapshot.displayWatts, 0)})` : ''}`}
          >
            Tắt màn hình
          </Button>
        </div>
      </div>

      <IdleStatusRail live={liveIdle} onInspect={inspectProfile} />

      <SurfaceCard padding="md" className="space-y-4">
        <div className="flex flex-wrap items-baseline justify-between gap-2">
          <div className="flex flex-wrap items-center gap-2">
            <h2 className="text-[16px] font-semibold">Chế độ nguồn</h2>
            {isAutoBoosted && (
              <span className="text-[12px] text-[var(--text-secondary)]">
                Đang áp dụng <strong className="text-[var(--text-primary)]">{getPowerModeProfile(effectiveMode).name}</strong> · Đã lưu{' '}
                <strong className="text-[var(--accent-energy)]">{profile.name}</strong>
              </span>
            )}
          </div>
          <p className="text-[12px] text-[var(--text-secondary)]">
            Dự toán mỗi tháng so với Tự do khi dùng {settings.assumedDailyHoursForForecast || 8} giờ/ngày
          </p>
        </div>
        <div className="grid grid-cols-2 min-[970px]:grid-cols-4 gap-2.5">
          {POWER_MODES.map((m) => {
            const selected = pa.activeMode === m.id;
            const isEffective = effectiveMode === m.id;
            const row = getHudMascot('standard', m.id, '').row;
            const targetHz =
              pa.allowRefreshRateSwitch && supportedRates.length > 1
                ? resolveModeTargetHz(m.id, supportedRates)
                : null;
            const [low, high] = m.estSavingsWatts.map((watts) => Math.round(estimateMonthlyVndForWatts(
              watts, settings.assumedDailyHoursForForecast || 8, snapshot?.monthKwh ?? 0, settings, billingCycle.daysInCycle
            )));
            return (
              <button
                key={m.id}
                data-activity={row}
                type="button"
                disabled={applyingMode !== null}
                aria-pressed={selected}
                onClick={() => handleSelectMode(m.id)}
                className={`flex min-w-0 cursor-pointer flex-col justify-between gap-3 rounded-[6px] border p-3 text-left transition-colors ${
                  isEffective
                    ? 'border-[var(--pixel-accent)] bg-[var(--pixel-soft)]'
                    : selected
                      ? 'border-[var(--pixel-line)] bg-[var(--bg-subtle)] hover:bg-[var(--bg-hover)]'
                      : 'border-[var(--border-hairline)] hover:border-[var(--pixel-line)] hover:bg-[var(--bg-hover)]'
                }`}
              >
                <div className="w-full space-y-2">
                  <ActivityArt row={row} animate={false} />
                  <div className="flex w-full items-center gap-1.5 min-w-0">
                    <span className="shrink-0 text-[var(--pixel-accent)]"><ActivityIcon row={row} /></span>
                    <span className="truncate text-[14px] font-semibold text-[var(--text-primary)]">
                      {m.name}
                    </span>
                    {isEffective && (
                      <UiIcon
                        name="check.circle"
                        size={17}
                        weight="fill"
                        color="var(--pixel-accent)"
                        className="ml-auto shrink-0"
                      />
                    )}
                  </div>

                  {isAutoBoosted && (isEffective || selected) && (
                    <div>
                      <span
                        className={`inline-flex items-center rounded-sm px-1.5 py-0.5 text-[10.5px] font-semibold ${
                          isEffective
                            ? 'bg-[var(--pixel-soft)] text-[var(--pixel-accent)]'
                            : 'bg-[var(--bg-elevated)] border border-[var(--border-strong)] text-[var(--text-secondary)]'
                        }`}
                      >
                        {isEffective ? 'Đang áp dụng · Auto-Boost' : 'Đã chọn'}
                      </span>
                    </div>
                  )}

                  <div className="space-y-0.5 text-[12px] leading-snug text-[var(--text-secondary)]">
                    <div className="flex flex-wrap items-center gap-x-1.5">
                      <span>
                        {m.vampireThresholdW && pa.autoSaverEnabled
                          ? `${m.id === 'ultra' || pa.autoSaverAction === 'freeze' ? 'Tạm dừng' : 'Giảm tải'} từ ${m.vampireThresholdW} W`
                          : 'Không tự giảm tải'}
                      </span>
                    </div>
                    <div>
                      {idlePolicy.useCustomPolicy
                        ? 'Theo hồ sơ tùy chỉnh'
                        : `Mặc định · ${m.afkMonitorOffMin ? `${m.afkMonitorOffMin} phút` : 'Tắt'}`}
                    </div>
                    <div className="pt-0.5 text-[11px] text-[var(--text-tertiary)] flex flex-wrap items-center gap-x-1">
                      <span className="truncate">{m.windowsPlanLabel}</span>
                      {targetHz !== null && (
                        <>
                          <span>·</span>
                          <span className="font-mono-num whitespace-nowrap">{targetHz} Hz</span>
                        </>
                      )}
                    </div>
                  </div>
                </div>

                <div className="mt-auto border-t border-[var(--border-hairline)] pt-2">
                  <div className="text-[10.5px] text-[var(--text-tertiary)]">
                    {isAutoBoosted && selected
                      ? 'Chọn lại để hủy Auto-Boost'
                      : high > 0
                        ? 'Dự toán tiết kiệm / tháng'
                        : 'Mốc so sánh'}
                  </div>
                  <div
                    className={`mt-0.5 text-[12.5px] font-semibold font-mono-num whitespace-nowrap ${
                      high > 0 ? 'text-[var(--accent-cost)]' : 'text-[var(--text-secondary)]'
                    }`}
                  >
                    {applyingMode === m.id
                      ? 'Đang áp dụng…'
                      : high > 0
                        ? `${low.toLocaleString('vi-VN')}–${formatVnd(high)}`
                        : 'Mức tham chiếu'}
                  </div>
                </div>
              </button>
            );
          })}
        </div>
        {modeError && <div role="alert" className="text-[var(--accent-danger)]">{modeError}</div>}

        <div className="grid grid-cols-1 gap-x-8 gap-y-4 border-t border-[var(--border-hairline)] pt-4 md:grid-cols-2">
          <Switch
            label="Auto-Boost"
            description="Tạm chuyển sang Tự do khi chơi game hoặc chạy tác vụ đã chọn."
            checked={pa.autoGameBoost}
            onChange={(autoGameBoost) => updatePowerAuto({ autoGameBoost })}
          />
          <Switch
            label="Tự đổi tần số quét"
            description={
              maxHz && supportedRates.length > 1
                ? `Điều chỉnh theo chế độ, tối đa ${maxHz} Hz.`
                : maxHz
                  ? `Màn hình hiện chỉ hỗ trợ ${maxHz} Hz.`
                  : 'Chưa có thông tin tần số quét.'
            }
            checked={pa.allowRefreshRateSwitch}
            onChange={(allowRefreshRateSwitch) => updatePowerAuto({ allowRefreshRateSwitch })}
          />
          <Switch
            label="Tự giảm tải ứng dụng nền"
            description={
              profile.vampireThresholdW
                ? `${pa.autoSaverAction === 'freeze' || profile.id === 'ultra' ? 'Tạm dừng' : 'Bật EcoQoS cho'} ứng dụng dùng từ ${profile.vampireThresholdW} W trong 22 giây.`
                : 'Không áp dụng trong chế độ Tự do.'
            }
            checked={pa.autoSaverEnabled}
            onChange={(autoSaverEnabled) => updatePowerAuto({ autoSaverEnabled })}
          />
          {idlePolicy.useCustomPolicy ? (
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="min-w-0 flex-1 [overflow-wrap:anywhere]">
                <div className="font-medium">Hồ sơ nghỉ · {liveIdle?.activeProfileLabel || 'Đang chờ dữ liệu…'}</div>
                <div className={noteClass}>{idlePolicy.enabled ? liveIdle?.derivedTimeline.relativeSummaryVi : 'Tự động nghỉ đang tắt'}</div>
              </div>
              <Button size="sm" leadingIcon="sliders" onClick={inspectProfile}>Chỉnh hồ sơ</Button>
            </div>
          ) : (
            <Switch
              label="Tự tắt màn hình"
              description={!idlePolicy.enabled ? 'Bật tự động nghỉ để sử dụng.' : profile.afkMonitorOffMin
                ? `Sau ${profile.afkMonitorOffMin} phút không thao tác trong chế độ ${profile.name}.`
                : 'Không áp dụng trong chế độ Tự do.'}
              checked={pa.autoMonitorOffEnabled}
              onChange={(autoMonitorOffEnabled) => updatePowerAuto({ autoMonitorOffEnabled })}
            />
          )}
        </div>

        {pa.autoGameBoost && (
          <div className="space-y-2.5 border-t border-[var(--border-hairline)] pt-4">
            <div className="flex flex-wrap items-center gap-2">
              <span className="mr-1 text-[12px] text-[var(--text-secondary)]">Auto-Boost ngoài trò chơi</span>
              {[
                { label: 'Dựng phim và render', active: pa.autoBoostRender ?? true, onClick: () => updatePowerAuto({ autoBoostRender: !(pa.autoBoostRender ?? true) }) },
                { label: 'Video toàn màn hình', active: pa.autoBoostVideo ?? true, onClick: () => updatePowerAuto({ autoBoostVideo: !(pa.autoBoostVideo ?? true) }) },
              ].map((chip) => (
                <ChoiceChip
                  key={chip.label}
                  active={chip.active}
                  leadingIcon={chip.active ? 'check' : 'plus'}
                  onClick={chip.onClick}
                >
                  {chip.label}
                </ChoiceChip>
              ))}
            </div>
            {boostKeyList.length > 0 && (
              <div className="space-y-2">
                {shouldCollapseBoostApps ? (
                  <>
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <span className="text-[12px] text-[var(--text-secondary)]">
                        Ứng dụng ưu tiên{' '}
                        <span className="font-mono-num text-[var(--text-tertiary)]">
                          ({pinnedBoostCount > 0 ? `${pinnedBoostCount} đã chọn · ` : ''}{boostKeyList.length} gợi ý)
                        </span>
                      </span>
                      <Button
                        variant="ghost"
                        size="xs"
                        aria-expanded={priorityAppsOpen}
                        onClick={() => setPriorityAppsOpen((v) => !v)}
                        trailingIcon={
                          <UiIcon
                            name="caret.down"
                            size={12}
                            weight="bold"
                            rotate={priorityAppsOpen ? 180 : 0}
                          />
                        }
                      >
                        {priorityAppsOpen ? 'Thu gọn' : `Xem danh sách (${boostKeyList.length})`}
                      </Button>
                    </div>
                    <Collapsible open={priorityAppsOpen}>
                      <div className="flex flex-wrap items-center gap-1.5 pt-1">
                        {boostKeyList.map((key) => {
                          const pinned = customBoostKeys.some((k) => k.toLowerCase() === key);
                          return (
                            <ChoiceChip
                              key={key}
                              active={pinned}
                              leadingIcon={pinned ? 'check' : 'plus'}
                              onClick={() => handleToggleBoostApp(key, pinned)}
                              className="max-w-full"
                            >
                              <span className="truncate">{runningApps.get(key) ?? key}</span>
                            </ChoiceChip>
                          );
                        })}
                      </div>
                    </Collapsible>
                  </>
                ) : (
                  <div className="flex flex-wrap items-center gap-1.5">
                    <span className="mr-1 text-[12px] text-[var(--text-secondary)]">Ứng dụng ưu tiên</span>
                    {boostKeyList.map((key) => {
                      const pinned = customBoostKeys.some((k) => k.toLowerCase() === key);
                      return (
                        <ChoiceChip
                          key={key}
                          active={pinned}
                          leadingIcon={pinned ? 'check' : 'plus'}
                          onClick={() => handleToggleBoostApp(key, pinned)}
                          className="max-w-full"
                        >
                          <span className="truncate">{runningApps.get(key) ?? key}</span>
                        </ChoiceChip>
                      );
                    })}
                  </div>
                )}
              </div>
            )}
          </div>
        )}
      </SurfaceCard>

      <WakeScheduleCard />

      <IdlePolicySection
        policy={idlePolicy}
        live={liveIdle}
        activePowerPlan={auto?.activePowerPlan}
        capability={capability}
        apps={snapshot?.apps ?? []}
        icons={history.appIcons}
        sectionRef={idleSectionRef}
        editorRef={editorRef}
        editorOpen={editorOpen}
        onToggleEditor={() => setEditorOpen(!editorOpen)}
        schedulesRef={schedulesRef}
        schedulesOpen={schedulesOpen}
        onToggleSchedules={() => setSchedulesOpen(!schedulesOpen)}
        scheduleAutoDraftNonce={scheduleAutoDraftNonce}
        onPatch={updateIdlePolicy}
        saveError={idleSaveError}
      />

      <div className="grid grid-cols-1 items-start gap-5 min-[1230px]:grid-cols-[1.2fr_1fr]">
        <SurfaceCard padding="md" className="min-w-0 space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <h2 className="text-[16px] font-semibold">Hạn mức sử dụng</h2>
            <span className="text-[12px] text-[var(--text-secondary)]">
              {billingCycle.shortLabel} · {billingCycle.daysInCycle} ngày
            </span>
          </div>

          <ProgressRow label="Hôm nay" percentage={budget.todayPct}
            value={`${formatVnd(budget.todaySpentVnd)} / ${formatVnd(budget.dailyCapVnd)}`}
            detail={`${formatKwh(budget.todaySpentKwh)} / ${formatKwh(budget.dailyCapKwh)}`} />
          <ProgressRow label="Kỳ này" percentage={budget.monthPct}
            value={`${formatVnd(budget.monthSpentVnd)} / ${formatVnd(budget.monthlyGoalVnd)}`}
            detail={`${formatKwh(budget.monthSpentKwh)} / ${formatKwh(budget.monthlyGoalKwh)}`} />
          <ProgressRow label="Thời gian bật máy hôm nay"
            percentage={budgetCfg.dailyTimeCapEnabled ? budget.todayTimePct : null}
            value={formatDurationVi(budget.todayActiveSec) + (budgetCfg.dailyTimeCapEnabled ? ` / ${budgetCfg.dailyTimeCapHours.toLocaleString('vi-VN')} giờ` : '')} />

          {budget.nextTierLabel && budget.kwhToNextTier != null && (
            <div className="text-[12px] text-[var(--text-secondary)]">
              Còn <strong className="text-[var(--text-primary)]">{formatKwh(budget.kwhToNextTier)}</strong> đến {budget.nextTierLabel}
              {budget.nextTierRateVnd != null && ` · ${formatVnd(budget.nextTierRateVnd)}/kWh`}
            </div>
          )}

          <div className="space-y-3 border-t border-[var(--border-hairline)] pt-4">
            <div className="flex items-center justify-between gap-3">
              <span className="font-medium">Mục tiêu tháng</span>
              <SegmentedControl<'vnd' | 'kwh'> id="goal-unit" size="sm" value={budgetCfg.monthlyGoalType}
                onChange={(monthlyGoalType) => updateBudget({ monthlyGoalType })}
                options={[{ value: 'vnd', label: 'Tiền điện' }, { value: 'kwh', label: 'kWh' }]} />
            </div>
            <label className="flex items-center gap-4">
              <input type="range" min={useKwh ? 10 : 30000} max={useKwh ? 250 : 600000} step={useKwh ? 5 : 10000}
                aria-label={useKwh ? 'Mục tiêu tháng theo kWh' : 'Mục tiêu tiền điện tháng'}
                aria-valuetext={useKwh ? `${budgetCfg.monthlyGoalKwh} kWh` : formatVnd(budgetCfg.monthlyGoalVnd)}
                value={useKwh ? budgetCfg.monthlyGoalKwh : budgetCfg.monthlyGoalVnd}
                onChange={(e) => updateBudget(useKwh ? { monthlyGoalKwh: Number(e.target.value) } : { monthlyGoalVnd: Number(e.target.value) })}
                className="min-w-0 flex-1 cursor-pointer accent-[var(--accent-energy)]" />
              <span className="font-mono-num font-semibold text-[var(--accent-energy)]">
                {useKwh ? `${budgetCfg.monthlyGoalKwh} kWh` : formatVnd(budgetCfg.monthlyGoalVnd)}
              </span>
            </label>

            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="font-medium">Chia hạn mức ngày</span>
              <SegmentedControl<'adaptive' | 'even'> id="cap-strategy" size="sm" value={budgetCfg.dailyCapStrategy}
                onChange={(dailyCapStrategy) => updateBudget({ dailyCapStrategy })}
                options={[{ value: 'adaptive', label: 'Tự cân đối' }, { value: 'even', label: 'Chia đều' }]} />
            </div>
            <p className="text-[12px] text-[var(--text-secondary)]">
              {budgetCfg.dailyCapStrategy === 'adaptive'
                ? 'Chia phần ngân sách còn lại cho số ngày còn lại trong kỳ.'
                : 'Mỗi ngày có cùng hạn mức trong suốt kỳ tính điện.'}
            </p>
            <Switch
              size="sm"
              label="Giới hạn thời gian bật máy"
              checked={budgetCfg.dailyTimeCapEnabled}
              onChange={(dailyTimeCapEnabled) => updateBudget({ dailyTimeCapEnabled })}
            />
            {budgetCfg.dailyTimeCapEnabled && (
              <label className="flex items-center gap-4">
                <input type="range" min={1} max={20} step={0.5} value={budgetCfg.dailyTimeCapHours}
                  aria-label="Số giờ bật máy mỗi ngày" aria-valuetext={`${budgetCfg.dailyTimeCapHours.toLocaleString('vi-VN')} giờ`}
                  onChange={(e) => updateBudget({ dailyTimeCapHours: Number(e.target.value) })}
                  className="min-w-0 flex-1 cursor-pointer accent-[var(--accent-energy)]" />
                <span className="font-mono-num font-semibold text-[var(--accent-energy)]">
                  {budgetCfg.dailyTimeCapHours.toLocaleString('vi-VN')} giờ/ngày
                </span>
              </label>
            )}
          </div>

          <div className="space-y-3 border-t border-[var(--border-hairline)] pt-4">
            <div className="flex items-center justify-between gap-3">
              <h3 className="font-semibold">Thông báo WattPulse</h3>
              <Button variant="secondary" size="sm" leadingIcon="bell" disabled={alertBusy} onClick={() => handleAlert('test')}>
                Gửi thử
              </Button>
            </div>
            <p className={noteClass}>Bảng mascot hiện tạm thời và không lưu trong Trung tâm thông báo Windows. Dùng phím Tab để đến nút Tắt lời nhắc của cảnh báo đang hoạt động bên dưới.</p>
            <div className="grid grid-cols-1 gap-x-6 gap-y-3 sm:grid-cols-2">
              <Switch
                size="sm"
                label="Bật thông báo"
                checked={budgetCfg.notifyEnabled}
                onChange={(notifyEnabled) => updateBudget({ notifyEnabled })}
              />
              <Switch
                size="sm"
                label="Báo mức 80% và 100% ngày"
                checked={budgetCfg.notifyDaily80 && budgetCfg.notifyDaily100}
                onChange={(next) => updateBudget({ notifyDaily80: next, notifyDaily100: next })}
              />
              <Switch
                size="sm"
                label="Báo hạn mức tháng và bậc EVN"
                checked={budgetCfg.notifyMonthlyAndTier}
                onChange={(notifyMonthlyAndTier) => updateBudget({ notifyMonthlyAndTier })}
              />
              <Switch
                size="sm"
                label="Tự bật Tiết kiệm khi hết hạn mức ngày"
                checked={budgetCfg.autoEcoOnDailyCap}
                onChange={(autoEcoOnDailyCap) => updateBudget({ autoEcoOnDailyCap })}
              />
            </div>
            {budgetCfg.autoEcoOnDailyCap && !budgetCfg.notifyDaily100 && (
              <p className="text-[12px] text-[var(--cat-peripheral)]">Bật báo hạn mức ngày để tự chuyển sang Tiết kiệm.</p>
            )}
            <p className="text-[12px] text-[var(--text-secondary)]">
              Chế độ {profile.name} nhắc lại sau {profile.notifyRepeatWarningMin} phút
              {profile.notifyRepeatCriticalMin !== profile.notifyRepeatWarningMin && `, sau ${profile.notifyRepeatCriticalMin} phút khi vượt hạn mức`}.
            </p>

            {activeAlerts.map((alert) => (
              <div key={alert.id} className="flex flex-wrap items-center justify-between gap-2 rounded-lg bg-[var(--bg-subtle)] p-3">
                <div className="min-w-0">
                  <div className="font-medium">{alert.title}</div>
                  <div className="mt-1 break-words text-[13px]">{alert.body}</div>
                  <div className="mt-1 text-[12px] text-[var(--text-secondary)]">
                    Nhắc mỗi {alert.reminderIntervalMin} phút · Đã gửi {alert.sendCount} lần
                  </div>
                </div>
                <Button variant="secondary" size="sm" aria-label={`Tắt lời nhắc · ${alert.title}`} disabled={alertBusy} onClick={() => handleAlert('dismiss', alert.id)}>
                  Tắt lời nhắc
                </Button>
              </div>
            ))}
            {dismissedAlertCount > 0 && (
              <div className="flex flex-wrap items-center justify-between gap-2 text-[12px]">
                <span>Đã tắt {dismissedAlertCount} cảnh báo</span>
                <Button variant="secondary" size="sm" disabled={alertBusy} onClick={() => handleAlert('restore')}>
                  Bật lại tất cả
                </Button>
              </div>
            )}
            {alertFeedback && <p role="status" className="text-[12px] text-[var(--text-secondary)]">{alertFeedback}</p>}
          </div>
        </SurfaceCard>

        <div className="min-w-0 space-y-5">
          <SurfaceCard padding="md" className="space-y-4">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <h2 className="text-[16px] font-semibold">Ứng dụng chạy nền</h2>
              <SegmentedControl<'eco' | 'freeze'> id="auto-saver-action" size="sm" value={pa.autoSaverAction}
                onChange={(autoSaverAction) => updatePowerAuto({ autoSaverAction })}
                options={[{ value: 'eco', label: 'EcoQoS' }, { value: 'freeze', label: 'Tạm dừng' }]} />
            </div>
            <p className="text-[12px] text-[var(--text-secondary)]">
              EcoQoS giảm mức ưu tiên của tiến trình. Chế độ Siêu tiết kiệm luôn dùng Tạm dừng khi tự giảm tải.
            </p>
            <div className="grid grid-cols-2 gap-3 border-y border-[var(--border-hairline)] py-3 text-[12px] text-[var(--text-secondary)]">
              <div>
                Tiết kiệm hôm nay (ước tính)
                <div className="mt-1 text-[13px] font-semibold font-tabular text-[var(--accent-cost)]">
                  {auto ? `${Math.round(auto.estimatedSavedWhToday ?? 0)} Wh · ${formatVnd(auto.estimatedSavedVndToday)}` : 'Chưa có dữ liệu'}
                </div>
              </div>
              <div>
                Điện dùng khi vắng mặt
                <div className="mt-1 text-[13px] font-semibold font-tabular text-[var(--text-primary)]">
                  {auto ? `${Math.round(auto.afkWasteWhToday ?? 0)} Wh · ${formatVnd(auto.afkWasteVndToday)}` : 'Chưa có dữ liệu'}
                </div>
              </div>
            </div>

            {wasteApps.length === 0 ? (
              <p className="text-[12px] text-[var(--text-secondary)]">
                {auto ? 'Không có ứng dụng nền nào dùng từ 6 W.' : 'Đang chờ dữ liệu từ cảm biến…'}
              </p>
            ) : (
              <div className="divide-y divide-[var(--border-hairline)]">
                {wasteApps.map((app) => {
                  const appIcon = history.appIcons[app.appKey] ?? app.iconBase64;
                  const locked = isAppProtected(app.appKey, []);
                  return (
                    <div key={app.appKey} className="flex flex-wrap items-center justify-between gap-2 py-2.5">
                      <div className="flex min-w-0 flex-1 items-center gap-2.5">
                        <AppIcon src={appIcon} size="sm" />
                        <div className="min-w-0">
                          <div className="truncate font-medium" title={app.name}>{app.name}</div>
                          <div className="text-[12px] text-[var(--text-secondary)]">
                            {app.mitigation === 'frozen' ? 'Tạm dừng' : formatWatts(app.liveWatts)} · ~{formatVnd(app.monthlyVndImpact, true)}/tháng
                            {app.mitigation === 'eco' && ' · EcoQoS'}
                          </div>
                        </div>
                      </div>
                      <div className="flex shrink-0 items-center gap-1.5">
                        {app.mitigation !== 'none' ? (
                          <Button variant="secondary" size="sm" leadingIcon="play" disabled={busyApp !== null}
                            onClick={() => handleApp(app.appKey, 'restore')} title={`Khôi phục ${app.name}`}>
                            Khôi phục
                          </Button>
                        ) : !app.isProtected && (
                          <>
                            <Button variant="secondary" size="sm" leadingIcon="hw.cpu" disabled={busyApp !== null}
                              onClick={() => handleApp(app.appKey, 'eco')} title={`Bật EcoQoS cho ${app.name}`}>
                              Eco
                            </Button>
                            <Button variant="secondary" size="sm" leadingIcon="snowflake" disabled={busyApp !== null}
                              onClick={() => handleApp(app.appKey, 'freeze')} title={`Tạm dừng ${app.name}`}>
                              Tạm dừng
                            </Button>
                          </>
                        )}
                        <Button variant="secondary" size="icon" active={app.isProtected} disabled={busyApp !== null || locked}
                          onClick={() => handleApp(app.appKey, 'protect')}
                          aria-label={`Bảo vệ ${app.name}`}
                          title={locked ? 'Ứng dụng hệ thống luôn được bảo vệ' : app.isProtected ? 'Bỏ bảo vệ' : 'Không tự động giảm tải ứng dụng này'}
                          className="aria-pressed:text-[var(--accent-energy)]">
                          <UiIcon name={app.isProtected ? 'shield' : 'shield.off'} size={15} weight={app.isProtected ? 'fill' : 'regular'} />
                        </Button>
                      </div>
                    </div>
                  );
                })}
              </div>
            )}
            {appError && <p role="alert" className="text-[var(--accent-danger)]">{appError}</p>}
          </SurfaceCard>
          <SurfaceCard padding="md" className="space-y-3">
            <h2 className="flex items-center gap-2 text-[15px] font-semibold">
              <UiIcon name="history" size={17} /> Nhật ký tự động
            </h2>
            {(auto?.recentLogs ?? []).length === 0 ? (
              <p className="text-[12px] text-[var(--text-secondary)]">Chưa có hoạt động tự động trong phiên này.</p>
            ) : (
              <div className="ios-scroll max-h-[230px] space-y-2 overflow-y-auto">
                {auto?.recentLogs.slice(0, 6).map((log, i) => (
                  <div key={`${log.ts}-${i}`} className="flex items-start gap-3 text-[12px]">
                    <span className="font-mono-num shrink-0 text-[var(--text-tertiary)]">
                      {new Date(log.ts).toLocaleTimeString('vi-VN', { hour: '2-digit', minute: '2-digit' })}
                    </span>
                    <span className="text-[var(--text-secondary)]">{log.message}</span>
                  </div>
                ))}
              </div>
            )}
            <p className="text-[12px] text-[var(--text-tertiary)]">WattPulse khôi phục các ứng dụng khi thoát.</p>
          </SurfaceCard>
        </div>
      </div>

      <SavingsComparisonCard snapshot={snapshot} history={history} />
    </div>
  );
}
