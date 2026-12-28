import type { KeepAwakeSchedule } from '../types/telemetry';
import { isCrossMidnightSchedule, parseHhmmMinutes } from './idlePolicy';

export const MINUTES_PER_DAY = 1440;
export const MINUTES_PER_WEEK = 7 * MINUTES_PER_DAY;
export const ISO_WEEKDAYS = [1, 2, 3, 4, 5, 6, 7] as const;
export type IsoWeekday = (typeof ISO_WEEKDAYS)[number];

export const WEEKDAY_SHORT_VI: Record<IsoWeekday, string> = {
  1: 'T2',
  2: 'T3',
  3: 'T4',
  4: 'T5',
  5: 'T6',
  6: 'T7',
  7: 'CN',
};

export const WEEKDAY_FULL_VI: Record<IsoWeekday, string> = {
  1: 'Thứ Hai',
  2: 'Thứ Ba',
  3: 'Thứ Tư',
  4: 'Thứ Năm',
  5: 'Thứ Sáu',
  6: 'Thứ Bảy',
  7: 'Chủ nhật',
};

export type TimetableSegmentKind = 'single' | 'overnight-start' | 'overnight-end';

export interface TimetableBlock {
  key: string;
  scheduleId: string;
  scheduleName: string;
  startTime: string;
  endTime: string;
  enabled: boolean;
  dayIso: IsoWeekday;
  originDayIso: IsoWeekday;
  startMin: number;
  endMin: number;
  durationMin: number;
  segment: TimetableSegmentKind;
  colorIndex: number;
  isDraftPreview: boolean;
}

export interface LaidOutTimetableBlock extends TimetableBlock {
  lane: number;
  laneCount: number;
}

export interface WeeklyKeepAwakeSummary {
  totalUniqueMinutes: number;
  byDayMinutes: Record<IsoWeekday, number>;
  enabledScheduleCount: number;
  totalScheduleCount: number;
}

export interface TimetablePreset {
  id: string;
  label: string;
  name: string;
  startTime: string;
  endTime: string;
  daysOfWeek: IsoWeekday[];
}

export const TIMETABLE_PRESETS: readonly TimetablePreset[] = [
  {
    id: 'workday',
    label: 'Giờ làm T2–T6',
    name: 'Giờ làm việc',
    startTime: '08:00',
    endTime: '17:30',
    daysOfWeek: [1, 2, 3, 4, 5],
  },
  {
    id: 'evening',
    label: 'Buổi tối 19:00–22:30',
    name: 'Học & làm buổi tối',
    startTime: '19:00',
    endTime: '22:30',
    daysOfWeek: [1, 2, 3, 4, 5],
  },
  {
    id: 'overnight',
    label: 'Qua đêm 22:00–06:00',
    name: 'Tải / chạy qua đêm',
    startTime: '22:00',
    endTime: '06:00',
    daysOfWeek: [1, 2, 3, 4, 5, 6, 7],
  },
];

export function nextIsoWeekday(dayIso: IsoWeekday): IsoWeekday {
  return ((dayIso % 7) + 1) as IsoWeekday;
}

export function getLocalIsoWeekday(date: Date): IsoWeekday {
  const jsDay = date.getDay();
  return (jsDay === 0 ? 7 : jsDay) as IsoWeekday;
}

export function formatHhmmFromMinutes(totalMin: number): string {
  const normalized = ((Math.floor(totalMin) % MINUTES_PER_DAY) + MINUTES_PER_DAY) % MINUTES_PER_DAY;
  const hh = Math.floor(normalized / 60);
  const mm = normalized % 60;
  return `${String(hh).padStart(2, '0')}:${String(mm).padStart(2, '0')}`;
}

export function formatTimetableDurationVi(minutes: number): string {
  const safe = Math.max(0, Math.round(minutes));
  if (safe === 0) return '0p';
  const h = Math.floor(safe / 60);
  const m = safe % 60;
  if (h === 0) return `${m}p`;
  if (m === 0) return `${h}g`;
  return `${h}g ${m}p`;
}

/**
 * Duration in minutes of a single occurrence of a schedule.
 * Returns 0 when inputs are invalid or startMin === endMin.
 */
export function scheduleDurationMinutes(startMin: number, endMin: number): number {
  if (
    !Number.isInteger(startMin) ||
    !Number.isInteger(endMin) ||
    startMin < 0 ||
    startMin >= MINUTES_PER_DAY ||
    endMin < 0 ||
    endMin >= MINUTES_PER_DAY ||
    startMin === endMin
  ) {
    return 0;
  }
  return endMin > startMin ? endMin - startMin : MINUTES_PER_DAY - startMin + endMin;
}

export function normalizeUniqueWeekdays(daysOfWeek: readonly number[]): IsoWeekday[] {
  const seen = new Set<IsoWeekday>();
  for (const raw of daysOfWeek) {
    if (Number.isInteger(raw) && raw >= 1 && raw <= 7) {
      seen.add(raw as IsoWeekday);
    }
  }
  return Array.from(seen).sort((a, b) => a - b);
}

