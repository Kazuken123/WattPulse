import { describe, expect, it } from 'vitest';
import { aggregateAppUsage, type DisplayAppRow } from '../src/components/AppUsageList';
import {
  buildCategoryBreakdown,
  buildCategoryDetailBreakdown,
  classifyApp,
  computeAppWallReconciliation,
  computeExpandedDonutSlicePath,
  describeDonutArcPath,
  getAppDisplayName,
  resolveAppHistoryBuckets,
  resolvePeriodComputeKwh,
  resolvePeriodWallKwh,
} from '../src/lib/appCategories';
import type { DayRecord } from '../src/types/telemetry';

function makeApp(overrides: Partial<DisplayAppRow> & Pick<DisplayAppRow, 'appKey' | 'name' | 'exeName'>): DisplayAppRow {
  return {
    kwh: 0,
    costVnd: 0,
    foregroundSec: 0,
    backgroundSec: 0,
    avgWatts: 0,
    liveWatts: 0,
    peakWatts: 0,
    cpuKwh: 0,
    gpuKwh: 0,
    isForeground: false,
    ...overrides,
  };
}

describe('appCategories classification', () => {
  it('classifies real games into game while keeping game launchers in system/utility', () => {
    expect(classifyApp({ appKey: 'zenless-zone-zero', name: 'Zenless Zone Zero', exeName: 'ZenlessZoneZero.exe' })).toEqual({
      category: 'game',
      isBackgroundSystem: false,
    });
    expect(classifyApp({ appKey: 'tlou-i', name: 'Tlou-i', exeName: 'tlou-i.exe' })).toEqual({
      category: 'game',
      isBackgroundSystem: false,
    });
    expect(classifyApp({ appKey: 'black-myth-wukong', name: 'Black Myth: Wukong', exeName: 'b1-Win64-Shipping.exe' })).toEqual({
      category: 'game',
      isBackgroundSystem: false,
    });
    expect(classifyApp({ appKey: 'pcbs', name: 'PCBS', exeName: 'PCBS.exe' })).toEqual({
      category: 'game',
      isBackgroundSystem: false,
    });
    expect(classifyApp({ appKey: 'some-unreal-game', name: 'Some Game', exeName: 'MyGame-Win64-Shipping.exe' })).toEqual({
      category: 'game',
      isBackgroundSystem: false,
    });

    // Launchers stay out of pure Games comparison so Steam/HoYoPlay don't pollute game charts
    expect(classifyApp({ appKey: 'steam', name: 'Steam', exeName: 'steam.exe' })).toEqual({
      category: 'system',
      isBackgroundSystem: false,
    });
    expect(classifyApp({ appKey: 'hoyoplay', name: 'HoYoPlay Launcher', exeName: 'HYPHelper.exe' })).toEqual({
      category: 'system',
      isBackgroundSystem: false,
    });
  });

  it('classifies browsers, creative/3D, dev/AI, media/chat, utilities, and OS background services', () => {
    expect(classifyApp({ appKey: 'opera', name: 'Opera GX', exeName: 'opera.exe' }).category).toBe('browser');
    expect(classifyApp({ appKey: 'msedge', name: 'Microsoft Edge', exeName: 'msedge.exe' }).category).toBe('browser');

    expect(classifyApp({ appKey: 'blender', name: 'Blender', exeName: 'blender.exe' }).category).toBe('creative');
    expect(classifyApp({ appKey: 'roblox-studio', name: 'Roblox Studio', exeName: 'RobloxStudioBeta.exe' }).category).toBe('creative');

    expect(classifyApp({ appKey: 'antigravity', name: 'Antigravity', exeName: 'Antigravity.exe' }).category).toBe('dev');
    expect(classifyApp({ appKey: 'openai.codex', name: 'OpenAI.Codex', exeName: 'OpenAI.Codex.exe' }).category).toBe('dev');
    expect(classifyApp({ appKey: 'chatgpt', name: 'ChatGPT', exeName: 'ChatGPT.exe' }).category).toBe('dev');
    expect(classifyApp({ appKey: 'python', name: 'Python', exeName: 'python.exe' }).category).toBe('dev');

    expect(classifyApp({ appKey: 'discord', name: 'Discord', exeName: 'Discord.exe' }).category).toBe('media');
    expect(classifyApp({ appKey: 'zalo', name: 'Zalo', exeName: 'Zalo.exe' }).category).toBe('media');
    expect(classifyApp({ appKey: 'vlc', name: 'VLC Media Player', exeName: 'vlc.exe' }).category).toBe('media');

    // User utilities stay visible even when OS background services are hidden
    expect(classifyApp({ appKey: 'wallpaper-engine', name: 'Wallpaper Engine', exeName: 'webwallpaper64.exe' })).toEqual({
      category: 'system',
      isBackgroundSystem: false,
    });
    expect(classifyApp({ appKey: 'wattpulse', name: 'WattPulse', exeName: 'WattPulse.exe' })).toEqual({
      category: 'system',
      isBackgroundSystem: false,
    });

    // Windows OS background services are flagged so SRUM FaceTime doesn't drown out user apps
    expect(classifyApp({ appKey: 'windows-system', name: 'Hệ thống Windows', exeName: 'SearchHost.exe' })).toEqual({
      category: 'system',
      isBackgroundSystem: true,
    });
    expect(classifyApp({ appKey: 'svchost.exe [netsvcs] [usosvc]', name: 'Svchost.exe [netsvcs] [UsoSvc]', exeName: 'svchost.exe [netsvcs] [UsoSvc].exe' })).toEqual({
      category: 'system',
      isBackgroundSystem: true,
    });
    expect(classifyApp({ appKey: 'nvcontainer', name: 'Nvcontainer', exeName: 'nvcontainer.exe' })).toEqual({
      category: 'system',
      isBackgroundSystem: true,
    });
    expect(classifyApp({ appKey: 'conhost', name: 'Conhost', exeName: 'conhost.exe' })).toEqual({
      category: 'system',
      isBackgroundSystem: true,
    });
  });

  it('normalizes rough executable display names for known games without altering clean names', () => {
    expect(getAppDisplayName({ appKey: 'tlou-i', name: 'Tlou-i', exeName: 'tlou-i.exe' })).toBe('The Last of Us Part I');
    expect(getAppDisplayName({ appKey: 'pcbs', name: 'PCBS', exeName: 'PCBS.exe' })).toBe('PC Building Simulator');
    expect(getAppDisplayName({ appKey: 'zenless-zone-zero', name: 'Zenless Zone Zero', exeName: 'ZenlessZoneZero.exe' })).toBe('Zenless Zone Zero');
  });

  it('respects backend detectedCategory and gives customAppCategories highest priority', () => {
    // Unknown custom Unity/C++ game detected by Rust backend persists as game even without known exe name
    const customGame = makeApp({
      appKey: 'my_indie_prototype',
      name: 'My Indie Prototype',
      exeName: 'my_indie_prototype.exe',
      category: 'game',
      kwh: 0.08,
      costVnd: 240,
      foregroundSec: 2400,
    });
    expect(classifyApp(customGame)).toEqual({
      category: 'game',
      isBackgroundSystem: false,
    });

    // User manual override beats both backend detectedCategory and static heuristics
    expect(
      classifyApp(customGame, { my_indie_prototype: 'creative' })
    ).toEqual({
      category: 'creative',
      isBackgroundSystem: false,
    });

    // Even a background OS app manually categorized by user becomes visible (isBackgroundSystem: false)
    const customSystem = makeApp({
      appKey: 'conhost',
      name: 'Conhost',
      exeName: 'conhost.exe',
      category: 'system',
    });
    expect(classifyApp(customSystem)).toEqual({
      category: 'system',
      isBackgroundSystem: true,
    });
    expect(classifyApp(customSystem, { conhost: 'dev' })).toEqual({
      category: 'dev',
      isBackgroundSystem: false,
    });

    // Breakdown uses customAppCategories seamlessly
    const breakdown = buildCategoryBreakdown([customGame], {
      metric: 'energy',
      hideBackgroundSystem: true,
      customAppCategories: { my_indie_prototype: 'dev' },
    });
    expect(breakdown.categories).toHaveLength(1);
    expect(breakdown.categories[0].id).toBe('dev');
    expect(breakdown.categories[0].apps[0].appKey).toBe('my_indie_prototype');

    // aggregateAppUsage merges detected category across multiple days & live metrics without losing specific categories
    const merged = aggregateAppUsage(
      [
        {
          my_indie_prototype: {
            appKey: 'my_indie_prototype',
            name: 'My Indie Prototype',
            exeName: 'my_indie_prototype.exe',
            kwh: 0.03,
            foregroundSec: 900,
            backgroundSec: 0,
            peakWatts: 95,
            sumWatts: 900,
            samples: 10,
            cpuKwh: 0.01,
            gpuKwh: 0.02,
            category: 'system',
          },
        },
        {
          my_indie_prototype: {
            appKey: 'my_indie_prototype',
            name: 'My Indie Prototype',
            exeName: 'my_indie_prototype.exe',
            kwh: 0.05,
            foregroundSec: 1500,
            backgroundSec: 0,
            peakWatts: 130,
            sumWatts: 1200,
            samples: 10,
            cpuKwh: 0.015,
            gpuKwh: 0.035,
            category: 'game',
          },
        },
      ],
      [],
      {},
      2800
    );
    expect(merged[0].category).toBe('game');
  });
});

