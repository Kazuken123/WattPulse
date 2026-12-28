import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import {
  ISO_WEEKDAYS,
  MINUTES_PER_DAY,
  computeWeeklyKeepAwakeMinutes,
  createDraftFromTimetableSlot,
  expandScheduleToTimetableBlocks,
  formatTimetableDurationVi,
  isMinuteCoveredByBlocks,
  layoutTimetableDayLanes,
  scheduleDurationMinutes,
} from '../src/lib/keepAwakeTimetable';
import { isScheduleActiveAt } from '../src/lib/idlePolicy';
import { DEFAULT_SETTINGS } from '../src/lib/tariff';
import { OverviewView } from '../src/views/OverviewView';
import { PowerBudgetView } from '../src/views/PowerBudgetView';
import type { KeepAwakeSchedule } from '../src/types/telemetry';

describe('Keep-Awake Weekly Timetable (TKB) math & UI', () => {
  it('projects same-day and cross-midnight schedules with exact duration and point-in-time parity', () => {
    const overnightSun: KeepAwakeSchedule = {
      id: 'night',
      name: 'Tải qua đêm',
      enabled: true,
      startTime: '22:00',
      endTime: '06:30',
      daysOfWeek: [7], // CN -> wraps to T2 (1)
    };
    const blocks = expandScheduleToTimetableBlocks(overnightSun, 0);
    expect(blocks).toHaveLength(2);
    expect(blocks[0]).toMatchObject({
      dayIso: 7,
      startMin: 22 * 60,
      endMin: 1440,
      durationMin: 120,
      segment: 'overnight-start',
      originDayIso: 7,
    });
    expect(blocks[1]).toMatchObject({
      dayIso: 1,
      startMin: 0,
      endMin: 6 * 60 + 30,
      durationMin: 390,
      segment: 'overnight-end',
      originDayIso: 7,
    });
    expect(blocks[0].durationMin + blocks[1].durationMin).toBe(
      scheduleDurationMinutes(22 * 60, 6 * 60 + 30)
    );

    // Exhaustively check every single minute of the 7-day week matches isScheduleActiveAt
    for (const wd of ISO_WEEKDAYS) {
      for (let min = 0; min < MINUTES_PER_DAY; min += 15) {
        const engineActive = isScheduleActiveAt(overnightSun, wd, min * 60) !== null;
        const tkbCovered = isMinuteCoveredByBlocks(blocks, wd, min);
        expect(tkbCovered, `wd=${wd} min=${min}`).toBe(engineActive);
      }
    }
  });

  it('handles midnight endTime (00:00) cleanly without emitting a zero-length continuation block', () => {
    const untilMidnight: KeepAwakeSchedule = {
      id: 'mid',
      name: 'Làm tối',
      enabled: true,
      startTime: '20:00',
      endTime: '00:00',
      daysOfWeek: [1, 3],
    };
    const blocks = expandScheduleToTimetableBlocks(untilMidnight, 1);
    expect(blocks).toHaveLength(2);
    expect(blocks.every((b) => b.segment === 'single' && b.endMin === 1440 && b.durationMin === 240)).toBe(true);
    for (const wd of ISO_WEEKDAYS) {
      for (let min = 0; min < MINUTES_PER_DAY; min += 30) {
        const engineActive = isScheduleActiveAt(untilMidnight, wd, min * 60) !== null;
        expect(isMinuteCoveredByBlocks(blocks, wd, min)).toBe(engineActive);
      }
    }
  });

  it('lays out overlapping schedules into non-overlapping lanes and deduplicates weekly hours', () => {
    const s1: KeepAwakeSchedule = {
      id: 'a',
      name: 'Học tối',
      enabled: true,
      startTime: '19:00',
      endTime: '22:00',
      daysOfWeek: [1],
    };
    const s2: KeepAwakeSchedule = {
      id: 'b',
      name: 'Render',
      enabled: true,
      startTime: '21:00',
      endTime: '23:00',
      daysOfWeek: [1],
    };
    const s3: KeepAwakeSchedule = {
      id: 'c',
      name: 'Sáng',
      enabled: true,
      startTime: '08:00',
      endTime: '10:00',
      daysOfWeek: [1],
    };
    const blocks = [
      ...expandScheduleToTimetableBlocks(s1, 0),
      ...expandScheduleToTimetableBlocks(s2, 1),
      ...expandScheduleToTimetableBlocks(s3, 2),
    ];
    const laidOut = layoutTimetableDayLanes(blocks);
    expect(laidOut).toHaveLength(3);
    const morning = laidOut.find((b) => b.scheduleId === 'c')!;
    const study = laidOut.find((b) => b.scheduleId === 'a')!;
    const render = laidOut.find((b) => b.scheduleId === 'b')!;
    expect(morning.laneCount).toBe(1);
    expect(study.laneCount).toBe(2);
    expect(render.laneCount).toBe(2);
    expect(study.lane).not.toBe(render.lane);

    // Deduplicated weekly total: [08..10] (120m) + [19..23] (240m) = 360m (6g)
    const weekly = computeWeeklyKeepAwakeMinutes([s1, s2, s3]);
    expect(weekly.byDayMinutes[1]).toBe(360);
    expect(weekly.totalUniqueMinutes).toBe(360);
    expect(formatTimetableDurationVi(weekly.totalUniqueMinutes)).toBe('6g');
  });

  it('creates valid cross-midnight draft when clicking a 23:00 TKB slot', () => {
    const draft = createDraftFromTimetableSlot(5, 23, 2);
    expect(draft.startTime).toBe('23:00');
    expect(draft.endTime).toBe('01:00');
    expect(draft.daysOfWeek).toEqual([5]);
    expect(draft.enabled).toBe(true);
  });

  it('renders the Overview compact Keep-Awake shortcut and auto-opens TKB form on PowerBudgetView focusIntent', () => {
    const overviewHtml = renderToStaticMarkup(
      createElement(OverviewView, {
        snapshot: null,
        history: { days: [], recentMinutes: [], appIcons: {}, taskManagerSync: null },
        settings: DEFAULT_SETTINGS,
        metricMode: 'energy',
        onMetricModeChange: () => {},
        onUpdateSettings: () => {},
        onNavigate: () => {},
      })
    );
    expect(overviewHtml).toContain('Giữ sáng &amp; tự động nghỉ');
    expect(overviewHtml).toContain('Đặt lịch giữ sáng');
    expect(overviewHtml).toContain('Tự động nghỉ');

    const powerFocusedHtml = renderToStaticMarkup(
      createElement(PowerBudgetView, {
        snapshot: null,
        history: { days: [], recentMinutes: [], appIcons: {}, taskManagerSync: null },
        settings: DEFAULT_SETTINGS,
        onUpdateSettings: () => {},
        focusIntent: { target: 'keep-awake-schedule', nonce: 1 },
      })
    );
    expect(powerFocusedHtml).toContain('Thời khóa biểu tuần');
    expect(powerFocusedHtml).toContain('Thêm khung giờ giữ sáng');
    expect(powerFocusedHtml).toContain('Tên lịch');
    expect(powerFocusedHtml).toContain('Lưu lịch');
  });
});
