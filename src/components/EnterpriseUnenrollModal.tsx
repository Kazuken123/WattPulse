import { useCallback, useId, useState } from 'react';
import type { EnterpriseUnenrollRequest } from '../types/enterprise';
import {
  Button,
  Modal,
  NoticeBanner,
  SegmentedControl,
  TextInput,
  UiIcon,
} from '../ui';

interface EnterpriseUnenrollModalProps {
  open: boolean;
  orgName: string;
  deviceName: string;
  onClose: () => void;
  onConfirmUnenroll: (
    req: EnterpriseUnenrollRequest,
  ) => Promise<{ ok: boolean; error?: string; requiresTotp?: boolean }>;
}

type ApprovalMethod = 'otp' | 'admin';

export function EnterpriseUnenrollModal({
  open,
  orgName,
  deviceName,
  onClose,
  onConfirmUnenroll,
}: EnterpriseUnenrollModalProps) {
  const formId = useId();
  const otpInputId = useId();
  const emailInputId = useId();
  const passInputId = useId();
  const totpInputId = useId();
  const [method, setMethod] = useState<ApprovalMethod>('otp');
  const [otp, setOtp] = useState('');
  const [adminEmail, setAdminEmail] = useState('');
  const [adminPassword, setAdminPassword] = useState('');
  const [totpCode, setTotpCode] = useState('');
  const [needTotp, setNeedTotp] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');

  const handleClose = useCallback(() => {
    if (busy) return;
    setError('');
    setAdminPassword('');
    setTotpCode('');
    onClose();
  }, [busy, onClose]);

  const handleSubmit = async (e?: React.FormEvent) => {
    e?.preventDefault();
    if (busy) return;
    setBusy(true);
    setError('');
    try {
      const req: EnterpriseUnenrollRequest =
        method === 'otp'
          ? { unenrollOtp: otp.trim().toUpperCase() }
          : {
              adminEmail: adminEmail.trim(),
              adminPassword,
              totpCode: totpCode.trim() || undefined,
            };
      const res = await onConfirmUnenroll(req);
      if (!res.ok) {
        if (res.requiresTotp) setNeedTotp(true);
        setError(res.error ?? 'Xác thực gỡ thiết bị thất bại.');
        return;
      }
      setOtp('');
      setAdminPassword('');
      setTotpCode('');
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Không thể xác thực gỡ thiết bị.');
    } finally {
      setBusy(false);
    }
  };

  return (
    <Modal
      open={open}
      onClose={handleClose}
      preventClose={busy}
      title="Rời khỏi Doanh nghiệp (Yêu cầu Admin)"
      description={`Máy "${deviceName}" đang được khóa dưới chính sách của ${orgName || 'Doanh nghiệp'}. Cần xác nhận từ Quản trị viên để gỡ kết nối.`}
      width={480}
      footer={
        <>
          <Button variant="secondary" onClick={handleClose} disabled={busy}>
            Hủy
          </Button>
          <Button
            type="submit"
            form={formId}
            variant="dangerSolid"
            loading={busy}
            icon="enterprise.lock"
          >
            Xác thực & Gỡ khỏi Doanh nghiệp
          </Button>
        </>
      }
    >
      <form id={formId} onSubmit={handleSubmit} className="space-y-4">
        <SegmentedControl
          id="unenroll-method"
          value={method}
          onChange={(v) => {
            setMethod(v);
            setError('');
          }}
          options={[
            { value: 'otp', label: 'Mã gỡ (Unenroll OTP)', icon: 'enterprise.key' },
            { value: 'admin', label: 'Tài khoản Admin', icon: 'shield' },
          ]}
        />

        <NoticeBanner visible={Boolean(error)} tone="danger" role="alert">{error}</NoticeBanner>

        {method === 'otp' ? (
          <div className="space-y-2">
            <label htmlFor={otpInputId} className="text-[12.5px] font-medium block">
              Mã gỡ 1 lần do Quản trị viên cấp riêng cho máy này
            </label>
            <TextInput
              id={otpInputId}
              data-modal-initial-focus=""
              value={otp}
              onChange={(e) => setOtp(e.target.value.toUpperCase())}
              placeholder="UNENROLL-XXXX-XXXX"
              autoComplete="off"
              className="w-full font-mono-num uppercase tracking-wider"
            />
            <p className="text-[12px] text-[var(--text-secondary)]">
              Quản trị viên tạo mã này trong Admin Console → Máy nhân viên → Cấp mã gỡ (hiệu lực 15 phút, chỉ dùng được đúng 1 lần cho máy này).
            </p>
          </div>
        ) : (
          <div className="space-y-3">
            <div className="space-y-1.5">
              <label htmlFor={emailInputId} className="text-[12.5px] font-medium block">
                Email Quản trị viên
              </label>
              <TextInput
                id={emailInputId}
                data-modal-initial-focus=""
                type="email"
                value={adminEmail}
                onChange={(e) => setAdminEmail(e.target.value)}
                placeholder="admin@company.com"
                autoComplete="username"
                className="w-full"
              />
            </div>
            <div className="space-y-1.5">
              <label htmlFor={passInputId} className="text-[12.5px] font-medium block">
                Mật khẩu Quản trị viên
              </label>
              <TextInput
                id={passInputId}
                type="password"
                value={adminPassword}
                onChange={(e) => setAdminPassword(e.target.value)}
                placeholder="••••••••••••"
                autoComplete="current-password"
                className="w-full"
              />
            </div>
            {needTotp && (
              <div className="space-y-1.5">
                <label htmlFor={totpInputId} className="text-[12.5px] font-medium block">
                  Mã 2FA Authenticator (6 số)
                </label>
                <TextInput
                  id={totpInputId}
                  value={totpCode}
                  onChange={(e) => setTotpCode(e.target.value.replace(/\D/g, '').slice(0, 6))}
                  placeholder="123456"
                  inputMode="numeric"
                  className="w-full font-mono-num tracking-[0.25em]"
                />
              </div>
            )}
          </div>
        )}

        <div className="rounded-lg bg-[var(--bg-subtle)] p-3 text-[11.5px] text-[var(--text-secondary)] flex gap-2">
          <UiIcon name="shield" size={14} className="text-[var(--accent-energy)] shrink-0 mt-0.5" />
          <span>
            Mọi yêu cầu gỡ máy (kể cả thất bại) đều được ghi lại vào Nhật ký kiểm toán (Audit Log) của máy chủ công ty.
          </span>
        </div>
      </form>
    </Modal>
  );
}
