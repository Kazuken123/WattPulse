import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from 'react';
import type { AppSettings, HudPreviewId, HudSceneId, LiveSnapshot } from '../types/telemetry';
import { DEFAULT_SETTINGS } from '../lib/tariff';
import { getPowerModeProfile } from '../lib/powerModes';
import { formatKwh, formatVnd, formatWatts } from '../lib/format';
import { getHudMascot, shouldAnimateHudMascot } from '../lib/hudMascot';
import { ActivityIcon } from '../components/ActivityArt';
import { buildComputeMetricBlocks } from '../components/SidebarSensorSummary';
import './HudMascot.css';

const activityLabels = {
  standard: 'AUTO-BOOST',
  game: 'GAME MODE',
  edit: 'EDIT',
  render: 'RENDER',
  video: 'VIDEO',
};

function subscribeToDocumentVisibility(onChange: () => void) {
  document.addEventListener('visibilitychange', onChange);
  return () => document.removeEventListener('visibilitychange', onChange);
}

function isDocumentVisible() {
  return document.visibilityState === 'visible';
}

/** Cross-platform HUD overlay with a shared header for activity and boost notices. */
export function HudOverlay() {
  const [snapshot, setSnapshot] = useState<LiveSnapshot | null>(null);
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [awake, setAwake] = useState(false);
  const [dragging, setDragging] = useState(false);
  const documentVisible = useSyncExternalStore(subscribeToDocumentVisibility, isDocumentVisible);
  const [banner, setBanner] = useState<{
    title: string;
    subtitle: string;
  } | null>(null);
  const prevSceneRef = useRef<HudPreviewId>('standard');
  const prevBoostRef = useRef(false);
  const bannerTimerRef = useRef<number | null>(null);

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
      if (bannerTimerRef.current !== null) {
        window.clearTimeout(bannerTimerRef.current);
      }
      window.wattpulse?.setHudAwake(false);
    };
  }, []);

  const hudScene: HudSceneId = snapshot?.automation?.hudScene ?? 'standard';
  const hudSceneApp = snapshot?.automation?.hudSceneAppName?.trim() || snapshot?.apps?.[0]?.name || '';
  const boostActive = Boolean(snapshot?.automation?.gameBoostActive);
  const modeId = snapshot?.automation?.effectiveMode ?? settings.powerAutomation?.activeMode ?? 'balanced';
  const preview = snapshot?.automation?.hudPreviewId;
  const mascot = getHudMascot(hudScene, modeId, hudSceneApp, preview);
  const { activity } = mascot;

  const mascotActive = shouldAnimateHudMascot(settings.hudVisible, documentVisible);

  useEffect(() => {
    const enteredScene = activity !== prevSceneRef.current && activity !== 'standard';
    const enteredBoost = boostActive && !prevBoostRef.current;
    prevSceneRef.current = activity;
    prevBoostRef.current = boostActive;
    if (activity === 'standard' && !boostActive) {
      if (bannerTimerRef.current !== null) window.clearTimeout(bannerTimerRef.current);
      bannerTimerRef.current = null;
      setBanner(null);
      return;
    }
    if (!enteredScene && !enteredBoost) return;

    const title = {
      standard: 'Hiệu năng tối đa',
      game: boostActive ? 'Auto-Boost · Đã bật' : 'Giao diện chơi game',
      edit: 'Dựng video',
      render: 'Chế độ xử lý nặng',
      video: 'Video toàn màn hình',
    }[activity];
    setBanner({ title, subtitle: hudSceneApp || 'Tối ưu theo tác vụ' });
    if (bannerTimerRef.current !== null) window.clearTimeout(bannerTimerRef.current);
    bannerTimerRef.current = window.setTimeout(() => {
      setBanner(null);
      bannerTimerRef.current = null;
    }, 4500);
  }, [activity, boostActive, hudSceneApp]);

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

  const visualOpacity = awake || dragging || banner || preview ? activeOpacity : idleOpacity;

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
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const st = dragStateRef.current;
    if (!st.active) return;

    const dist = Math.hypot(e.screenX - st.startX, e.screenY - st.startY);
    if (!st.moved && dist >= 4) {
      st.moved = true;
      setDragging(true);
      void window.wattpulse?.hudDragStart();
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

  const modeProfile = getPowerModeProfile(modeId);
  const showWorkload = hudScene === 'game' || hudScene === 'render';
  const [cpuMetric, gpuMetric] = snapshot ? buildComputeMetricBlocks(snapshot) : [null, null];
  const gpuTempText =
    typeof snapshot?.gpuTempC === 'number' && Number.isFinite(snapshot.gpuTempC) && snapshot.gpuTempC > 0
      ? `${Math.round(snapshot.gpuTempC)}°C`
      : '—';
  const gpuUtilText =
    !snapshot || snapshot.gpuUtilSource === 'unavailable'
      ? '—'
      : `${Math.round(snapshot.gpuUtilPct)}%`;
  const gpuLabel = `GPU ${gpuUtilText} · ${gpuTempText}`;
  const cpuLabel = `CPU ${Math.round(snapshot?.cpuUtilPct ?? 0)}%`;

  return (
    <div className="w-full h-full p-1 flex items-start justify-end">
      <div
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={(e) => finishPointer(e, false)}
        onPointerCancel={(e) => finishPointer(e, true)}
        onWheel={handleWheel}
        data-activity={mascot.row}
        data-light={isLight ? 'true' : 'false'}
        className={`hud-console ${dragging ? 'cursor-grabbing' : awake ? 'cursor-grab' : 'cursor-pointer'}`}
        style={{ opacity: visualOpacity, transition: dragging ? 'none' : 'opacity 220ms ease-out' }}
      >
        {(banner || activity !== 'standard' || boostActive) && (
          <div className="hud-header">
            <span className="hud-badge">
              <ActivityIcon row={mascot.row} size={14} />
              {activityLabels[activity]}
            </span>
            <div className="min-w-0 flex-1">
              {banner && <div className="truncate font-semibold" title={banner.title}>{banner.title}</div>}
              <div className="truncate" title={banner?.subtitle || hudSceneApp}>
                {banner?.subtitle || hudSceneApp || (activity === 'video' ? 'Video toàn màn hình' : 'Tác vụ nặng')}
              </div>
            </div>
            {showWorkload && (
              <div className="shrink-0 text-right font-mono-num text-[10px]">
                <div title={gpuMetric?.tempTitle}>{gpuLabel}</div>
                <div title={cpuMetric?.tempTitle}>{cpuLabel}</div>
              </div>
            )}
          </div>
        )}

        <div className="hud-readings">
          <span className="hud-grip" aria-hidden="true" />
          <span
            key={mascot.row}
            aria-hidden="true"
            className="hud-mascot"
            style={{
              backgroundPositionY: -mascot.row * 32,
              animationDuration: `${mascot.frameMs * 12}ms`,
              animationPlayState: mascotActive ? 'running' : 'paused',
            }}
          />
          <div className="hud-tile hud-power">
            <div className="font-mono-num">{formatWatts(wallW, 1)}</div>
            <div className="hud-label truncate" title={modeProfile.name}>
              {preview ? 'Xem thử' : activity === 'standard' ? modeProfile.name : activity === 'video' ? 'Video' : 'Công suất'}
            </div>
          </div>
          <div className="hud-tile hud-energy">
            <div className="font-mono-num">{formatKwh(todayKwh)}</div>
            <div className="hud-label">Hôm nay</div>
          </div>
          <div className="hud-tile hud-cost">
            <div className="font-mono-num">{formatVnd(todayVnd)}</div>
            <div className="hud-label">Tiền hôm nay</div>
          </div>
          {/* Micro Actions */}
          <div className="hud-actions">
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
              className="hud-action"
            >
              <svg aria-hidden="true" width="10" height="10" viewBox="0 0 10 10" fill="currentColor">
                <path d="M3 0h7v7H8V4H6v2H4v2H2v2H0V8h2V6h2V4h2V2H3Z" />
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
              className="hud-action"
            >
              <svg aria-hidden="true" width="10" height="10" viewBox="0 0 10 10" fill="currentColor">
                <path transform={expanded ? 'rotate(180 5 5)' : undefined} d="M0 2h2v2h2v2h2V4h2V2h2v2H8v2H6v2H4V6H2V4H0Z" />
              </svg>
            </button>
          </div>
        </div>

        <div className="hud-footer">
          <span className="hud-caption">
            <span className="hud-dot" title={`Chế độ: ${modeProfile.name}`} />
            <span className="truncate" title={cycleLabel}>
              Tổng <strong>
                <span className="min-[390px]:hidden">{cycleLabel.split(' (')[0]}</span>
                <span className="hidden min-[390px]:inline">{cycleLabel}</span>
              </strong>
            </span>
          </span>
          <div className="hud-totals font-mono-num">
            <span className="hud-energy">{formatKwh(monthKwh)}</span>
            <span className="hud-divider">·</span>
            <span className="hud-cost" data-status={snapshot?.budget?.status}>{formatVnd(monthVnd)}</span>
          </div>
        </div>

        <div className="hud-footer">
          <span className="hud-caption">
            <span className="hud-dot hud-savings" />
            <span>Tiết kiệm</span>
            {savedWattsNow >= 0.5 && (
              <span className="hud-badge hud-savings font-mono-num">
                -{formatWatts(savedWattsNow, 0).replace(' ', '')}
              </span>
            )}
          </span>
          <div className="hud-totals hud-savings font-mono-num">
            <span>{formatKwh(monthSavedKwh > todaySavedKwh + 0.005 ? monthSavedKwh : todaySavedKwh, true)}</span>
            <span className="hud-divider">·</span>
            <span>{formatVnd(monthSavedKwh > todaySavedKwh + 0.005 ? monthSavedVnd : todaySavedVnd)}</span>
          </div>
        </div>
        {expanded && (() => {
          const catTotalW =
            (snapshot?.categoryWatts.compute ?? 0) +
            (snapshot?.categoryWatts.display ?? 0) +
            (snapshot?.categoryWatts.peripheral ?? 0) +
            (snapshot?.categoryWatts.system ?? 0);
          return (
          <div className="hud-details">
            <div className="hud-meter">
              {[
                { w: snapshot?.categoryWatts.compute ?? 0, c: 'var(--hud-compute)' },
                { w: snapshot?.categoryWatts.display ?? 0, c: 'var(--hud-energy)' },
                { w: snapshot?.categoryWatts.peripheral ?? 0, c: 'var(--hud-warning)' },
                { w: snapshot?.categoryWatts.system ?? 0, c: 'var(--hud-system)' },
              ].map((seg, i) => (
                <div
                  key={i}
                  style={{
                    width: `${catTotalW > 0 ? (seg.w / catTotalW) * 100 : 25}%`,
                    background: seg.c,
                    transition: 'width 350ms ease-out',
                  }}
                />
              ))}
            </div>

            <div className="grid grid-cols-4 gap-1 font-mono-num">
              <div>
                <div style={{ color: 'var(--hud-compute)' }}>CPU/GPU</div>
                <strong>{formatWatts(snapshot?.categoryWatts.compute ?? 0, 0)}</strong>
              </div>
              <div>
                <div className="hud-energy">Màn hình</div>
                <strong>{formatWatts(snapshot?.categoryWatts.display ?? 0, 0)}</strong>
              </div>
              <div>
                <div style={{ color: 'var(--hud-warning)' }}>Ngoại vi</div>
                <strong>{formatWatts(snapshot?.categoryWatts.peripheral ?? 0, 1)}</strong>
              </div>
              <div>
                <div style={{ color: 'var(--hud-system)' }}>PSU/Khác</div>
                <strong>{formatWatts(snapshot?.categoryWatts.system ?? 0, 0)}</strong>
              </div>
            </div>

            <div className="hud-footer">
              <span className="truncate">
                Top app: <strong>{topApp?.name ?? '—'}</strong>
              </span>
              <span className="font-mono-num">
                {topApp ? formatWatts(topApp.watts, 1) : ''}
              </span>
            </div>

            <div className="hud-footer hud-baseline">
              <span>
                <span className="min-[390px]:hidden">Mức gốc</span>
                <span className="hidden min-[390px]:inline">Nếu không setup</span>{' '}
                <strong className="font-mono-num">{formatWatts(baselineWallW, 1)}</strong>
              </span>
              <span className="font-mono-num hud-savings">
                Hôm nay -{formatKwh(todaySavedKwh, true)} · Tháng -{formatVnd(monthSavedVnd)}
              </span>
            </div>
          </div>
          );
        })()}
      </div>
    </div>
  );
}
