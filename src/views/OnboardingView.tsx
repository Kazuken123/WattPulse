import { useEffect, useState } from 'react';
import { AnimatePresence, motion } from 'motion/react';
import type {
  AdminSessionState,
  EnterpriseEnrollRequest,
  ServerHealthPayload,
} from '../types/enterprise';
import {
  bootstrapEnterpriseOrg,
  checkServerHealth,
  ENTERPRISE_NOT_SYNCED_SUMMARY,
  ENTERPRISE_SYNCED_FIELDS,
  EnterpriseApiError,
  loginEnterpriseAdmin,
} from '../lib/enterpriseClient';
import {
  Button,
  IconBadge,
  NoticeBanner,
  SurfaceCard,
  TextInput,
  UiIcon,
} from '../ui';

type StepId = 'edition' | 'enterprise-role' | 'employee-enroll' | 'admin-auth';

interface OnboardingViewProps {
  initialStep?: StepId;
  initialServerUrl?: string;
  isPackagedStore?: boolean;
  theme: 'dark' | 'light';
  onToggleTheme: () => void;
  onSelectPersonal: () => Promise<void> | void;
  onEnrollEmployee: (req: EnterpriseEnrollRequest) => Promise<{ ok: boolean; error?: string }>;
  onAdminAuthenticated: (session: AdminSessionState) => Promise<void> | void;
}

const DEFAULT_SERVER_HINT = 'http://127.0.0.1:4780';

