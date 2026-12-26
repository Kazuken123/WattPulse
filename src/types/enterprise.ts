import type { TariffMode } from './telemetry';

export type AppDeploymentMode =
  | 'unset'
  | 'personal'
  | 'enterprise_employee'
  | 'enterprise_admin';

export type PrivacyTier =
  | 'tier1_energy_only'
  | 'tier2_categories'
  | 'tier3_detailed';

export type AdminRole = 'owner' | 'admin' | 'viewer';

export interface EnterprisePolicy {
  tariffMode: TariffMode;
  fixedRateVnd: number;
  vatPercent: number;
  telemetryIntervalSec: number;
  privacyTier: PrivacyTier;
  lockEmployeeSettings: boolean;
  requireAdminToUnenroll: boolean;
  offlineAlertMinutes: number;
  updatedAt: number;
}

export interface EnterpriseSettings {
  appMode: AppDeploymentMode;
  serverUrl: string;
  orgId: string;
  orgName: string;
  department: string;
  deviceId: string;
  deviceName: string;
  enrolledAt: number | null;
  lastSyncTs: number | null;
  lastSyncError: string | null;
  policy: EnterprisePolicy;
}

export const DEFAULT_ENTERPRISE_POLICY: EnterprisePolicy = {
  tariffMode: 'fixed',
  fixedRateVnd: 3200,
  vatPercent: 8,
  telemetryIntervalSec: 30,
  privacyTier: 'tier1_energy_only',
  lockEmployeeSettings: true,
  requireAdminToUnenroll: true,
  offlineAlertMinutes: 15,
  updatedAt: 0,
};

export const DEFAULT_ENTERPRISE_SETTINGS: EnterpriseSettings = {
  appMode: 'unset',
  serverUrl: '',
  orgId: '',
  orgName: '',
  department: '',
  deviceId: '',
  deviceName: '',
  enrolledAt: null,
  lastSyncTs: null,
  lastSyncError: null,
  policy: DEFAULT_ENTERPRISE_POLICY,
};

export interface EnterpriseEnrollRequest {
  serverUrl: string;
  enrollmentKey: string;
  displayName: string;
  department?: string;
}

export interface EnterpriseUnenrollRequest {
  unenrollOtp?: string;
  adminEmail?: string;
  adminPassword?: string;
  totpCode?: string;
}

export interface EnterpriseActionResult<TSettings = unknown> {
  ok: boolean;
  settings?: TSettings;
  error?: string;
  requiresTotp?: boolean;
}

export interface ServerHealthPayload {
  ok: boolean;
  service: string;
  version: string;
  initialized: boolean;
  orgName: string | null;
}

export interface AdminUserPublic {
  id: string;
  orgId: string;
  email: string;
  displayName: string;
  role: AdminRole;
  totpEnabled: boolean;
  createdAt: number;
  lastLoginAt: number | null;
}

export interface OrganizationPublic {
  id: string;
  name: string;
  createdAt: number;
}

/**
 * In-memory-only authenticated Admin session.
 * NEVER serialized to localStorage, sessionStorage, or local SQLite.
 */
export interface AdminSessionState {
  serverUrl: string;
  accessToken: string;
  expiresAt: number;
  user: AdminUserPublic;
  org: OrganizationPublic;
  policy: EnterprisePolicy;
}

export type DeviceStatus = 'active' | 'revoked' | 'unenrolled';
export type DevicePresence = 'online' | 'idle' | 'offline' | 'tamper_alert';

export interface DeviceRecordPublic {
  id: string;
  orgId: string;
  displayName: string;
  hostname: string;
  department: string;
  osPlatform: string;
  formFactor: 'desktop' | 'laptop';
  appVersion: string;
  status: DeviceStatus;
  presence: DevicePresence;
  enrolledAt: number;
  lastSeenAt: number | null;
  lastWallWatts: number;
  lastCpuWatts: number;
  lastGpuWatts: number;
  lastPowerMode: string;
  onBattery: boolean;
  batteryPct: number | null;
  todayKwh: number;
  todayCostVnd: number;
  monthKwh: number;
  monthCostVnd: number;
  activeSecToday: number;
  tamperReason: string | null;
}

export interface FleetDepartmentSummary {
  department: string;
  deviceCount: number;
  onlineCount: number;
  liveWatts: number;
  todayKwh: number;
  todayCostVnd: number;
  monthKwh: number;
  monthCostVnd: number;
}

export interface FleetAlertItem {
  id: string;
  deviceId: string;
  deviceName: string;
  department: string;
  severity: 'warning' | 'critical';
  kind: 'offline' | 'tamper' | 'high_power';
  message: string;
  ts: number;
}

export interface FleetOverviewPayload {
  org: OrganizationPublic;
  policy: EnterprisePolicy;
  summary: {
    totalDevices: number;
    onlineDevices: number;
    idleDevices: number;
    offlineDevices: number;
    tamperAlerts: number;
    liveFleetWatts: number;
    todayKwh: number;
    todayCostVnd: number;
    monthKwh: number;
    monthCostVnd: number;
    projectedMonthKwh: number;
    projectedMonthCostVnd: number;
  };
  departments: FleetDepartmentSummary[];
  alerts: FleetAlertItem[];
  generatedAt: number;
}

export interface EnrollmentKeyRecord {
  id: string;
  orgId: string;
  label: string;
  department: string;
  keyPrefix: string;
  maxUses: number;
  usedCount: number;
  expiresAt: number | null;
  revokedAt: number | null;
  createdAt: number;
  createdByEmail: string;
}

export interface AuditLogEntry {
  id: number;
  orgId: string;
  actorType: 'admin' | 'device' | 'anonymous';
  actorId: string;
  actorLabel: string;
  action: string;
  targetId: string | null;
  details: string;
  ip: string;
  createdAt: number;
}
