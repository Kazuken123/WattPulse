import { describe, expect, it } from 'vitest';
import {
  buildCalendarWeekSummary,
  buildDayPickerOptions,
  buildMonthCalendarGrid,
  buildPreviousDaysList,
  findEarliestRecordedDateKey,
  formatDayStepperLabel,
  getEarliestRecordedDateKey,
  getEmptyDayStatusLabel,
  getMinWeekOffset,
  getMondayOfWeek,
  shiftDateKey,
} from '../src/lib/dailyHistory';
import type { DayRecord } from '../src/types/telemetry';

function makeDay(date: string, kwh: number, activeSec = 14400, avgWatts = 140): DayRecord {
  return {
    date,
    kwh,
    activeSec,
    totalTrackedSec: activeSec,
    samples: 100,
    sumWatts: avgWatts * 100,
    peakWatts: avgWatts + 40,
    categoryKwh: {
      compute: kwh * 0.4,
      display: kwh * 0.35,
      peripheral: kwh * 0.05,
      system: kwh * 0.2,
    },
    hours: [],
    apps: {},
  };
}

describe('dailyHistory weekly & previous-days helpers', () => {
  it('resolves Monday start of week accurately for Saturday, Sunday, and Monday dates', () => {
    // 2026-12-26 is Saturday -> Monday is 2026-12-21
    expect(getMondayOfWeek('2026-12-26')).toBe('2026-12-21');
    // 2026-12-27 is Sunday -> Monday is still 2026-12-21
    expect(getMondayOfWeek('2026-12-27')).toBe('2026-12-21');
    // 2026-12-21 is Monday -> Monday is 2026-12-21
    expect(getMondayOfWeek('2026-12-21')).toBe('2026-12-21');
    // Crossing year boundary: 2027-01-01 is Friday -> Monday is 2026-12-28
    expect(getMondayOfWeek('2027-01-01')).toBe('2026-12-28');
  });

  it('builds a complete Mon->Sun week with exact kWh, VND, yesterday badge, today live sync, and future day flag', () => {
    const days = [
      makeDay('2026-12-21', 1.2, 28800, 150),
      makeDay('2026-12-23', 2.0, 36000, 200),
      makeDay('2026-12-25', 1.9, 32400, 175),
      makeDay('2026-12-26', 0.01, 180, 120),
    ];

    const week = buildCalendarWeekSummary({
      days,
      todayKey: '2026-12-26',
      weekOffset: 0,
      effectiveRateVndPerKwh: 3000,
      liveTodayKwh: 0.05,
      liveTodayCostVnd: 150,
      liveTodayActiveSec: 900,
      liveWallWatts: 130,
    });

    expect(week.title).toBe('Tuần này');
    expect(week.startDateKey).toBe('2026-12-21');
    expect(week.endDateKey).toBe('2026-12-27');
    expect(week.rangeLabel).toBe('21/12 – 27/12');
    expect(week.days).toHaveLength(7);
    expect(week.days.map((d) => d.weekdayShort)).toEqual([
      'T2',
      'T3',
      'T4',
      'T5',
      'T6',
      'T7',
      'CN',
    ]);

    // T6 (2026-12-25) is Hôm qua
    const fri = week.days[4];
    expect(fri.date).toBe('2026-12-25');
    expect(fri.relativeBadge).toBe('Hôm qua');
    expect(fri.kwh).toBeCloseTo(1.9, 4);
    expect(fri.costVnd).toBeCloseTo(5700, 1);

    // T7 (2026-12-26) is Hôm nay with live kWh override
    const sat = week.days[5];
    expect(sat.date).toBe('2026-12-26');
    expect(sat.relativeBadge).toBe('Hôm nay');
    expect(sat.kwh).toBeCloseTo(0.05, 4);
    expect(sat.costVnd).toBeCloseTo(150, 1);

    // CN (2026-12-27) is in the future
    const sun = week.days[6];
    expect(sun.isFuture).toBe(true);
    expect(sun.hasData).toBe(false);

    // Week totals & averages across active days (Mon, Wed, Fri, Sat = 4 active days)
    expect(week.activeDaysCount).toBe(4);
    expect(week.totalKwh).toBeCloseTo(5.15, 4);
    expect(week.totalCostVnd).toBeCloseTo(15450, 1);
  });

  it('navigates cleanly to previous weeks and bounds minWeekOffset to earliest recorded day', () => {
    const days = [
      makeDay('2026-12-15', 1.5),
      makeDay('2026-12-25', 2.0),
    ];

    expect(getMinWeekOffset(days, '2026-12-26')).toBe(-1);
    expect(getEarliestRecordedDateKey(days, '2026-12-26')).toBe('2026-12-15');

    const prevWeek = buildCalendarWeekSummary({
      days,
      todayKey: '2026-12-26',
      weekOffset: -1,
      effectiveRateVndPerKwh: 2500,
    });
    expect(prevWeek.title).toBe('Tuần trước');
    expect(prevWeek.startDateKey).toBe('2026-12-14');
    expect(prevWeek.endDateKey).toBe('2026-12-20');
    expect(prevWeek.days[1].date).toBe('2026-12-15');
    expect(prevWeek.days[1].costVnd).toBeCloseTo(3750, 1);
  });

  it('lists previous days in descending order starting with yesterday and excludes today', () => {
    const days = [
      makeDay('2026-12-20', 1.1),
      makeDay('2026-12-24', 1.8),
      makeDay('2026-12-25', 2.2),
      makeDay('2026-12-26', 0.02),
    ];

    const list = buildPreviousDaysList({
      days,
      todayKey: '2026-12-26',
      effectiveRateVndPerKwh: 3000,
    });

    expect(list.map((d) => d.date)).toEqual(['2026-12-25', '2026-12-24', '2026-12-20']);
    expect(list[0].relativeBadge).toBe('Hôm qua');
    expect(list[0].costVnd).toBeCloseTo(6600, 1);
    expect(shiftDateKey('2026-12-26', -1)).toBe('2026-12-25');
  });

  it('formats dynamic day stepper labels as Hôm nay followed by prior Vietnamese weekdays', () => {
    expect(formatDayStepperLabel('2026-12-26', '2026-12-26')).toBe('Hôm nay');
    expect(formatDayStepperLabel('2026-12-25', '2026-12-26')).toBe('T6, 25/12');
    expect(formatDayStepperLabel('2026-12-24', '2026-12-26')).toBe('T5, 24/12');
    expect(formatDayStepperLabel('2026-12-23', '2026-12-26')).toBe('T4, 23/12');
    expect(formatDayStepperLabel('2026-12-20', '2026-12-26')).toBe('CN, 20/12');
    expect(formatDayStepperLabel('2025-12-25', '2026-12-26')).toBe('T5, 25/12/2025');

    const picker = buildDayPickerOptions({
      days: [makeDay('2026-12-24', 1.4), makeDay('2026-12-25', 2.0)],
      todayKey: '2026-12-26',
      effectiveRateVndPerKwh: 3000,
      liveTodayKwh: 0.03,
      liveTodayCostVnd: 90,
    });
    expect(picker.map((d) => d.date)).toEqual(['2026-12-26', '2026-12-25', '2026-12-24']);
    expect(picker[0].relativeBadge).toBe('Hôm nay');
    expect(picker[1].weekdayFull).toBe('T6');
    expect(picker[2].weekdayFull).toBe('T5');
  });

  it('builds a Monday-first month calendar grid marking days with data, empty past days, and future days', () => {
    const cells = buildMonthCalendarGrid({
      year: 2026,
      monthIndex0: 11, // December 2026 (Dec 1 is Tuesday -> 1 leading Monday Nov 30)
      todayKey: '2026-12-26',
      days: [makeDay('2026-12-15', 1.5), makeDay('2026-12-25', 2.0)],
      effectiveRateVndPerKwh: 3000,
      liveTodayKwh: 0.04,
      liveTodayCostVnd: 120,
    });

    expect(cells.length % 7).toBe(0);
    expect(cells[0].dateKey).toBe('2026-11-30');
    expect(cells[0].inCurrentMonth).toBe(false);

    // Dec 14 has no data -> past empty day BEFORE earliest recorded day (Dec 15) -> "Máy tính chưa xuất hiện"
    const dec14 = cells.find((c) => c.dateKey === '2026-12-14')!;
    expect(dec14.inCurrentMonth).toBe(true);
    expect(dec14.hasData).toBe(false);
    expect(dec14.isFuture).toBe(false);
    expect(dec14.isBeforeFirstRecord).toBe(true);
    expect(getEmptyDayStatusLabel(dec14)).toBe('Máy tính chưa xuất hiện');

    // Dec 20 is a gap AFTER earliest recorded day (Dec 15) -> "Chưa có dữ liệu"
    const dec20 = cells.find((c) => c.dateKey === '2026-12-20')!;
    expect(dec20.hasData).toBe(false);
    expect(dec20.isBeforeFirstRecord).toBe(false);
    expect(getEmptyDayStatusLabel(dec20)).toBe('Chưa có dữ liệu');
    expect(findEarliestRecordedDateKey([makeDay('2026-12-15', 1.5), makeDay('2026-12-25', 2.0)])).toBe('2026-12-15');

    // Dec 25 has data
    const dec25 = cells.find((c) => c.dateKey === '2026-12-25')!;
    expect(dec25.hasData).toBe(true);
    expect(dec25.isYesterday).toBe(true);
    expect(dec25.costVnd).toBeCloseTo(6000, 1);

    // Dec 26 is today with live sync
    const dec26 = cells.find((c) => c.dateKey === '2026-12-26')!;
    expect(dec26.isToday).toBe(true);
    expect(dec26.hasData).toBe(true);
    expect(dec26.costVnd).toBeCloseTo(120, 1);

    // Dec 27 is future
    const dec27 = cells.find((c) => c.dateKey === '2026-12-27')!;
    expect(dec27.isFuture).toBe(true);
    expect(dec27.hasData).toBe(false);
    expect(getEmptyDayStatusLabel(dec27)).toBe('Chưa tới');
  });
});
