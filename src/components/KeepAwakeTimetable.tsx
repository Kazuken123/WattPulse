import { useEffect, useMemo, useState } from 'react';
import type { KeepAwakeSchedule } from '../types/telemetry';
import {
  ISO_WEEKDAYS,
  MINUTES_PER_DAY,
  WEEKDAY_FULL_VI,
  WEEKDAY_SHORT_VI,
  computeWeeklyKeepAwakeMinutes,
  expandScheduleToTimetableBlocks,
  formatHhmmFromMinutes,
  formatTimetableDurationVi,
  getLocalIsoWeekday,
  layoutTimetableDayLanes,
  type IsoWeekday,
  type LaidOutTimetableBlock,
} from '../lib/keepAwakeTimetable';
import { UiIcon } from '../ui';

const GRID_HEIGHT_PX = 312; // 13px/hour — full 24h week visible without inner scroll
const HOUR_MARKS = [0, 3, 6, 9, 12, 15, 18, 21, 24] as const;
const SLOT_HOURS = [0, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 22] as const;

export const TIMETABLE_PALETTE = [
  {
    accent: 'var(--accent-energy)',
    bg: 'color-mix(in srgb, var(--accent-energy) 16%, transparent)',
    border: 'color-mix(in srgb, var(--accent-energy) 52%, transparent)',
    dot: 'var(--accent-energy)',
  },
  {
    accent: 'var(--cat-display)',
    bg: 'color-mix(in srgb, var(--cat-display) 16%, transparent)',
    border: 'color-mix(in srgb, var(--cat-display) 52%, transparent)',
    dot: 'var(--cat-display)',
  },
  {
    accent: 'var(--accent-cost)',
    bg: 'color-mix(in srgb, var(--accent-cost) 16%, transparent)',
    border: 'color-mix(in srgb, var(--accent-cost) 52%, transparent)',
    dot: 'var(--accent-cost)',
  },
  {
    accent: 'var(--cat-system)',
    bg: 'color-mix(in srgb, var(--cat-system) 16%, transparent)',
    border: 'color-mix(in srgb, var(--cat-system) 52%, transparent)',
    dot: 'var(--cat-system)',
  },
  {
    accent: 'var(--accent-warn)',
    bg: 'color-mix(in srgb, var(--accent-warn) 16%, transparent)',
    border: 'color-mix(in srgb, var(--accent-warn) 52%, transparent)',
    dot: 'var(--accent-warn)',
  },
] as const;

export function getTimetableColor(index: number) {
  return TIMETABLE_PALETTE[((index % TIMETABLE_PALETTE.length) + TIMETABLE_PALETTE.length) % TIMETABLE_PALETTE.length];
}

interface KeepAwakeTimetableProps {
  schedules: KeepAwakeSchedule[];
  draft: KeepAwakeSchedule | null;
  policyEnabled: boolean;
  onSelectSchedule: (schedule: KeepAwakeSchedule, triggerEl: HTMLButtonElement) => void;
  onSelectEmptySlot: (dayIso: IsoWeekday, startHour: number, triggerEl: HTMLButtonElement) => void;
}