export function OnboardingView({
  initialStep = 'edition',
  initialServerUrl,
  isPackagedStore = false,
  theme,
  onToggleTheme,
  onSelectPersonal,
  onEnrollEmployee,
  onAdminAuthenticated,
}: OnboardingViewProps) {
  const [step, setStep] = useState<StepId>(initialStep);
  const [serverUrl, setServerUrl] = useState(initialServerUrl || DEFAULT_SERVER_HINT);
  const [health, setHealth] = useState<ServerHealthPayload | null>(null);
  const [checkingServer, setCheckingServer] = useState(false);

  // Employee Enrollment state
  const [enrollmentKey, setEnrollmentKey] = useState('');
  const [displayName, setDisplayName] = useState('');
  const [department, setDepartment] = useState('');

  // Admin Login / Bootstrap state
  const [orgName, setOrgName] = useState('');
  const [adminDisplayName, setAdminDisplayName] = useState('Quản trị viên IT');
  const [adminEmail, setAdminEmail] = useState('');
  const [adminPassword, setAdminPassword] = useState('');
  const [totpCode, setTotpCode] = useState('');
  const [showTotpField, setShowTotpField] = useState(false);

  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [infoMsg, setInfoMsg] = useState('');

  useEffect(() => {
    setStep(initialStep);
  }, [initialStep]);

  const probeServer = async (urlToCheck = serverUrl) => {
    if (isPackagedStore) {
      setError('Chế độ Doanh nghiệp bị tắt trên bản Microsoft Store.');
      return;
    }
    setCheckingServer(true);
    setError('');
    setInfoMsg('');
    try {
      const res = await checkServerHealth(urlToCheck);
      setHealth(res);
      if (res.initialized) {
        setInfoMsg(`Đã kết nối tới máy chủ ${res.orgName ? `"${res.orgName}"` : 'WattPulse Enterprise'} (v${res.version}).`);
      } else {
        setInfoMsg('Máy chủ mới chưa có Quản trị viên — bạn có thể khởi tạo Tổ chức & tài khoản Owner đầu tiên.');
      }
    } catch (err) {
      setHealth(null);
      setError(err instanceof Error ? err.message : 'Không kết nối được tới máy chủ.');
    } finally {
      setCheckingServer(false);
    }
  };

  const activeStep = isPackagedStore ? 'edition' : step;

  useEffect(() => {
    // Only auto-probe if the user already has a saved Enterprise Server URL (e.g. returning Admin),
    // never spam an error banner against the default placeholder before they enter their server.
    if (activeStep === 'admin-auth' && initialServerUrl && initialServerUrl.trim()) {
      void probeServer(initialServerUrl);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeStep, initialServerUrl]);

  const handleChoosePersonal = async () => {
    setBusy(true);
    setError('');
    try {
      await onSelectPersonal();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Không thể chuyển sang chế độ Cá nhân.');
    } finally {
      setBusy(false);
    }
  };

  const handleEnrollSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (isPackagedStore) {
      setError('Chế độ Doanh nghiệp bị tắt trên bản Microsoft Store.');
      return;
    }
    setBusy(true);
    setError('');
    try {
      const res = await onEnrollEmployee({
        serverUrl: serverUrl.trim(),
        enrollmentKey: enrollmentKey.trim().toUpperCase(),
        displayName: displayName.trim(),
        department: department.trim(),
      });
      if (!res.ok) {
        setError(res.error ?? 'Kích hoạt máy nhân viên thất bại.');
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Kích hoạt máy nhân viên thất bại.');
    } finally {
      setBusy(false);
    }
  };

  const handleAdminSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (isPackagedStore) {
      setError('Chế độ Doanh nghiệp bị tắt trên bản Microsoft Store.');
      return;
    }
    setError('');
    // Step 1: Never submit login/bootstrap blindly before probing server initialization status.
    if (!health) {
      await probeServer(serverUrl);
      return;
    }

    setBusy(true);
    try {
      const session = health.initialized
        ? await loginEnterpriseAdmin(serverUrl, {
            email: adminEmail.trim(),
            password: adminPassword,
            totpCode: totpCode.trim() || undefined,
          })
        : await bootstrapEnterpriseOrg(serverUrl, {
            orgName: orgName.trim(),
            displayName: adminDisplayName.trim() || 'Quản trị viên',
            email: adminEmail.trim(),
            password: adminPassword,
          });

      setAdminPassword('');
      setTotpCode('');
      await onAdminAuthenticated(session);
    } catch (err) {
      setInfoMsg('');
      if (err instanceof EnterpriseApiError && err.requiresTotp) {
        setShowTotpField(true);
      }
      setError(err instanceof Error ? err.message : 'Xác thực Quản trị viên thất bại.');
    } finally {
      setBusy(false);
    }
  };

  const serverVerified = health !== null;
  const isBootstrapMode = health !== null && !health.initialized;

  return (
    <div className="h-full flex flex-col bg-[var(--bg-canvas)] text-[var(--text-primary)] overflow-hidden">
      {/* Top Drag / Utility Bar */}
      <header
        data-tauri-drag-region
        className="app-drag h-[50px] shrink-0 flex items-center justify-between px-5 bg-[var(--bg-sidebar)] border-b border-[var(--border-hairline)]"
      >
        <div className="pointer-events-none flex items-center gap-2.5">
          <img className="size-7" src={new URL('../../build/icon.png', import.meta.url).href} alt="" />
          <span className="font-bold text-[16px] tracking-tight">WattPulse</span>
          <span className="text-[11px] font-medium px-2 py-0.5 rounded-full bg-[var(--accent-energy-soft)] text-[var(--accent-energy)]">
            v2.0
          </span>
        </div>

        <div className="app-no-drag flex items-center gap-1.5">
          <Button
            variant="ghost"
            size="sm"
            onClick={onToggleTheme}
            icon={theme === 'dark' ? 'theme.light' : 'theme.dark'}
            title={theme === 'dark' ? 'Chuyển giao diện sáng' : 'Chuyển giao diện tối'}
          >
            {theme === 'dark' ? 'Sáng' : 'Tối'}
          </Button>
          {typeof window !== 'undefined' && window.wattpulse && (
            <div className="flex h-full items-center ml-1">
              <button
                type="button"
                aria-label="Thu nhỏ"
                className="window-action"
                onClick={() => window.wattpulse?.windowMinimize()}
              >
                <UiIcon name="window.min" size={14} />
              </button>
              <button
                type="button"
                aria-label="Phóng to"
                className="window-action"
                onClick={() => window.wattpulse?.windowMaximize()}
              >
                <UiIcon name="window.max" size={13} />
              </button>
              <button
                type="button"
                aria-label="Đóng xuống khay hệ thống"
                className="window-action"
                onClick={() => window.wattpulse?.windowCloseToTray()}
              >
                <UiIcon name="window.close" size={14} />
              </button>
            </div>
          )}
        </div>
      </header>

      {/* Main Centered Onboarding Flow */}
      <main className="flex-1 overflow-y-auto px-6 py-10 grid place-items-center">
        <div className="w-full max-w-[820px]">
          <AnimatePresence mode="wait">
            {activeStep === 'edition' && (
              <motion.section
                key="edition"
                initial={{ opacity: 0, y: 12 }}
                animate={{ opacity: 1, y: 0 }}
                exit={{ opacity: 0, y: -10 }}
                transition={{ duration: 0.14 }}
                className="space-y-7"
              >
                <div className="text-center space-y-2 max-w-[540px] mx-auto">
                  <h1 className="text-[24px] font-semibold tracking-tight">
                    Chọn cách sử dụng WattPulse
                  </h1>
                  <p className="text-[13px] leading-relaxed text-[var(--text-secondary)]">
                    {isPackagedStore
                      ? 'Bản Microsoft Store dành cho máy cá nhân. Dữ liệu và cài đặt lưu riêng; không tự chuyển lịch sử từ bản GitHub. Không hỗ trợ Enterprise.'
                      : 'Dùng độc lập trên máy tính của bạn hoặc kết nối với máy chủ doanh nghiệp.'}
                  </p>
                </div>

                <NoticeBanner visible={Boolean(error)} tone="danger">{error}</NoticeBanner>

                <div className={isPackagedStore ? 'max-w-[420px] mx-auto' : 'grid grid-cols-1 md:grid-cols-2 gap-5'}>
                  {/* Option 1: Personal */}
                  <SurfaceCard padding="lg" className="flex flex-col justify-between gap-6 hover:border-[var(--accent-energy)] transition-colors">
                    <div className="space-y-4">
                      <div className="flex items-center justify-between">
                        <IconBadge icon="enterprise.desktop" size="lg" className="size-12 rounded-xl bg-[var(--accent-energy-soft)] text-[var(--accent-energy)]" />
                        <span className="text-[11px] font-semibold px-2.5 py-1 rounded-full bg-[var(--bg-subtle)] text-[var(--text-secondary)]">
                          Lưu tại máy
                        </span>
                      </div>
                      <div className="space-y-1.5">
                        <h2 className="text-[18px] font-semibold">Máy cá nhân</h2>
                        <p className="text-[13px] leading-relaxed text-[var(--text-secondary)]">
                          Theo dõi điện năng và chi phí trên máy này. Dữ liệu lưu tại máy, không cần tài khoản.
                        </p>
                      </div>
                      <ul className="space-y-2 text-[12.5px] text-[var(--text-secondary)]">
                        <li className="flex items-start gap-2">
                          <UiIcon name="check.circle" size={15} className="text-[var(--accent-cost)] shrink-0 mt-0.5" />
                          <span>Đọc cảm biến phần cứng hoặc ước tính công suất khi chưa gắn ổ cắm đo LAN.</span>
                        </li>
                        <li className="flex items-start gap-2">
                          <UiIcon name="check.circle" size={15} className="text-[var(--accent-cost)] shrink-0 mt-0.5" />
                          <span>Tùy chỉnh biểu giá EVN, bảng nổi HUD và tự động tiết kiệm điện.</span>
                        </li>
                      </ul>
                    </div>

                    <Button
                      variant="primary"
                      size="lg"
                      className="w-full"
                      loading={busy}
                      iconRight="arrow.right"
                      onClick={handleChoosePersonal}
                    >
                      Dùng cá nhân
                    </Button>
                  </SurfaceCard>

                  {/* Option 2: Enterprise (disabled in Consumer Store MSIX build) */}
                  {!isPackagedStore && (
                  <SurfaceCard padding="lg" className="flex flex-col justify-between gap-6 hover:border-[var(--accent-energy)] transition-colors">
                    <div className="space-y-4">
                      <div className="flex items-center justify-between">
                        <IconBadge icon="enterprise.building" size="lg" className="size-12 rounded-xl bg-[var(--accent-cost-soft)] text-[var(--accent-cost)]" />
                        <span className="text-[11px] font-semibold px-2.5 py-1 rounded-full bg-[var(--accent-cost-soft)] text-[var(--accent-cost)]">
                          Quản trị đội máy
                        </span>
                      </div>
                      <div className="space-y-1.5">
                        <h2 className="text-[18px] font-semibold">Doanh nghiệp</h2>
                        <p className="text-[13px] leading-relaxed text-[var(--text-secondary)]">
                          Kết nối máy với tổ chức bằng mã kích hoạt hoặc đăng nhập để quản trị.
                        </p>
                      </div>
                      <ul className="space-y-2 text-[12.5px] text-[var(--text-secondary)]">
                        <li className="flex items-start gap-2">
                          <UiIcon name="check.circle" size={15} className="text-[var(--accent-cost)] shrink-0 mt-0.5" />
                          <span>Phân tách riêng vai trò Nhân viên và Quản trị viên.</span>
                        </li>
                        <li className="flex items-start gap-2">
                          <UiIcon name="check.circle" size={15} className="text-[var(--accent-cost)] shrink-0 mt-0.5" />
                          <span>Thống kê điện năng và chi phí theo phòng ban trực tiếp từ máy chủ công ty.</span>
                        </li>
                      </ul>
                    </div>

                    <Button
                      variant="secondary"
                      size="lg"
                      className="w-full"
                      iconRight="arrow.right"
                      onClick={() => {
                        setError('');
                        setInfoMsg('');
                        setStep('enterprise-role');
                      }}
                    >
                      Tiếp tục
                    </Button>
                  </SurfaceCard>
                  )}
                </div>
              </motion.section>
            )}

            {activeStep === 'enterprise-role' && (
              <motion.section
                key="enterprise-role"
                initial={{ opacity: 0, y: 12 }}
                animate={{ opacity: 1, y: 0 }}
                exit={{ opacity: 0, y: -10 }}
                transition={{ duration: 0.14 }}
                className="space-y-6"
              >
                <div className="flex items-center justify-between">
                  <Button
                    variant="ghost"
                    size="sm"
                    icon="arrow.left"
                    onClick={() => {
                      setError('');
                      setStep('edition');
                    }}
                  >
                    Quay lại chọn phiên bản
                  </Button>
                  <span className="text-[12px] text-[var(--text-secondary)]">
                    WattPulse Enterprise · Bước 2 / 2
                  </span>
                </div>

                <div className="text-center space-y-2 max-w-[580px] mx-auto">
                  <h1 className="text-[26px] font-bold tracking-tight">
                    Chọn vai trò cho máy tính này
                  </h1>
                  <p className="text-[13.5px] leading-relaxed text-[var(--text-secondary)]">
                    Nhân viên chỉ xem được thông số máy mình và gửi số điện về công ty. Cổng Quản trị viên yêu cầu xác thực trực tiếp trên Enterprise Server.
                  </p>
                </div>

                <div className="grid grid-cols-1 md:grid-cols-2 gap-5">
                  {/* Role 1: Employee */}
                  <div className="ios-card p-6 flex flex-col justify-between gap-6 border border-[var(--border-subtle)] hover:border-[var(--accent-energy)] transition-colors">
                    <div className="space-y-4">
                      <div className="flex items-center justify-between">
                        <IconBadge icon="enterprise.user" size="lg" className="size-12 rounded-xl bg-[var(--accent-energy-soft)] text-[var(--accent-energy)]" />
                        <span className="text-[11px] font-semibold uppercase tracking-wider px-2.5 py-1 rounded-full bg-[var(--accent-energy-soft)] text-[var(--accent-energy)]">
                          Nhân viên
                        </span>
                      </div>
                      <div className="space-y-1.5">
                        <h2 className="text-[18px] font-bold">Máy nhân viên (Employee)</h2>
                        <p className="text-[13px] leading-relaxed text-[var(--text-secondary)]">
                          Giao diện xem điện năng, phần cứng và ứng dụng của chính máy này giống bản cá nhân, đồng thời đồng bộ công suất thực về bảng quản trị công ty.
                        </p>
                      </div>
                      <div className="rounded-lg bg-[var(--bg-subtle)] p-3 text-[12px] text-[var(--text-secondary)] space-y-1.5">
                        <div className="flex items-center gap-1.5 font-medium text-[var(--text-primary)]">
                          <UiIcon name="enterprise.lock" size={14} className="text-[var(--accent-energy)]" />
                          Cơ chế bảo vệ
                        </div>
                        <p>
                          Kích hoạt bằng <strong>Mã công ty (Enrollment Key)</strong>. Chỉ giữ token ghi một chiều, không có quyền xem dữ liệu công ty và khóa đổi chế độ nếu không có mã xác nhận từ Admin.
                        </p>
                      </div>
                    </div>

                    <Button
                      variant="primary"
                      size="lg"
                      className="w-full"
                      iconRight="arrow.right"
                      onClick={() => {
                        setError('');
                        setInfoMsg('');
                        setStep('employee-enroll');
                      }}
                    >
                      Kích hoạt Máy nhân viên
                    </Button>
                  </div>

                  {/* Role 2: Admin */}
                  <div className="ios-card p-6 flex flex-col justify-between gap-6 border border-[var(--border-subtle)] hover:border-[var(--accent-cost)] transition-colors">
                    <div className="space-y-4">
                      <div className="flex items-center justify-between">
                        <IconBadge icon="shield" size="lg" className="size-12 rounded-xl bg-[var(--accent-cost-soft)] text-[var(--accent-cost)]" />
                        <span className="text-[11px] font-semibold uppercase tracking-wider px-2.5 py-1 rounded-full bg-[var(--accent-cost-soft)] text-[var(--accent-cost)]">
                          Quản trị viên
                        </span>
                      </div>
                      <div className="space-y-1.5">
                        <h2 className="text-[18px] font-bold">Quản trị viên (Admin Console)</h2>
                        <p className="text-[13px] leading-relaxed text-[var(--text-secondary)]">
                          Theo dõi toàn bộ PC/Laptop trong công ty theo phòng ban, tổng tiền điện tháng, cảnh báo máy tắt agent/bất thường, cấp mã kích hoạt và cấu hình chính sách chung.
                        </p>
                      </div>
                      <div className="rounded-lg bg-[var(--bg-subtle)] p-3 text-[12px] text-[var(--text-secondary)] space-y-1.5">
                        <div className="flex items-center gap-1.5 font-medium text-[var(--text-primary)]">
                          <UiIcon name="shield" size={14} className="text-[var(--accent-cost)]" />
                          Xác thực Zero-Trust phía Server
                        </div>
                        <p>
                          Bắt buộc đăng nhập Email + Mật khẩu (Argon2id) + hỗ trợ <strong>2FA (TOTP)</strong>. Phiên chỉ nằm trong RAM và bị thu hồi ngay khi đăng xuất.
                        </p>
                      </div>
                    </div>

                    <Button
                      variant="secondary"
                      size="lg"
                      className="w-full"
                      iconRight="arrow.right"
                      onClick={() => {
                        setError('');
                        setInfoMsg('');
                        setStep('admin-auth');
                      }}
                    >
                      Đăng nhập Quản trị viên
                    </Button>
                  </div>
                </div>
              </motion.section>
            )}

            {activeStep === 'employee-enroll' && (
              <motion.section
                key="employee-enroll"
                initial={{ opacity: 0, y: 12 }}
                animate={{ opacity: 1, y: 0 }}
                exit={{ opacity: 0, y: -10 }}
                transition={{ duration: 0.14 }}
                className="max-w-[540px] mx-auto space-y-5"
              >
                <div className="flex items-center justify-between">
                  <Button
                    variant="ghost"
                    size="sm"
                    icon="arrow.left"
                    onClick={() => {
                      setError('');
                      setStep('enterprise-role');
                    }}
                  >
                    Quay lại chọn vai trò
                  </Button>
                  <Button
                    variant="ghost"
                    size="sm"
                    onClick={() => {
                      setError('');
                      setStep('edition');
                    }}
                  >
                    Về màn hình chọn phiên bản
                  </Button>
                </div>

                <form onSubmit={handleEnrollSubmit} className="ios-card p-6 space-y-5 border border-[var(--border-subtle)]">
                  <div className="flex items-center gap-3.5">
                    <IconBadge icon="enterprise.user" size="lg" className="size-11 rounded-xl bg-[var(--accent-energy-soft)] text-[var(--accent-energy)]" />
                    <div>
                      <h1 className="text-[20px] font-bold">Kích hoạt Máy nhân viên</h1>
                      <p className="text-[12.5px] text-[var(--text-secondary)]">
                        Nhập địa chỉ máy chủ và Mã kích hoạt do IT/Admin công ty cung cấp.
                      </p>
                    </div>
                  </div>

                  <NoticeBanner visible={Boolean(error)} tone="danger">{error}</NoticeBanner>
                  <NoticeBanner visible={Boolean(infoMsg)} tone="info">{infoMsg}</NoticeBanner>

                  <div className="space-y-4">
                    <div className="space-y-1.5">
                      <label className="text-[12.5px] font-medium block">Địa chỉ Enterprise Server</label>
                      <div className="flex gap-2">
                        <TextInput
                          value={serverUrl}
                          onChange={(e) => setServerUrl(e.target.value)}
                          placeholder="http://192.168.1.10:4780"
                          className="flex-1 font-mono-num"
                          required
                        />
                        <Button
                          type="button"
                          variant="secondary"
                          loading={checkingServer}
                          onClick={() => probeServer(serverUrl)}
                        >
                          Kiểm tra
                        </Button>
                      </div>
                    </div>

                    <div className="space-y-1.5">
                      <label className="text-[12.5px] font-medium block">Mã kích hoạt (Enrollment Key)</label>
                      <TextInput
                        value={enrollmentKey}
                        onChange={(e) => setEnrollmentKey(e.target.value.toUpperCase())}
                        placeholder="WP-XXXX-XXXX-XXXX"
                        className="w-full font-mono-num tracking-wider uppercase"
                        required
                      />
                    </div>

                    <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                      <div className="space-y-1.5">
                        <label className="text-[12.5px] font-medium block">Tên hiển thị máy</label>
                        <TextInput
                          value={displayName}
                          onChange={(e) => setDisplayName(e.target.value)}
                          placeholder="VD: PC-Dev-Nam"
                          className="w-full"
                        />
                      </div>
                      <div className="space-y-1.5">
                        <label className="text-[12.5px] font-medium block">Phòng ban (nếu mã không gán sẵn)</label>
                        <TextInput
                          value={department}
                          onChange={(e) => setDepartment(e.target.value)}
                          placeholder="VD: Kỹ thuật"
                          className="w-full"
                        />
                      </div>
                    </div>
                  </div>

                  <div className="grid grid-cols-1 gap-3 text-[12px] leading-relaxed text-[var(--text-secondary)]">
                    <div className="rounded-lg bg-[var(--bg-subtle)] p-3.5 space-y-1.5">
                      <div className="font-semibold text-[var(--text-primary)]">
                        Dữ liệu máy này sẽ gửi về tổ chức
                      </div>
                      <ul className="list-disc pl-4 space-y-0.5">
                        {ENTERPRISE_SYNCED_FIELDS.map((field) => (
                          <li key={field}>{field}</li>
                        ))}
                      </ul>
                      <p className="text-[11.5px] text-[var(--text-tertiary)] pt-0.5">
                        {ENTERPRISE_NOT_SYNCED_SUMMARY}
                      </p>
                    </div>

                    <div className="rounded-lg bg-[var(--bg-subtle)] p-3.5 flex gap-2.5">
                      <UiIcon name="enterprise.lock" size={16} className="text-[var(--accent-energy)] shrink-0 mt-0.5" />
                      <div>
                        <div className="font-semibold text-[var(--text-primary)]">Chính sách của tổ chức</div>
                        <p className="mt-0.5">
                          Sau khi kích hoạt, máy sẽ tuân theo biểu giá điện do công ty quản lý và cần <strong>Mã gỡ (OTP)</strong> hoặc xác nhận từ Quản trị viên để rời tổ chức.
                        </p>
                      </div>
                    </div>
                  </div>

                  <Button
                    type="submit"
                    variant="primary"
                    size="lg"
                    className="w-full"
                    loading={busy}
                    icon="enterprise.key"
                  >
                    Kích hoạt & Kết nối Công ty
                  </Button>
                </form>
              </motion.section>
            )}

            {activeStep === 'admin-auth' && (
              <motion.section
                key="admin-auth"
                initial={{ opacity: 0, y: 12 }}
                animate={{ opacity: 1, y: 0 }}
                exit={{ opacity: 0, y: -10 }}
                transition={{ duration: 0.14 }}
                className="max-w-[540px] mx-auto space-y-5"
              >
                <div className="flex items-center justify-between">
                  <Button
                    variant="ghost"
                    size="sm"
                    icon="arrow.left"
                    onClick={() => {
                      setError('');
                      setInfoMsg('');
                      setStep('enterprise-role');
                    }}
                  >
                    Quay lại chọn vai trò
                  </Button>
                  <Button
                    variant="ghost"
                    size="sm"
                    onClick={() => {
                      setError('');
                      setStep('edition');
                    }}
                  >
                    Về màn hình chọn phiên bản
                  </Button>
                </div>

                <form onSubmit={handleAdminSubmit} className="ios-card p-6 space-y-5 border border-[var(--border-subtle)]">
                  <div className="flex items-center gap-3.5">
                    <IconBadge icon="shield" size="lg" className="size-11 rounded-xl bg-[var(--accent-cost-soft)] text-[var(--accent-cost)]" />
                    <div>
                      <h1 className="text-[20px] font-semibold">
                        {!serverVerified
                          ? 'Kết nối máy chủ doanh nghiệp'
                          : isBootstrapMode
                            ? 'Tạo tổ chức và tài khoản quản trị đầu tiên'
                            : 'Đăng nhập quản trị viên'}
                      </h1>
                      <p className="text-[12.5px] text-[var(--text-secondary)]">
                        {!serverVerified
                          ? 'Kiểm tra địa chỉ máy chủ trước để xác định cần tạo tổ chức mới hay đăng nhập.'
                          : isBootstrapMode
                            ? 'Máy chủ mới chưa có tổ chức — hãy nhập thông tin tổ chức và tài khoản Owner.'
                            : 'Xác thực trực tiếp với máy chủ để quản lý toàn đội máy.'}
                      </p>
                    </div>
                  </div>

                  <NoticeBanner visible={Boolean(error)} tone="danger">{error}</NoticeBanner>
                  <NoticeBanner visible={Boolean(infoMsg)} tone="info">{infoMsg}</NoticeBanner>

                  <div className="space-y-4">
                    <div className="space-y-1.5">
                      <label className="text-[12.5px] font-medium block">Địa chỉ máy chủ doanh nghiệp</label>
                      <div className="flex gap-2">
                        <TextInput
                          value={serverUrl}
                          onChange={(e) => {
                            setServerUrl(e.target.value);
                            setHealth(null);
                            setInfoMsg('');
                          }}
                          placeholder="http://192.168.1.10:4780"
                          className="flex-1 font-mono-num"
                          required
                        />
                        <Button
                          type="button"
                          variant="secondary"
                          loading={checkingServer}
                          onClick={() => probeServer(serverUrl)}
                        >
                          Kiểm tra
                        </Button>
                      </div>
                    </div>

                    {serverVerified && isBootstrapMode && (
                      <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                        <div className="space-y-1.5">
                          <label className="text-[12.5px] font-medium block">Tên tổ chức</label>
                          <TextInput
                            value={orgName}
                            onChange={(e) => setOrgName(e.target.value)}
                            placeholder="VD: Công ty TNHH ABC"
                            className="w-full"
                            required
                          />
                        </div>
                        <div className="space-y-1.5">
                          <label className="text-[12.5px] font-medium block">Tên hiển thị quản trị viên</label>
                          <TextInput
                            value={adminDisplayName}
                            onChange={(e) => setAdminDisplayName(e.target.value)}
                            placeholder="Quản trị viên IT"
                            className="w-full"
                            required
                          />
                        </div>
                      </div>
                    )}

                    {serverVerified && (
                      <>
                        <div className="space-y-1.5">
                          <label className="text-[12.5px] font-medium block">Email quản trị viên</label>
                          <TextInput
                            type="email"
                            value={adminEmail}
                            onChange={(e) => setAdminEmail(e.target.value)}
                            placeholder="admin@company.com"
                            className="w-full"
                            autoComplete="username"
                            required
                          />
                        </div>

                        <div className="space-y-1.5">
                          <label className="text-[12.5px] font-medium block">
                            Mật khẩu {isBootstrapMode ? '(tối thiểu 10 ký tự)' : ''}
                          </label>
                          <TextInput
                            type="password"
                            value={adminPassword}
                            onChange={(e) => setAdminPassword(e.target.value)}
                            placeholder="••••••••••••"
                            className="w-full"
                            autoComplete="off"
                            required
                          />
                        </div>

                        {!isBootstrapMode && (showTotpField ? (
                          <div className="space-y-1.5">
                            <label className="text-[12.5px] font-medium block">
                              Mã xác thực 2 lớp (2FA · 6 chữ số)
                            </label>
                            <TextInput
                              value={totpCode}
                              onChange={(e) => setTotpCode(e.target.value.replace(/\D/g, '').slice(0, 6))}
                              placeholder="123456"
                              className="w-full font-mono-num tracking-[0.25em]"
                              inputMode="numeric"
                            />
                          </div>
                        ) : (
                          <button
                            type="button"
                            onClick={() => setShowTotpField(true)}
                            className="text-[12px] text-[var(--accent-energy)] hover:underline cursor-pointer"
                          >
                            Tài khoản có bật 2FA? Nhập mã 6 số Authenticator
                          </button>
                        ))}
                      </>
                    )}
                  </div>

                  <div className="rounded-lg bg-[var(--bg-subtle)] p-3.5 text-[12px] leading-relaxed text-[var(--text-secondary)] flex gap-2.5">
                    <UiIcon name="shield" size={16} className="text-[var(--accent-cost)] shrink-0 mt-0.5" />
                    <span>
                      Phiên quản trị chỉ lưu trong RAM và bị thu hồi ngay khi đăng xuất hoặc đóng ứng dụng.
                    </span>
                  </div>

                  <Button
                    type="submit"
                    variant="primary"
                    size="lg"
                    className="w-full"
                    loading={busy || checkingServer}
                    icon={!serverVerified ? 'sync' : 'shield'}
                  >
                    {!serverVerified
                      ? 'Kiểm tra máy chủ'
                      : isBootstrapMode
                        ? 'Tạo tổ chức'
                        : 'Đăng nhập'}
                  </Button>
                </form>
              </motion.section>
            )}
          </AnimatePresence>
        </div>
      </main>
    </div>
  );
}
