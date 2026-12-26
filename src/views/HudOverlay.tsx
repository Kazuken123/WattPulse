import { useCallback, useEffect, useRef, useState } from 'react';
import type { AppSettings, LiveSnapshot } from '../types/telemetry';
import { DEFAULT_SETTINGS } from '../lib/tariff';
import { getPowerModeProfile } from '../lib/powerModes';
import { formatKwh, formatVnd, formatWatts } from '../lib/format';

/**
 * Ultra-lean zero-animation-loop HUD overlay (no motion/react, no backdrop-blur GPU shader,
 * no 180Hz keyframe animations). Only repaints when telemetry ticks arrive or user clicks/drags.
 */
export function HudOverlay() {
  const [snapshot, setSnapshot] = useState<LiveSnapshot | null>(null);
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [awake, setAwake] = useState(false);
  const [dragging, setDragging] = useState(false);

  const awakeRef = useRef(false);
  const sleepTimerRef = useRef<number | null>(null);
  const dragStateRef = useRef<{
    active: boolean;
    moved: boolean;
    wasAwakeAtDown: boolean;
    startX: number;
    startY: number;
    pointerId: number;
  }>({ active: false, moved: false, wasAwakeAtDown: false, startX: 0, startY: 0, pointerId: -1 });
  const rafMovePending = useRef(false);

  const setSleepSoon = useCallback((durationMs: number) => {
    if (sleepTimerRef.current !== null) {
      window.clearTimeout(sleepTimerRef.current);
    }
    sleepTimerRef.current = window.setTimeout(() => {
      awakeRef.current = false;
      setAwake(false);
      window.wattpulse?.setHudAwake(false);
      sleepTimerRef.current = null;
    }, durationMs);
  }, []);

  const wakeBriefly = useCallback(
    (durationMs = 6000) => {
      awakeRef.current = true;
      setAwake(true);
      window.wattpulse?.setHudAwake(true);
      setSleepSoon(durationMs);
    },
    [setSleepSoon]
  );

  useEffect(() => {
    document.documentElement.classList.add('hud-mode');
    let unsubTick: (() => void) | undefined;
    let unsubSet: (() => void) | undefined;

    window.wattpulse?.getInitialState().then((st) => {
      if (st.settings) setSettings(st.settings);
      if (st.snapshot) setSnapshot(st.snapshot);
    });

    unsubTick = window.wattpulse?.onTick((s) => setSnapshot(s));
    unsubSet = window.wattpulse?.onSettingsUpdate((s) => setSettings(s));

    return () => {
      unsubTick?.();
      unsubSet?.();
      if (sleepTimerRef.current !== null) {
        window.clearTimeout(sleepTimerRef.current);
      }
      window.wattpulse?.setHudAwake(false);
    };
  }, []);

  const wallW = snapshot?.wallWatts ?? 0;
  const todayKwh = snapshot?.todayKwh ?? 0;
  const todayVnd = snapshot?.todayCostVnd ?? 0;
  const monthKwh = snapshot?.monthKwh ?? 0;
  const monthVnd = snapshot?.monthCostVnd ?? 0;
  const savedWattsNow = snapshot?.savings?.savedWattsNow ?? 0;
  const todaySavedKwh = snapshot?.savings?.todaySavedKwh ?? 0;
  const todaySavedVnd = snapshot?.savings?.todaySavedVnd ?? 0;
  const monthSavedKwh = snapshot?.savings?.monthSavedKwh ?? 0;
  const monthSavedVnd = snapshot?.savings?.monthSavedVnd ?? 0;
  const baselineWallW = snapshot?.savings?.baselineWallWattsNow ?? wallW;
  const cycleLabel =
    snapshot?.billingCycleLabel ??
    `Tháng ${new Date().getMonth() + 1} (từ 01/${String(new Date().getMonth() + 1).padStart(2, '0')})`;
  const expanded = settings.hudExpanded;
  const topApp = snapshot?.apps?.[0];

  const isLight = settings.theme === 'light';
  const idleOpacity = settings.hudIdleOpacity ?? 0.35;
  const activeOpacity = settings.hudOpacity ?? 0.96;

  // Transparent when idle; ONLY brightens when clicked or dragged (NEVER on hover!)
  const visualOpacity = awake || dragging ? activeOpacity : idleOpacity;

  const bgStyle = isLight ? 'rgba(248, 248, 252, 0.96)' : 'rgba(14, 15, 20, 0.96)';
  const borderStyle = isLight
    ? dragging || awake
      ? '1px solid rgba(10, 132, 255, 0.55)'
      : '1px solid rgba(17, 17, 20, 0.16)'
    : dragging || awake
      ? '1px solid rgba(10, 132, 255, 0.65)'
      : '1px solid rgba(255, 255, 255, 0.16)';

  const handlePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    if ((e.target as HTMLElement).closest('button')) return;

    e.currentTarget.setPointerCapture(e.pointerId);
    const alreadyAwake = awakeRef.current;

    dragStateRef.current = {
      active: true,
      moved: false,
      wasAwakeAtDown: alreadyAwake,
      startX: e.screenX,
      startY: e.screenY,
      pointerId: e.pointerId,
    };

    wakeBriefly(6000);
    window.wattpulse?.hudDragStart();
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const st = dragStateRef.current;
    if (!st.active) return;

    const dist = Math.hypot(e.screenX - st.startX, e.screenY - st.startY);
    if (!st.moved && dist >= 4) {
      st.moved = true;
      setDragging(true);
    }

    if (st.moved && !rafMovePending.current) {
      rafMovePending.current = true;
      window.requestAnimationFrame(() => {
        rafMovePending.current = false;
        if (dragStateRef.current.active) {
          window.wattpulse?.hudDragMove();
        }
      });
    }
  };

  const finishPointer = (e: React.PointerEvent<HTMLDivElement>, cancelled: boolean) => {
    const st = dragStateRef.current;
    if (!st.active) return;

    const wasMoved = st.moved;
    const wasAlreadyAwake = st.wasAwakeAtDown;
    dragStateRef.current.active = false;
    dragStateRef.current.moved = false;
    setDragging(false);

    try {
      if (e.currentTarget.hasPointerCapture(st.pointerId)) {
        e.currentTarget.releasePointerCapture(st.pointerId);
      }
    } catch {
      // ignore
    }

    window.wattpulse?.hudDragEnd(wasMoved);

    if (cancelled) return;
    if (wasMoved) {
      wakeBriefly(4500);
      return;
    }
    if (!wasAlreadyAwake) {
      wakeBriefly(6000);
      return;
    }
    window.wattpulse?.openDashboard();
    setSleepSoon(1500);
  };

  const handleWheel = (e: React.WheelEvent<HTMLDivElement>) => {
    if (!awakeRef.current) return;
    const step = e.deltaY < 0 ? 16 : -16;
    const curW = settings.hudWidth ?? 412;
    const nextW = Math.max(340, Math.min(540, curW + step));
    if (nextW !== curW) {
      setSettings((prev) => ({ ...prev, hudWidth: nextW }));
      window.wattpulse?.setHudWidth(nextW);
    }
    wakeBriefly(6000);
  };

  const modeId = snapshot?.automation?.effectiveMode ?? settings.powerAutomation?.activeMode ?? 'balanced';
  const modeProfile = getPowerModeProfile(modeId);

  return (
    <div className="w-full h-full p-1 flex items-start justify-end">
      <div
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={(e) => finishPointer(e, false)}
        onPointerCancel={(e) => finishPointer(e, true)}
        onWheel={handleWheel}
        className={`w-full rounded-[18px] px-3 py-2.5 overflow-hidden ${
          dragging ? 'cursor-grabbing' : awake ? 'cursor-grab' : 'cursor-pointer'
        }`}
        style={{
          opacity: visualOpacity,
          transition: dragging ? 'none' : 'opacity 220ms ease-out',
          background: bgStyle,
          border: borderStyle,
          boxShadow: isLight
            ? '0 4px 16px rgba(0,0,0,0.12), inset 0 1px 0 rgba(255,255,255,0.9)'
            : '0 6px 18px rgba(0,0,0,0.45), inset 0 1px 0 rgba(255,255,255,0.10)',
          color: isLight ? '#111114' : '#F5F5F7',
        }}
      >
        {/* Main Compact Strip */}
        <div className="flex items-center justify-between gap-2">
          <div className="flex flex-1 items-center justify-between gap-2">
            {/* Subtle grip + Live Power */}
            <div className="flex items-center gap-1.5 shrink-0">
              <svg
                width="10"
                height="14"
                viewBox="0 0 10 14"
                fill="currentColor"
                className="shrink-0 -ml-0.5"
                style={{
                  color: awake
                    ? '#0A84FF'
                    : isLight
                      ? 'rgba(0,0,0,0.28)'
                      : 'rgba(255,255,255,0.28)',
                }}
              >
                <circle cx="3" cy="3" r="1.2" />
                <circle cx="7" cy="3" r="1.2" />
                <circle cx="3" cy="7" r="1.2" />
                <circle cx="7" cy="7" r="1.2" />
                <circle cx="3" cy="11" r="1.2" />
                <circle cx="7" cy="11" r="1.2" />
              </svg>
              <div className="relative flex h-7 w-7 shrink-0 items-center justify-center rounded-[9px] bg-[#0A84FF]/18 text-[#0A84FF]">
                <svg width="14" height="14" viewBox="0 0 24 24" fill="currentColor">
                  <path d="M13 2L4 14h7l-1 8 9-12h-7l1-8z" />
                </svg>
                <span className="absolute -top-0.5 -right-0.5 h-2 w-2 rounded-full bg-[#30D158] ring-2 ring-[#0E0F14]" />
              </div>
              <div className="whitespace-nowrap">
                <div className="font-mono-num text-[14.5px] font-bold leading-tight tracking-tight">
                  {formatWatts(wallW, 1)}
                </div>
                <div
                  className="text-[9.5px] leading-tight"
                  style={{ color: isLight ? '#6E6E78' : '#8E8E98' }}
                >
                  Công suất
                </div>
              </div>
            </div>

            <div
              className="h-6 w-[1px] shrink-0"
              style={{ background: isLight ? 'rgba(0,0,0,0.1)' : 'rgba(255,255,255,0.12)' }}
            />

            {/* Energy kWh */}
            <div className="text-right whitespace-nowrap shrink-0">
              <div className="font-mono-num text-[13px] font-semibold leading-tight text-[#38BDF8]">
                {formatKwh(todayKwh)}
              </div>
              <div
                className="text-[9.5px] leading-tight"
                style={{ color: isLight ? '#6E6E78' : '#8E8E98' }}
              >
                Hôm nay
              </div>
            </div>

            <div
              className="h-6 w-[1px] shrink-0"
              style={{ background: isLight ? 'rgba(0,0,0,0.1)' : 'rgba(255,255,255,0.12)' }}
            />

            {/* Electricity Cost VND */}
            <div className="text-right whitespace-nowrap shrink-0">
              <div className="font-mono-num text-[13.5px] font-bold leading-tight text-[#30D158]">
                {formatVnd(todayVnd)}
              </div>
              <div
                className="text-[9.5px] leading-tight"
                style={{ color: isLight ? '#6E6E78' : '#8E8E98' }}
              >
                Tiền hôm nay
              </div>
            </div>
          </div>

          {/* Micro Actions */}
          <div className="flex flex-col gap-0.5 pl-0.5 shrink-0">
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                if (!awakeRef.current) {
                  wakeBriefly(6000);
                  return;
                }
                window.wattpulse?.openDashboard();
                setSleepSoon(1500);
              }}
              title="Mở ứng dụng WattPulse"
              className="p-1 rounded-md cursor-pointer"
              style={{ color: isLight ? '#5C5C66' : '#A1A1AA' }}
            >
              <svg width="11" height="11" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.8">
                <path d="M9.5 2.5h4v4M13.5 2.5L8.5 7.5M6.5 13.5h-4v-4M2.5 13.5l5-5" />
              </svg>
            </button>
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                wakeBriefly(8000);
                window.wattpulse?.setHudExpanded(!expanded);
              }}
              title={expanded ? 'Thu gọn HUD' : 'Mở rộng chi tiết HUD'}
              className="p-1 rounded-md cursor-pointer"
              style={{ color: isLight ? '#5C5C66' : '#A1A1AA' }}
            >
              <svg width="11" height="11" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="2">
                {expanded ? <path d="M4 10l4-4 4 4" /> : <path d="M4 6l4 4 4-4" />}
              </svg>
            </button>
          </div>
        </div>

        {/* Always-Visible Compact Monthly Total + Mode/Budget Indicator */}
        <div
          className="mt-2 pt-1.5 flex items-center justify-between gap-2 text-[11px] whitespace-nowrap"
          style={{
            borderTop: isLight ? '1px solid rgba(0,0,0,0.08)' : '1px solid rgba(255,255,255,0.09)',
          }}
        >
          <span
            className="flex items-center gap-1.5 min-w-0 truncate"
            style={{ color: isLight ? '#5C5C66' : '#9A9AA6' }}
          >
            <span
              className="inline-block h-1.5 w-1.5 rounded-full shrink-0"
              style={{ background: modeProfile.accentColor }}
              title={`Chế độ: ${modeProfile.name}`}
            />
            <span>
              Tổng <strong style={{ color: isLight ? '#111114' : '#F5F5F7' }}>{cycleLabel}</strong>
            </span>
          </span>
          <div className="flex items-center gap-2 font-mono-num shrink-0">
            <span className="font-semibold text-[#38BDF8]">{formatKwh(monthKwh)}</span>
            <span style={{ color: isLight ? 'rgba(0,0,0,0.22)' : 'rgba(255,255,255,0.22)' }}>·</span>
            <span
              className="font-bold"
              style={{
                color:
                  snapshot?.budget?.status === 'exceeded'
                    ? '#FF453A'
                    : snapshot?.budget?.status === 'warning'
                      ? '#FF9F0A'
                      : '#30D158',
              }}
            >
              {formatVnd(monthVnd)}
            </span>
          </div>
        </div>

        {/* Always-Visible Compact Counterfactual Savings Strip */}
        <div
          className="mt-1.5 pt-1.5 flex items-center justify-between gap-2 text-[10.5px] whitespace-nowrap"
          style={{
            borderTop: isLight ? '1px solid rgba(0,0,0,0.06)' : '1px solid rgba(255,255,255,0.07)',
          }}
        >
          <span
            className="flex items-center gap-1.5 min-w-0"
            style={{ color: isLight ? '#5C5C66' : '#9A9AA6' }}
          >
            <svg width="11" height="11" viewBox="0 0 24 24" fill="#30D158" className="shrink-0">
              <path d="M17 8C8 10 5.9 16.17 3.82 21.34l1.89.66.95-2.3c.48.17.98.3 1.34.3C19 20 22 3 22 3c-1 2-8 2.25-13 3.25S2 11.5 2 13.5s1.75 3.75 1.75 3.75C7 8 17 8 17 8Z" />
            </svg>
            <span>Tiết kiệm</span>
            {savedWattsNow >= 0.5 ? (
              <span
                className="font-mono-num font-bold rounded px-1 py-0.2"
                style={{ background: 'rgba(48,209,88,0.16)', color: '#30D158' }}
              >
                -{savedWattsNow.toFixed(0)}W
              </span>
            ) : (
              <span
                className="font-mono-num text-[9.5px]"
                style={{ color: isLight ? '#8E8E98' : '#71717A' }}
              >
                Tự do
              </span>
            )}
          </span>
          <div className="flex items-center gap-1.5 font-mono-num shrink-0">
            <span className="font-semibold text-[#30D158]">
              {formatKwh(monthSavedKwh > todaySavedKwh + 0.005 ? monthSavedKwh : todaySavedKwh, true)}
            </span>
            <span style={{ color: isLight ? 'rgba(0,0,0,0.22)' : 'rgba(255,255,255,0.22)' }}>·</span>
            <span className="font-bold text-[#30D158]">
              {formatVnd(monthSavedKwh > todaySavedKwh + 0.005 ? monthSavedVnd : todaySavedVnd)}
            </span>
          </div>
        </div>

        {/* Expanded Telemetry Strip (pure CSS transitions, zero rAF loops) */}
        {expanded && (
          <div
            className="mt-2.5 pt-2.5 space-y-2"
            style={{
              borderTop: isLight ? '1px solid rgba(0,0,0,0.08)' : '1px solid rgba(255,255,255,0.09)',
            }}
          >
            <div className="h-1.5 w-full rounded-full overflow-hidden flex gap-0.5 bg-white/10">
              {[
                { w: snapshot?.categoryWatts.compute ?? 0, c: '#0A84FF' },
                { w: snapshot?.categoryWatts.display ?? 0, c: '#38BDF8' },
                { w: snapshot?.categoryWatts.peripheral ?? 0, c: '#FF9F0A' },
                { w: snapshot?.categoryWatts.system ?? 0, c: '#7B79FF' },
              ].map((seg, i) => (
                <div
                  key={i}
                  style={{
                    width: `${wallW > 0 ? (seg.w / wallW) * 100 : 25}%`,
                    background: seg.c,
                    transition: 'width 350ms ease-out',
                  }}
                  className="h-full"
                />
              ))}
            </div>

            <div className="grid grid-cols-4 gap-1 text-[10.5px] font-mono-num">
              <div>
                <div style={{ color: '#0A84FF' }}>CPU/GPU</div>
                <div className="font-semibold">{(snapshot?.categoryWatts.compute ?? 0).toFixed(0)}W</div>
              </div>
              <div>
                <div style={{ color: '#38BDF8' }}>Màn hình</div>
                <div className="font-semibold">{(snapshot?.categoryWatts.display ?? 0).toFixed(0)}W</div>
              </div>
              <div>
                <div style={{ color: '#FF9F0A' }}>Ngoại vi</div>
                <div className="font-semibold">{(snapshot?.categoryWatts.peripheral ?? 0).toFixed(1)}W</div>
              </div>
              <div>
                <div style={{ color: '#7B79FF' }}>PSU/Khác</div>
                <div className="font-semibold">{(snapshot?.categoryWatts.system ?? 0).toFixed(0)}W</div>
              </div>
            </div>

            <div
              className="flex items-center justify-between text-[10.5px] pt-1"
              style={{
                borderTop: isLight ? '1px solid rgba(0,0,0,0.06)' : '1px solid rgba(255,255,255,0.07)',
                color: isLight ? '#5C5C66' : '#A1A1AA',
              }}
            >
              <span className="truncate max-w-[235px]">
                Top app: <strong style={{ color: isLight ? '#111' : '#fff' }}>{topApp?.name ?? '—'}</strong>
              </span>
              <span className="font-mono-num whitespace-nowrap">
                {topApp ? formatWatts(topApp.watts, 1) : ''}
              </span>
            </div>

            <div
              className="flex items-center justify-between text-[10px] pt-1"
              style={{
                borderTop: isLight ? '1px solid rgba(0,0,0,0.06)' : '1px solid rgba(255,255,255,0.07)',
                color: isLight ? '#5C5C66' : '#8E8E98',
              }}
            >
              <span>Nếu không setup: <strong className="font-mono-num">{formatWatts(baselineWallW, 1)}</strong></span>
              <span className="font-mono-num text-[#30D158]">
                Hôm nay -{formatKwh(todaySavedKwh, true)} · Tháng -{formatVnd(monthSavedVnd)}
              </span>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