/**
 * Projects a KeepAwakeSchedule onto 7-day timetable blocks.
 * Cross-midnight schedules (startMin > endMin && endMin > 0) split cleanly into
 * an evening block [startMin, 1440) on originDay and a morning continuation
 * [0, endMin) on nextIsoWeekday(originDay), preserving exact duration and exact
 * point-in-time parity with `isScheduleActiveAt`.
 */
export function expandScheduleToTimetableBlocks(
  schedule: KeepAwakeSchedule,
  colorIndex: number,
  isDraftPreview = false
): TimetableBlock[] {
  const startMin = parseHhmmMinutes(schedule.startTime);
  const endMin = parseHhmmMinutes(schedule.endTime);
  if (startMin === null || endMin === null || startMin === endMin) return [];

  const days = normalizeUniqueWeekdays(schedule.daysOfWeek);
  if (!days.length) return [];

  const label = schedule.name.trim() || 'Khung giờ mới';
  const blocks: TimetableBlock[] = [];
  const cross = isCrossMidnightSchedule(schedule.startTime, schedule.endTime);

  for (const day of days) {
    if (!cross) {
      blocks.push({
        key: `${schedule.id}:${day}:single`,
        scheduleId: schedule.id,
        scheduleName: label,
        startTime: schedule.startTime,
        endTime: schedule.endTime,
        enabled: schedule.enabled,
        dayIso: day,
        originDayIso: day,
        startMin,
        endMin,
        durationMin: endMin - startMin,
        segment: 'single',
        colorIndex,
        isDraftPreview,
      });
    } else if (endMin === 0) {
      blocks.push({
        key: `${schedule.id}:${day}:single`,
        scheduleId: schedule.id,
        scheduleName: label,
        startTime: schedule.startTime,
        endTime: schedule.endTime,
        enabled: schedule.enabled,
        dayIso: day,
        originDayIso: day,
        startMin,
        endMin: MINUTES_PER_DAY,
        durationMin: MINUTES_PER_DAY - startMin,
        segment: 'single',
        colorIndex,
        isDraftPreview,
      });
    } else {
      blocks.push({
        key: `${schedule.id}:${day}:start`,
        scheduleId: schedule.id,
        scheduleName: label,
        startTime: schedule.startTime,
        endTime: schedule.endTime,
        enabled: schedule.enabled,
        dayIso: day,
        originDayIso: day,
        startMin,
        endMin: MINUTES_PER_DAY,
        durationMin: MINUTES_PER_DAY - startMin,
        segment: 'overnight-start',
        colorIndex,
        isDraftPreview,
      });
      const nextDay = nextIsoWeekday(day);
      blocks.push({
        key: `${schedule.id}:${day}:end:${nextDay}`,
        scheduleId: schedule.id,
        scheduleName: label,
        startTime: schedule.startTime,
        endTime: schedule.endTime,
        enabled: schedule.enabled,
        dayIso: nextDay,
        originDayIso: day,
        startMin: 0,
        endMin,
        durationMin: endMin,
        segment: 'overnight-end',
        colorIndex,
        isDraftPreview,
      });
    }
  }

  return blocks;
}

/**
 * Checks whether a projected timetable block covers (weekdayIso, minuteOfDay).
 */
export function isMinuteCoveredByBlocks(
  blocks: readonly TimetableBlock[],
  weekdayIso: IsoWeekday,
  minuteOfDay: number
): boolean {
  if (minuteOfDay < 0 || minuteOfDay >= MINUTES_PER_DAY) return false;
  return blocks.some(
    (b) => b.enabled && b.dayIso === weekdayIso && minuteOfDay >= b.startMin && minuteOfDay < b.endMin
  );
}

/**
 * Assigns non-overlapping side-by-side lanes to all blocks within a single weekday column.
 */
export function layoutTimetableDayLanes(blocks: readonly TimetableBlock[]): LaidOutTimetableBlock[] {
  if (!blocks.length) return [];

  const sorted = [...blocks].sort(
    (a, b) =>
      a.startMin - b.startMin ||
      b.endMin - a.endMin ||
      a.scheduleId.localeCompare(b.scheduleId) ||
      a.key.localeCompare(b.key)
  );

  // Partition into connected overlap clusters
  const clusters: TimetableBlock[][] = [];
  let curCluster: TimetableBlock[] = [sorted[0]];
  let curClusterEnd = sorted[0].endMin;

  for (let i = 1; i < sorted.length; i++) {
    const blk = sorted[i];
    if (blk.startMin < curClusterEnd) {
      curCluster.push(blk);
      curClusterEnd = Math.max(curClusterEnd, blk.endMin);
    } else {
      clusters.push(curCluster);
      curCluster = [blk];
      curClusterEnd = blk.endMin;
    }
  }
  clusters.push(curCluster);

  const result: LaidOutTimetableBlock[] = [];
  for (const cluster of clusters) {
    const laneEnds: number[] = [];
    const assigned: Array<{ block: TimetableBlock; lane: number }> = [];

    for (const blk of cluster) {
      let chosenLane = laneEnds.findIndex((endMin) => endMin <= blk.startMin);
      if (chosenLane === -1) {
        chosenLane = laneEnds.length;
        laneEnds.push(blk.endMin);
      } else {
        laneEnds[chosenLane] = blk.endMin;
      }
      assigned.push({ block: blk, lane: chosenLane });
    }

    const laneCount = Math.max(1, laneEnds.length);
    for (const item of assigned) {
      result.push({
        ...item.block,
        lane: item.lane,
        laneCount,
      });
    }
  }

  return result;
}