describe('buildCategoryBreakdown & buildCategoryDetailBreakdown', () => {
  const sampleDayApps: DisplayAppRow[] = [
    makeApp({ appKey: 'zenless-zone-zero', name: 'Zenless Zone Zero', exeName: 'ZenlessZoneZero.exe', kwh: 0.06, costVnd: 180, foregroundSec: 6600 }),
    makeApp({ appKey: 'honkai-star-rail', name: 'Honkai: Star Rail', exeName: 'StarRail.exe', kwh: 0.02, costVnd: 60, foregroundSec: 1200 }),
    makeApp({ appKey: 'tlou-i', name: 'Tlou-i', exeName: 'tlou-i.exe', kwh: 0.02, costVnd: 60, foregroundSec: 600 }),
    makeApp({ appKey: 'opera', name: 'Opera GX', exeName: 'opera.exe', kwh: 0.05, costVnd: 150, foregroundSec: 3600 }),
    makeApp({ appKey: 'antigravity', name: 'Antigravity', exeName: 'Antigravity.exe', kwh: 0.05, costVnd: 150, foregroundSec: 7200 }),
    makeApp({ appKey: 'windows-system', name: 'Hệ thống Windows', exeName: 'SearchHost.exe', kwh: 0.05, costVnd: 150, foregroundSec: 90000 }),
  ];

  it('aggregates categories by energy and cost including all apps when hideBackgroundSystem is false', () => {
    const energy = buildCategoryBreakdown(sampleDayApps, { metric: 'energy', hideBackgroundSystem: false });
    expect(energy.totalKwh).toBeCloseTo(0.25, 6);
    expect(energy.categories[0].id).toBe('game');
    expect(energy.categories[0].kwh).toBeCloseTo(0.10, 6);
    expect(energy.categories[0].sharePct).toBeCloseTo(40, 2);
    expect(energy.categories[0].topApp?.appKey).toBe('zenless-zone-zero');

    const totalAngle = energy.slices.reduce((acc, s) => acc + (s.endAngleDeg - s.startAngleDeg), 0);
    expect(totalAngle).toBeCloseTo(360, 4);

    const cost = buildCategoryBreakdown(sampleDayApps, { metric: 'cost', hideBackgroundSystem: false });
    expect(cost.totalMetricValue).toBeCloseTo(750, 2);
    expect(cost.categories[0].costVnd).toBeCloseTo(300, 2);
    expect(cost.categories[0].sharePct).toBeCloseTo(40, 2);
  });

  it('filters background OS processes when hideBackgroundSystem is true so time chart reflects user apps', () => {
    const timeClean = buildCategoryBreakdown(sampleDayApps, { metric: 'time', hideBackgroundSystem: true });
    expect(timeClean.hiddenBackgroundCount).toBe(1);
    expect(timeClean.hiddenBackgroundKwh).toBeCloseTo(0.05, 6);
    // Game: 8400s, Dev: 7200s, Browser: 3600s -> total 19200s
    expect(timeClean.totalForegroundSec).toBe(19200);
    expect(timeClean.categories.map((c) => c.id)).toEqual(['game', 'dev', 'browser']);
    expect(timeClean.categories[0].sharePct).toBeCloseTo((8400 / 19200) * 100, 2);
  });

  it('drills into a specific category and compares apps within that category across metrics', () => {
    const gameEnergy = buildCategoryDetailBreakdown(sampleDayApps, {
      categoryId: 'game',
      metric: 'energy',
      hideBackgroundSystem: true,
    });
    expect(gameEnergy.category?.id).toBe('game');
    expect(gameEnergy.apps.map((a) => a.appKey)).toEqual([
      'zenless-zone-zero',
      'honkai-star-rail',
      'tlou-i',
    ]);
    // ZZZ is 0.06 / 0.10 = 60% within games, and games are 0.10 / 0.20 = 50% of visible apps
    expect(gameEnergy.slices[0].key).toBe('zenless-zone-zero');
    expect(gameEnergy.slices[0].sharePct).toBeCloseTo(60, 2);
    expect(gameEnergy.shareOfAllPct).toBeCloseTo(50, 2);

    const gameTime = buildCategoryDetailBreakdown(sampleDayApps, {
      categoryId: 'game',
      metric: 'time',
      hideBackgroundSystem: true,
    });
    // ZZZ is 6600 / 8400 = 78.57% of game time
    expect(gameTime.slices[0].sharePct).toBeCloseTo((6600 / 8400) * 100, 2);
  });

  it('groups overflow tail apps beyond maxNamedSlices into a single Other slice while keeping all apps in list', () => {
    const manyGames: DisplayAppRow[] = Array.from({ length: 9 }, (_, i) =>
      makeApp({
        appKey: `game-${i}`,
        name: `Game ${i}`,
        exeName: `Game${i}-Win64-Shipping.exe`,
        kwh: (10 - i) * 0.01,
        costVnd: (10 - i) * 30,
        foregroundSec: (10 - i) * 600,
      })
    );
    const detail = buildCategoryDetailBreakdown(manyGames, {
      categoryId: 'game',
      metric: 'energy',
      hideBackgroundSystem: true,
      maxNamedSlices: 6,
    });
    expect(detail.apps).toHaveLength(9);
    expect(detail.slices).toHaveLength(7); // 6 named + 1 "3 ứng dụng khác"
    expect(detail.slices[6].isOtherGroup).toBe(true);
    expect(detail.slices[6].appCount).toBe(3);
    const pctSum = detail.slices.reduce((acc, s) => acc + s.sharePct, 0);
    expect(pctSum).toBeCloseTo(100, 2);
  });

  it('handles empty category and zero-metric days without NaN', () => {
    const emptyDetail = buildCategoryDetailBreakdown(sampleDayApps, {
      categoryId: 'creative',
      metric: 'energy',
      hideBackgroundSystem: true,
    });
    expect(emptyDetail.apps).toEqual([]);
    expect(emptyDetail.slices).toEqual([]);
    expect(emptyDetail.totalMetricValue).toBe(0);

    const zeroTime = buildCategoryBreakdown(
      [makeApp({ appKey: 'opera', name: 'Opera GX', exeName: 'opera.exe', kwh: 0.01, costVnd: 30, foregroundSec: 0 })],
      { metric: 'time', hideBackgroundSystem: true }
    );
    expect(zeroTime.slices).toEqual([]);
    expect(zeroTime.totalMetricValue).toBe(0);
  });
});

