import { useCallback, useEffect, useRef, useState } from 'react';
import { motion, MotionConfig } from 'motion/react';
import type { AppSettings, HistoryPayload, LiveSnapshot, PowerModeId } from './types/telemetry';
import {
  DEFAULT_ENTERPRISE_SETTINGS,
  type AdminSessionState,
  type AppDeploymentMode,
  type EnterpriseEnrollRequest,
  type EnterpriseUnenrollRequest,
} from './types/enterprise';
import {
  canRenderAdminConsole,
  EnterpriseApiError,
  enrollEmployeeViaHttp,
  logoutEnterpriseAdmin,
  unenrollEmployeeViaHttp,
} from './lib/enterpriseClient';
import { DEFAULT_SETTINGS } from './lib/tariff';
import { DEFAULT_POWER_AUTOMATION } from './lib/powerModes';
import { formatKwh, formatVnd } from './lib/format';
import { mergeHistoryUpdate } from './lib/historyMerge';
import { getHudMascot } from './lib/hudMascot';
import { claimFirstGuide, rememberGuide, type GuideStatus } from './lib/tutorialGuide';
import { ActivityArt, ActivityIcon, activityNames } from './components/ActivityArt';
import { PowerModeMenu } from './components/PowerModeMenu';
import { UsageGuideModal } from './components/UsageGuideModal';
import { useUpdates } from './components/UpdateSettings';
import './components/PixelDashboard.css';
import { SidebarSensorSummary } from './components/SidebarSensorSummary';
import type { MetricMode } from './components/ScreenTimeChart';
import { OverviewView } from './views/OverviewView';
import { PowerBudgetView, type PowerFocusIntent, type PowerNavigationFocus } from './views/PowerBudgetView';
import { HardwareView } from './views/HardwareView';
import { AppsView } from './views/AppsView';
import { SettingsView, type SettingsSectionId } from './views/SettingsView';
import { OnboardingView } from './views/OnboardingView';
import { AdminConsoleView } from './views/AdminConsoleView';
import {
  NoticeBanner,
  PageTransition,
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
  const updates = useUpdates();
  const [activeTab, setActiveTab] = useState<TabId>('overview');
  const [settingsSection, setSettingsSection] = useState<SettingsSectionId>('tariff');
  const [guideStart, setGuideStart] = useState<number | null>(null);
  const initialMode = useRef<AppDeploymentMode | undefined>(window.wattpulse ? undefined : 'unset');
  const guideButton = useRef<HTMLButtonElement>(null);
  const [powerFocusIntent, setPowerFocusIntent] = useState<PowerFocusIntent | null>(null);
  const [metricMode, setMetricMode] = useState<MetricMode>('energy');

  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [isPackagedStore, setIsPackagedStore] = useState(false);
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

  // RAM-only Admin session — NEVER persisted to localStorage, sessionStorage, or SQLite.
  const [adminSession, setAdminSession] = useState<AdminSessionState | null>(null);
  // RAM-only browser-preview fallback device token (Tauri keeps device token privately in Rust SQLite meta).
  const previewDeviceTokenRef = useRef<string | null>(null);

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
      if (st.isPackagedStore || st.snapshot?.isPackagedStore) {
        setIsPackagedStore(true);
      }
      const initialSettings = hasSettings ? confirmedSettings.current : st.settings;
      initialMode.current ??= initialSettings?.enterprise?.appMode;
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

  const navigate = (tab: TabId, options?: { powerFocus?: PowerNavigationFocus }) => {
    setActiveTab(tab);
    if (tab !== 'settings') setSettingsSection('tariff');
    if (tab === 'power' && options?.powerFocus) {
      setPowerFocusIntent({ target: options.powerFocus, nonce: Date.now() });
    } else {
      setPowerFocusIntent(null);
      mainRef.current?.scrollTo(0, 0);
    }
  };

  const closeGuide = (status: GuideStatus) => {
    rememberGuide(status);
    setGuideStart(null);
  };

  const selectedMode = settings.powerAutomation?.activeMode ?? DEFAULT_POWER_AUTOMATION.activeMode;
  const effectiveMode = snapshot?.automation?.effectiveMode ?? selectedMode;
  const boostReason = snapshot?.automation?.boostReason ?? null;
  const mascot = getHudMascot(
    snapshot?.automation?.hudScene ?? 'standard',
    effectiveMode,
    snapshot?.automation?.hudSceneAppName ?? '',
    snapshot?.automation?.hudPreviewId,
  );
  const changeMode = async (mode: PowerModeId) => {
    if (mode === selectedMode && effectiveMode === selectedMode) return;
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
  const toggleTheme = useCallback(() => {
    handleUpdateSettings({ theme: settings.theme === 'dark' ? 'light' : 'dark' });
  }, [handleUpdateSettings, settings.theme]);

  const handleSelectPersonal = useCallback(async () => {
    setAdminSession(null);
    if (window.wattpulse?.setAppModePersonal) {
      const res = await window.wattpulse.setAppModePersonal();
      if (!res.ok) throw new Error(res.error ?? 'Không thể chuyển sang chế độ Cá nhân.');
      if (res.settings) {
        confirmedSettings.current = res.settings;
        setSettings(res.settings);
      }
      return;
    }
    setSettings((prev) => ({
      ...prev,
      enterprise: { ...(prev.enterprise ?? DEFAULT_ENTERPRISE_SETTINGS), appMode: 'personal' },
    }));
  }, []);

  const handleOpenModeSelector = useCallback(async () => {
    if (isPackagedStore) {
      setError('Phiên bản Microsoft Store chỉ hỗ trợ chế độ Cá nhân.');
      return;
    }
    setAdminSession(null);
    if (window.wattpulse?.openModeSelector) {
      const res = await window.wattpulse.openModeSelector();
      if (!res.ok) {
        setError(res.error ?? 'Không thể đổi chế độ khi đang bị khóa bởi Doanh nghiệp.');
        return;
      }
      if (res.settings) {
        confirmedSettings.current = res.settings;
        setSettings(res.settings);
      }
      return;
    }
    setSettings((prev) => ({
      ...prev,
      enterprise: { ...(prev.enterprise ?? DEFAULT_ENTERPRISE_SETTINGS), appMode: 'unset' },
    }));
  }, [isPackagedStore]);

  const handleEnrollEmployee = useCallback(async (req: EnterpriseEnrollRequest) => {
    if (isPackagedStore) {
      return { ok: false, error: 'Chế độ Doanh nghiệp bị tắt trên bản Microsoft Store.' };
    }
    setAdminSession(null);
    if (window.wattpulse?.enterpriseEnroll) {
      const res = await window.wattpulse.enterpriseEnroll(req);
      if (res.ok && res.settings) {
        confirmedSettings.current = res.settings;
        setSettings(res.settings);
      }
      return { ok: res.ok, error: res.error };
    }
    try {
      const enrolled = await enrollEmployeeViaHttp(req.serverUrl, {
        enrollmentKey: req.enrollmentKey,
        displayName: req.displayName || 'Browser-Workstation',
        hostname: 'WEB-PREVIEW',
        department: req.department,
        osPlatform: 'windows',
        formFactor: 'desktop',
      });
      previewDeviceTokenRef.current = enrolled.deviceToken;
      const now = Date.now();
      setSettings((prev) => ({
        ...prev,
        tariffMode: enrolled.policy.lockEmployeeSettings ? enrolled.policy.tariffMode : prev.tariffMode,
        fixedRateVnd: enrolled.policy.lockEmployeeSettings ? enrolled.policy.fixedRateVnd : prev.fixedRateVnd,
        vatPercent: enrolled.policy.lockEmployeeSettings ? enrolled.policy.vatPercent : prev.vatPercent,
        enterprise: {
          appMode: 'enterprise_employee',
          serverUrl: req.serverUrl.trim().replace(/\/+$/, ''),
          orgId: enrolled.orgId,
          orgName: enrolled.orgName,
          department: enrolled.department,
          deviceId: enrolled.deviceId,
          deviceName: req.displayName || 'Browser-Workstation',
          enrolledAt: now,
          lastSyncTs: now,
          lastSyncError: null,
          policy: enrolled.policy,
        },
      }));
      return { ok: true };
    } catch (err) {
      return { ok: false, error: err instanceof Error ? err.message : 'Kích hoạt thất bại.' };
    }
  }, [isPackagedStore]);

  const handleUnenrollEnterprise = useCallback(async (req: EnterpriseUnenrollRequest) => {
    if (isPackagedStore) {
      return { ok: false, error: 'Chế độ Doanh nghiệp bị tắt trên bản Microsoft Store.' };
    }
    if (window.wattpulse?.enterpriseUnenroll) {
      const res = await window.wattpulse.enterpriseUnenroll(req);
      if (res.ok && res.settings) {
        confirmedSettings.current = res.settings;
        setSettings(res.settings);
      }
      return { ok: res.ok, error: res.error, requiresTotp: res.requiresTotp };
    }
    const serverUrl = settings.enterprise?.serverUrl ?? '';
    const token = previewDeviceTokenRef.current;
    if (!serverUrl || !token) {
      return { ok: false, error: 'Không tìm thấy phiên thiết bị để gỡ.' };
    }
    try {
      await unenrollEmployeeViaHttp(serverUrl, token, req);
      previewDeviceTokenRef.current = null;
      setSettings((prev) => ({
        ...prev,
        enterprise: DEFAULT_ENTERPRISE_SETTINGS,
      }));
      return { ok: true };
    } catch (err) {
      return {
        ok: false,
        error: err instanceof Error ? err.message : 'Gỡ thiết bị thất bại.',
        requiresTotp: err instanceof EnterpriseApiError ? err.requiresTotp : false,
      };
    }
  }, [isPackagedStore, settings.enterprise?.serverUrl]);

  const handleSyncEnterpriseNow = useCallback(async () => {
    if (window.wattpulse?.enterpriseSyncNow) {
      const res = await window.wattpulse.enterpriseSyncNow();
      if (res.settings) {
        confirmedSettings.current = res.settings;
        setSettings(res.settings);
      }
      return { ok: res.ok, error: res.error };
    }
    return { ok: true };
  }, []);

  const handleAdminAuthenticated = useCallback(async (session: AdminSessionState) => {
    if (isPackagedStore) {
      setAdminSession(null);
      return;
    }
    setAdminSession(session);
    if (window.wattpulse?.setAppModeAdminPortal) {
      const res = await window.wattpulse.setAppModeAdminPortal(session.serverUrl);
      if (res.ok && res.settings) {
        confirmedSettings.current = res.settings;
        setSettings(res.settings);
        return;
      }
    }
    setSettings((prev) => ({
      ...prev,
      enterprise: {
        ...(prev.enterprise ?? DEFAULT_ENTERPRISE_SETTINGS),
        appMode: 'enterprise_admin',
        serverUrl: session.serverUrl,
        orgId: session.org.id,
        orgName: session.org.name,
      },
    }));
  }, [isPackagedStore]);

  const handleAdminSessionExpired = useCallback(() => {
    setAdminSession(null);
  }, []);

  const handleAdminLogout = useCallback(async () => {
    const active = adminSession;
    // Immediately wipe RAM session first so UI locks instantaneously
    setAdminSession(null);
    if (active) {
      await logoutEnterpriseAdmin(active);
    }
  }, [adminSession]);

  const storePackaged = isPackagedStore || Boolean(snapshot?.isPackagedStore);
  const enterprise = settings.enterprise ?? DEFAULT_ENTERPRISE_SETTINGS;
  const appMode = storePackaged ? 'personal' : (enterprise.appMode ?? 'unset');

  useEffect(() => {
    if (!loading && claimFirstGuide(initialMode.current, appMode)) {
      guideButton.current?.focus({ preventScroll: true });
      setGuideStart(0);
    }
  }, [appMode, loading]);

  if (!loading && appMode === 'unset') {
    return (
      <MotionConfig reducedMotion="user">
        <OnboardingView
          initialStep="edition"
          initialServerUrl={enterprise.serverUrl}
          isPackagedStore={storePackaged}
          theme={settings.theme}
          onToggleTheme={toggleTheme}
          onSelectPersonal={handleSelectPersonal}
          onEnrollEmployee={handleEnrollEmployee}
          onAdminAuthenticated={handleAdminAuthenticated}
        />
      </MotionConfig>
    );
  }

  if (!loading && appMode === 'enterprise_admin') {
    if (canRenderAdminConsole(adminSession)) {
      return (
        <MotionConfig reducedMotion="user">
          <AdminConsoleView
            session={adminSession}
            theme={settings.theme}
            onToggleTheme={toggleTheme}
            onSessionExpired={handleAdminSessionExpired}
            onLogout={handleAdminLogout}
            onSessionUpdate={setAdminSession}
          />
        </MotionConfig>
      );
    }
    // Zero-Trust gate: Admin portal NEVER renders without a live verified Server session in RAM.
    return (
      <MotionConfig reducedMotion="user">
        <OnboardingView
          initialStep="admin-auth"
          initialServerUrl={enterprise.serverUrl}
          theme={settings.theme}
          onToggleTheme={toggleTheme}
          onSelectPersonal={handleSelectPersonal}
          onEnrollEmployee={handleEnrollEmployee}
          onAdminAuthenticated={handleAdminAuthenticated}
        />
      </MotionConfig>
    );
  }

  const themeLabel = settings.theme === 'dark' ? 'Dùng giao diện sáng' : 'Dùng giao diện tối';
  const isEnterpriseEmployee = appMode === 'enterprise_employee';

  return (
    <MotionConfig reducedMotion="user">
    <div data-activity={mascot.row} className="dashboard h-full flex flex-col bg-[var(--bg-canvas)]">
      <header data-tauri-drag-region className="relative z-30 app-drag flex h-[50px] shrink-0 items-center gap-4 bg-[var(--bg-sidebar)] border-b border-[var(--border-hairline)]">
        <div className="dashboard-nav pointer-events-none flex items-center gap-2.5 pl-5 shrink-0">
          <img className="size-7" src={new URL('../build/icon.png', import.meta.url).href} alt="" />
          <span className="sidebar-label font-bold text-[16px] tracking-tight">WattPulse</span>
        </div>
        {snapshot && (
          <div className="pixel-summary pointer-events-none hidden min-[1040px]:flex gap-5 text-xs text-[var(--text-secondary)] whitespace-nowrap">
            <span>Hôm nay <strong className="ml-1 text-[var(--text-primary)] font-semibold">{formatKwh(snapshot.todayKwh)}</strong> · {formatVnd(snapshot.todayCostVnd)}</span>
            <span>{settings.billingStartDay > 1 ? 'Kỳ này' : `Tháng ${new Date().getMonth() + 1}`} <strong className="ml-1 text-[var(--text-primary)] font-semibold">{formatKwh(snapshot.monthKwh)}</strong> · {formatVnd(snapshot.monthCostVnd)}</span>
          </div>
        )}
        <div className="app-no-drag ml-auto h-full flex items-center gap-1.5 shrink-0">
          {isEnterpriseEmployee && (
            <button
              type="button"
              onClick={() => navigate('settings')}
              title={`Chế độ Doanh nghiệp (Nhân viên) · ${enterprise.orgName}`}
              className="inline-flex items-center gap-1.5 h-7 px-2.5 rounded-full bg-[var(--bg-subtle)] border border-[var(--border-hairline)] text-[11.5px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer"
            >
              <span
                className={`size-2 rounded-full ${
                  enterprise.lastSyncError ? 'bg-[var(--accent-danger)]' : 'bg-[var(--accent-save)]'
                }`}
              />
              <UiIcon name="enterprise.building" size={13} />
              <span className="max-w-[140px] truncate">{enterprise.orgName || 'Enterprise'}</span>
            </button>
          )}
          <PowerModeMenu
            activityRow={mascot.row}
            selectedMode={selectedMode}
            effectiveMode={effectiveMode}
            boostReason={boostReason}
            disabled={loading || changingMode}
            busy={changingMode}
            onSelectMode={changeMode}
          />
          <button type="button" className="title-action px-2.5" aria-pressed={settings.hudVisible}
            title="Hiển thị HUD (Windows · Ctrl+Shift+W)" disabled={loading}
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
      {settings.automaticUpdateChecks && updates.status?.phase === 'available' &&
        !updates.status.postponed && !(activeTab === 'settings' && settingsSection === 'system') && (
        <div className="flex shrink-0 flex-wrap items-center gap-3 border-b border-[var(--border-hairline)] px-5 py-2 text-sm">
          <span>Có bản cập nhật WattPulse {updates.status.version}</span>
          <button type="button" className="underline" onClick={() => {
            setSettingsSection('system');
            navigate('settings');
          }}>Xem cập nhật</button>
          <button type="button" className="underline" onClick={() => void updates.run('later')}>Để sau</button>
        </div>
      )}
      <div className="flex flex-1 min-h-0">
        <aside className="dashboard-nav flex shrink-0 flex-col bg-[var(--bg-sidebar)] border-r border-[var(--border-hairline)] py-3.5 px-3 overflow-y-auto ios-scroll">
          <nav aria-label="Điều hướng chính" className="flex flex-col gap-1 isolate">
            {NAV_ITEMS.map(({ id, label, icon }) => {
              const active = activeTab === id;
              return (
                <button key={id} type="button" aria-current={active ? 'page' : undefined} title={label}
                  onClick={() => navigate(id)}
                  className="relative w-full flex items-center gap-3 rounded-[5px] px-3 h-[36px] text-[13.5px] font-medium text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] aria-[current=page]:font-semibold transition-colors cursor-pointer">
                  <UiIcon name={icon} size={19} weight={active ? 'fill' : 'regular'} />
                  <span className="sidebar-label">{label}</span>
                </button>
              );
            })}
            <button ref={guideButton} type="button" title="Hướng dẫn" aria-label="Hướng dẫn" aria-haspopup="dialog"
              disabled={loading} onClick={() => setGuideStart(0)}
              className="flex h-[36px] w-full items-center gap-3 rounded-[5px] px-3 text-[13.5px] font-medium text-[var(--text-secondary)] transition-colors hover:bg-[var(--bg-hover)]">
              <UiIcon name="info" size={19} />
              <span className="sidebar-label">Hướng dẫn</span>
            </button>
          </nav>
          <div className="mt-auto pt-3">
            <div className="pixel-landscape">
              <ActivityArt row={mascot.row} animate />
              <div className="flex items-center gap-1.5 text-xs font-semibold text-[var(--pixel-accent)] min-w-0">
                <ActivityIcon row={mascot.row} size={14} />
                <span className="truncate">
                  {snapshot?.automation?.hudPreviewId && 'Xem thử · '}{activityNames[mascot.row]}
                </span>
              </div>
            </div>
            <SidebarSensorSummary snapshot={snapshot} />
          </div>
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
                    focusIntent={powerFocusIntent}
                    onConsumeFocusIntent={() => setPowerFocusIntent(null)}
                  />
                )}
                {activeTab === 'hardware' && (
                  <HardwareView
                    snapshot={snapshot}
                    history={history}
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
                    onOpenHardware={() => navigate('hardware')}
                  />
                )}
                {activeTab === 'settings' && (
                  <SettingsView
                    updates={updates}
                    section={settingsSection}
                    onSectionChange={setSettingsSection}
                    onReplayGuide={setGuideStart}
                    previewScene={snapshot?.automation?.hudPreviewId}
                    isPackagedStore={storePackaged}
                    settings={settings}
                    history={history}
                    onUpdateSettings={handleUpdateSettings}
                    onOpenModeSelector={handleOpenModeSelector}
                    onSyncEnterpriseNow={handleSyncEnterpriseNow}
                    onUnenrollEnterprise={handleUnenrollEnterprise}
                  />
                )}
            </PageTransition>
          )}
          </div>
        </motion.main>
      </div>
      <UsageGuideModal startIndex={guideStart} onClose={closeGuide} onJump={(target) => {
        if (target === 'hud') setSettingsSection('hud');
        navigate(target === 'hud' ? 'settings' : target);
      }} />
    </div>
    </MotionConfig>
  );
}
