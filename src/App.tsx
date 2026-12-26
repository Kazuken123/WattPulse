import { useCallback, useEffect, useRef, useState } from 'react';
import { motion, MotionConfig } from 'motion/react';
import type { AppSettings, HistoryPayload, LiveSnapshot, PowerModeId } from './types/telemetry';
import { DEFAULT_SETTINGS } from './lib/tariff';
import { DEFAULT_POWER_AUTOMATION } from './lib/powerModes';
import { formatKwh, formatVnd } from './lib/format';
import { mergeHistoryUpdate } from './lib/historyMerge';
import { PowerModeMenu } from './components/PowerModeMenu';
import { SidebarSensorSummary } from './components/SidebarSensorSummary';
import type { MetricMode } from './components/ScreenTimeChart';
import { OverviewView } from './views/OverviewView';
import { PowerBudgetView } from './views/PowerBudgetView';
import { HardwareView } from './views/HardwareView';
import { AppsView } from './views/AppsView';
import { SettingsView } from './views/SettingsView';
import {
  NoticeBanner,
  PageTransition,
  UI_SPRING,
  UiIcon,
  type BuiltinIconName,
} from './ui';

type TabId = 'overview' | 'power' | 'hardware' | 'apps' | 'settings';

const NAV_ITEMS: Array<{ id: TabId; label: string; icon: BuiltinIconName }> = [
  { id: 'overview', label: 'Tổng quan', icon: 'nav.overview' },
  { id: 'power', label: 'Tiết kiệm', icon: 'nav.power' },
  { id: 'hardware', label: 'Phần cứng', icon: 'nav.hardware' },
  { id: 'apps', label: 'Ứng dụng', icon: 'nav.apps' },
  { id: 'settings', label: 'Cài đặt', icon: 'nav.settings' },
];