describe('describeDonutArcPath geometry', () => {
  it('generates valid SVG path strings for normal arcs and full 360-degree rings without NaN', () => {
    const partial = describeDonutArcPath(120, 120, 100, 64, 0, 120);
    expect(partial).toContain('M ');
    expect(partial).toContain('A ');
    expect(partial).not.toContain('NaN');

    const full = describeDonutArcPath(120, 120, 100, 64, 0, 360);
    expect(full).toContain('M ');
    expect(full).toContain('A ');
    expect(full).not.toContain('NaN');
    expect(full.length).toBeGreaterThan(40);
  });

  it('expands donut slice geometry smoothly for hover progress including spring overshoot', () => {
    const rest = computeExpandedDonutSlicePath({
      startAngleDeg: 0,
      endAngleDeg: 120,
      sliceCount: 3,
      expandProgress: 0,
    });
    const hovered = computeExpandedDonutSlicePath({
      startAngleDeg: 0,
      endAngleDeg: 120,
      sliceCount: 3,
      expandProgress: 1,
    });
    const overshoot = computeExpandedDonutSlicePath({
      startAngleDeg: 0,
      endAngleDeg: 120,
      sliceCount: 3,
      expandProgress: 1.15,
    });
    const fullHovered = computeExpandedDonutSlicePath({
      startAngleDeg: 0,
      endAngleDeg: 360,
      sliceCount: 1,
      expandProgress: 1,
    });

    expect(rest).not.toBe(hovered);
    expect(hovered).toContain('A 112.50 112.50');
    expect(overshoot).not.toContain('NaN');
    expect(fullHovered).toContain('A 112.50 112.50');
    expect(fullHovered).not.toContain('NaN');
  });
});

