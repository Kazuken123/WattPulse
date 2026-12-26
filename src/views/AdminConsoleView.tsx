import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { motion } from 'motion/react';
import type {
  AdminRole,
  AdminSessionState,
  AdminUserPublic,
  AuditLogEntry,
  DeviceRecordPublic,
  EnterprisePolicy,
  EnrollmentKeyRecord,
  FleetOverviewPayload,
  PrivacyTier,
} from '../types/enterprise';
import type { TariffMode } from '../types/telemetry';
import {
  createAdminAccount,
  createEnrollmentKey,
  describePrivacyTier,
  disableAdminTotp,
  enableAdminTotp,
  ENTERPRISE_NOT_SYNCED_SUMMARY,
  ENTERPRISE_SYNCED_FIELDS,
  EnterpriseApiError,
  fetchAdmins,
  fetchAuditLogs,
  fetchEnrollmentKeys,
  fetchFleetCsvText,
  fetchFleetDevices,
  fetchFleetOverview,
  isEnterprisePolicyEqual,
  issueDeviceUnenrollOtp,
  reconcilePolicyRefresh,
  revokeEnrollmentKey,
  setupAdminTotp,
  updateFleetDevice,
  updateOrganizationPolicy,
  type PolicyDraftReconcileState,
} from '../lib/enterpriseClient';
import { formatKwh, formatVnd, formatWatts } from '../lib/format';
import {
  Button,
  IconBadge,
  Modal,
  NoticeBanner,
  PageTransition,
  SegmentedControl,
  Select,
  Switch,
  TextInput,
  UI_SPRING,
  UiIcon,
  type BuiltinIconName,
} from '../ui';

type AdminTabId = 'fleet' | 'devices' | 'keys' | 'policy';

interface AdminConsoleViewProps {
  session: AdminSessionState;
  theme: 'dark' | 'light';
  onToggleTheme: () => void;
  onSessionExpired: (reason?: string) => void;
  onLogout: () => Promise<void> | void;
  onSessionUpdate: (next: AdminSessionState) => void;
}

const ADMIN_NAV: Array<{ id: AdminTabId; label: string; icon: BuiltinIconName }> = [
  { id: 'fleet', label: 'Toàn công ty', icon: 'enterprise.building' },
  { id: 'devices', label: 'Máy nhân viên', icon: 'enterprise.desktop' },
  { id: 'keys', label: 'Mã kích hoạt', icon: 'enterprise.key' },
  { id: 'policy', label: 'Chính sách', icon: 'shield' },
];

function formatRelativeTime(ts: number | null): string {
  if (!ts) return 'Chưa có';
  const diffSec = Math.max(0, Math.round((Date.now() - ts) / 1000));
  if (diffSec < 60) return `${diffSec} giây trước`;
  const diffMin = Math.round(diffSec / 60);
  if (diffMin < 60) return `${diffMin} phút trước`;
  const diffHr = Math.round(diffMin / 60);
  if (diffHr < 24) return `${diffHr} giờ trước`;
  return new Date(ts).toLocaleDateString('vi-VN');
}

function presenceBadge(d: DeviceRecordPublic): { label: string; className: string } {
  if (d.status === 'revoked') {
    return { label: 'Đã thu hồi', className: 'bg-[var(--bg-subtle)] text-[var(--text-secondary)]' };
  }
  if (d.status === 'unenrolled') {
    return { label: 'Đã gỡ', className: 'bg-[var(--bg-subtle)] text-[var(--text-secondary)]' };
  }
  if (d.presence === 'tamper_alert') {
    return {
      label: 'Cảnh báo bất thường',
      className: 'bg-[var(--danger-soft)] text-[var(--accent-danger)]',
    };
  }
  if (d.presence === 'online') {
    return {
      label: 'Trực tuyến',
      className: 'bg-[var(--accent-save-soft)] text-[var(--accent-save)]',
    };
  }
  if (d.presence === 'idle') {
    return {
      label: 'Nghỉ (Idle)',
      className: 'bg-[var(--accent-energy-soft)] text-[var(--accent-energy)]',
    };
  }
  return {
    label: 'Ngoại tuyến',
    className: 'bg-[var(--accent-cost-soft)] text-[var(--accent-cost)]',
  };
}