/**
 * Computes deduplicated weekly keep-awake minutes across all enabled schedules.
 * Overlapping intervals on the same day are merged before summing so total
 * minutes per day stay in [0, 1440] and per week in [0, 10080].
 */
export function computeWeeklyKeepAwakeMinutes(
  schedules: readonly KeepAwakeSchedule[]
): WeeklyKeepAwakeSummary {
  const byDayIntervals: Record<IsoWeekday, Array<[number, number]>> = {
    1: [],
    2: [],
    3: [],
    4: [],
    5: [],
    6: [],
    7: [],
  };

  let enabledScheduleCount = 0;
  schedules.forEach((sched, idx) => {
    if (!sched.enabled) return;
    const blocks = expandScheduleToTimetableBlocks(sched, idx);
    if (!blocks.length) return;
    enabledScheduleCount++;
    for (const blk of blocks) {
      byDayIntervals[blk.dayIso].push([blk.startMin, blk.endMin]);
    }
  });

  const byDayMinutes: Record<IsoWeekday, number> = {
    1: 0,
    2: 0,
    3: 0,
    4: 0,
    5: 0,
    6: 0,
    7: 0,
  };

  let totalUniqueMinutes = 0;
  for (const day of ISO_WEEKDAYS) {
    const intervals = byDayIntervals[day];
    if (!intervals.length) continue;
    intervals.sort((a, b) => a[0] - b[0] || a[1] - b[1]);
    let curStart = intervals[0][0];
    let curEnd = intervals[0][1];
    let dayTotal = 0;
    for (let i = 1; i < intervals.length; i++) {
      const [s, e] = intervals[i];
      if (s <= curEnd) {
        curEnd = Math.max(curEnd, e);
      } else {
        dayTotal += curEnd - curStart;
        curStart = s;
        curEnd = e;
      }
    }
    dayTotal += curEnd - curStart;
    byDayMinutes[day] = Math.min(MINUTES_PER_DAY, Math.max(0, dayTotal));
    totalUniqueMinutes += byDayMinutes[day];
  }

  return {
    totalUniqueMinutes: Math.min(MINUTES_PER_WEEK, totalUniqueMinutes),
    byDayMinutes,
    enabledScheduleCount,
    totalScheduleCount: schedules.length,
  };
}

export function createDraftFromTimetableSlot(
  dayIso: IsoWeekday,
  startHour: number,
  durationHours = 2
): KeepAwakeSchedule {
  const clampedHour = Math.max(0, Math.min(23, Math.floor(startHour)));
  const clampedDur = Math.max(1, Math.min(23, Math.floor(durationHours)));
  const startMin = clampedHour * 60;
  const endMin = (startMin + clampedDur * 60) % MINUTES_PER_DAY;
  return {
    id: typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function'
      ? crypto.randomUUID()
      : `sched-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`,
    name: '',
    enabled: true,
    startTime: formatHhmmFromMinutes(startMin),
    endTime: formatHhmmFromMinutes(endMin),
    daysOfWeek: [dayIso],
  };
}

export function createQuickDraftSchedule(now = new Date()): KeepAwakeSchedule {
  const hour = now.getHours();
  const startMin = hour * 60;
  const endMin = (startMin + 120) % MINUTES_PER_DAY;
  const todayIso = getLocalIsoWeekday(now);
  return {
    id: typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function'
      ? crypto.randomUUID()
      : `sched-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`,
    name: '',
    enabled: true,
    startTime: formatHhmmFromMinutes(startMin),
    endTime: formatHhmmFromMinutes(endMin),
    daysOfWeek: todayIso <= 5 ? [1, 2, 3, 4, 5] : [todayIso],
  };
}

export function createDraftFromPreset(preset: TimetablePreset): KeepAwakeSchedule {
  return {
    id: typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function'
      ? crypto.randomUUID()
      : `sched-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`,
    name: preset.name,
    enabled: true,
    startTime: preset.startTime,
    endTime: preset.endTime,
    daysOfWeek: [...preset.daysOfWeek],
  };
}