describe('resolveAppHistoryBuckets calendar & scope resolution', () => {
  const mkDay = (date: string, appKey: string, kwh: number): DayRecord => ({
    date,
    kwh,
    activeSec: 3600,
    totalTrackedSec: 3600,
    samples: 10,
    sumWatts: 1000,
    peakWatts: 120,
    categoryKwh: { compute: kwh, display: 0, peripheral: 0, system: 0 },
    hours: Array.from({ length: 24 }, (_, hour) => ({
      hour,
      kwh: hour === 10 ? kwh : 0,
      activeSec: hour === 10 ? 3600 : 0,
      samples: hour === 10 ? 10 : 0,
      sumWatts: hour === 10 ? 1000 : 0,
      peakWatts: hour === 10 ? 120 : 0,
      categoryKwh: { compute: 0, display: 0, peripheral: 0, system: 0 },
      apps:
        hour === 10
          ? {
              [appKey]: {
                appKey,
                name: appKey,
                exeName: `${appKey}.exe`,
                kwh,
                foregroundSec: 1800,
                backgroundSec: 0,
                peakWatts: 120,
                cpuKwh: kwh,
                gpuKwh: 0,
              },
            }
          : {},
    })),
    apps: {
      [appKey]: {
        appKey,
        name: appKey,
        exeName: `${appKey}.exe`,
        kwh,
        foregroundSec: 3600,
        backgroundSec: 0,
        peakWatts: 120,
        sumWatts: 1000,
        samples: 10,
        cpuKwh: kwh,
        gpuKwh: 0,
      },
    },
  });

  const days = [
    mkDay('2026-12-23', 'zenless-zone-zero', 0.05),
    mkDay('2026-12-25', 'black-myth-wukong', 0.08),
    mkDay('2026-12-26', 'antigravity', 0.02),
  ];

  it('isolates the selected past calendar date and marks isViewingPastDay=true', () => {
    const res = resolveAppHistoryBuckets({
      days,
      scope: 'week',
      selectedDate: '2026-12-23',
      todayKey: '2026-12-26',
      curHour: 10,
      weekStart: '2026-12-20',
      billingStartDateKey: '2026-12-01',
      currentYearPrefix: '2026-',
    });
    expect(res.isViewingPastDay).toBe(true);
    expect(res.buckets).toHaveLength(1);
    expect(Object.keys(res.buckets[0])).toEqual(['zenless-zone-zero']);
  });

  it('returns empty bucket for an unrecorded past date without throwing', () => {
    const res = resolveAppHistoryBuckets({
      days,
      scope: 'today',
      selectedDate: '2026-12-10',
      todayKey: '2026-12-26',
      curHour: 10,
      weekStart: '2026-12-20',
      billingStartDateKey: '2026-12-01',
      currentYearPrefix: '2026-',
    });
    expect(res.isViewingPastDay).toBe(true);
    expect(res.buckets).toEqual([{}]);
  });

  it('uses scope ranges when selectedDate is null or equals todayKey', () => {
    const weekRes = resolveAppHistoryBuckets({
      days,
      scope: 'week',
      selectedDate: null,
      todayKey: '2026-12-26',
      curHour: 10,
      weekStart: '2026-12-20',
      billingStartDateKey: '2026-12-01',
      currentYearPrefix: '2026-',
    });
    expect(weekRes.isViewingPastDay).toBe(false);
    expect(weekRes.buckets).toHaveLength(3);

    const todayViaPicker = resolveAppHistoryBuckets({
      days,
      scope: 'today',
      selectedDate: '2026-12-26',
      todayKey: '2026-12-26',
      curHour: 10,
      weekStart: '2026-12-20',
      billingStartDateKey: '2026-12-01',
      currentYearPrefix: '2026-',
    });
    expect(todayViaPicker.isViewingPastDay).toBe(false);
    expect(Object.keys(todayViaPicker.buckets[0])).toEqual(['antigravity']);
  });
});

