import { execFile } from 'child_process';
import fs from 'fs';
import os from 'os';
import path from 'path';
import { canonicalizeAppIdentity } from '../src/lib/appCatalog';

export interface SrumAppHourRecord {
  date: string; // YYYY-MM-DD (local)
  hour: number; // 0..23
  appKey: string;
  name: string;
  exeName: string;
  energyKwh: number; // from TotalEnergyConsumption (mJ -> kWh), 0 if desktop lacks E3 mJ
  cpuEnergyKwh: number;
  activeSec: number; // from FaceTime / Foreground duration if present
  isForeground: boolean;
}

export interface SrumParseResult {
  records: SrumAppHourRecord[];
  rowCount: number;
  hasEnergyMj: boolean;
}

function splitCsvLine(line: string): string[] {
  const cols: string[] = [];
  let cur = '';
  let inQuotes = false;
  for (let i = 0; i < line.length; i++) {
    const ch = line[i];
    if (ch === '"') {
      if (inQuotes && line[i + 1] === '"') {
        cur += '"';
        i++;
      } else {
        inQuotes = !inQuotes;
      }
    } else if (ch === ',' && !inQuotes) {
      cols.push(cur.trim());
      cur = '';
    } else {
      cur += ch;
    }
  }
  cols.push(cur.trim());
  return cols;
}

export function normalizeSrumAppId(rawAppId: string): { appKey: string; name: string; exeName: string } | null {
  const id = canonicalizeAppIdentity(rawAppId);
  if (!id) return null;
  return { appKey: id.appKey, name: id.name, exeName: id.exeName };
}

function parseSrumTimestamp(raw: string): Date | null {
  const s = (raw || '').trim();
  if (!s) return null;
  // Formats like "2026-12-25:14:00:00" or "2026-12-25 14:00:00" or ISO
  const normalized = s.replace(/^(\d{4}-\d{2}-\d{2}):(\d{2}:\d{2})/, '$1T$2');
  const dt = new Date(normalized);
  if (!Number.isNaN(dt.getTime())) return dt;
  return null;
}

export function parseSrumCsv(csvContent: string, maxDaysBack = 30): SrumParseResult {
  const lines = csvContent.split(/\r?\n/).filter((l) => l.trim().length > 0);
  if (lines.length < 2) return { records: [], rowCount: 0, hasEnergyMj: false };

  const headers = splitCsvLine(lines[0]).map((h) => h.toLowerCase().replace(/[^a-z0-9]/g, ''));
  const findCol = (...candidates: string[]) =>
    headers.findIndex((h) => candidates.some((c) => h === c || h.includes(c)));

  const appIdx = findCol('appid', 'application', 'appname');
  const timeIdx = findCol('timestamp', 'time');
  const totalEIdx = findCol('totalenergyconsumption', 'totalenergy');
  const cpuEIdx = findCol('cpuenergyconsumption', 'cpuenergy');
  const fgIdx = findCol('foreground', 'isinforeground');
  const faceIdx = findCol('facetime', 'activeduration', 'duration');
  const faceIsFacetime = faceIdx >= 0 && headers[faceIdx].includes('facetime');

  if (appIdx === -1 || timeIdx === -1) {
    return { records: [], rowCount: 0, hasEnergyMj: false };
  }

  const cutoffMs = Date.now() - maxDaysBack * 86_400_000;
  const records: SrumAppHourRecord[] = [];
  let hasEnergyMj = false;

  for (let i = 1; i < lines.length; i++) {
    const cols = splitCsvLine(lines[i]);
    if (cols.length <= Math.max(appIdx, timeIdx)) continue;

    const dt = parseSrumTimestamp(cols[timeIdx]);
    if (!dt || dt.getTime() < cutoffMs) continue;

    const appInfo = normalizeSrumAppId(cols[appIdx]);
    if (!appInfo) continue;

    const totalMj = totalEIdx >= 0 ? Number(cols[totalEIdx]) || 0 : 0;
    const cpuMj = cpuEIdx >= 0 ? Number(cols[cpuEIdx]) || 0 : 0;
    if (totalMj > 0 || cpuMj > 0) hasEnergyMj = true;

    const isFg =
      fgIdx >= 0
        ? cols[fgIdx] === '1' || cols[fgIdx].toLowerCase() === 'true'
        : false;

    let activeSec = 0;
    if (faceIdx >= 0) {
      const rawDur = Number(cols[faceIdx]) || 0;
      if (!Number.isFinite(rawDur) || rawDur <= 0) activeSec = 0;
      else if (faceIsFacetime && rawDur > 3600) activeSec = Math.min(3600, rawDur / 1e7);
      else if (rawDur > 3_600_000) activeSec = Math.min(3600, rawDur / 1e7);
      else if (rawDur > 3600) activeSec = Math.min(3600, rawDur / 1000);
      else activeSec = rawDur;
    } else if (isFg) {
      // Standard SRUM energy row represents up to 1 active hourly slice when Foreground=1
      activeSec = 300;
    }

    const y = dt.getFullYear();
    const m = String(dt.getMonth() + 1).padStart(2, '0');
    const d = String(dt.getDate()).padStart(2, '0');

    records.push({
      date: `${y}-${m}-${d}`,
      hour: dt.getHours(),
      appKey: appInfo.appKey,
      name: appInfo.name,
      exeName: appInfo.exeName,
      energyKwh: totalMj > 0 ? totalMj / 3_600_000_000 : 0,
      cpuEnergyKwh: cpuMj > 0 ? cpuMj / 3_600_000_000 : 0,
      activeSec,
      isForeground: isFg,
    });
  }

  return { records, rowCount: lines.length - 1, hasEnergyMj };
}

/**
 * Runs Microsoft's signed `powercfg.exe /srumutil /output <tmp.csv> /csv` via Windows UAC
 * (1-click Administrator prompt) to pull up to 30 days of official Task Manager / SRUM history.
 */
export function runElevatedSrumExport(): Promise<{ ok: boolean; parsed?: SrumParseResult; error?: string }> {
  return new Promise((resolve) => {
    const tmpCsv = path.join(os.tmpdir(), `wattpulse-srum-${Date.now()}.csv`);
    const psCmd = [
      `$p = Start-Process -FilePath 'powercfg.exe'`,
      `-ArgumentList '/srumutil', '/output', '${tmpCsv.replace(/'/g, "''")}', '/csv'`,
      `-Verb RunAs -WindowStyle Hidden -PassThru -Wait;`,
      `exit $p.ExitCode`,
    ].join(' ');

    execFile(
      'powershell.exe',
      ['-NoProfile', '-WindowStyle', 'Hidden', '-Command', psCmd],
      { timeout: 60_000 },
      (err) => {
        try {
          if (!fs.existsSync(tmpCsv) || fs.statSync(tmpCsv).size === 0) {
            resolve({
              ok: false,
              error: err
                ? 'Bạn đã hủy quyền Quản trị viên (UAC) hoặc Windows SRUM không trả dữ liệu.'
                : 'Windows không xuất được tệp SRUM CSV.',
            });
            return;
          }
          const content = fs.readFileSync(tmpCsv, 'utf8');
          const parsed = parseSrumCsv(content, 30);
          resolve({ ok: true, parsed });
        } catch (readErr) {
          resolve({
            ok: false,
            error: readErr instanceof Error ? readErr.message : 'Lỗi đọc dữ liệu SRUM.',
          });
        } finally {
          try {
            if (fs.existsSync(tmpCsv)) fs.unlinkSync(tmpCsv);
          } catch {
            // ignore cleanup error
          }
        }
      }
    );
  });
}
