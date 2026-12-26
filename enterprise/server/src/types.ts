export type AdminRole = 'owner' | 'admin' | 'viewer';

export type PrivacyTier =
  | 'tier1_energy_only'
  | 'tier2_categories'
  | 'tier3_detailed';

export type EnterpriseTariffMode = 'fixed' | 'evn-5-tier' | 'evn-6-tier';

export interface OrganizationPolicy {
  tariffMode: EnterpriseTariffMode;
  fixedRateVnd: number;
  vatPercent: number;
  telemetryIntervalSec: number;
  privacyTier: PrivacyTier;
  lockEmployeeSettings: boolean;
  requireAdminToUnenroll: boolean;
  offlineAlertMinutes: number;
  updatedAt: number;
}

export const DEFAULT_ORG_POLICY: OrganizationPolicy = {
  tariffMode: 'fixed',
  fixedRateVnd: 3200,
  vatPercent: 8,
  telemetryIntervalSec: 30,
  privacyTier: 'tier1_energy_only',
  lockEmployeeSettings: true,
  requireAdminToUnenroll: true,
  offlineAlertMinutes: 15,
  updatedAt: Date.now(),
};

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

export interface TelemetryHeartbeatInput {
  ts?: number;
  wallWatts: number;
  cpuWatts?: number;
  gpuWatts?: number;
  todayKwh: number;
  monthKwh: number;
  deltaKwh?: number;
  activeSec?: number;
  idleSec?: number;
  powerMode?: string;
  onBattery?: boolean;
  batteryPct?: number | null;
  osPlatform?: string;
  formFactor?: 'desktop' | 'laptop';
  appVersion?: string;
  categoryKwh?: Record<string, number>;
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
  policy: OrganizationPolicy;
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