describe('App-to-wall energy reconciliation', () => {
  it('reconciles 2026-12-28 app dynamic draw (574 VND) against total PC wall energy (3251 VND) exactly', () => {
    const recon = computeAppWallReconciliation({
      wallKwh: 1.2647,
      visibleAppsKwh: 0.2237,
      hiddenBackgroundKwh: 0,
      effectiveRateVndPerKwh: 2570.4,
    });
    expect(recon.allAppsKwh).toBeCloseTo(0.2237, 6);
    expect(recon.overheadKwh).toBeCloseTo(1.041, 4);
    expect(recon.allAppsKwh + recon.overheadKwh).toBeCloseTo(recon.wallKwh, 8);
    expect(recon.visibleAppsCostVnd + recon.hiddenBackgroundCostVnd + recon.overheadCostVnd).toBeCloseTo(
      recon.wallCostVnd,
      6
    );
    expect(recon.appsSharePct).toBeCloseTo((0.2237 / 1.2647) * 100, 2);
  });

  it('tracks hidden background processes separately so visible + hidden + overhead still equals wall total', () => {
    const recon = computeAppWallReconciliation({
      wallKwh: 1.2647,
      visibleAppsKwh: 0.19,
      hiddenBackgroundKwh: 0.0337,
      effectiveRateVndPerKwh: 2570.4,
    });
    expect(recon.allAppsKwh).toBeCloseTo(0.2237, 6);
    expect(recon.visibleAppsKwh + recon.hiddenBackgroundKwh + recon.overheadKwh).toBeCloseTo(
      recon.wallKwh,
      8
    );
    expect(recon.overheadKwh).toBeGreaterThan(0);
  });

  it('never produces negative overhead if app sum slightly exceeds wall total', () => {
    const recon = computeAppWallReconciliation({
      wallKwh: 0.1,
      visibleAppsKwh: 0.12,
      hiddenBackgroundKwh: 0,
      effectiveRateVndPerKwh: 2500,
    });
    expect(recon.overheadKwh).toBe(0);
    expect(recon.overheadCostVnd).toBe(0);
    expect(recon.appsSharePct).toBe(100);
  });

  it('resolves matching period wall kWh for today, hour, past day, week and month scopes', () => {
    const mkDayWithWall = (date: string, kwh: number, hour10Kwh = 0): DayRecord => ({
      date,
      kwh,
      activeSec: 3600,
      totalTrackedSec: 3600,
      samples: 10,
      sumWatts: 1000,
      peakWatts: 150,
      categoryKwh: { compute: kwh * 0.4, display: kwh * 0.3, peripheral: kwh * 0.05, system: kwh * 0.25 },
      hours: Array.from({ length: 24 }, (_, h) => ({
        hour: h,
        kwh: h === 10 ? hour10Kwh : 0,
        activeSec: h === 10 ? 3600 : 0,
        samples: h === 10 ? 10 : 0,
        sumWatts: h === 10 ? 1000 : 0,
        peakWatts: h === 10 ? 150 : 0,
        categoryKwh: { compute: 0, display: 0, peripheral: 0, system: 0 },
        apps: {},
      })),
      apps: {},
    });
    const days = [
      mkDayWithWall('2026-12-26', 1.8),
      mkDayWithWall('2026-12-27', 2.9),
      mkDayWithWall('2026-12-28', 1.2, 0.18),
    ];
    expect(
      resolvePeriodWallKwh({
        days,
        scope: 'today',
        selectedDate: null,
        todayKey: '2026-12-28',
        curHour: 10,
        weekStart: '2026-12-22',
        billingStartDateKey: '2026-12-01',
        currentYearPrefix: '2026-',
        liveTodayKwh: 1.26,
        liveMonthKwh: 29.2,
      })
    ).toBeCloseTo(1.26, 6);
    expect(
      resolvePeriodWallKwh({
        days,
        scope: 'hour',
        selectedDate: null,
        todayKey: '2026-12-28',
        curHour: 10,
        weekStart: '2026-12-22',
        billingStartDateKey: '2026-12-01',
        currentYearPrefix: '2026-',
        liveTodayKwh: 1.26,
        liveMonthKwh: 29.2,
      })
    ).toBeCloseTo(0.24, 6);
    expect(
      resolvePeriodWallKwh({
        days,
        scope: 'today',
        selectedDate: '2026-12-27',
        todayKey: '2026-12-28',
        curHour: 10,
        weekStart: '2026-12-22',
        billingStartDateKey: '2026-12-01',
        currentYearPrefix: '2026-',
        liveTodayKwh: 1.26,
        liveMonthKwh: 29.2,
      })
    ).toBeCloseTo(2.9, 6);
    expect(
      resolvePeriodWallKwh({
        days,
        scope: 'week',
        selectedDate: null,
        todayKey: '2026-12-28',
        curHour: 10,
        weekStart: '2026-12-22',
        billingStartDateKey: '2026-12-01',
        currentYearPrefix: '2026-',
        liveTodayKwh: 1.26,
        liveMonthKwh: 29.2,
      })
    ).toBeCloseTo(1.8 + 2.9 + 1.26, 6);
    expect(
      resolvePeriodWallKwh({
        days,
        scope: 'month',
        selectedDate: null,
        todayKey: '2026-12-28',
        curHour: 10,
        weekStart: '2026-12-22',
        billingStartDateKey: '2026-12-01',
        currentYearPrefix: '2026-',
        liveTodayKwh: 1.26,
        liveMonthKwh: 29.2,
      })
    ).toBeCloseTo(29.2, 6);

    // Compute kWh resolution & 3-way reconciliation matches Overview CPU & GPU (0.407 kWh) vs Apps (0.226 kWh)
    const compToday = resolvePeriodComputeKwh({
      days,
      scope: 'today',
      selectedDate: null,
      todayKey: '2026-12-28',
      curHour: 10,
      weekStart: '2026-12-22',
      billingStartDateKey: '2026-12-01',
      currentYearPrefix: '2026-',
      liveTodayKwh: 1.26,
      liveComputeShare: 0.4,
    });
    expect(compToday).toBeCloseTo(1.2 * 0.4 + 0.06 * 0.4, 6);

    const fullRecon = computeAppWallReconciliation({
      wallKwh: 1.354,
      computeKwh: 0.407,
      visibleAppsKwh: 0.226,
      hiddenBackgroundKwh: 0,
      effectiveRateVndPerKwh: 2570.4,
    });
    expect(fullRecon.unattributedComputeKwh).toBeCloseTo(0.181, 6);
    expect(fullRecon.hardwareOverheadKwh).toBeCloseTo(0.947, 6);
    expect(
      fullRecon.allAppsKwh + fullRecon.unattributedComputeKwh + fullRecon.hardwareOverheadKwh
    ).toBeCloseTo(1.354, 6);
  });
});