export function KeepAwakeTimetable({
  schedules,
  draft,
  policyEnabled,
  onSelectSchedule,
  onSelectEmptySlot,
}: KeepAwakeTimetableProps) {
  const [now, setNow] = useState(() => new Date());

  useEffect(() => {
    const timer = window.setInterval(() => {
      if (!document.hidden) setNow(new Date());
    }, 30_000);
    return () => window.clearInterval(timer);
  }, []);

  const todayIso = getLocalIsoWeekday(now);
  const nowMinutes = now.getHours() * 60 + now.getMinutes();
  const nowTopPct = (nowMinutes / MINUTES_PER_DAY) * 100;

  const scheduleMap = useMemo(() => {
    const map = new Map<string, { item: KeepAwakeSchedule; colorIndex: number }>();
    schedules.forEach((item, idx) => map.set(item.id, { item, colorIndex: idx }));
    return map;
  }, [schedules]);

  const weeklySummary = useMemo(() => computeWeeklyKeepAwakeMinutes(schedules), [schedules]);

  const blocksByDay = useMemo(() => {
    const byDay: Record<IsoWeekday, LaidOutTimetableBlock[]> = {
      1: [],
      2: [],
      3: [],
      4: [],
      5: [],
      6: [],
      7: [],
    };
    const rawByDay: Record<IsoWeekday, ReturnType<typeof expandScheduleToTimetableBlocks>> = {
      1: [],
      2: [],
      3: [],
      4: [],
      5: [],
      6: [],
      7: [],
    };

    schedules.forEach((sched, idx) => {
      // Replace the edited schedule in-place with the live draft preview on the TKB
      if (draft && draft.id === sched.id) return;
      for (const blk of expandScheduleToTimetableBlocks(sched, idx, false)) {
        rawByDay[blk.dayIso].push(blk);
      }
    });

    if (draft) {
      const existing = scheduleMap.get(draft.id);
      const colorIdx = existing ? existing.colorIndex : schedules.length;
      for (const blk of expandScheduleToTimetableBlocks(draft, colorIdx, true)) {
        rawByDay[blk.dayIso].push(blk);
      }
    }

    for (const day of ISO_WEEKDAYS) {
      byDay[day] = layoutTimetableDayLanes(rawByDay[day]);
    }
    return byDay;
  }, [schedules, draft, scheduleMap]);

  return (
    <div className="space-y-2.5" aria-label="Thời khóa biểu giữ sáng theo tuần">
      <div className="flex flex-wrap items-center justify-between gap-2 text-[12px] text-[var(--text-secondary)]">
        <div className="flex flex-wrap items-center gap-2">
          <span className="inline-flex items-center gap-1.5 font-medium text-[var(--text-primary)]">
            <UiIcon name="timeframe.daily" size={14} color="var(--accent-energy)" />
            Thời khóa biểu tuần
          </span>
          <span>·</span>
          <span className="font-mono-num">
            {weeklySummary.enabledScheduleCount > 0
              ? `${weeklySummary.enabledScheduleCount} lịch bật · ${formatTimetableDurationVi(weeklySummary.totalUniqueMinutes)}/tuần`
              : 'Nhấn ô trống trên lịch để thêm nhanh khung giờ'}
          </span>
          {!policyEnabled && weeklySummary.enabledScheduleCount > 0 && (
            <span className="rounded-full bg-[var(--accent-warn-soft)] px-2 py-0.5 text-[11px] font-medium text-[var(--accent-warn)]">
              Chờ bật tự động nghỉ
            </span>
          )}
        </div>
        <span className="inline-flex items-center gap-1.5 text-[11.5px] font-mono-num">
          <span className="inline-block h-2 w-2 rounded-full bg-[var(--accent-danger)]" />
          Hôm nay {WEEKDAY_SHORT_VI[todayIso]} · {formatHhmmFromMinutes(nowMinutes)}
        </span>
      </div>

      <div className="overflow-x-auto rounded-[var(--ui-radius-sm)] border border-[var(--border-hairline)] bg-[var(--bg-subtle)]/50">
        <div className="min-w-[560px]">
          {/* Weekday header row */}
          <div className="grid grid-cols-[44px_repeat(7,minmax(0,1fr))] border-b border-[var(--border-hairline)] bg-[var(--bg-elevated)]/70">
            <div className="flex items-center justify-center py-2 text-[10.5px] font-mono-num text-[var(--text-tertiary)]">
              Giờ
            </div>
            {ISO_WEEKDAYS.map((day) => {
              const isToday = day === todayIso;
              const dayMin = weeklySummary.byDayMinutes[day];
              return (
                <div
                  key={day}
                  className={`border-l border-[var(--border-hairline)] px-1.5 py-1.5 text-center ${
                    isToday ? 'bg-[var(--accent-energy-soft)]/70' : ''
                  }`}
                >
                  <div className="flex items-center justify-center gap-1">
                    <span
                      className={`text-[12px] font-semibold ${
                        isToday ? 'text-[var(--accent-energy)]' : 'text-[var(--text-primary)]'
                      }`}
                    >
                      {WEEKDAY_SHORT_VI[day]}
                    </span>
                    {isToday && (
                      <span
                        className="h-1.5 w-1.5 rounded-full bg-[var(--accent-energy)]"
                        title={`Hôm nay (${WEEKDAY_FULL_VI[day]})`}
                      />
                    )}
                  </div>
                  <div className="font-mono-num text-[10.5px] text-[var(--text-tertiary)]">
                    {dayMin > 0 ? formatTimetableDurationVi(dayMin) : '—'}
                  </div>
                </div>
              );
            })}
          </div>

          {/* 24h vertical grid */}
          <div
            className="grid grid-cols-[44px_repeat(7,minmax(0,1fr))] select-none"
            style={{ height: `${GRID_HEIGHT_PX}px` }}
          >
            {/* Left hour axis */}
            <div className="relative bg-[var(--bg-elevated)]/35">
              {HOUR_MARKS.map((hr) => {
                const topPct = (hr / 24) * 100;
                const translate =
                  hr === 0 ? 'translate-y-0.5' : hr === 24 ? '-translate-y-full' : '-translate-y-1/2';
                return (
                  <span
                    key={hr}
                    style={{ top: `${topPct}%` }}
                    className={`pointer-events-none absolute right-1.5 ${translate} font-mono-num text-[10px] leading-none text-[var(--text-tertiary)]`}
                  >
                    {String(hr).padStart(2, '0')}h
                  </span>
                );
              })}
            </div>

            {/* 7 weekday columns */}
            {ISO_WEEKDAYS.map((day) => {
              const isToday = day === todayIso;
              const dayBlocks = blocksByDay[day];
              return (
                <div
                  key={day}
                  className={`relative border-l border-[var(--border-hairline)] ${
                    isToday ? 'bg-[var(--accent-energy-soft)]/18' : ''
                  }`}
                >
                  {/* Horizontal hour guidelines & clickable 2-hour empty slots */}
                  {SLOT_HOURS.map((hr) => {
                    const topPct = (hr / 24) * 100;
                    const heightPct = (2 / 24) * 100;
                    const isMajor = hr % 6 === 0 && hr > 0;
                    const nextHr = (hr + 2) % 24;
                    const slotLabel = `${String(hr).padStart(2, '0')}:00–${String(nextHr).padStart(2, '0')}:00`;
                    return (
                      <button
                        key={hr}
                        type="button"
                        aria-label={`Thêm lịch giữ sáng ${WEEKDAY_FULL_VI[day]} ${slotLabel}`}
                        title={`Nhấn để thêm lịch ${WEEKDAY_SHORT_VI[day]} ${slotLabel}`}
                        onClick={(e) => onSelectEmptySlot(day, hr, e.currentTarget)}
                        style={{ top: `${topPct}%`, height: `${heightPct}%` }}
                        className={`group absolute inset-x-0 cursor-pointer border-t text-left transition-colors hover:bg-[var(--accent-energy-soft)]/55 focus-visible:z-10 focus-visible:outline-2 focus-visible:outline-[var(--accent-energy)] ${
                          isMajor
                            ? 'border-[var(--border-strong)]/60'
                            : hr === 0
                              ? 'border-transparent'
                              : 'border-[var(--border-hairline)]/65'
                        }`}
                      >
                        <span className="pointer-events-none absolute inset-0 flex items-center justify-center font-mono-num text-[9.5px] font-medium text-[var(--accent-energy)] opacity-0 transition-opacity group-hover:opacity-100">
                          +{String(hr).padStart(2, '0')}h
                        </span>
                      </button>
                    );
                  })}

                  {/* Schedule blocks */}
                  {dayBlocks.map((blk) => {
                    const palette = getTimetableColor(blk.colorIndex);
                    const topPct = (blk.startMin / MINUTES_PER_DAY) * 100;
                    const rawHeightPct = (blk.durationMin / MINUTES_PER_DAY) * 100;
                    const heightPct = Math.min(
                      100 - topPct,
                      Math.max(rawHeightPct, (35 / MINUTES_PER_DAY) * 100)
                    );
                    const widthPct = 100 / blk.laneCount;
                    const leftPct = blk.lane * widthPct;
                    const blockPx = (rawHeightPct / 100) * GRID_HEIGHT_PX;
                    const showTime = blockPx >= 28;
                    const showMeta = blockPx >= 42;
                    const isOvernightStart = blk.segment === 'overnight-start';
                    const isOvernightEnd = blk.segment === 'overnight-end';
                    const existingEntry = scheduleMap.get(blk.scheduleId);
                    const isActiveEdit = Boolean(draft && draft.id === blk.scheduleId);
                    const titleAttr = [
                      blk.scheduleName,
                      `${blk.startTime}–${blk.endTime}`,
                      isOvernightStart
                        ? 'Qua đêm (tiếp sang ngày hôm sau)'
                        : isOvernightEnd
                          ? `Tiếp nối qua đêm từ ${WEEKDAY_SHORT_VI[blk.originDayIso]}`
                          : '',
                      !blk.enabled ? 'Đang tắt' : '',
                      blk.isDraftPreview ? 'Đang chỉnh sửa' : 'Nhấn để sửa',
                    ]
                      .filter(Boolean)
                      .join(' · ');

                    return (
                      <button
                        key={blk.key}
                        type="button"
                        title={titleAttr}
                        aria-label={`Lịch ${blk.scheduleName} · ${WEEKDAY_FULL_VI[day]} ${blk.startTime} đến ${blk.endTime}${
                          !blk.enabled ? ' · Đang tắt' : ''
                        }`}
                        onClick={(e) => {
                          e.stopPropagation();
                          if (existingEntry) {
                            onSelectSchedule(existingEntry.item, e.currentTarget);
                          }
                        }}
                        style={{
                          top: `${topPct}%`,
                          height: `${heightPct}%`,
                          left: `calc(${leftPct}% + 2px)`,
                          width: `calc(${widthPct}% - 4px)`,
                          backgroundColor: blk.enabled ? palette.bg : 'var(--bg-elevated)',
                          borderColor: isActiveEdit ? palette.accent : palette.border,
                          borderLeftColor: palette.accent,
                          borderBottomStyle: isOvernightStart ? 'dashed' : undefined,
                          borderTopStyle: isOvernightEnd ? 'dashed' : undefined,
                        }}
                        className={`absolute z-10 flex cursor-pointer flex-col justify-start overflow-hidden border border-l-[3px] px-1 py-0.5 text-left transition-all hover:z-20 hover:brightness-110 focus-visible:z-20 focus-visible:outline-2 focus-visible:outline-[var(--accent-energy)] ${
                          isOvernightStart
                            ? 'rounded-t-[5px] rounded-b-none'
                            : isOvernightEnd
                              ? 'rounded-t-none rounded-b-[5px]'
                              : 'rounded-[5px]'
                        } ${blk.isDraftPreview ? 'border-dashed ring-1 ring-[var(--accent-energy)]/50' : ''} ${
                          !blk.enabled ? 'opacity-50' : ''
                        }`}
                      >
                        <div className="flex items-center gap-1 min-w-0">
                          <span
                            className="truncate text-[10.5px] font-semibold leading-tight"
                            style={{ color: blk.enabled ? 'var(--text-primary)' : 'var(--text-secondary)' }}
                          >
                            {isOvernightEnd ? `↳ ${blk.scheduleName}` : blk.scheduleName}
                          </span>
                        </div>
                        {showTime && (
                          <span className="truncate font-mono-num text-[9.5px] leading-tight text-[var(--text-secondary)]">
                            {isOvernightStart
                              ? `${blk.startTime}→24h`
                              : isOvernightEnd
                                ? `00h→${blk.endTime}`
                                : `${blk.startTime}–${blk.endTime}`}
                          </span>
                        )}
                        {showMeta && (isOvernightStart || blk.isDraftPreview) && (
                          <span
                            className="truncate text-[9px] font-medium leading-tight"
                            style={{ color: palette.accent }}
                          >
                            {blk.isDraftPreview ? 'Đang nhập…' : 'Qua đêm'}
                          </span>
                        )}
                      </button>
                    );
                  })}

                  {/* Live current-time line on today's column */}
                  {isToday && (
                    <div
                      aria-hidden="true"
                      style={{ top: `${nowTopPct}%` }}
                      className="pointer-events-none absolute inset-x-0 z-30 flex items-center"
                    >
                      <span className="-ml-1 h-2 w-2 rounded-full bg-[var(--accent-danger)] shadow-xs" />
                      <span className="h-[1.5px] flex-1 bg-[var(--accent-danger)]" />
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        </div>
      </div>
    </div>
  );
}
