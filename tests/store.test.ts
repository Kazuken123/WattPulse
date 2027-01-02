import fs from 'fs';
import os from 'os';
import path from 'path';
import { afterEach, describe, expect, it } from 'vitest';
import { parseSrumCsv } from '../electron/srumImporter';
import { EnergyStore } from '../electron/store';
import type { RawSensorTick, WindowsBackfillPayload } from '../src/types/telemetry';

const tmpDirs: string[] = [];

function makeTempDir(): string {
  const d = fs.mkdtempSync(path.join(os.tmpdir(), 'wattpulse-test-'));
  tmpDirs.push(d);
  return d;
}

afterEach(() => {
  while (tmpDirs.length > 0) {
    const dir = tmpDirs.pop();
    if (dir && fs.existsSync(dir)) {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  }
});

function sampleTick(ts: number): RawSensorTick {
  return {
    ts,
    cpuWatts: 20,
    cpuSensorReal: true,
    cpuUtilPct: 18,
    gpuWatts: 40,
    gpuSensorReal: true,
    gpuUtilPct: 30,
    gpuTempC: 52,
    ramWatts: 4,
    ramUsedGb: 12,
    ramTotalGb: 32,
    diskPct: 2,
    dcInternalWatts: 90,
    displayWatts: 50,
    idleSec: 0,
    userActive: true,
    foregroundAppKey: 'chrome',
    foregroundTitle: 'Google Chrome',
    components: [
      {
        id: 'cpu-0',
        name: 'Intel Core i5-14400F',
        category: 'compute',
        subType: 'cpu',
        connectionType: 'Socket',
        watts: 20,
        maxWatts: 120,
        source: 'sensor',
        status: 'active',
        details: 'RAPL',
      },
      {
        id: 'gpu-0',
        name: 'RTX 5060',
        category: 'compute',
        subType: 'gpu',
        connectionType: 'PCIe',
        watts: 40,
        maxWatts: 145,
        source: 'sensor',
        status: 'active',
        details: 'NVML',
      },
      {
        id: 'monitor-0',
        name: 'MAY DP 34"',
        category: 'display',
        subType: 'monitor',
        connectionType: 'DisplayPort',
        watts: 50,
        maxWatts: 75,
        source: 'estimated',
        status: 'active',
        details: '3440x1440 180Hz',
      },
      {
        id: 'usb-kbd',
        name: 'USB Keyboard',
        category: 'peripheral',
        subType: 'keyboard',
        connectionType: 'USB',
        watts: 2,
        maxWatts: 2.5,
        source: 'usb-spec',
        status: 'active',
        details: 'USB',
      },
      {
        id: 'mobo-0',
        name: 'ASRock B760M',
        category: 'system',
        subType: 'motherboard',
        connectionType: 'ATX',
        watts: 28,
        maxWatts: 35,
        source: 'estimated',
        status: 'active',
        details: 'Board',
      },
    ],
    apps: [
      {
        appKey: 'chrome',
        name: 'Google Chrome',
        exeName: 'chrome.exe',
        exePath: 'C:\\chrome.exe',
        watts: 36,
        cpuWatts: 16,
        gpuWatts: 20,
        cpuPct: 12,
        gpuPct: 20,
        ramMb: 1200,
        isForeground: true,
        windowTitle: 'YouTube',
      },
      {
        appKey: 'wallpaper-engine',
        name: 'Wallpaper Engine',
        exeName: 'webwallpaper64.exe',
        exePath: 'C:\\wp.exe',
        watts: 18,
        cpuWatts: 4,
        gpuWatts: 14,
        cpuPct: 3,
        gpuPct: 10,
        ramMb: 350,
        isForeground: false,
        windowTitle: '',
      },
    ],
  };
}

describe('EnergyStore media setting compatibility', () => {
  it('normalizes only media consent without resetting unrelated malformed idle lists or user preferences', () => {
    const root = makeTempDir();
    fs.writeFileSync(path.join(root, 'settings.json'), JSON.stringify({
      fixedRateVnd: 7123, hudWidth: 515,
      powerAutomation: { activeMode: 'eco', protectedAppKeys: ['opera'], idlePolicy: {
        enabled: false, useCustomPolicy: true, schedules: [null], appOverrides: [null],
        keepAwakeApps: [{ appKey: 'opera', allowVideo: true }],
      } },
    }));
    const settings = new EnergyStore(root).getSettings();
    expect(settings.fixedRateVnd).toBe(7123);
    expect(settings.hudWidth).toBe(515);
    expect(settings.powerAutomation.activeMode).toBe('eco');
    expect(settings.powerAutomation.protectedAppKeys).toEqual(['opera']);
    const policy = settings.powerAutomation.idlePolicy!;
    expect(policy.enabled).toBe(false);
    expect(policy.useCustomPolicy).toBe(true);
    expect(policy.schedules).toEqual([null]);
    expect(policy.appOverrides).toEqual([null]);
    expect(policy.keepAwakeApps[0]).toMatchObject({
      appKey: 'opera', enabled: false, allowAudio: false, allowVideo: true, allowPresentation: false,
    });
  });
});

describe('EnergyStore PSU wall power, calibration, app attribution, and persistence', () => {
  it('computes AC wall power with PSU efficiency loss while excluding direct AC monitors from PSU loss', () => {
    const dir = makeTempDir();
    const store = new EnergyStore(dir);
    store.updateSettings({ psuEfficiency: 0.9 });

    // DC internal = CPU(20) + GPU(40) + KBD(2) + MOBO(28) = 90 W -> AC from PSU = 90 / 0.9 = 100 W (10 W PSU loss)
    // Direct AC = Monitor(50 W)
    // Total Wall AC = 150 W
    const snap = store.ingestTick(sampleTick(1_700_000_000_000));
    expect(snap.dcInternalWatts).toBeCloseTo(90, 1);
    expect(snap.psuLossWatts).toBeCloseTo(10, 1);
    expect(snap.displayWatts).toBeCloseTo(50, 1);
    expect(snap.wallWatts).toBeCloseTo(150, 1);
  });

  it('applies user component wattage override and custom wall accessories', () => {
    const dir = makeTempDir();
    const store = new EnergyStore(dir);
    store.updateSettings({
      psuEfficiency: 0.9,
      componentOverrides: { 'monitor-0': { watts: 35, enabled: true } },
      customAccessories: [
        {
          id: 'custom-1',
          name: 'Loa ngoài 2.1',
          category: 'peripheral',
          subType: 'audio',
          watts: 15,
          enabled: true,
          details: 'Loa bàn',
        },
      ],
    });

    // DC = 90 -> PSU AC = 100 W; Monitor override = 35 W; Custom AC speaker = 15 W => Total = 150 W
    const snap = store.ingestTick(sampleTick(1_700_000_000_000));
    expect(snap.displayWatts).toBeCloseTo(35, 1);
    expect(snap.peripheralWatts).toBeCloseTo(17, 1); // 2W kbd + 15W speaker
    expect(snap.wallWatts).toBeCloseTo(150, 1);
  });

  it('persists hourly buckets and per-app energy + foreground screen time cleanly across restarts', () => {
    const dir = makeTempDir();
    const store = new EnergyStore(dir);
    const t0 = new Date(2026, 11, 25, 18, 0, 0).getTime();

    store.ingestTick(sampleTick(t0));
    store.ingestTick(sampleTick(t0 + 2000)); // +2s elapsed
    store.flush();

    const reloaded = new EnergyStore(dir);
    const hist = reloaded.getHistoryPayload();
    expect(hist.days).toHaveLength(1);
    const day = hist.days[0];
    expect(day.date).toBe('2026-12-25');
    expect(day.activeSec).toBeCloseTo(3, 1); // 1s initial + 2s second tick
    expect(day.hours[18].kwh).toBeGreaterThan(0);
    expect(day.apps['chrome'].foregroundSec).toBeCloseTo(3, 1);
    expect(day.apps['chrome'].kwh).toBeGreaterThan(day.apps['wallpaper-engine'].kwh);
  });

  it('backfills Windows Event Log & Task Manager process history idempotently without double counting', () => {
    const dir = makeTempDir();
    const store = new EnergyStore(dir);
    const nowMs = new Date(2026, 11, 25, 18, 30, 0).getTime();
    const sessionStartMs = new Date(2026, 11, 25, 16, 30, 0).getTime();

    const hoursYesterday = Array(24).fill(0);
    hoursYesterday[19] = 3600;
    hoursYesterday[20] = 3600;
    const hoursToday = Array(24).fill(0);
    hoursToday[16] = 1800;
    hoursToday[17] = 3600;
    hoursToday[18] = 1800;

    const payload: WindowsBackfillPayload = {
      generatedAt: nowMs,
      currentSessionStartMs: sessionStartMs,
      sessionCount: 4,
      days: [
        { date: '2026-12-24', hourActiveSec: hoursYesterday },
        { date: '2026-12-25', hourActiveSec: hoursToday },
      ],
      taskManagerProcesses: [
        { appKey: 'wallpaper-engine', name: 'Wallpaper Engine', exeName: 'webwallpaper64.exe', cpuSec: 900, runtimeSec: 7200, ramMb: 350 },
        { appKey: 'chrome', name: 'Google Chrome', exeName: 'chrome.exe', cpuSec: 300, runtimeSec: 5400, ramMb: 1200 },
      ],
      appIcons: {},
    };

    const profile = {
      wallWatts: 160,
      categoryWatts: { compute: 60, display: 57, peripheral: 7, system: 36 },
    };

    store.applyWindowsBackfill(payload, profile);
    const afterFirst = store.getHistoryPayload();
    const yestKwh1 = afterFirst.days.find((d) => d.date === '2026-12-24')!.kwh;
    const todayKwh1 = afterFirst.days.find((d) => d.date === '2026-12-25')!.kwh;
    const wpKwh1 = afterFirst.days.find((d) => d.date === '2026-12-25')!.apps['wallpaper-engine'].kwh;

    expect(yestKwh1).toBeGreaterThan(0.25);
    expect(todayKwh1).toBeGreaterThan(0.25);
    expect(wpKwh1).toBeGreaterThan(0);

    // Re-running backfill must be idempotent (zero double counting)
    store.applyWindowsBackfill(payload, profile);
    const afterSecond = store.getHistoryPayload();
    expect(afterSecond.days.find((d) => d.date === '2026-12-24')!.kwh).toBeCloseTo(yestKwh1, 6);
    expect(afterSecond.days.find((d) => d.date === '2026-12-25')!.kwh).toBeCloseTo(todayKwh1, 6);
    expect(afterSecond.days.find((d) => d.date === '2026-12-25')!.apps['wallpaper-engine'].kwh).toBeCloseTo(wpKwh1, 6);
  });

  it('parses official Microsoft SRUM CSV rows and merges historical app data cleanly', () => {
    const csv = [
      'AppId,TimeStamp,CPUEnergyConsumption,TotalEnergyConsumption,Foreground,FaceTime',
      '\\Device\\HarddiskVolume3\\Program Files\\Google\\Chrome\\Application\\chrome.exe,2026-12-24:20:00:00,180000000,360000000,1,1800',
      '\\Device\\HarddiskVolume3\\Program Files (x86)\\Steam\\steamapps\\common\\wallpaper_engine\\bin\\webwallpaper64.exe,2026-12-24:20:00:00,72000000,180000000,0,0',
    ].join('\n');

    const parsed = parseSrumCsv(csv, 30);
    expect(parsed.hasEnergyMj).toBe(true);
    expect(parsed.records).toHaveLength(2);
    expect(parsed.records[0].appKey).toBe('chrome');
    expect(parsed.records[0].energyKwh).toBeCloseTo(0.1, 5); // 360,000,000 mJ = 0.1 kWh

    const dir = makeTempDir();
    const store = new EnergyStore(dir);
    store.applySrumRecords(parsed, {
      wallWatts: 150,
      categoryWatts: { compute: 60, display: 50, peripheral: 6, system: 34 },
    });
    const hist = store.getHistoryPayload();
    const dec24 = hist.days.find((d) => d.date === '2026-12-24')!;
    expect(dec24.apps['chrome'].kwh).toBeCloseTo(0.1, 4);
    expect(dec24.apps['wallpaper-engine'].kwh).toBeCloseTo(0.05, 4);
  });

  it('persists custom dragged HUD position across app restarts and resets cleanly to null', () => {
    const dir = makeTempDir();
    const store = new EnergyStore(dir);
    store.updateSettings({ hudPosition: { x: 1850, y: 240 } });

    const reloaded = new EnergyStore(dir);
    expect(reloaded.getSettings().hudPosition).toEqual({ x: 1850, y: 240 });

    reloaded.updateSettings({ hudPosition: null });
    const afterReset = new EnergyStore(dir);
    expect(afterReset.getSettings().hudPosition).toBeNull();
  });

  it('tracks per-hour app energy slices and sanitizes legacy Unknown/EMI + cryptic game keys on reload', () => {
    const dir = makeTempDir();
    // Seed a legacy history.json with Unknown, EMI, b1 + b1-win64-shipping, apk2, zenlesszonezero, starrail
    const legacy = {
      version: 2,
      days: {
        '2026-12-25': {
          date: '2026-12-25',
          kwh: 1.5,
          activeSec: 30000,
          totalTrackedSec: 30000,
          samples: 1000,
          sumWatts: 150000,
          peakWatts: 220,
          categoryKwh: { compute: 0.6, display: 0.5, peripheral: 0.1, system: 0.3 },
          hours: Array.from({ length: 24 }, (_, hour) => ({
            hour,
            kwh: 0,
            activeSec: 0,
            samples: 0,
            sumWatts: 0,
            peakWatts: 0,
            categoryKwh: { compute: 0, display: 0, peripheral: 0, system: 0 },
          })),
          apps: {
            unknown: { appKey: 'unknown', name: 'Unknown', exeName: 'Unknown.exe', kwh: 0.49, foregroundSec: 3000, backgroundSec: 0, peakWatts: 90, sumWatts: 5400, samples: 60, cpuKwh: 0.49, gpuKwh: 0, source: 'srum-taskmgr' },
            emi: { appKey: 'emi', name: 'EMI', exeName: 'EMI.exe', kwh: 0.37, foregroundSec: 16800, backgroundSec: 0, peakWatts: 50, sumWatts: 3000, samples: 60, cpuKwh: 0.37, gpuKwh: 0, source: 'srum-taskmgr' },
            'b1-win64-shipping': { appKey: 'b1-win64-shipping', name: 'B1-Win64-Shipping', exeName: 'b1-Win64-Shipping.exe', kwh: 0.0534, foregroundSec: 3300, backgroundSec: 0, peakWatts: 80, sumWatts: 4800, samples: 60, cpuKwh: 0.0534, gpuKwh: 0, source: 'srum-taskmgr' },
            b1: { appKey: 'b1', name: 'B1', exeName: 'b1.exe', kwh: 0.001, foregroundSec: 600, backgroundSec: 0, peakWatts: 10, sumWatts: 600, samples: 60, cpuKwh: 0.001, gpuKwh: 0, source: 'srum-taskmgr' },
            apk2: { appKey: 'apk2', name: 'APK2', exeName: 'APK2.exe', kwh: 0.012, foregroundSec: 6900, backgroundSec: 0, peakWatts: 30, sumWatts: 1800, samples: 60, cpuKwh: 0.012, gpuKwh: 0, source: 'srum-taskmgr' },
            zenlesszonezero: { appKey: 'zenlesszonezero', name: 'ZenlessZoneZero', exeName: 'ZenlessZoneZero.exe', kwh: 0.0092, foregroundSec: 1800, backgroundSec: 0, peakWatts: 40, sumWatts: 2400, samples: 60, cpuKwh: 0.0092, gpuKwh: 0, source: 'srum-taskmgr' },
            starrail: { appKey: 'starrail', name: 'StarRail', exeName: 'StarRail.exe', kwh: 0.0017, foregroundSec: 1200, backgroundSec: 0, peakWatts: 20, sumWatts: 1200, samples: 60, cpuKwh: 0.0017, gpuKwh: 0, source: 'srum-taskmgr' },
          },
        },
      },
      appIcons: {},
    };
    fs.writeFileSync(path.join(dir, 'history.json'), JSON.stringify(legacy), 'utf8');

    const store = new EnergyStore(dir);
    const t0 = new Date(2026, 11, 25, 20, 15, 0).getTime();
    store.ingestTick(sampleTick(t0));
    store.ingestTick(sampleTick(t0 + 2000));

    const day = store.getHistoryPayload().days.find((d) => d.date === '2026-12-25')!;
    // Junk buckets gone
    expect(day.apps['unknown']).toBeUndefined();
    expect(day.apps['emi']).toBeUndefined();
    // All 4 games cleanly canonicalized and merged
    expect(day.apps['black-myth-wukong'].name).toBe('Black Myth: Wukong');
    expect(day.apps['black-myth-wukong'].kwh).toBeCloseTo(0.0544, 4);
    expect(day.apps['black-myth-wukong'].foregroundSec).toBe(3900);
    expect(day.apps['demon-slayer-2'].name).toBe('Demon Slayer: Hinokami Chronicles 2');
    expect(day.apps['zenless-zone-zero'].name).toBe('Zenless Zone Zero');
    expect(day.apps['honkai-star-rail'].name).toBe('Honkai: Star Rail');
    // Hourly app slice recorded for hour 20
    expect(day.hours[20].apps?.['chrome']).toBeDefined();
    expect(day.hours[20].apps?.['chrome'].kwh).toBeGreaterThan(0);
    expect(day.hours[20].apps?.['chrome'].foregroundSec).toBeCloseTo(3, 1);
  });

  it('persists daily/monthly counterfactual savings and baselineProfile across restarts with EVN marginal pricing', () => {
    const dir = makeTempDir();
    const store = new EnergyStore(dir);
    store.updateSettings({
      tariffMode: 'fixed',
      fixedRateVnd: 3000,
    });

    const t0 = new Date(2026, 11, 25, 20, 0, 0).getTime();
    store.ingestTick(sampleTick(t0));
    const sav = store.recordSavingsTick(
      {
        bucketId: 'game-menu-idle',
        bucketLabel: 'Game đứng menu / Idle 3D',
        calibrationSource: 'bucket-calibrated',
        baselineWallWatts: 190,
        savedWattsTotal: 36,
        modeAndHzWatts: 18,
        appMitigationWatts: 18,
        monitorOffWatts: 0,
      },
      3600, // 1 hour @ 36 W saved = 0.036 kWh = 108 VND @ 3000 VND/kWh
      t0
    );

    expect(sav.todaySavedKwh).toBeCloseTo(0.036, 4);
    expect(sav.todaySavedVnd).toBeCloseTo(108, 1);
    expect(sav.monthSavedKwh).toBeCloseTo(0.036, 4);
    expect(sav.monthSavedVnd).toBeCloseTo(108, 1);
    store.flush();

    const reloaded = new EnergyStore(dir);
    const hist = reloaded.getHistoryPayload();
    const dec25 = hist.days.find((d) => d.date === '2026-12-25')!;
    expect(dec25.savedKwh).toBeCloseTo(0.036, 4);
    expect(dec25.savedModeKwh).toBeCloseTo(0.018, 4);
    expect(dec25.savedAppKwh).toBeCloseTo(0.018, 4);
    expect(hist.baselineProfile?.setupStartedDateKey).toBe('2026-12-25');
  });
});
