import type {
  AdminRole,
  AdminSessionState,
  AdminUserPublic,
  AuditLogEntry,
  DeviceRecordPublic,
  DeviceStatus,
  EnterprisePolicy,
  EnterpriseSettings,
  EnrollmentKeyRecord,
  FleetOverviewPayload,
  PrivacyTier,
  ServerHealthPayload,
} from '../types/enterprise';

export class EnterpriseApiError extends Error {
  readonly status: number;
  readonly code: string;
  readonly requiresTotp: boolean;
  readonly retryAfterSec?: number;

  constructor(
    message: string,
    status: number,
    code = 'REQUEST_FAILED',
    requiresTotp = false,
    retryAfterSec?: number,
  ) {
    super(message);
    this.name = 'EnterpriseApiError';
    this.status = status;
    this.code = code;
    this.requiresTotp = requiresTotp;
    this.retryAfterSec = retryAfterSec;
  }
}

export function normalizeEnterpriseUrl(raw: string): string {
  const clean = raw.trim().replace(/\/+$/, '');
  if (!clean) throw new EnterpriseApiError('Vui lòng nhập địa chỉ Enterprise Server.', 0, 'INVALID_URL');
  if (/^http:\/\//i.test(clean)) {
    throw new EnterpriseApiError(
      'Kết nối Enterprise bắt buộc sử dụng https:// để bảo vệ token và thông tin xác thực.',
      0,
      'INSECURE_URL',
    );
  }
  if (!/^https:\/\//i.test(clean)) {
    throw new EnterpriseApiError(
      'Địa chỉ máy chủ phải bắt đầu bằng https://.',
      0,
      'INVALID_URL',
    );
  }
  const authority = clean.slice(8).split(/[/?#]/)[0] ?? '';
  if (!authority || authority.includes('@')) {
    throw new EnterpriseApiError('Địa chỉ Enterprise Server không hợp lệ.', 0, 'INVALID_URL');
  }
  return clean;
}

/**
 * Exact telemetry fields transmitted in `build_heartbeat_payload` (src-tauri/src/enterprise.rs).
 * Kept in one place so Onboarding, Settings, and Admin Console always disclose the exact reality.
 */
export const ENTERPRISE_SYNCED_FIELDS = [
  'Công suất tổng, CPU và GPU (W)',
  'Điện năng tiêu thụ hôm nay và trong kỳ (kWh)',
  'Thời gian hoạt động hôm nay',
  'Chế độ nguồn đang áp dụng',
  'Trạng thái nguồn AC/pin và % pin (nếu là laptop)',
  'Hệ điều hành, loại máy (PC/Laptop) và phiên bản WattPulse',
] as const;

export const ENTERPRISE_NOT_SYNCED_SUMMARY =
  'Không gửi tên ứng dụng đang chạy, tiêu đề cửa sổ, ảnh chụp màn hình hay tệp cá nhân.';

export interface PrivacyTierDescription {
  shortLabel: string;
  optionLabel: string;
  detail: string;
}

export function describePrivacyTier(tier?: PrivacyTier | null): PrivacyTierDescription {
  switch (tier) {
    case 'tier2_categories':
      return {
        shortLabel: 'Điện năng & trạng thái máy (mức 2)',
        optionLabel: 'Mức 2 — Điện năng & trạng thái máy (nhóm ứng dụng chưa thu thập)',
        detail:
          'Hiện máy gửi gói điện năng và trạng thái thiết bị tương tự Mức 1; nhóm ứng dụng chưa được thu thập trong phiên bản này.',
      };
    case 'tier3_detailed':
      return {
        shortLabel: 'Vận hành IT (điện năng & trạng thái máy)',
        optionLabel: 'Mức 3 — Vận hành IT (điện năng, nguồn & trạng thái máy)',
        detail:
          'Gửi công suất (W), điện năng (kWh), thời gian hoạt động, chế độ nguồn, trạng thái pin và thông tin thiết bị để IT theo dõi vận hành.',
      };
    case 'tier1_energy_only':
    default:
      return {
        shortLabel: 'Điện năng & trạng thái máy',
        optionLabel: 'Mức 1 — Điện năng & trạng thái máy (mặc định)',
        detail:
          'Gửi công suất (W), điện năng (kWh), thời gian hoạt động, chế độ nguồn, pin (nếu có), hệ điều hành, loại máy và phiên bản ứng dụng.',
      };
  }
}

export function isEnterprisePolicyEqual(a: EnterprisePolicy, b: EnterprisePolicy): boolean {
  return (
    a.tariffMode === b.tariffMode &&
    a.fixedRateVnd === b.fixedRateVnd &&
    a.vatPercent === b.vatPercent &&
    a.telemetryIntervalSec === b.telemetryIntervalSec &&
    a.offlineAlertMinutes === b.offlineAlertMinutes &&
    a.privacyTier === b.privacyTier &&
    a.lockEmployeeSettings === b.lockEmployeeSettings &&
    a.requireAdminToUnenroll === b.requireAdminToUnenroll
  );
}

export interface PolicyDraftReconcileState {
  serverPolicy: EnterprisePolicy;
  draftPolicy: EnterprisePolicy;
  serverChangedWhileEditing: boolean;
}

/**
 * Reconciles a background server policy refresh with an admin's local edit draft.
 * - Clean draft: silently adopts the latest server policy.
 * - Dirty draft: preserves user edits and flags `serverChangedWhileEditing` if the server changed.
 */
export function reconcilePolicyRefresh(
  current: PolicyDraftReconcileState,
  incomingServerPolicy: EnterprisePolicy,
): PolicyDraftReconcileState {
  const dirty = !isEnterprisePolicyEqual(current.draftPolicy, current.serverPolicy);
  if (!dirty) {
    return {
      serverPolicy: incomingServerPolicy,
      draftPolicy: incomingServerPolicy,
      serverChangedWhileEditing: false,
    };
  }
  const serverChanged = !isEnterprisePolicyEqual(current.serverPolicy, incomingServerPolicy);
  return {
    serverPolicy: incomingServerPolicy,
    draftPolicy: current.draftPolicy,
    serverChangedWhileEditing: current.serverChangedWhileEditing || serverChanged,
  };
}

export function isEmployeeModeLocked(enterprise?: EnterpriseSettings | null): boolean {
  return Boolean(
    enterprise &&
      enterprise.appMode === 'enterprise_employee' &&
      enterprise.policy.requireAdminToUnenroll,
  );
}

export function isEmployeeTariffLocked(enterprise?: EnterpriseSettings | null): boolean {
  return Boolean(
    enterprise &&
      enterprise.appMode === 'enterprise_employee' &&
      enterprise.policy.lockEmployeeSettings,
  );
}

/**
 * Hard UI gate: Admin Console can ONLY render when we hold a live, non-expired,
 * server-issued AdminSessionState in RAM — never from any persisted local flag.
 */
export function canRenderAdminConsole(
  session: AdminSessionState | null,
  nowMs = Date.now(),
): session is AdminSessionState {
  if (!session) return false;
  if (!session.accessToken || session.accessToken.startsWith('wp_dev_')) return false;
  if (!session.user?.id || !session.org?.id) return false;
  return session.expiresAt > nowMs;
}

async function requestJson<T>(
  serverUrl: string,
  path: string,
  options: {
    method?: string;
    token?: string;
    body?: unknown;
    fetchImpl?: typeof fetch;
  } = {},
): Promise<T> {
  const base = normalizeEnterpriseUrl(serverUrl);
  const fetcher = options.fetchImpl ?? fetch;
  const headers: Record<string, string> = {};
  if (options.body !== undefined) headers['Content-Type'] = 'application/json';
  if (options.token) headers.Authorization = `Bearer ${options.token}`;

  let resp: Response;
  try {
    resp = await fetcher(`${base}${path}`, {
      method: options.method ?? 'GET',
      headers,
      redirect: 'error',
      body: options.body !== undefined ? JSON.stringify(options.body) : undefined,
    });
  } catch {
    throw new EnterpriseApiError(
      `Không kết nối được tới máy chủ ${base}. Hãy kiểm tra server đã chạy và địa chỉ IP/cổng đúng.`,
      0,
      'NETWORK_ERROR',
    );
  }

  let data: unknown = null;
  const contentType = resp.headers.get('content-type') ?? '';
  if (contentType.includes('application/json')) {
    data = await resp.json().catch(() => null);
  } else {
    data = await resp.text().catch(() => '');
  }

  if (!resp.ok) {
    const obj = (data && typeof data === 'object' ? data : {}) as {
      message?: string;
      error?: string;
      requiresTotp?: boolean;
      retryAfterSec?: number;
    };
    throw new EnterpriseApiError(
      obj.message ?? obj.error ?? `Máy chủ trả về lỗi HTTP ${resp.status}.`,
      resp.status,
      obj.error ?? `HTTP_${resp.status}`,
      Boolean(obj.requiresTotp),
      obj.retryAfterSec,
    );
  }

  return data as T;
}

export async function checkServerHealth(
  serverUrl: string,
  fetchImpl?: typeof fetch,
): Promise<ServerHealthPayload> {
  return requestJson<ServerHealthPayload>(serverUrl, '/api/health', { fetchImpl });
}

export async function bootstrapEnterpriseOrg(
  serverUrl: string,
  payload: { orgName: string; email: string; displayName: string; password: string },
  fetchImpl?: typeof fetch,
): Promise<AdminSessionState> {
  const base = normalizeEnterpriseUrl(serverUrl);
  const res = await requestJson<Omit<AdminSessionState, 'serverUrl'>>(base, '/api/auth/bootstrap', {
    method: 'POST',
    body: payload,
    fetchImpl,
  });
  return { ...res, serverUrl: base };
}

export async function loginEnterpriseAdmin(
  serverUrl: string,
  payload: { email: string; password: string; totpCode?: string },
  fetchImpl?: typeof fetch,
): Promise<AdminSessionState> {
  const base = normalizeEnterpriseUrl(serverUrl);
  const res = await requestJson<Omit<AdminSessionState, 'serverUrl'>>(base, '/api/auth/login', {
    method: 'POST',
    body: payload,
    fetchImpl,
  });
  return { ...res, serverUrl: base };
}

export async function logoutEnterpriseAdmin(
  session: AdminSessionState,
  fetchImpl?: typeof fetch,
): Promise<void> {
  try {
    await requestJson(session.serverUrl, '/api/auth/logout', {
      method: 'POST',
      token: session.accessToken,
      fetchImpl,
    });
  } catch {
    // Even if server is unreachable, caller MUST immediately wipe RAM session
  }
}

export async function fetchFleetOverview(
  session: AdminSessionState,
  fetchImpl?: typeof fetch,
): Promise<FleetOverviewPayload> {
  return requestJson<FleetOverviewPayload>(session.serverUrl, '/api/admin/overview', {
    token: session.accessToken,
    fetchImpl,
  });
}

export async function fetchFleetDevices(
  session: AdminSessionState,
  fetchImpl?: typeof fetch,
): Promise<DeviceRecordPublic[]> {
  const res = await requestJson<{ devices: DeviceRecordPublic[] }>(
    session.serverUrl,
    '/api/admin/devices',
    { token: session.accessToken, fetchImpl },
  );
  return res.devices;
}

export async function updateFleetDevice(
  session: AdminSessionState,
  deviceId: string,
  patch: { displayName?: string; department?: string; status?: DeviceStatus; clearTamper?: boolean },
  fetchImpl?: typeof fetch,
): Promise<void> {
  await requestJson(session.serverUrl, `/api/admin/devices/${encodeURIComponent(deviceId)}`, {
    method: 'PATCH',
    token: session.accessToken,
    body: patch,
    fetchImpl,
  });
}

export async function issueDeviceUnenrollOtp(
  session: AdminSessionState,
  deviceId: string,
  fetchImpl?: typeof fetch,
): Promise<{ otp: string; deviceId: string; deviceName: string; expiresAt: number }> {
  return requestJson(
    session.serverUrl,
    `/api/admin/devices/${encodeURIComponent(deviceId)}/unenroll-otp`,
    { method: 'POST', token: session.accessToken, fetchImpl },
  );
}

export async function fetchEnrollmentKeys(
  session: AdminSessionState,
  fetchImpl?: typeof fetch,
): Promise<EnrollmentKeyRecord[]> {
  const res = await requestJson<{ keys: EnrollmentKeyRecord[] }>(
    session.serverUrl,
    '/api/admin/enrollment-keys',
    { token: session.accessToken, fetchImpl },
  );
  return res.keys;
}

export async function createEnrollmentKey(
  session: AdminSessionState,
  payload: { label: string; department: string; maxUses: number; expiresInDays?: number | null },
  fetchImpl?: typeof fetch,
): Promise<{ key: string; record: EnrollmentKeyRecord }> {
  return requestJson(session.serverUrl, '/api/admin/enrollment-keys', {
    method: 'POST',
    token: session.accessToken,
    body: payload,
    fetchImpl,
  });
}

export async function revokeEnrollmentKey(
  session: AdminSessionState,
  keyId: string,
  fetchImpl?: typeof fetch,
): Promise<void> {
  await requestJson(session.serverUrl, `/api/admin/enrollment-keys/${encodeURIComponent(keyId)}`, {
    method: 'DELETE',
    token: session.accessToken,
    fetchImpl,
  });
}

export async function updateOrganizationPolicy(
  session: AdminSessionState,
  patch: Partial<EnterprisePolicy>,
  fetchImpl?: typeof fetch,
): Promise<EnterprisePolicy> {
  const res = await requestJson<{ policy: EnterprisePolicy }>(
    session.serverUrl,
    '/api/admin/policy',
    { method: 'PUT', token: session.accessToken, body: patch, fetchImpl },
  );
  return res.policy;
}

export async function fetchAdmins(
  session: AdminSessionState,
  fetchImpl?: typeof fetch,
): Promise<AdminUserPublic[]> {
  const res = await requestJson<{ admins: AdminUserPublic[] }>(
    session.serverUrl,
    '/api/admin/admins',
    { token: session.accessToken, fetchImpl },
  );
  return res.admins;
}

export async function createAdminAccount(
  session: AdminSessionState,
  payload: { email: string; displayName: string; password: string; role: AdminRole },
  fetchImpl?: typeof fetch,
): Promise<AdminUserPublic> {
  const res = await requestJson<{ user: AdminUserPublic }>(
    session.serverUrl,
    '/api/admin/admins',
    { method: 'POST', token: session.accessToken, body: payload, fetchImpl },
  );
  return res.user;
}

export async function setupAdminTotp(
  session: AdminSessionState,
  fetchImpl?: typeof fetch,
): Promise<{ secret: string; otpauthUri: string }> {
  return requestJson(session.serverUrl, '/api/auth/totp/setup', {
    method: 'POST',
    token: session.accessToken,
    fetchImpl,
  });
}

export async function enableAdminTotp(
  session: AdminSessionState,
  code: string,
  fetchImpl?: typeof fetch,
): Promise<void> {
  await requestJson(session.serverUrl, '/api/auth/totp/enable', {
    method: 'POST',
    token: session.accessToken,
    body: { code },
    fetchImpl,
  });
}

export async function disableAdminTotp(
  session: AdminSessionState,
  password: string,
  fetchImpl?: typeof fetch,
): Promise<void> {
  await requestJson(session.serverUrl, '/api/auth/totp/disable', {
    method: 'POST',
    token: session.accessToken,
    body: { password },
    fetchImpl,
  });
}

export async function fetchAuditLogs(
  session: AdminSessionState,
  fetchImpl?: typeof fetch,
): Promise<AuditLogEntry[]> {
  const res = await requestJson<{ logs: AuditLogEntry[] }>(
    session.serverUrl,
    '/api/admin/audit-logs',
    { token: session.accessToken, fetchImpl },
  );
  return res.logs;
}

export async function fetchFleetCsvText(
  session: AdminSessionState,
  fetchImpl?: typeof fetch,
): Promise<string> {
  return requestJson<string>(session.serverUrl, '/api/admin/export.csv', {
    token: session.accessToken,
    fetchImpl,
  });
}

/**
 * Direct HTTP enrollment helper used in browser preview/testing when Tauri bridge isn't present.
 */
export async function enrollEmployeeViaHttp(
  serverUrl: string,
  payload: {
    enrollmentKey: string;
    displayName: string;
    hostname: string;
    department?: string;
    osPlatform?: string;
    formFactor?: 'desktop' | 'laptop';
  },
  fetchImpl?: typeof fetch,
): Promise<{
  deviceId: string;
  deviceToken: string;
  orgId: string;
  orgName: string;
  department: string;
  policy: EnterprisePolicy;
}> {
  return requestJson(serverUrl, '/api/enroll', {
    method: 'POST',
    body: payload,
    fetchImpl,
  });
}

export async function unenrollEmployeeViaHttp(
  serverUrl: string,
  deviceToken: string,
  payload: {
    unenrollOtp?: string;
    adminEmail?: string;
    adminPassword?: string;
    totpCode?: string;
  },
  fetchImpl?: typeof fetch,
): Promise<void> {
  await requestJson(serverUrl, '/api/device/unenroll', {
    method: 'POST',
    token: deviceToken,
    body: payload,
    fetchImpl,
  });
}