export function AdminConsoleView({
  session,
  theme,
  onToggleTheme,
  onSessionExpired,
  onLogout,
  onSessionUpdate,
}: AdminConsoleViewProps) {
  const [tab, setTab] = useState<AdminTabId>('fleet');
  const [overview, setOverview] = useState<FleetOverviewPayload | null>(null);
  const [devices, setDevices] = useState<DeviceRecordPublic[]>([]);
  const [keys, setKeys] = useState<EnrollmentKeyRecord[]>([]);
  const [admins, setAdmins] = useState<AdminUserPublic[]>([]);
  const [auditLogs, setAuditLogs] = useState<AuditLogEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [error, setError] = useState('');
  const [toast, setToast] = useState('');

  // Device filter + OTP modal
  const [deptFilter, setDeptFilter] = useState('all');
  const [searchQuery, setSearchQuery] = useState('');
  const [otpModal, setOtpModal] = useState<{
    otp: string;
    deviceName: string;
    expiresAt: number;
  } | null>(null);

  // New Enrollment Key form
  const [keyLabel, setKeyLabel] = useState('Máy văn phòng');
  const [keyDept, setKeyDept] = useState('Kỹ thuật');
  const [keyMaxUses, setKeyMaxUses] = useState('50');
  const [keyDays, setKeyDays] = useState('30');
  const [createdKeyRaw, setCreatedKeyRaw] = useState<string | null>(null);
  const [creatingKey, setCreatingKey] = useState(false);

  // Policy draft separated from live server snapshot so 15s polling never clobbers edits
  const [policyState, setPolicyState] = useState<PolicyDraftReconcileState>(() => ({
    serverPolicy: session.policy,
    draftPolicy: session.policy,
    serverChangedWhileEditing: false,
  }));
  const [savingPolicy, setSavingPolicy] = useState(false);

  const policyDraft = policyState.draftPolicy;
  const isPolicyDirty = !isEnterprisePolicyEqual(policyState.draftPolicy, policyState.serverPolicy);
  const updatePolicyDraft = useCallback(
    (updater: (prev: EnterprisePolicy) => EnterprisePolicy) => {
      setPolicyState((prev) => ({
        ...prev,
        draftPolicy: updater(prev.draftPolicy),
      }));
    },
    [],
  );
  const discardPolicyDraft = useCallback(() => {
    setPolicyState((prev) => ({
      serverPolicy: prev.serverPolicy,
      draftPolicy: prev.serverPolicy,
      serverChangedWhileEditing: false,
    }));
  }, []);

  // 2FA TOTP modal / setup
  const [totpSetup, setTotpSetup] = useState<{ secret: string; otpauthUri: string } | null>(null);
  const [totpVerifyCode, setTotpVerifyCode] = useState('');
  const [totpDisablePassword, setTotpDisablePassword] = useState('');
  const [totpBusy, setTotpBusy] = useState(false);

  // New Admin user form (owner only)
  const [newAdminEmail, setNewAdminEmail] = useState('');
  const [newAdminName, setNewAdminName] = useState('');
  const [newAdminPass, setNewAdminPass] = useState('');
  const [newAdminRole, setNewAdminRole] = useState<AdminRole>('admin');
  const [creatingAdmin, setCreatingAdmin] = useState(false);

  const canWrite = session.user.role === 'owner' || session.user.role === 'admin';
  const isOwner = session.user.role === 'owner';

  const onSessionExpiredRef = useRef(onSessionExpired);
  useEffect(() => {
    onSessionExpiredRef.current = onSessionExpired;
  }, [onSessionExpired]);

  const handleApiErr = useCallback((err: unknown) => {
    if (err instanceof EnterpriseApiError && err.status === 401) {
      onSessionExpiredRef.current(err.message);
      return;
    }
    setError(err instanceof Error ? err.message : 'Thao tác với Enterprise Server thất bại.');
  }, []);

  const sessionRef = useRef(session);
  useEffect(() => {
    sessionRef.current = session;
  }, [session]);

  const refreshAll = useCallback(
    async (silent = false) => {
      if (!silent) setRefreshing(true);
      setError('');
      const activeSession = sessionRef.current;
      try {
        const [ov, devs, ks, adms, logs] = await Promise.all([
          fetchFleetOverview(activeSession),
          fetchFleetDevices(activeSession),
          fetchEnrollmentKeys(activeSession),
          fetchAdmins(activeSession),
          fetchAuditLogs(activeSession),
        ]);
        setOverview(ov);
        setDevices(devs);
        setKeys(ks);
        setAdmins(adms);
        setAuditLogs(logs);
        setPolicyState((prev) => reconcilePolicyRefresh(prev, ov.policy));
      } catch (err) {
        handleApiErr(err);
      } finally {
        setLoading(false);
        setRefreshing(false);
      }
    },
    [session.accessToken, session.serverUrl, handleApiErr],
  );

  useEffect(() => {
    void refreshAll(false);
    const timer = window.setInterval(() => {
      void refreshAll(true);
    }, 15_000);
    return () => window.clearInterval(timer);
  }, [refreshAll]);

  const copyText = async (text: string, msg: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setToast(msg);
    } catch {
      setToast('Không thể sao chép tự động — hãy chọn và copy thủ công.');
    }
  };

  const departmentOptions = useMemo(() => {
    const unique = new Set<string>();
    for (const d of devices) unique.add(d.department);
    return [
      { value: 'all', label: 'Tất cả phòng ban' },
      ...Array.from(unique)
        .sort()
        .map((dept) => ({ value: dept, label: dept })),
    ];
  }, [devices]);

  const filteredDevices = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    return devices.filter((d) => {
      if (deptFilter !== 'all' && d.department !== deptFilter) return false;
      if (!q) return true;
      return (
        d.displayName.toLowerCase().includes(q) ||
        d.hostname.toLowerCase().includes(q) ||
        d.department.toLowerCase().includes(q) ||
        d.osPlatform.toLowerCase().includes(q)
      );
    });
  }, [devices, deptFilter, searchQuery]);

  const handleIssueOtp = async (device: DeviceRecordPublic) => {
    setError('');
    try {
      const res = await issueDeviceUnenrollOtp(session, device.id);
      setOtpModal({ otp: res.otp, deviceName: res.deviceName, expiresAt: res.expiresAt });
      void refreshAll(true);
    } catch (err) {
      handleApiErr(err);
    }
  };

  const handleToggleRevokeDevice = async (device: DeviceRecordPublic) => {
    setError('');
    try {
      const nextStatus = device.status === 'active' ? 'revoked' : 'active';
      await updateFleetDevice(session, device.id, { status: nextStatus });
      setToast(
        nextStatus === 'revoked'
          ? `Đã thu hồi quyền gửi dữ liệu của "${device.displayName}".`
          : `Đã kích hoạt lại "${device.displayName}".`,
      );
      void refreshAll(true);
    } catch (err) {
      handleApiErr(err);
    }
  };

  const handleClearTamper = async (device: DeviceRecordPublic) => {
    setError('');
    try {
      await updateFleetDevice(session, device.id, { clearTamper: true });
      setToast(`Đã xác nhận và xóa cờ cảnh báo cho "${device.displayName}".`);
      void refreshAll(true);
    } catch (err) {
      handleApiErr(err);
    }
  };

  const handleCreateKey = async (e: React.FormEvent) => {
    e.preventDefault();
    setCreatingKey(true);
    setError('');
    try {
      const res = await createEnrollmentKey(session, {
        label: keyLabel.trim() || 'Đội máy công ty',
        department: keyDept.trim() || 'Chung',
        maxUses: Math.max(1, Number(keyMaxUses) || 50),
        expiresInDays: Number(keyDays) > 0 ? Number(keyDays) : null,
      });
      setCreatedKeyRaw(res.key);
      setToast('Đã tạo Mã kích hoạt mới. Sao chép và gửi cho bộ phận IT / Nhân viên.');
      void refreshAll(true);
    } catch (err) {
      handleApiErr(err);
    } finally {
      setCreatingKey(false);
    }
  };

  const handleRevokeKey = async (keyId: string) => {
    setError('');
    try {
      await revokeEnrollmentKey(session, keyId);
      setToast('Đã thu hồi mã kích hoạt.');
      void refreshAll(true);
    } catch (err) {
      handleApiErr(err);
    }
  };

  const handleSavePolicy = async () => {
    setSavingPolicy(true);
    setError('');
    try {
      const saved = await updateOrganizationPolicy(session, policyDraft);
      setPolicyState({
        serverPolicy: saved,
        draftPolicy: saved,
        serverChangedWhileEditing: false,
      });
      onSessionUpdate({ ...session, policy: saved });
      setToast('Đã cập nhật chính sách toàn công ty. Các máy nhân viên sẽ tự đồng bộ ở nhịp tiếp theo.');
      void refreshAll(true);
    } catch (err) {
      handleApiErr(err);
    } finally {
      setSavingPolicy(false);
    }
  };

  const handleStartTotp = async () => {
    setTotpBusy(true);
    setError('');
    try {
      const res = await setupAdminTotp(session);
      setTotpSetup(res);
      setTotpVerifyCode('');
    } catch (err) {
      handleApiErr(err);
    } finally {
      setTotpBusy(false);
    }
  };

  const handleConfirmTotp = async () => {
    setTotpBusy(true);
    setError('');
    try {
      await enableAdminTotp(session, totpVerifyCode);
      setTotpSetup(null);
      setTotpVerifyCode('');
      onSessionUpdate({
        ...session,
        user: { ...session.user, totpEnabled: true },
      });
      setToast('Đã bật xác thực 2 lớp (2FA TOTP) cho tài khoản Quản trị viên.');
      void refreshAll(true);
    } catch (err) {
      handleApiErr(err);
    } finally {
      setTotpBusy(false);
    }
  };

  const handleDisableTotp = async () => {
    setTotpBusy(true);
    setError('');
    try {
      await disableAdminTotp(session, totpDisablePassword);
      setTotpDisablePassword('');
      onSessionUpdate({
        ...session,
        user: { ...session.user, totpEnabled: false },
      });
      setToast('Đã tắt 2FA TOTP.');
      void refreshAll(true);
    } catch (err) {
      handleApiErr(err);
    } finally {
      setTotpBusy(false);
    }
  };

  const handleCreateAdmin = async (e: React.FormEvent) => {
    e.preventDefault();
    setCreatingAdmin(true);
    setError('');
    try {
      await createAdminAccount(session, {
        email: newAdminEmail.trim(),
        displayName: newAdminName.trim() || newAdminEmail.split('@')[0],
        password: newAdminPass,
        role: newAdminRole,
      });
      setNewAdminEmail('');
      setNewAdminName('');
      setNewAdminPass('');
      setToast('Đã tạo tài khoản quản trị mới.');
      void refreshAll(true);
    } catch (err) {
      handleApiErr(err);
    } finally {
      setCreatingAdmin(false);
    }
  };

  const handleExportCsv = async () => {
    setError('');
    try {
      const csv = await fetchFleetCsvText(session);
      const blob = new Blob([csv], { type: 'text/csv;charset=utf-8;' });
      const url = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = url;
      a.download = `wattpulse-fleet-${new Date().toISOString().slice(0, 10)}.csv`;
      a.click();
      URL.revokeObjectURL(url);
      setToast('Đã xuất báo cáo CSV toàn công ty.');
    } catch (err) {
      handleApiErr(err);
    }
  };

  const summary = overview?.summary;

  return (
    <div className="dashboard h-full flex flex-col bg-[var(--bg-canvas)] text-[var(--text-primary)]">
      {/* Header */}
      <header
        data-tauri-drag-region
        className="relative z-30 app-drag flex h-[50px] shrink-0 items-center gap-3 bg-[var(--bg-sidebar)] border-b border-[var(--border-hairline)]"
      >
        <div className="dashboard-nav pointer-events-none flex items-center gap-2.5 pl-5 shrink-0">
          <img className="size-7" src={new URL('../../build/icon.png', import.meta.url).href} alt="" />
          <span className="sidebar-label font-bold text-[15px] tracking-tight truncate">
            {session.org.name}
          </span>
        </div>

        <div className="pointer-events-none hidden sm:flex items-center gap-2 text-[12px] text-[var(--text-secondary)]">
          <span className="inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full bg-[var(--accent-cost-soft)] text-[var(--accent-cost)] font-semibold whitespace-nowrap">
            <UiIcon name="shield" size={13} />
            Admin · {session.user.role.toUpperCase()}
          </span>
          <span className="hidden min-[1040px]:inline truncate max-w-[220px]">{session.user.email}</span>
        </div>

        <div className="app-no-drag ml-auto h-full flex items-center gap-1.5 shrink-0 pr-1">
          <Button
            variant="ghost"
            size="sm"
            icon="sync"
            loading={refreshing}
            onClick={() => refreshAll(false)}
          >
            Làm mới
          </Button>
          <Button
            variant="danger"
            size="sm"
            icon="enterprise.signout"
            onClick={() => onLogout()}
          >
            Đăng xuất & Khóa
          </Button>
          <button
            type="button"
            className="title-action"
            title={theme === 'dark' ? 'Dùng giao diện sáng' : 'Dùng giao diện tối'}
            onClick={onToggleTheme}
          >
            <UiIcon name={theme === 'dark' ? 'theme.light' : 'theme.dark'} size={17} />
          </button>
          {window.wattpulse && (
            <>
              <div className="w-px h-4 bg-[var(--border-strong)] mx-1" />
              <div className="flex h-full">
                <button type="button" className="window-action" onClick={() => window.wattpulse?.windowMinimize()} title="Thu nhỏ">
                  <UiIcon name="window.min" size={15} />
                </button>
                <button type="button" className="window-action" onClick={() => window.wattpulse?.windowMaximize()} title="Phóng to">
                  <UiIcon name="window.max" size={13} />
                </button>
                <button type="button" className="window-action" onClick={() => window.wattpulse?.windowCloseToTray()} title="Ẩn xuống khay">
                  <UiIcon name="window.close" size={16} />
                </button>
              </div>
            </>
          )}
        </div>
      </header>

      <div className="flex flex-1 min-h-0">
        {/* Sidebar */}
        <aside className="dashboard-nav flex shrink-0 flex-col justify-between bg-[var(--bg-sidebar)] border-r border-[var(--border-hairline)] py-5 px-3 overflow-y-auto ios-scroll">
          <nav aria-label="Điều hướng Quản trị" className="space-y-1.5 isolate">
            {ADMIN_NAV.map(({ id, label, icon }) => {
              const active = tab === id;
              return (
                <button
                  key={id}
                  type="button"
                  aria-current={active ? 'page' : undefined}
                  aria-label={label}
                  title={label}
                  onClick={() => setTab(id)}
                  className="relative w-full flex items-center gap-3 rounded-[9px] px-3 h-[42px] text-[13.5px] font-medium text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] aria-[current=page]:text-[var(--accent-energy)] aria-[current=page]:font-semibold transition-colors cursor-pointer whitespace-nowrap"
                >
                  {active && (
                    <motion.div
                      layoutId="admin-sidebar-pill"
                      layoutDependency={tab}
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

          <div className="sensor-readings rounded-xl bg-[var(--bg-subtle)] p-3 text-[11.5px] text-[var(--text-secondary)] space-y-1">
            <div className="flex items-center gap-1.5 font-semibold text-[var(--text-primary)]">
              <UiIcon name="shield" size={14} className="text-[var(--accent-save)]" />
              Phiên bảo mật RAM
            </div>
            <p className="truncate font-mono-num text-[11px]">{session.serverUrl}</p>
            <p>
              2FA:{' '}
              <strong className={session.user.totpEnabled ? 'text-[var(--accent-save)]' : 'text-[var(--accent-cost)]'}>
                {session.user.totpEnabled ? 'Đang bật' : 'Chưa bật'}
              </strong>
            </p>
          </div>
        </aside>

        {/* Main Content */}
        <main className="dashboard-main flex-1 min-w-0 overflow-y-auto ios-scroll">
          <div className="max-w-[1200px] mx-auto space-y-5 pb-8">
            <NoticeBanner
              visible={Boolean(error)}
              tone="danger"
              onDismiss={() => setError('')}
            >
              {error}
            </NoticeBanner>
            <NoticeBanner
              visible={Boolean(toast)}
              tone="success"
              onDismiss={() => setToast('')}
            >
              {toast}
            </NoticeBanner>

            {loading ? (
              <p className="text-sm text-[var(--text-secondary)]">Đang tải dữ liệu đội máy từ Enterprise Server…</p>
            ) : (
              <PageTransition pageKey={tab}>
                {tab === 'fleet' && summary && (
                  <div className="space-y-5">
                    <div className="flex flex-wrap items-center justify-between gap-3">
                      <div>
                        <h1 className="text-[24px] font-bold tracking-tight">
                          Tổng quan điện năng toàn công ty
                        </h1>
                        <p className="text-[13px] text-[var(--text-secondary)]">
                          Giám sát trực tiếp {summary.totalDevices} máy tính · Biểu giá công ty{' '}
                          {policyDraft.tariffMode === 'fixed'
                            ? `${formatVnd(policyDraft.fixedRateVnd)}/kWh`
                            : policyDraft.tariffMode}{' '}
                          (+{policyDraft.vatPercent}% VAT)
                        </p>
                      </div>
                      <Button variant="secondary" icon="download" onClick={handleExportCsv}>
                        Xuất báo cáo CSV
                      </Button>
                    </div>

                    {/* 4 KPI Cards */}
                    <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-4">
                      <div className="ios-card p-5 space-y-1.5">
                        <div className="flex items-center justify-between text-[12px] text-[var(--text-secondary)]">
                          <span>Công suất đội máy hiện tại</span>
                          <UiIcon name="metric.energy" size={16} className="text-[var(--accent-energy)]" />
                        </div>
                        <div className="text-[26px] font-bold font-mono-num">
                          {formatWatts(summary.liveFleetWatts)}
                        </div>
                        <p className="text-[12px] text-[var(--text-secondary)]">
                          <strong className="text-[var(--accent-save)]">{summary.onlineDevices}</strong> trực tuyến ·{' '}
                          {summary.offlineDevices} ngoại tuyến
                          {summary.tamperAlerts > 0 && (
                            <> · <strong className="text-[var(--accent-danger)]">{summary.tamperAlerts} bất thường</strong></>
                          )}
                        </p>
                      </div>

                      <div className="ios-card p-5 space-y-1.5">
                        <div className="flex items-center justify-between text-[12px] text-[var(--text-secondary)]">
                          <span>Tiêu thụ hôm nay</span>
                          <UiIcon name="timeframe.today" size={16} className="text-[var(--accent-energy)]" />
                        </div>
                        <div className="text-[26px] font-bold font-mono-num">
                          {formatKwh(summary.todayKwh)}
                        </div>
                        <p className="text-[12.5px] font-semibold font-mono-num text-[var(--accent-cost)]">
                          {formatVnd(summary.todayCostVnd)}
                        </p>
                      </div>

                      <div className="ios-card p-5 space-y-1.5">
                        <div className="flex items-center justify-between text-[12px] text-[var(--text-secondary)]">
                          <span>Tổng tháng này</span>
                          <UiIcon name="timeframe.month" size={16} className="text-[var(--accent-cost)]" />
                        </div>
                        <div className="text-[26px] font-bold font-mono-num">
                          {formatKwh(summary.monthKwh)}
                        </div>
                        <p className="text-[12.5px] font-semibold font-mono-num text-[var(--accent-cost)]">
                          {formatVnd(summary.monthCostVnd)}
                        </p>
                      </div>

                      <div className="ios-card p-5 space-y-1.5">
                        <div className="flex items-center justify-between text-[12px] text-[var(--text-secondary)]">
                          <span>Dự báo cuối tháng</span>
                          <UiIcon name="trend.up" size={16} className="text-[var(--accent-save)]" />
                        </div>
                        <div className="text-[26px] font-bold font-mono-num">
                          {formatVnd(summary.projectedMonthCostVnd)}
                        </div>
                        <p className="text-[12px] text-[var(--text-secondary)] font-mono-num">
                          Ước tính {formatKwh(summary.projectedMonthKwh)}
                        </p>
                      </div>
                    </div>

                    {/* Alerts */}
                    {overview && overview.alerts.length > 0 && (
                      <section className="ios-card p-5 space-y-3">
                        <div className="flex items-center gap-2">
                          <UiIcon name="enterprise.warning" size={18} className="text-[var(--accent-danger)]" />
                          <h2 className="text-[16px] font-semibold">
                            Cảnh báo vận hành & bất thường ({overview.alerts.length})
                          </h2>
                        </div>
                        <div className="space-y-2">
                          {overview.alerts.map((al) => (
                            <div
                              key={al.id}
                              className="flex flex-wrap items-center justify-between gap-2 rounded-lg bg-[var(--bg-subtle)] px-3.5 py-2.5 text-[12.5px]"
                            >
                              <div className="flex items-center gap-2.5">
                                <span
                                  className={`size-2 rounded-full ${
                                    al.severity === 'critical'
                                      ? 'bg-[var(--accent-danger)]'
                                      : 'bg-[var(--accent-cost)]'
                                  }`}
                                />
                                <strong>{al.deviceName}</strong>
                                <span className="text-[var(--text-secondary)]">({al.department})</span>
                                <span>— {al.message}</span>
                              </div>
                              <span className="text-[11.5px] text-[var(--text-secondary)]">
                                {formatRelativeTime(al.ts)}
                              </span>
                            </div>
                          ))}
                        </div>
                      </section>
                    )}

                    {/* Department Breakdown */}
                    <section className="ios-card p-5 space-y-4">
                      <div className="flex items-center justify-between">
                        <h2 className="text-[16px] font-semibold">Tiêu thụ & tiền điện theo phòng ban</h2>
                        {summary.totalDevices === 0 && (
                          <Button size="sm" variant="primary" icon="enterprise.key" onClick={() => setTab('keys')}>
                            Tạo Mã kích hoạt đầu tiên
                          </Button>
                        )}
                      </div>
                      {overview && overview.departments.length === 0 ? (
                        <div className="rounded-xl bg-[var(--bg-subtle)] p-6 text-center space-y-2">
                          <p className="text-[14px] font-medium">Chưa có máy nhân viên nào kết nối</p>
                          <p className="text-[12.5px] text-[var(--text-secondary)]">
                            Vào tab <strong>Mã kích hoạt</strong> để tạo Enrollment Key và nhập trên máy nhân viên.
                          </p>
                        </div>
                      ) : (
                        <div className="space-y-3">
                          {overview?.departments.map((dept) => {
                            const maxMonth = Math.max(
                              0.001,
                              ...overview.departments.map((x) => x.monthKwh),
                            );
                            const pct = Math.min(100, Math.round((dept.monthKwh / maxMonth) * 100));
                            return (
                              <div key={dept.department} className="space-y-1.5">
                                <div className="flex flex-wrap items-center justify-between gap-2 text-[13px]">
                                  <div className="flex items-center gap-2">
                                    <strong>{dept.department}</strong>
                                    <span className="text-[12px] text-[var(--text-secondary)]">
                                      {dept.onlineCount}/{dept.deviceCount} máy trực tuyến · {formatWatts(dept.liveWatts)}
                                    </span>
                                  </div>
                                  <div className="font-mono-num text-[12.5px]">
                                    Hôm nay: <strong>{formatKwh(dept.todayKwh)}</strong> ({formatVnd(dept.todayCostVnd)}) · Tháng:{' '}
                                    <strong className="text-[var(--accent-cost)]">{formatVnd(dept.monthCostVnd)}</strong>
                                  </div>
                                </div>
                                <div className="h-2 rounded-full bg-[var(--bg-subtle)] overflow-hidden">
                                  <div
                                    className="h-full rounded-full bg-[var(--accent-energy)] transition-all"
                                    style={{ width: `${Math.max(4, pct)}%` }}
                                  />
                                </div>
                              </div>
                            );
                          })}
                        </div>
                      )}
                    </section>
                  </div>
                )}

                {tab === 'devices' && (
                  <div className="space-y-4">
                    <div className="flex flex-wrap items-center justify-between gap-3">
                      <h1 className="text-[24px] font-bold tracking-tight">
                        Danh sách máy nhân viên ({filteredDevices.length})
                      </h1>
                      <div className="flex flex-wrap items-center gap-2.5">
                        <TextInput
                          value={searchQuery}
                          onChange={(e) => setSearchQuery(e.target.value)}
                          placeholder="Tìm theo tên máy, phòng ban…"
                          className="w-60"
                        />
                        <Select
                          value={deptFilter}
                          onChange={setDeptFilter}
                          options={departmentOptions}
                          className="min-w-[170px]"
                        />
                      </div>
                    </div>

                    <section className="ios-card overflow-x-auto">
                      <table className="w-full text-left text-[12.5px] border-collapse">
                        <thead>
                          <tr className="border-b border-[var(--border-hairline)] text-[var(--text-secondary)]">
                            <th className="py-3 px-4 font-semibold">Máy tính</th>
                            <th className="py-3 px-3 font-semibold">Phòng ban</th>
                            <th className="py-3 px-3 font-semibold">Trạng thái</th>
                            <th className="py-3 px-3 font-semibold text-right">Công suất</th>
                            <th className="py-3 px-3 font-semibold text-right">Hôm nay</th>
                            <th className="py-3 px-3 font-semibold text-right">Tháng này</th>
                            <th className="py-3 px-4 font-semibold text-right">Hành động</th>
                          </tr>
                        </thead>
                        <tbody>
                          {filteredDevices.length === 0 ? (
                            <tr>
                              <td colSpan={7} className="py-8 text-center text-[var(--text-secondary)]">
                                Không có máy nào khớp bộ lọc.
                              </td>
                            </tr>
                          ) : (
                            filteredDevices.map((d) => {
                              const badge = presenceBadge(d);
                              return (
                                <tr
                                  key={d.id}
                                  className="border-b border-[var(--border-hairline)] last:border-b-0 hover:bg-[var(--bg-hover)]/40"
                                >
                                  <td className="py-3 px-4">
                                    <div className="flex items-center gap-2.5">
                                      <IconBadge
                                        icon={d.formFactor === 'laptop' ? 'enterprise.laptop' : 'enterprise.desktop'}
                                        size="sm"
                                        className="size-8 rounded-lg bg-[var(--bg-subtle)] text-[var(--text-primary)]"
                                      />
                                      <div>
                                        <div className="font-semibold">{d.displayName}</div>
                                        <div className="text-[11px] text-[var(--text-secondary)]">
                                          {d.hostname} · {d.osPlatform}
                                          {d.formFactor === 'laptop' && d.batteryPct != null
                                            ? ` · Pin ${d.batteryPct}%${d.onBattery ? ' (DC)' : ' (AC)'}`
                                            : ''}
                                        </div>
                                        {d.tamperReason && (
                                          <div className="text-[11px] text-[var(--accent-danger)] mt-0.5">
                                            {d.tamperReason}
                                          </div>
                                        )}
                                      </div>
                                    </div>
                                  </td>
                                  <td className="py-3 px-3">{d.department}</td>
                                  <td className="py-3 px-3">
                                    <span className={`inline-flex px-2 py-0.5 rounded-full text-[11px] font-semibold ${badge.className}`}>
                                      {badge.label}
                                    </span>
                                    <div className="text-[11px] text-[var(--text-secondary)] mt-0.5">
                                      {formatRelativeTime(d.lastSeenAt)}
                                    </div>
                                  </td>
                                  <td className="py-3 px-3 text-right font-mono-num font-semibold">
                                    {formatWatts(d.lastWallWatts)}
                                  </td>
                                  <td className="py-3 px-3 text-right font-mono-num">
                                    <div>{formatKwh(d.todayKwh)}</div>
                                    <div className="text-[11px] text-[var(--text-secondary)]">
                                      {formatVnd(d.todayCostVnd)}
                                    </div>
                                  </td>
                                  <td className="py-3 px-3 text-right font-mono-num">
                                    <div className="font-semibold text-[var(--accent-cost)]">
                                      {formatVnd(d.monthCostVnd)}
                                    </div>
                                    <div className="text-[11px] text-[var(--text-secondary)]">
                                      {formatKwh(d.monthKwh)}
                                    </div>
                                  </td>
                                  <td className="py-3 px-4 text-right">
                                    {canWrite && d.status !== 'unenrolled' ? (
                                      <div className="flex justify-end gap-1.5 flex-wrap">
                                        {d.status === 'active' && (
                                          <Button
                                            size="sm"
                                            variant="secondary"
                                            icon="enterprise.key"
                                            onClick={() => handleIssueOtp(d)}
                                          >
                                            Cấp mã gỡ
                                          </Button>
                                        )}
                                        {d.tamperReason && (
                                          <Button
                                            size="sm"
                                            variant="ghost"
                                            onClick={() => handleClearTamper(d)}
                                          >
                                            Xóa cảnh báo
                                          </Button>
                                        )}
                                        <Button
                                          size="sm"
                                          variant={d.status === 'active' ? 'danger' : 'secondary'}
                                          onClick={() => handleToggleRevokeDevice(d)}
                                        >
                                          {d.status === 'active' ? 'Thu hồi' : 'Mở lại'}
                                        </Button>
                                      </div>
                                    ) : (
                                      <span className="text-[11px] text-[var(--text-secondary)]">—</span>
                                    )}
                                  </td>
                                </tr>
                              );
                            })
                          )}
                        </tbody>
                      </table>
                    </section>
                  </div>
                )}

                {tab === 'keys' && (
                  <div className="space-y-5">
                    <h1 className="text-[24px] font-bold tracking-tight">Mã kích hoạt máy nhân viên (Enrollment Keys)</h1>

                    {canWrite && (
                      <form onSubmit={handleCreateKey} className="ios-card p-5 space-y-4">
                        <h2 className="text-[16px] font-semibold">Tạo mã kích hoạt mới</h2>
                        <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-3">
                          <div className="space-y-1">
                            <label className="text-[12px] font-medium block">Tên gợi nhớ</label>
                            <TextInput value={keyLabel} onChange={(e) => setKeyLabel(e.target.value)} className="w-full" />
                          </div>
                          <div className="space-y-1">
                            <label className="text-[12px] font-medium block">Phòng ban tự gán</label>
                            <TextInput value={keyDept} onChange={(e) => setKeyDept(e.target.value)} className="w-full" />
                          </div>
                          <div className="space-y-1">
                            <label className="text-[12px] font-medium block">Số máy tối đa</label>
                            <TextInput type="number" min={1} max={10000} value={keyMaxUses} onChange={(e) => setKeyMaxUses(e.target.value)} className="w-full font-mono-num" />
                          </div>
                          <div className="space-y-1">
                            <label className="text-[12px] font-medium block">Hết hạn sau (ngày)</label>
                            <TextInput type="number" min={0} max={3650} value={keyDays} onChange={(e) => setKeyDays(e.target.value)} className="w-full font-mono-num" />
                          </div>
                        </div>
                        <div className="flex justify-end">
                          <Button type="submit" variant="primary" icon="plus" loading={creatingKey}>
                            Tạo Mã kích hoạt
                          </Button>
                        </div>

                        {createdKeyRaw && (
                          <div className="rounded-xl bg-[var(--accent-energy-soft)] border border-[var(--accent-energy)]/40 p-4 flex flex-wrap items-center justify-between gap-3">
                            <div>
                              <div className="text-[12px] text-[var(--text-secondary)]">
                                Mã kích hoạt mới (chỉ hiển thị toàn bộ đúng 1 lần lúc tạo):
                              </div>
                              <div className="text-[20px] font-bold font-mono-num tracking-wider text-[var(--accent-energy)]">
                                {createdKeyRaw}
                              </div>
                            </div>
                            <Button
                              type="button"
                              variant="primary"
                              icon="enterprise.copy"
                              onClick={() => copyText(createdKeyRaw, 'Đã sao chép Mã kích hoạt.')}
                            >
                              Sao chép mã
                            </Button>
                          </div>
                        )}
                      </form>
                    )}

                    <section className="ios-card overflow-x-auto">
                      <table className="w-full text-left text-[12.5px] border-collapse">
                        <thead>
                          <tr className="border-b border-[var(--border-hairline)] text-[var(--text-secondary)]">
                            <th className="py-3 px-4 font-semibold">Tiền tố mã</th>
                            <th className="py-3 px-3 font-semibold">Nhãn</th>
                            <th className="py-3 px-3 font-semibold">Phòng ban</th>
                            <th className="py-3 px-3 font-semibold">Lượt dùng</th>
                            <th className="py-3 px-3 font-semibold">Hết hạn</th>
                            <th className="py-3 px-3 font-semibold">Trạng thái</th>
                            <th className="py-3 px-4 font-semibold text-right">Hành động</th>
                          </tr>
                        </thead>
                        <tbody>
                          {keys.length === 0 ? (
                            <tr>
                              <td colSpan={7} className="py-8 text-center text-[var(--text-secondary)]">
                                Chưa có mã kích hoạt nào.
                              </td>
                            </tr>
                          ) : (
                            keys.map((k) => {
                              const revoked = Boolean(k.revokedAt);
                              const expired = Boolean(k.expiresAt && k.expiresAt <= Date.now());
                              return (
                                <tr key={k.id} className="border-b border-[var(--border-hairline)] last:border-b-0">
                                  <td className="py-3 px-4 font-mono-num font-semibold">{k.keyPrefix}-****-****</td>
                                  <td className="py-3 px-3">{k.label}</td>
                                  <td className="py-3 px-3">{k.department}</td>
                                  <td className="py-3 px-3 font-mono-num">
                                    {k.usedCount} / {k.maxUses}
                                  </td>
                                  <td className="py-3 px-3 text-[var(--text-secondary)]">
                                    {k.expiresAt ? new Date(k.expiresAt).toLocaleDateString('vi-VN') : 'Không giới hạn'}
                                  </td>
                                  <td className="py-3 px-3">
                                    <span
                                      className={`inline-flex px-2 py-0.5 rounded-full text-[11px] font-semibold ${
                                        revoked || expired
                                          ? 'bg-[var(--danger-soft)] text-[var(--accent-danger)]'
                                          : 'bg-[var(--accent-save-soft)] text-[var(--accent-save)]'
                                      }`}
                                    >
                                      {revoked ? 'Đã thu hồi' : expired ? 'Hết hạn' : 'Đang hoạt động'}
                                    </span>
                                  </td>
                                  <td className="py-3 px-4 text-right">
                                    {canWrite && !revoked ? (
                                      <Button size="sm" variant="danger" onClick={() => handleRevokeKey(k.id)}>
                                        Thu hồi
                                      </Button>
                                    ) : (
                                      '—'
                                    )}
                                  </td>
                                </tr>
                              );
                            })
                          )}
                        </tbody>
                      </table>
                    </section>
                  </div>
                )}

                {tab === 'policy' && (
                  <div className="space-y-5">
                    <h1 className="text-[24px] font-bold tracking-tight">Chính sách tổ chức & Bảo mật</h1>

                    {/* Company Tariff & Lock Policy */}
                    <section className="ios-card p-5 space-y-4">
                      <div className="flex flex-wrap items-center justify-between gap-3">
                        <div className="min-w-0">
                          <div className="flex flex-wrap items-center gap-2">
                            <h2 className="text-[16px] font-semibold">Biểu giá điện & khóa máy nhân viên</h2>
                            {isPolicyDirty && (
                              <span className="inline-flex items-center rounded-full bg-[var(--accent-warn-soft)] px-2.5 py-0.5 text-[11px] font-semibold text-[var(--accent-warn)]">
                                Chưa lưu
                              </span>
                            )}
                          </div>
                          <p className="text-[12px] text-[var(--text-secondary)] mt-0.5">
                            Mọi tiền điện toàn công ty được tính ở phía Server theo chính sách này — nhân viên không thể tự sửa giá.
                          </p>
                        </div>
                        {canWrite && (
                          <div className="flex items-center gap-2 shrink-0">
                            {isPolicyDirty && (
                              <Button
                                variant="secondary"
                                disabled={savingPolicy}
                                onClick={discardPolicyDraft}
                              >
                                Hủy
                              </Button>
                            )}
                            <Button
                              variant="primary"
                              loading={savingPolicy}
                              disabled={!isPolicyDirty}
                              onClick={handleSavePolicy}
                            >
                              Lưu chính sách
                            </Button>
                          </div>
                        )}
                      </div>

                      <NoticeBanner
                        visible={policyState.serverChangedWhileEditing}
                        tone="warning"
                        action={
                          <div className="flex items-center gap-2">
                            <button
                              type="button"
                              onClick={discardPolicyDraft}
                              className="font-semibold text-[var(--accent-energy)] hover:underline cursor-pointer"
                            >
                              Tải lại bản mới
                            </button>
                            <button
                              type="button"
                              onClick={() =>
                                setPolicyState((prev) => ({
                                  ...prev,
                                  serverChangedWhileEditing: false,
                                }))
                              }
                              className="text-[var(--text-secondary)] hover:underline cursor-pointer"
                            >
                              Giữ bản đang sửa
                            </button>
                          </div>
                        }
                      >
                        Chính sách trên máy chủ vừa được cập nhật từ phiên khác. Bản chỉnh sửa của bạn vẫn đang được giữ nguyên.
                      </NoticeBanner>

                      <SegmentedControl<TariffMode>
                        id="admin-policy-tariff"
                        value={policyDraft.tariffMode}
                        onChange={(tariffMode) => updatePolicyDraft((p) => ({ ...p, tariffMode }))}
                        disabled={!canWrite}
                        fullWidth
                        options={[
                          { value: 'fixed', label: 'Giá cố định doanh nghiệp' },
                          { value: 'evn-5-tier', label: 'EVN 5 bậc' },
                          { value: 'evn-6-tier', label: 'EVN 6 bậc' },
                        ]}
                      />

                      <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-3">
                        <div className="space-y-1">
                          <label className="text-[12px] font-medium block">Đơn giá cố định (₫/kWh)</label>
                          <TextInput
                            type="number"
                            disabled={!canWrite}
                            value={policyDraft.fixedRateVnd}
                            onChange={(e) =>
                              updatePolicyDraft((p) => ({ ...p, fixedRateVnd: Number(e.target.value) || 3200 }))
                            }
                            className="w-full font-mono-num"
                          />
                        </div>
                        <div className="space-y-1">
                          <label className="text-[12px] font-medium block">Thuế VAT (%)</label>
                          <TextInput
                            type="number"
                            disabled={!canWrite}
                            value={policyDraft.vatPercent}
                            onChange={(e) =>
                              updatePolicyDraft((p) => ({ ...p, vatPercent: Number(e.target.value) || 0 }))
                            }
                            className="w-full font-mono-num"
                          />
                        </div>
                        <div className="space-y-1">
                          <label className="text-[12px] font-medium block">Chu kỳ đồng bộ (giây)</label>
                          <TextInput
                            type="number"
                            min={15}
                            max={600}
                            disabled={!canWrite}
                            value={policyDraft.telemetryIntervalSec}
                            onChange={(e) =>
                              updatePolicyDraft((p) => ({
                                ...p,
                                telemetryIntervalSec: Number(e.target.value) || 30,
                              }))
                            }
                            className="w-full font-mono-num"
                          />
                        </div>
                        <div className="space-y-1">
                          <label className="text-[12px] font-medium block">Cảnh báo Offline (phút)</label>
                          <TextInput
                            type="number"
                            min={2}
                            max={1440}
                            disabled={!canWrite}
                            value={policyDraft.offlineAlertMinutes}
                            onChange={(e) =>
                              updatePolicyDraft((p) => ({
                                ...p,
                                offlineAlertMinutes: Number(e.target.value) || 15,
                              }))
                            }
                            className="w-full font-mono-num"
                          />
                        </div>
                      </div>

                      <div className="flex flex-wrap items-center justify-between gap-3 pt-1">
                        <div className="min-w-0 flex-1">
                          <div className="font-medium text-[13px]">Mức riêng tư dữ liệu nhân viên</div>
                          <div className="text-[12px] text-[var(--text-secondary)]">
                            {describePrivacyTier(policyDraft.privacyTier).detail}
                          </div>
                        </div>
                        <Select<PrivacyTier>
                          ariaLabel="Mức riêng tư dữ liệu nhân viên"
                          value={policyDraft.privacyTier}
                          disabled={!canWrite}
                          onChange={(privacyTier) => updatePolicyDraft((p) => ({ ...p, privacyTier }))}
                          className="min-w-[270px]"
                          options={[
                            { value: 'tier1_energy_only', label: describePrivacyTier('tier1_energy_only').optionLabel },
                            { value: 'tier2_categories', label: describePrivacyTier('tier2_categories').optionLabel },
                            { value: 'tier3_detailed', label: describePrivacyTier('tier3_detailed').optionLabel },
                          ]}
                        />
                      </div>

                      <div className="rounded-lg bg-[var(--bg-subtle)] p-3 text-[12px] text-[var(--text-secondary)] space-y-1">
                        <div className="font-semibold text-[var(--text-primary)]">Dữ liệu máy nhân viên hiện gửi về máy chủ</div>
                        <div>{ENTERPRISE_SYNCED_FIELDS.join(' · ')}.</div>
                        <div className="text-[var(--text-tertiary)]">{ENTERPRISE_NOT_SYNCED_SUMMARY}</div>
                      </div>

                      <Switch
                        checked={policyDraft.lockEmployeeSettings}
                        disabled={!canWrite}
                        onChange={(lockEmployeeSettings) =>
                          updatePolicyDraft((p) => ({ ...p, lockEmployeeSettings }))
                        }
                        label="Khóa chỉnh sửa biểu giá điện trên máy nhân viên"
                        description="Khóa ở cả giao diện lẫn backend Rust của máy nhân viên."
                      />
                      <Switch
                        checked={policyDraft.requireAdminToUnenroll}
                        disabled={!canWrite}
                        onChange={(requireAdminToUnenroll) =>
                          updatePolicyDraft((p) => ({ ...p, requireAdminToUnenroll }))
                        }
                        label="Bắt buộc Mã gỡ (Unenroll OTP) hoặc tài khoản Admin để rời Doanh nghiệp"
                        description="Nhân viên không thể tự thoát sang chế độ Cá nhân hay tự mở cổng Admin."
                      />
                    </section>

                    {/* 2FA Security for current Admin */}
                    <section className="ios-card p-5 space-y-4">
                      <div className="flex flex-wrap items-center justify-between gap-3">
                        <div>
                          <h2 className="text-[16px] font-semibold">Xác thực 2 lớp (2FA TOTP) cho tài khoản của bạn</h2>
                          <p className="text-[12px] text-[var(--text-secondary)]">
                            Dùng Google Authenticator / Microsoft Authenticator / Authy để bảo vệ tài khoản Admin.
                          </p>
                        </div>
                        {!session.user.totpEnabled && !totpSetup && (
                          <Button variant="primary" icon="shield" loading={totpBusy} onClick={handleStartTotp}>
                            Thiết lập 2FA ngay
                          </Button>
                        )}
                      </div>

                      {totpSetup && (
                        <div className="rounded-xl bg-[var(--bg-subtle)] p-4 space-y-3">
                          <div className="text-[12.5px]">
                            Nhập khóa bí mật này vào ứng dụng Authenticator của bạn (chế độ Time-based / TOTP):
                          </div>
                          <div className="flex flex-wrap items-center gap-2">
                            <code className="px-3 py-1.5 rounded-lg bg-[var(--bg-card)] font-mono-num text-[14px] font-bold tracking-wider">
                              {totpSetup.secret}
                            </code>
                            <Button
                              size="sm"
                              variant="secondary"
                              icon="enterprise.copy"
                              onClick={() => copyText(totpSetup.secret, 'Đã copy mã bí mật 2FA.')}
                            >
                              Sao chép Secret
                            </Button>
                          </div>
                          <div className="flex flex-wrap items-center gap-2 pt-1">
                            <TextInput
                              value={totpVerifyCode}
                              onChange={(e) => setTotpVerifyCode(e.target.value.replace(/\D/g, '').slice(0, 6))}
                              placeholder="Nhập mã 6 số để xác nhận"
                              className="w-56 font-mono-num tracking-[0.2em]"
                            />
                            <Button variant="primary" loading={totpBusy} onClick={handleConfirmTotp}>
                              Xác nhận bật 2FA
                            </Button>
                            <Button variant="ghost" onClick={() => setTotpSetup(null)}>
                              Hủy
                            </Button>
                          </div>
                        </div>
                      )}

                      {session.user.totpEnabled && (
                        <div className="flex flex-wrap items-center gap-3 rounded-xl bg-[var(--accent-save-soft)]/50 p-3.5">
                          <UiIcon name="check.circle" size={18} className="text-[var(--accent-save)]" />
                          <span className="text-[13px] font-medium">2FA đang bảo vệ tài khoản {session.user.email}</span>
                          <div className="ml-auto flex items-center gap-2">
                            <TextInput
                              type="password"
                              value={totpDisablePassword}
                              onChange={(e) => setTotpDisablePassword(e.target.value)}
                              placeholder="Nhập mật khẩu để tắt 2FA"
                              className="w-48"
                            />
                            <Button variant="danger" size="sm" loading={totpBusy} onClick={handleDisableTotp}>
                              Tắt 2FA
                            </Button>
                          </div>
                        </div>
                      )}
                    </section>

                    {/* Admins management */}
                    <section className="ios-card p-5 space-y-4">
                      <h2 className="text-[16px] font-semibold">Tài khoản Quản trị & Kế toán ({admins.length})</h2>
                      <div className="space-y-2">
                        {admins.map((a) => (
                          <div
                            key={a.id}
                            className="flex flex-wrap items-center justify-between gap-2 rounded-lg bg-[var(--bg-subtle)] px-3.5 py-2.5 text-[12.5px]"
                          >
                            <div>
                              <strong>{a.displayName}</strong> · <span className="text-[var(--text-secondary)]">{a.email}</span>
                            </div>
                            <div className="flex items-center gap-2">
                              <span className="px-2 py-0.5 rounded-full bg-[var(--bg-card)] text-[11px] font-semibold uppercase">
                                {a.role}
                              </span>
                              <span className="text-[11px] text-[var(--text-secondary)]">
                                2FA: {a.totpEnabled ? 'Bật' : 'Tắt'}
                              </span>
                            </div>
                          </div>
                        ))}
                      </div>

                      {isOwner && (
                        <form onSubmit={handleCreateAdmin} className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-5 gap-2.5 pt-2">
                          <TextInput
                            type="email"
                            value={newAdminEmail}
                            onChange={(e) => setNewAdminEmail(e.target.value)}
                            placeholder="Email tài khoản mới"
                            required
                          />
                          <TextInput
                            value={newAdminName}
                            onChange={(e) => setNewAdminName(e.target.value)}
                            placeholder="Tên hiển thị"
                          />
                          <TextInput
                            type="password"
                            value={newAdminPass}
                            onChange={(e) => setNewAdminPass(e.target.value)}
                            placeholder="Mật khẩu (≥10 ký tự)"
                            required
                          />
                          <Select<AdminRole>
                            value={newAdminRole}
                            onChange={setNewAdminRole}
                            options={[
                              { value: 'admin', label: 'Admin (Toàn quyền)' },
                              { value: 'viewer', label: 'Viewer (Chỉ xem)' },
                            ]}
                          />
                          <Button type="submit" variant="secondary" icon="plus" loading={creatingAdmin}>
                            Thêm tài khoản
                          </Button>
                        </form>
                      )}
                    </section>

                    {/* Security Audit Log */}
                    <section className="ios-card p-5 space-y-3">
                      <h2 className="text-[16px] font-semibold">Nhật ký kiểm toán bảo mật (Audit Log)</h2>
                      <div className="max-h-[280px] overflow-y-auto space-y-1.5 text-[12px]">
                        {auditLogs.map((log) => (
                          <div
                            key={log.id}
                            className="flex flex-wrap items-center justify-between gap-2 rounded-lg bg-[var(--bg-subtle)] px-3 py-2"
                          >
                            <div className="flex flex-wrap items-center gap-2">
                              <span className="font-mono-num text-[11px] px-1.5 py-0.5 rounded bg-[var(--bg-card)] font-semibold">
                                {log.action}
                              </span>
                              <strong>{log.actorLabel}</strong>
                              <span className="text-[var(--text-secondary)]">{log.details}</span>
                            </div>
                            <span className="text-[11px] text-[var(--text-secondary)] font-mono-num">
                              {new Date(log.createdAt).toLocaleString('vi-VN')}
                            </span>
                          </div>
                        ))}
                      </div>
                    </section>
                  </div>
                )}
              </PageTransition>
            )}
          </div>
        </main>
      </div>

      {/* One-Time Unenroll OTP Modal */}
      <Modal
        open={Boolean(otpModal)}
        onClose={() => setOtpModal(null)}
        title="Mã gỡ thiết bị 1 lần (Unenroll OTP)"
        description={
          otpModal
            ? `Cấp riêng cho "${otpModal.deviceName}". Hết hạn lúc ${new Date(otpModal.expiresAt).toLocaleTimeString('vi-VN')}.`
            : undefined
        }
        width={440}
        footer={
          <>
            <Button variant="secondary" onClick={() => setOtpModal(null)}>
              Đóng
            </Button>
            {otpModal && (
              <Button
                variant="primary"
                icon="enterprise.copy"
                onClick={() => copyText(otpModal.otp, 'Đã sao chép Mã gỡ thiết bị.')}
              >
                Sao chép mã
              </Button>
            )}
          </>
        }
      >
        {otpModal && (
          <div className="space-y-3">
            <div className="rounded-xl bg-[var(--bg-subtle)] p-4 text-center">
              <div className="text-[22px] font-bold font-mono-num tracking-widest text-[var(--accent-energy)]">
                {otpModal.otp}
              </div>
            </div>
            <p className="text-[12px] text-[var(--text-secondary)] leading-relaxed">
              Mã này chỉ dùng được đúng <strong>1 lần</strong> trên đúng thiết bị <strong>{otpModal.deviceName}</strong> và không thể dùng cho máy nhân viên khác.
            </p>
          </div>
        )}
      </Modal>
    </div>
  );
}
