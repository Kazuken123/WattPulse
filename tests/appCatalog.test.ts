import { describe, expect, it } from 'vitest';
import { canonicalizeAppIdentity, isIgnoredNonApp } from '../src/lib/appCatalog';
import { parseSrumCsv } from '../electron/srumImporter';

describe('App catalog & SRUM game normalization', () => {
  it('filters out non-app SRUM aggregate buckets like Unknown and EMI', () => {
    expect(isIgnoredNonApp('Unknown')).toBe(true);
    expect(isIgnoredNonApp('EMI')).toBe(true);
    expect(isIgnoredNonApp('emi.exe')).toBe(true);
    expect(isIgnoredNonApp('Idle')).toBe(true);
    expect(canonicalizeAppIdentity('Unknown')).toBeNull();
    expect(canonicalizeAppIdentity('EMI')).toBeNull();
  });

  it('maps Wukong, Demon Slayer 2, ZZZ, HSR, Naruto, and PCBS2 to clean canonical names', () => {
    const wukongMain = canonicalizeAppIdentity('\\Device\\HarddiskVolume5\\SteamLibrary\\steamapps\\common\\BlackMythWukong\\b1\\Binaries\\Win64\\b1-Win64-Shipping.exe');
    const wukongLauncher = canonicalizeAppIdentity('b1');
    expect(wukongMain?.appKey).toBe('black-myth-wukong');
    expect(wukongMain?.name).toBe('Black Myth: Wukong');
    expect(wukongLauncher?.appKey).toBe('black-myth-wukong');

    const ds2 = canonicalizeAppIdentity('APK2.exe');
    const ds2Ship = canonicalizeAppIdentity('APK2-Win64-Shipping');
    expect(ds2?.appKey).toBe('demon-slayer-2');
    expect(ds2?.name).toBe('Demon Slayer: Hinokami Chronicles 2');
    expect(ds2Ship?.appKey).toBe('demon-slayer-2');

    const zzz = canonicalizeAppIdentity('D:\\ZenlessZoneZero Game\\ZenlessZoneZero.exe');
    expect(zzz?.appKey).toBe('zenless-zone-zero');
    expect(zzz?.name).toBe('Zenless Zone Zero');

    const hsr = canonicalizeAppIdentity('D:\\Star Rail Games\\StarRail.exe');
    expect(hsr?.appKey).toBe('honkai-star-rail');
    expect(hsr?.name).toBe('Honkai: Star Rail');

    const naruto = canonicalizeAppIdentity('NSUNSC');
    expect(naruto?.appKey).toBe('naruto-storm-connections');
    expect(naruto?.name).toBe('Naruto x Boruto Storm Connections');

    const pcbs2 = canonicalizeAppIdentity('PCBS2');
    expect(pcbs2?.appKey).toBe('pc-building-sim-2');
    expect(pcbs2?.name).toBe('PC Building Simulator 2');
  });

  it('derives clean game names from arbitrary Steam common install paths', () => {
    const game = canonicalizeAppIdentity('D:\\SteamLibrary\\steamapps\\common\\Hollow Knight\\hollow_knight.exe');
    expect(game?.name).toBe('Hollow Knight');
    expect(game?.isGame).toBe(true);
  });

  it('parses SRUM CSV rows while dropping EMI/Unknown and mapping games with hourly timestamps', () => {
    const now = new Date();
    const y = now.getFullYear();
    const m = String(now.getMonth() + 1).padStart(2, '0');
    const d = String(now.getDate()).padStart(2, '0');
    const csv = [
      'AppId,UserId,TimeStamp,Foreground,TotalEnergyConsumption,CPUEnergyConsumption,FaceTime',
      `Unknown,S-1-5-18,${y}-${m}-${d}:14:00:00,1,1500000000,1500000000,1800`,
      `EMI,S-1-5-18,${y}-${m}-${d}:14:00:00,1,1200000000,1200000000,1800`,
      `\\Device\\HarddiskVolume5\\SteamLibrary\\steamapps\\common\\BlackMythWukong\\b1\\Binaries\\Win64\\b1-Win64-Shipping.exe,S-1-5-21,${y}-${m}-${d}:15:00:00,1,192000000,192000000,3300`,
      `\\Device\\HarddiskVolume5\\ZenlessZoneZero Game\\ZenlessZoneZero.exe,S-1-5-21,${y}-${m}-${d}:16:00:00,1,33120000,33120000,1800`,
    ].join('\n');

    const parsed = parseSrumCsv(csv, 30);
    expect(parsed.records).toHaveLength(2);
    expect(parsed.records[0].appKey).toBe('black-myth-wukong');
    expect(parsed.records[0].name).toBe('Black Myth: Wukong');
    expect(parsed.records[0].hour).toBe(15);
    expect(parsed.records[1].appKey).toBe('zenless-zone-zero');
    expect(parsed.records[1].name).toBe('Zenless Zone Zero');
    expect(parsed.records[1].hour).toBe(16);
  });
});
