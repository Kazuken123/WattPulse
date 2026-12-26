import { ChildProcess, execFile, spawn } from 'child_process';
import fs from 'fs';
import path from 'path';
import type { RawSensorTick, WindowsBackfillPayload } from '../src/types/telemetry';

export class SensorBridge {
  private proc: ChildProcess | null = null;
  private buffer = '';
  private stopped = false;
  private restartTimer: NodeJS.Timeout | null = null;
  private readonly exePath: string;
  private readonly onTick: (tick: RawSensorTick) => void;
  private readonly onError?: (err: string) => void;
  private readonly onAltChange?: (down: boolean) => void;

  constructor(
    exePath: string,
    onTick: (tick: RawSensorTick) => void,
    onError?: (err: string) => void,
    onAltChange?: (down: boolean) => void
  ) {
    this.exePath = exePath;
    this.onTick = onTick;
    this.onError = onError;
    this.onAltChange = onAltChange;
  }

  public static resolveSensorExe(isPackaged: boolean, resourcesPath: string, appPath: string): string {
    const candidates = isPackaged
      ? [path.join(resourcesPath, 'native', 'WattPulseSensor.exe')]
      : [
          path.join(appPath, 'native', 'bin', 'WattPulseSensor.exe'),
          path.join(process.cwd(), 'native', 'bin', 'WattPulseSensor.exe'),
        ];
    for (const c of candidates) {
      if (fs.existsSync(c)) return c;
    }
    return candidates[0];
  }

  public static runHistoryBackfill(exePath: string, days = 30): Promise<WindowsBackfillPayload | null> {
    return new Promise((resolve) => {
      if (!fs.existsSync(exePath)) {
        resolve(null);
        return;
      }
      execFile(
        exePath,
        ['--history-backfill', '--days', String(days)],
        { windowsHide: true, timeout: 20_000, maxBuffer: 16 * 1024 * 1024 },
        (err, stdout) => {
          if (err || !stdout) {
            resolve(null);
            return;
          }
          try {
            const line = stdout.trim().split(/\r?\n/).find((l) => l.startsWith('{'));
            if (!line) {
              resolve(null);
              return;
            }
            resolve(JSON.parse(line) as WindowsBackfillPayload);
          } catch {
            resolve(null);
          }
        }
      );
    });
  }

  public start(): void {
    this.stopped = false;
    this.launch();
  }

  private launch(): void {
    if (this.stopped) return;
    if (!fs.existsSync(this.exePath)) {
      this.onError?.(`Không tìm thấy cảm biến hệ thống tại ${this.exePath}`);
      return;
    }

    this.buffer = '';
    const child = spawn(this.exePath, [], {
      windowsHide: true,
      stdio: ['pipe', 'pipe', 'pipe'],
    });
    this.proc = child;

    child.stdout?.setEncoding('utf8');
    child.stdout?.on('data', (chunk: string) => {
      this.buffer += chunk;
      let nl = this.buffer.indexOf('\n');
      while (nl !== -1) {
        const line = this.buffer.slice(0, nl).trim();
        this.buffer = this.buffer.slice(nl + 1);
        if (line.startsWith('{')) {
          try {
            const parsed = JSON.parse(line) as RawSensorTick & { _ctrl?: string; down?: boolean };
            if (parsed._ctrl === 'alt') {
              this.onAltChange?.(Boolean(parsed.down));
            } else {
              this.onTick(parsed);
            }
          } catch {
            // skip partial/malformed line
          }
        }
        nl = this.buffer.indexOf('\n');
      }
    });

    child.stderr?.setEncoding('utf8');
    child.stderr?.on('data', (chunk: string) => {
      const msg = chunk.trim();
      if (msg) this.onError?.(msg);
    });

    child.on('exit', () => {
      this.proc = null;
      if (!this.stopped) {
        this.restartTimer = setTimeout(() => this.launch(), 2500);
      }
    });
  }

  public setCadenceMode(mode: 'hud' | 'dashboard'): void {
    try {
      if (this.proc && this.proc.stdin && !this.proc.stdin.destroyed) {
        this.proc.stdin.write(`mode:${mode}\n`);
      }
    } catch {
      // ignore if process restarting
    }
  }

  public stop(): void {
    this.stopped = true;
    if (this.restartTimer) {
      clearTimeout(this.restartTimer);
      this.restartTimer = null;
    }
    if (this.proc) {
      try {
        this.proc.stdin?.end();
        this.proc.kill();
      } catch {
        // ignore
      }
      this.proc = null;
    }
  }
}