export function App() {
  const [activeTab, setActiveTab] = useState<TabId>('overview');
  const [metricMode, setMetricMode] = useState<MetricMode>('energy');

  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [snapshot, setSnapshot] = useState<LiveSnapshot | null>(null);
  const [history, setHistory] = useState<HistoryPayload>({
    days: [],
    recentMinutes: [],
    appIcons: {},
    taskManagerSync: null,
  });

  const mainRef = useRef<HTMLElement>(null);
  const [error, setError] = useState('');
  const [loading, setLoading] = useState(Boolean(window.wattpulse));
  const [retry, setRetry] = useState(0);
  const [changingMode, setChangingMode] = useState(false);
  const pendingWrites = useRef(0);
  const confirmedSettings = useRef(DEFAULT_SETTINGS);

  useEffect(() => {
    const bridge = window.wattpulse;
    if (!bridge) return;
    let active = true;
    let hasTick = false;
    let hasSettings = false;
    setLoading(true);
    bridge.getInitialState().then((st) => {
      if (!active) return;
      if (st.settings && !hasSettings) {
        confirmedSettings.current = st.settings;
        setSettings(st.settings);
      }
      if (st.snapshot && !hasTick) setSnapshot(st.snapshot);
      if (st.history) setHistory((prev) => mergeHistoryUpdate(prev, st.history));
    }).catch(() => {
      if (active) setError('Không tải được dữ liệu WattPulse.');
    }).finally(() => {
      if (active) setLoading(false);
    });

    const unsubTick = bridge.onTick((snap) => {
      hasTick = true;
      setSnapshot(snap);
    });
    const unsubHistory = bridge.onHistoryUpdate((hist) =>
      setHistory((prev) => mergeHistoryUpdate(prev, hist))
    );
    const unsubSettings = bridge.onSettingsUpdate((s) => {
      hasSettings = true;
      confirmedSettings.current = s;
      if (!pendingWrites.current) setSettings(s);
    });
    return () => {
      active = false;
      unsubTick?.();
      unsubHistory?.();
      unsubSettings?.();
    };
  }, [retry]);

  useEffect(() => {
    document.documentElement.classList.toggle('dark', settings.theme === 'dark');
  }, [settings.theme]);

  const handleUpdateSettings = useCallback((patch: Partial<AppSettings>) => {
    setSettings((prev) => ({ ...prev, ...patch }));
    if (!window.wattpulse) return;
    pendingWrites.current++;
    window.wattpulse.updateSettings(patch).then((saved) => {
      if (saved) confirmedSettings.current = saved;
      else confirmedSettings.current = { ...confirmedSettings.current, ...patch };
    }).catch(() => {
      setError('Không lưu được thay đổi. Vui lòng thử lại.');
    }).finally(() => {
      pendingWrites.current -= 1;
      if (pendingWrites.current === 0) setSettings(confirmedSettings.current);
    });
  }, []);

  const navigate = (tab: TabId) => {
    setActiveTab(tab);
    mainRef.current?.scrollTo(0, 0);
  };

  const selectedMode = settings.powerAutomation?.activeMode ?? DEFAULT_POWER_AUTOMATION.activeMode;
  const effectiveMode = snapshot?.automation?.effectiveMode ?? selectedMode;
  const changeMode = async (mode: PowerModeId) => {
    if (mode === selectedMode) return;
    if (!window.wattpulse) {
      handleUpdateSettings({ powerAutomation: { ...DEFAULT_POWER_AUTOMATION, ...settings.powerAutomation, activeMode: mode } });
      return;
    }
    setChangingMode(true);
    try {
      const result = await window.wattpulse.applyPowerMode(mode);
      if (!result.ok) setError('Không áp dụng được chế độ điện.');
    } catch {
      setError('Không áp dụng được chế độ điện.');
    } finally {
      setChangingMode(false);
    }
  };
  const themeLabel = settings.theme === 'dark' ? 'Dùng giao diện sáng' : 'Dùng giao diện tối';

  return (
    <MotionConfig reducedMotion="user">
    <div className="dashboard h-full flex flex-col bg-[var(--bg-canvas)]">
      <header data-tauri-drag-region className="relative z-30 app-drag flex h-[50px] shrink-0 items-center gap-4 bg-[var(--bg-sidebar)] border-b border-[var(--border-hairline)]">
        <div className="dashboard-nav pointer-events-none flex items-center gap-2.5 pl-5 shrink-0">
          <img className="size-7" src={new URL('../build/icon.png', import.meta.url).href} alt="" />
          <span className="sidebar-label font-bold text-[16px] tracking-tight">WattPulse</span>
        </div>
        {snapshot && (
          <div className="pointer-events-none hidden min-[1040px]:flex gap-5 text-xs text-[var(--text-secondary)] whitespace-nowrap">
            <span>Hôm nay <strong className="ml-1 text-[var(--text-primary)] font-semibold">{formatKwh(snapshot.todayKwh)}</strong> · {formatVnd(snapshot.todayCostVnd)}</span>
            <span className="hidden min-[1180px]:inline">{settings.billingStartDay > 1 ? 'Kỳ này' : `Tháng ${new Date().getMonth() + 1}`} <strong className="ml-1 text-[var(--text-primary)] font-semibold">{formatKwh(snapshot.monthKwh)}</strong> · {formatVnd(snapshot.monthCostVnd)}</span>
          </div>
        )}
        <div className="app-no-drag ml-auto h-full flex items-center gap-1.5 shrink-0">
          <PowerModeMenu
            selectedMode={selectedMode}
            effectiveMode={effectiveMode}
            disabled={loading || changingMode}
            busy={changingMode}
            onSelectMode={changeMode}
          />
          <button type="button" className="title-action px-2.5" aria-pressed={settings.hudVisible}
            title="Hiển thị HUD (Ctrl+Shift+W)" disabled={loading}
            onClick={() => handleUpdateSettings({ hudVisible: !settings.hudVisible })}>
            <UiIcon name={settings.hudVisible ? 'eye' : 'eye.off'} size={16} /> HUD
          </button>
          <button type="button" className="title-action" disabled={loading} title={themeLabel} aria-label={themeLabel}
            onClick={() => handleUpdateSettings({ theme: settings.theme === 'dark' ? 'light' : 'dark' })}>
            <UiIcon name={settings.theme === 'dark' ? 'theme.light' : 'theme.dark'} size={17} />
          </button>
          <div className="w-px h-4 bg-[var(--border-strong)] mx-1.5" />
          <div className="flex h-full">
            <button type="button" className="window-action" onClick={() => window.wattpulse?.windowMinimize()} title="Thu nhỏ"><UiIcon name="window.min" size={15} /></button>
            <button type="button" className="window-action" onClick={() => window.wattpulse?.windowMaximize()} title="Phóng to hoặc khôi phục"><UiIcon name="window.max" size={13} /></button>
            <button type="button" className="window-action" onClick={() => window.wattpulse?.windowCloseToTray()} title="Ẩn xuống khay hệ thống"><UiIcon name="window.close" size={16} /></button>
          </div>
        </div>
      </header>
      <div className="flex flex-1 min-h-0">
        <aside className="dashboard-nav flex shrink-0 flex-col justify-between bg-[var(--bg-sidebar)] border-r border-[var(--border-hairline)] py-5 px-3 overflow-y-auto ios-scroll">
          <nav aria-label="Điều hướng chính" className="space-y-1.5 isolate">
            {NAV_ITEMS.map(({ id, label, icon }) => {
              const active = activeTab === id;
              return (
                <button key={id} type="button" aria-current={active ? 'page' : undefined} title={label}
                  onClick={() => navigate(id)}
                  className="relative w-full flex items-center gap-3 rounded-[9px] px-3 h-[42px] text-[13.5px] font-medium text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] aria-[current=page]:text-[var(--accent-energy)] aria-[current=page]:font-semibold transition-colors cursor-pointer">
                  {active && (
                    <motion.div
                      layoutId="sidebar-active-pill"
                      layoutDependency={activeTab}
                      transition={UI_SPRING.sidebarPill}
                      className="absolute inset-0 rounded-[9px] bg-[var(--accent-energy-soft)] -z-10"
                    />
                  )}
                  <UiIcon name={icon} size={19} weight={active ? 'fill' : 'regular'} />
                  <span className="sidebar-label">{label}</span>
                </button>
              );
            })}
          </nav>
          <SidebarSensorSummary snapshot={snapshot} />
        </aside>
        <motion.main layoutScroll ref={mainRef} className="dashboard-main flex-1 min-w-0 overflow-y-auto ios-scroll">
          <div className="max-w-[1200px] mx-auto">
          <NoticeBanner
            visible={Boolean(error)}
            tone="danger"
            role="alert"
            onDismiss={() => setError('')}
            action={
              <button
                type="button"
                className="text-[var(--accent-energy)] font-semibold hover:underline cursor-pointer"
                onClick={() => {
                  setError('');
                  setRetry((v) => v + 1);
                }}
              >
                Tải lại
              </button>
            }
            className="mb-4"
          >
            {error}
          </NoticeBanner>
          {loading ? <p role="status" className="text-sm text-[var(--text-secondary)]">Đang tải dữ liệu…</p> : (
            <PageTransition pageKey={activeTab}>
                {activeTab === 'overview' && (
                  <OverviewView
                    snapshot={snapshot}
                    history={history}
                    settings={settings}
                    metricMode={metricMode}
                    onMetricModeChange={setMetricMode}
                    onUpdateSettings={handleUpdateSettings}
                    onNavigate={navigate}
                  />
                )}
                {activeTab === 'power' && (
                  <PowerBudgetView
                    snapshot={snapshot}
                    history={history}
                    settings={settings}
                    onUpdateSettings={handleUpdateSettings}
                  />
                )}
                {activeTab === 'hardware' && (
                  <HardwareView
                    snapshot={snapshot}
                    settings={settings}
                    onUpdateSettings={handleUpdateSettings}
                  />
                )}
                {activeTab === 'apps' && (
                  <AppsView
                    snapshot={snapshot}
                    history={history}
                    settings={settings}
                    metricMode={metricMode}
                    onMetricModeChange={setMetricMode}
                    onUpdateSettings={handleUpdateSettings}
                  />
                )}
                {activeTab === 'settings' && (
                  <SettingsView
                    settings={settings}
                    history={history}
                    onUpdateSettings={handleUpdateSettings}
                  />
                )}
            </PageTransition>
          )}
          </div>
        </motion.main>
      </div>
    </div>
    </MotionConfig>
  );
}
