import { DatabaseSync } from 'node:sqlite';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {
  DEFAULT_ORG_POLICY,
  type AdminRole,
  type AdminUserPublic,
  type AuditLogEntry,
  type DevicePresence,
  type DeviceRecordPublic,
  type DeviceStatus,
  type EnrollmentKeyRecord,
  type FleetAlertItem,
  type FleetDepartmentSummary,
  type FleetOverviewPayload,
  type OrganizationPolicy,
  type OrganizationPublic,
  type TelemetryHeartbeatInput,
} from './types.js';
import { computeCompanyCostVnd } from './tariff.js';
import { sha256Hex } from './crypto.js';

export interface AdminUserRow extends AdminUserPublic {
  passwordHash: string;
  totpSecret: string | null;
  pendingTotpSecret: string | null;
}

export interface DeviceInternalRow {
  id: string;
  orgId: string;
  displayName: string;
  hostname: string;
  department: string;
  osPlatform: string;
  formFactor: 'desktop' | 'laptop';
  appVersion: string;
  tokenHash: string;
  status: DeviceStatus;
  enrolledAt: number;
  lastSeenAt: number | null;
  lastWallWatts: number;
  lastCpuWatts: number;
  lastGpuWatts: number;
  lastPowerMode: string;
  onBattery: number;
  batteryPct: number | null;
  todayDate: string | null;
  todayKwh: number;
  monthKey: string | null;
  monthKwh: number;
  activeSecToday: number;
  tamperReason: string | null;
  tamperAt: number | null;
}

function localDateKey(ms: number): string {
  const d = new Date(ms);
  const y = d.getFullYear();
  const m = String(d.getMonth() + 1).padStart(2, '0');
  const day = String(d.getDate()).padStart(2, '0');
  return `${y}-${m}-${day}`;
}

function localMonthKey(ms: number): string {
  const d = new Date(ms);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}`;
}

export class EnterpriseStore {
  private readonly db: DatabaseSync;

  constructor(dbPath: string) {
    if (dbPath !== ':memory:') {
      fs.mkdirSync(path.dirname(dbPath), { recursive: true });
    }
    this.db = new DatabaseSync(dbPath);
    this.db.exec('PRAGMA journal_mode = WAL;');
    this.db.exec('PRAGMA foreign_keys = ON;');
    this.migrate();
  }

  close(): void {
    this.db.close();
  }

  private migrate(): void {
    this.db.exec(`
      CREATE TABLE IF NOT EXISTS organizations (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        policy_json TEXT NOT NULL,
        created_at INTEGER NOT NULL
      );

      CREATE TABLE IF NOT EXISTS admin_users (
        id TEXT PRIMARY KEY,
        org_id TEXT NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
        email TEXT NOT NULL UNIQUE,
        display_name TEXT NOT NULL,
        password_hash TEXT NOT NULL,
        role TEXT NOT NULL CHECK (role IN ('owner', 'admin', 'viewer')),
        totp_secret TEXT,
        pending_totp_secret TEXT,
        totp_enabled INTEGER NOT NULL DEFAULT 0,
        created_at INTEGER NOT NULL,
        last_login_at INTEGER
      );

      CREATE TABLE IF NOT EXISTS admin_sessions (
        jti TEXT PRIMARY KEY,
        user_id TEXT NOT NULL REFERENCES admin_users(id) ON DELETE CASCADE,
        org_id TEXT NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
        expires_at INTEGER NOT NULL,
        revoked_at INTEGER,
        created_at INTEGER NOT NULL,
        ip TEXT NOT NULL
      );

      CREATE TABLE IF NOT EXISTS enrollment_keys (
        id TEXT PRIMARY KEY,
        org_id TEXT NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
        label TEXT NOT NULL,
        department TEXT NOT NULL,
        key_prefix TEXT NOT NULL,
        key_hash TEXT NOT NULL UNIQUE,
        max_uses INTEGER NOT NULL DEFAULT 100,
        used_count INTEGER NOT NULL DEFAULT 0,
        expires_at INTEGER,
        revoked_at INTEGER,
        created_at INTEGER NOT NULL,
        created_by_email TEXT NOT NULL
      );

      CREATE TABLE IF NOT EXISTS devices (
        id TEXT PRIMARY KEY,
        org_id TEXT NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
        display_name TEXT NOT NULL,
        hostname TEXT NOT NULL,
        department TEXT NOT NULL,
        os_platform TEXT NOT NULL,
        form_factor TEXT NOT NULL DEFAULT 'desktop',
        app_version TEXT NOT NULL DEFAULT '2.0.0',
        token_hash TEXT NOT NULL UNIQUE,
        status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'revoked', 'unenrolled')),
        enrolled_at INTEGER NOT NULL,
        last_seen_at INTEGER,
        last_wall_watts REAL NOT NULL DEFAULT 0,
        last_cpu_watts REAL NOT NULL DEFAULT 0,
        last_gpu_watts REAL NOT NULL DEFAULT 0,
        last_power_mode TEXT NOT NULL DEFAULT 'balanced',
        on_battery INTEGER NOT NULL DEFAULT 0,
        battery_pct INTEGER,
        today_date TEXT,
        today_kwh REAL NOT NULL DEFAULT 0,
        month_key TEXT,
        month_kwh REAL NOT NULL DEFAULT 0,
        active_sec_today REAL NOT NULL DEFAULT 0,
        tamper_reason TEXT,
        tamper_at INTEGER
      );

      CREATE TABLE IF NOT EXISTS telemetry_rollups (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        org_id TEXT NOT NULL,
        device_id TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
        ts INTEGER NOT NULL,
        wall_watts REAL NOT NULL,
        cpu_watts REAL NOT NULL,
        gpu_watts REAL NOT NULL,
        delta_kwh REAL NOT NULL,
        today_kwh REAL NOT NULL,
        month_kwh REAL NOT NULL,
        active_sec REAL NOT NULL,
        power_mode TEXT NOT NULL
      );

      CREATE INDEX IF NOT EXISTS idx_rollups_org_device_ts
        ON telemetry_rollups(org_id, device_id, ts DESC);

      CREATE TABLE IF NOT EXISTS unenroll_otps (
        id TEXT PRIMARY KEY,
        org_id TEXT NOT NULL,
        device_id TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
        otp_hash TEXT NOT NULL,
        expires_at INTEGER NOT NULL,
        used_at INTEGER,
        created_by_email TEXT NOT NULL,
        created_at INTEGER NOT NULL
      );

      CREATE TABLE IF NOT EXISTS audit_logs (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        org_id TEXT NOT NULL,
        actor_type TEXT NOT NULL,
        actor_id TEXT NOT NULL,
        actor_label TEXT NOT NULL,
        action TEXT NOT NULL,
        target_id TEXT,
        details TEXT NOT NULL,
        ip TEXT NOT NULL,
        created_at INTEGER NOT NULL
      );

      CREATE INDEX IF NOT EXISTS idx_audit_org_created
        ON audit_logs(org_id, created_at DESC);

      CREATE TABLE IF NOT EXISTS login_attempts (
        key TEXT PRIMARY KEY,
        failures INTEGER NOT NULL DEFAULT 0,
        locked_until INTEGER,
        updated_at INTEGER NOT NULL
      );
    `);
  }

  hasAnyOrganization(): boolean {
    const row = this.db.prepare('SELECT id FROM organizations LIMIT 1').get() as
      | { id: string }
      | undefined;
    return Boolean(row);
  }

  getFirstOrganization(): OrganizationPublic | null {
    const row = this.db
      .prepare('SELECT id, name, created_at FROM organizations ORDER BY created_at ASC LIMIT 1')
      .get() as { id: string; name: string; created_at: number } | undefined;
    if (!row) return null;
    return { id: row.id, name: row.name, createdAt: row.created_at };
  }

  getOrganization(orgId: string): { org: OrganizationPublic; policy: OrganizationPolicy } | null {
    const row = this.db
      .prepare('SELECT id, name, policy_json, created_at FROM organizations WHERE id = ?')
      .get(orgId) as
      | { id: string; name: string; policy_json: string; created_at: number }
      | undefined;
    if (!row) return null;
    let parsed: Partial<OrganizationPolicy> = {};
    try {
      parsed = JSON.parse(row.policy_json) as Partial<OrganizationPolicy>;
    } catch {
      parsed = {};
    }
    return {
      org: { id: row.id, name: row.name, createdAt: row.created_at },
      policy: { ...DEFAULT_ORG_POLICY, ...parsed },
    };
  }

  bootstrapOrganization(params: {
    orgName: string;
    email: string;
    displayName: string;
    passwordHash: string;
    now: number;
  }): { org: OrganizationPublic; user: AdminUserPublic; policy: OrganizationPolicy } {
    const orgId = `org_${crypto.randomBytes(8).toString('hex')}`;
    const userId = `adm_${crypto.randomBytes(8).toString('hex')}`;
    const policy: OrganizationPolicy = { ...DEFAULT_ORG_POLICY, updatedAt: params.now };
    const cleanEmail = params.email.trim().toLowerCase();

    this.db.exec('BEGIN IMMEDIATE');
    try {
      const existing = this.db.prepare('SELECT id FROM organizations LIMIT 1').get();
      if (existing) {
        throw new Error('ALREADY_INITIALIZED');
      }
      this.db
        .prepare(
          'INSERT INTO organizations (id, name, policy_json, created_at) VALUES (?, ?, ?, ?)',
        )
        .run(orgId, params.orgName.trim(), JSON.stringify(policy), params.now);

      this.db
        .prepare(
          `INSERT INTO admin_users
            (id, org_id, email, display_name, password_hash, role, totp_enabled, created_at, last_login_at)
           VALUES (?, ?, ?, ?, ?, 'owner', 0, ?, ?)`,
        )
        .run(userId, orgId, cleanEmail, params.displayName.trim(), params.passwordHash, params.now, params.now);

      this.db.exec('COMMIT');
    } catch (err) {
      this.db.exec('ROLLBACK');
      throw err;
    }

    return {
      org: { id: orgId, name: params.orgName.trim(), createdAt: params.now },
      policy,
      user: {
        id: userId,
        orgId,
        email: cleanEmail,
        displayName: params.displayName.trim(),
        role: 'owner',
        totpEnabled: false,
        createdAt: params.now,
        lastLoginAt: params.now,
      },
    };
  }

  findAdminByEmail(email: string): AdminUserRow | null {
    const row = this.db
      .prepare(
        `SELECT id, org_id, email, display_name, password_hash, role,
                totp_secret, pending_totp_secret, totp_enabled, created_at, last_login_at
         FROM admin_users WHERE email = ?`,
      )
      .get(email.trim().toLowerCase()) as
      | {
          id: string;
          org_id: string;
          email: string;
          display_name: string;
          password_hash: string;
          role: AdminRole;
          totp_secret: string | null;
          pending_totp_secret: string | null;
          totp_enabled: number;
          created_at: number;
          last_login_at: number | null;
        }
      | undefined;
    if (!row) return null;
    return {
      id: row.id,
      orgId: row.org_id,
      email: row.email,
      displayName: row.display_name,
      passwordHash: row.password_hash,
      role: row.role,
      totpSecret: row.totp_secret,
      pendingTotpSecret: row.pending_totp_secret,
      totpEnabled: Boolean(row.totp_enabled),
      createdAt: row.created_at,
      lastLoginAt: row.last_login_at,
    };
  }

  findAdminById(id: string): AdminUserRow | null {
    const row = this.db
      .prepare(
        `SELECT id, org_id, email, display_name, password_hash, role,
                totp_secret, pending_totp_secret, totp_enabled, created_at, last_login_at
         FROM admin_users WHERE id = ?`,
      )
      .get(id) as
      | {
          id: string;
          org_id: string;
          email: string;
          display_name: string;
          password_hash: string;
          role: AdminRole;
          totp_secret: string | null;
          pending_totp_secret: string | null;
          totp_enabled: number;
          created_at: number;
          last_login_at: number | null;
        }
      | undefined;
    if (!row) return null;
    return {
      id: row.id,
      orgId: row.org_id,
      email: row.email,
      displayName: row.display_name,
      passwordHash: row.password_hash,
      role: row.role,
      totpSecret: row.totp_secret,
      pendingTotpSecret: row.pending_totp_secret,
      totpEnabled: Boolean(row.totp_enabled),
      createdAt: row.created_at,
      lastLoginAt: row.last_login_at,
    };
  }

  listAdmins(orgId: string): AdminUserPublic[] {
    const rows = this.db
      .prepare(
        `SELECT id, org_id, email, display_name, role, totp_enabled, created_at, last_login_at
         FROM admin_users WHERE org_id = ? ORDER BY created_at ASC`,
      )
      .all(orgId) as Array<{
      id: string;
      org_id: string;
      email: string;
      display_name: string;
      role: AdminRole;
      totp_enabled: number;
      created_at: number;
      last_login_at: number | null;
    }>;
    return rows.map((r) => ({
      id: r.id,
      orgId: r.org_id,
      email: r.email,
      displayName: r.display_name,
      role: r.role,
      totpEnabled: Boolean(r.totp_enabled),
      createdAt: r.created_at,
      lastLoginAt: r.last_login_at,
    }));
  }

  createAdminUser(params: {
    orgId: string;
    email: string;
    displayName: string;
    passwordHash: string;
    role: AdminRole;
    now: number;
  }): AdminUserPublic {
    const id = `adm_${crypto.randomBytes(8).toString('hex')}`;
    const email = params.email.trim().toLowerCase();
    this.db
      .prepare(
        `INSERT INTO admin_users
          (id, org_id, email, display_name, password_hash, role, totp_enabled, created_at)
         VALUES (?, ?, ?, ?, ?, ?, 0, ?)`,
      )
      .run(id, params.orgId, email, params.displayName.trim(), params.passwordHash, params.role, params.now);
    return {
      id,
      orgId: params.orgId,
      email,
      displayName: params.displayName.trim(),
      role: params.role,
      totpEnabled: false,
      createdAt: params.now,
      lastLoginAt: null,
    };
  }

  touchAdminLogin(userId: string, now: number): void {
    this.db
      .prepare('UPDATE admin_users SET last_login_at = ? WHERE id = ?')
      .run(now, userId);
  }

  setPendingTotpSecret(userId: string, secret: string): void {
    this.db
      .prepare('UPDATE admin_users SET pending_totp_secret = ? WHERE id = ?')
      .run(secret, userId);
  }

  enableTotp(userId: string, secret: string): void {
    this.db
      .prepare(
        'UPDATE admin_users SET totp_secret = ?, pending_totp_secret = NULL, totp_enabled = 1 WHERE id = ?',
      )
      .run(secret, userId);
  }

  disableTotp(userId: string): void {
    this.db
      .prepare(
        'UPDATE admin_users SET totp_secret = NULL, pending_totp_secret = NULL, totp_enabled = 0 WHERE id = ?',
      )
      .run(userId);
  }

  createAdminSession(params: {
    jti: string;
    userId: string;
    orgId: string;
    expiresAt: number;
    now: number;
    ip: string;
  }): void {
    this.db
      .prepare(
        `INSERT INTO admin_sessions (jti, user_id, org_id, expires_at, created_at, ip)
         VALUES (?, ?, ?, ?, ?, ?)`,
      )
      .run(params.jti, params.userId, params.orgId, params.expiresAt, params.now, params.ip);
  }

  isSessionActive(jti: string, now: number): boolean {
    const row = this.db
      .prepare('SELECT expires_at, revoked_at FROM admin_sessions WHERE jti = ?')
      .get(jti) as { expires_at: number; revoked_at: number | null } | undefined;
    if (!row) return false;
    if (row.revoked_at !== null) return false;
    return row.expires_at > now;
  }

  revokeSession(jti: string, now: number): void {
    this.db
      .prepare('UPDATE admin_sessions SET revoked_at = ? WHERE jti = ? AND revoked_at IS NULL')
      .run(now, jti);
  }

  checkLoginRateLimit(key: string, now: number): { blocked: boolean; retryAfterSec: number } {
    const row = this.db
      .prepare('SELECT failures, locked_until FROM login_attempts WHERE key = ?')
      .get(key) as { failures: number; locked_until: number | null } | undefined;
    if (!row || !row.locked_until || row.locked_until <= now) {
      return { blocked: false, retryAfterSec: 0 };
    }
    return {
      blocked: true,
      retryAfterSec: Math.max(1, Math.ceil((row.locked_until - now) / 1000)),
    };
  }

  recordLoginFailure(key: string, now: number): { failures: number; lockedUntil: number | null } {
    const existing = this.db
      .prepare('SELECT failures, updated_at FROM login_attempts WHERE key = ?')
      .get(key) as { failures: number; updated_at: number } | undefined;

    // Decay old failures after 15 minutes
    const baseFailures =
      existing && now - existing.updated_at < 15 * 60 * 1000 ? existing.failures : 0;
    const failures = baseFailures + 1;
    let lockedUntil: number | null = null;
    if (failures >= 5) {
      const lockSec = Math.min(900, 60 * 2 ** (failures - 5));
      lockedUntil = now + lockSec * 1000;
    }

    this.db
      .prepare(
        `INSERT INTO login_attempts (key, failures, locked_until, updated_at)
         VALUES (?, ?, ?, ?)
         ON CONFLICT(key) DO UPDATE SET
           failures = excluded.failures,
           locked_until = excluded.locked_until,
           updated_at = excluded.updated_at`,
      )
      .run(key, failures, lockedUntil, now);

    return { failures, lockedUntil };
  }

  clearLoginFailures(key: string): void {
    this.db.prepare('DELETE FROM login_attempts WHERE key = ?').run(key);
  }

  updateOrganizationPolicy(orgId: string, patch: Partial<OrganizationPolicy>, now: number): OrganizationPolicy {
    const current = this.getOrganization(orgId);
    if (!current) throw new Error('ORG_NOT_FOUND');
    const next: OrganizationPolicy = {
      ...current.policy,
      ...patch,
      fixedRateVnd: Math.max(500, Math.min(20000, Number(patch.fixedRateVnd ?? current.policy.fixedRateVnd))),
      vatPercent: Math.max(0, Math.min(30, Number(patch.vatPercent ?? current.policy.vatPercent))),
      telemetryIntervalSec: Math.max(
        15,
        Math.min(600, Math.round(Number(patch.telemetryIntervalSec ?? current.policy.telemetryIntervalSec))),
      ),
      offlineAlertMinutes: Math.max(
        2,
        Math.min(1440, Math.round(Number(patch.offlineAlertMinutes ?? current.policy.offlineAlertMinutes))),
      ),
      updatedAt: now,
    };
    this.db
      .prepare('UPDATE organizations SET policy_json = ? WHERE id = ?')
      .run(JSON.stringify(next), orgId);
    return next;
  }

  createEnrollmentKey(params: {
    orgId: string;
    label: string;
    department: string;
    rawKey: string;
    maxUses: number;
    expiresAt: number | null;
    createdByEmail: string;
    now: number;
  }): EnrollmentKeyRecord {
    const id = `key_${crypto.randomBytes(6).toString('hex')}`;
    const keyPrefix = params.rawKey.slice(0, 7); // e.g. WP-XXXX
    const keyHash = sha256Hex(params.rawKey);
    this.db
      .prepare(
        `INSERT INTO enrollment_keys
          (id, org_id, label, department, key_prefix, key_hash, max_uses, used_count, expires_at, created_at, created_by_email)
         VALUES (?, ?, ?, ?, ?, ?, ?, 0, ?, ?, ?)`,
      )
      .run(
        id,
        params.orgId,
        params.label.trim() || 'Chung',
        params.department.trim() || 'Chung',
        keyPrefix,
        keyHash,
        Math.max(1, Math.min(10000, params.maxUses)),
        params.expiresAt,
        params.now,
        params.createdByEmail,
      );
    return {
      id,
      orgId: params.orgId,
      label: params.label.trim() || 'Chung',
      department: params.department.trim() || 'Chung',
      keyPrefix,
      maxUses: Math.max(1, Math.min(10000, params.maxUses)),
      usedCount: 0,
      expiresAt: params.expiresAt,
      revokedAt: null,
      createdAt: params.now,
      createdByEmail: params.createdByEmail,
    };
  }

  listEnrollmentKeys(orgId: string): EnrollmentKeyRecord[] {
    const rows = this.db
      .prepare(
        `SELECT id, org_id, label, department, key_prefix, max_uses, used_count,
                expires_at, revoked_at, created_at, created_by_email
         FROM enrollment_keys WHERE org_id = ? ORDER BY created_at DESC`,
      )
      .all(orgId) as Array<{
      id: string;
      org_id: string;
      label: string;
      department: string;
      key_prefix: string;
      max_uses: number;
      used_count: number;
      expires_at: number | null;
      revoked_at: number | null;
      created_at: number;
      created_by_email: string;
    }>;
    return rows.map((r) => ({
      id: r.id,
      orgId: r.org_id,
      label: r.label,
      department: r.department,
      keyPrefix: r.key_prefix,
      maxUses: r.max_uses,
      usedCount: r.used_count,
      expiresAt: r.expires_at,
      revokedAt: r.revoked_at,
      createdAt: r.created_at,
      createdByEmail: r.created_by_email,
    }));
  }

  revokeEnrollmentKey(orgId: string, keyId: string, now: number): boolean {
    const res = this.db
      .prepare(
        'UPDATE enrollment_keys SET revoked_at = ? WHERE id = ? AND org_id = ? AND revoked_at IS NULL',
      )
      .run(now, keyId, orgId);
    return Number(res.changes) > 0;
  }

  enrollDevice(params: {
    rawEnrollmentKey: string;
    displayName: string;
    hostname: string;
    departmentOverride?: string;
    osPlatform: string;
    formFactor: 'desktop' | 'laptop';
    appVersion: string;
    rawDeviceToken: string;
    now: number;
  }): {
    deviceId: string;
    org: OrganizationPublic;
    department: string;
    policy: OrganizationPolicy;
  } {
    const keyHash = sha256Hex(params.rawEnrollmentKey.trim().toUpperCase());
    const tokenHash = sha256Hex(params.rawDeviceToken);
    const deviceId = `dev_${crypto.randomBytes(8).toString('hex')}`;

    this.db.exec('BEGIN IMMEDIATE');
    try {
      const keyRow = this.db
        .prepare(
          `SELECT id, org_id, department, max_uses, used_count, expires_at, revoked_at
           FROM enrollment_keys WHERE key_hash = ?`,
        )
        .get(keyHash) as
        | {
            id: string;
            org_id: string;
            department: string;
            max_uses: number;
            used_count: number;
            expires_at: number | null;
            revoked_at: number | null;
          }
        | undefined;

      if (!keyRow) throw new Error('INVALID_ENROLLMENT_KEY');
      if (keyRow.revoked_at !== null) throw new Error('ENROLLMENT_KEY_REVOKED');
      if (keyRow.expires_at !== null && keyRow.expires_at <= params.now) {
        throw new Error('ENROLLMENT_KEY_EXPIRED');
      }
      if (keyRow.used_count >= keyRow.max_uses) {
        throw new Error('ENROLLMENT_KEY_EXHAUSTED');
      }

      const orgBundle = this.getOrganization(keyRow.org_id);
      if (!orgBundle) throw new Error('ORG_NOT_FOUND');

      const department =
        keyRow.department && keyRow.department !== 'Chung'
          ? keyRow.department
          : (params.departmentOverride?.trim() || keyRow.department || 'Chung');

      this.db
        .prepare('UPDATE enrollment_keys SET used_count = used_count + 1 WHERE id = ?')
        .run(keyRow.id);

      this.db
        .prepare(
          `INSERT INTO devices
            (id, org_id, display_name, hostname, department, os_platform, form_factor,
             app_version, token_hash, status, enrolled_at, last_seen_at, today_date, month_key)
           VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 'active', ?, ?, ?, ?)`,
        )
        .run(
          deviceId,
          keyRow.org_id,
          params.displayName.trim() || params.hostname.trim() || 'Workstation',
          params.hostname.trim() || 'unknown-host',
          department,
          params.osPlatform.trim() || 'unknown',
          params.formFactor === 'laptop' ? 'laptop' : 'desktop',
          params.appVersion.trim() || '2.0.0',
          tokenHash,
          params.now,
          params.now,
          localDateKey(params.now),
          localMonthKey(params.now),
        );

      this.db.exec('COMMIT');
      return {
        deviceId,
        org: orgBundle.org,
        department,
        policy: orgBundle.policy,
      };
    } catch (err) {
      this.db.exec('ROLLBACK');
      throw err;
    }
  }

  findDeviceByToken(rawToken: string): DeviceInternalRow | null {
    const tokenHash = sha256Hex(rawToken);
    return this.mapDeviceRow(
      this.db.prepare('SELECT * FROM devices WHERE token_hash = ?').get(tokenHash),
    );
  }

  findDeviceById(orgId: string, deviceId: string): DeviceInternalRow | null {
    return this.mapDeviceRow(
      this.db
        .prepare('SELECT * FROM devices WHERE id = ? AND org_id = ?')
        .get(deviceId, orgId),
    );
  }

  private mapDeviceRow(row: unknown): DeviceInternalRow | null {
    if (!row || typeof row !== 'object') return null;
    const r = row as Record<string, unknown>;
    return {
      id: String(r.id),
      orgId: String(r.org_id),
      displayName: String(r.display_name),
      hostname: String(r.hostname),
      department: String(r.department),
      osPlatform: String(r.os_platform),
      formFactor: r.form_factor === 'laptop' ? 'laptop' : 'desktop',
      appVersion: String(r.app_version),
      tokenHash: String(r.token_hash),
      status: r.status as DeviceStatus,
      enrolledAt: Number(r.enrolled_at),
      lastSeenAt: r.last_seen_at === null ? null : Number(r.last_seen_at),
      lastWallWatts: Number(r.last_wall_watts ?? 0),
      lastCpuWatts: Number(r.last_cpu_watts ?? 0),
      lastGpuWatts: Number(r.last_gpu_watts ?? 0),
      lastPowerMode: String(r.last_power_mode ?? 'balanced'),
      onBattery: Number(r.on_battery ?? 0),
      batteryPct: r.battery_pct === null ? null : Number(r.battery_pct),
      todayDate: r.today_date ? String(r.today_date) : null,
      todayKwh: Number(r.today_kwh ?? 0),
      monthKey: r.month_key ? String(r.month_key) : null,
      monthKwh: Number(r.month_kwh ?? 0),
      activeSecToday: Number(r.active_sec_today ?? 0),
      tamperReason: r.tamper_reason ? String(r.tamper_reason) : null,
      tamperAt: r.tamper_at === null ? null : Number(r.tamper_at),
    };
  }

  recordHeartbeat(
    device: DeviceInternalRow,
    input: TelemetryHeartbeatInput,
    now: number,
  ): { tamperFlagged: string | null } {
    const todayKey = localDateKey(now);
    const monthKey = localMonthKey(now);
    const wallWatts = Math.max(0, Math.min(5000, Number(input.wallWatts) || 0));
    const cpuWatts = Math.max(0, Math.min(2000, Number(input.cpuWatts) || 0));
    const gpuWatts = Math.max(0, Math.min(2000, Number(input.gpuWatts) || 0));
    const reportedToday = Number(input.todayKwh);
    const reportedMonth = Number(input.monthKwh);
    const deltaKwh = Number(input.deltaKwh ?? 0);

    // Server-side tamper & rollback anomaly checks
    let tamperReason: string | null = null;
    if (
      !Number.isFinite(reportedToday) ||
      reportedToday < 0 ||
      !Number.isFinite(reportedMonth) ||
      reportedMonth < 0 ||
      deltaKwh < -0.0001
    ) {
      tamperReason = 'Giá trị điện năng âm hoặc không hợp lệ';
    } else if (device.todayDate === todayKey && reportedToday + 0.02 < device.todayKwh) {
      tamperReason = `Bộ đếm điện trong ngày bị lùi (${device.todayKwh.toFixed(3)} → ${reportedToday.toFixed(3)} kWh)`;
    } else if (device.monthKey === monthKey && reportedMonth + 0.05 < device.monthKwh) {
      tamperReason = `Bộ đếm điện tháng bị lùi (${device.monthKwh.toFixed(3)} → ${reportedMonth.toFixed(3)} kWh)`;
    }

    // Never allow client rollback to reduce authoritative server totals within same day/month
    const safeTodayKwh =
      device.todayDate === todayKey
        ? Math.max(device.todayKwh, Math.max(0, Number.isFinite(reportedToday) ? reportedToday : 0))
        : Math.max(0, Number.isFinite(reportedToday) ? reportedToday : 0);
    const safeMonthKwh =
      device.monthKey === monthKey
        ? Math.max(device.monthKwh, Math.max(0, Number.isFinite(reportedMonth) ? reportedMonth : 0))
        : Math.max(0, Number.isFinite(reportedMonth) ? reportedMonth : 0);
    const safeActiveSec =
      device.todayDate === todayKey
        ? Math.max(device.activeSecToday, Math.max(0, Number(input.activeSec) || 0))
        : Math.max(0, Number(input.activeSec) || 0);

    const nextTamperReason = tamperReason ?? device.tamperReason;
    const nextTamperAt = tamperReason ? now : device.tamperAt;

    this.db
      .prepare(
        `UPDATE devices SET
          last_seen_at = ?,
          last_wall_watts = ?,
          last_cpu_watts = ?,
          last_gpu_watts = ?,
          last_power_mode = ?,
          on_battery = ?,
          battery_pct = ?,
          os_platform = COALESCE(NULLIF(?, ''), os_platform),
          form_factor = CASE WHEN ? IN ('desktop', 'laptop') THEN ? ELSE form_factor END,
          app_version = COALESCE(NULLIF(?, ''), app_version),
          today_date = ?,
          today_kwh = ?,
          month_key = ?,
          month_kwh = ?,
          active_sec_today = ?,
          tamper_reason = ?,
          tamper_at = ?
         WHERE id = ?`,
      )
      .run(
        now,
        wallWatts,
        cpuWatts,
        gpuWatts,
        input.powerMode?.trim() || device.lastPowerMode || 'balanced',
        input.onBattery ? 1 : 0,
        typeof input.batteryPct === 'number' ? Math.max(0, Math.min(100, Math.round(input.batteryPct))) : null,
        input.osPlatform?.trim() ?? '',
        input.formFactor ?? '',
        input.formFactor ?? '',
        input.appVersion?.trim() ?? '',
        todayKey,
        safeTodayKwh,
        monthKey,
        safeMonthKwh,
        safeActiveSec,
        nextTamperReason,
        nextTamperAt,
        device.id,
      );

    this.db
      .prepare(
        `INSERT INTO telemetry_rollups
          (org_id, device_id, ts, wall_watts, cpu_watts, gpu_watts, delta_kwh, today_kwh, month_kwh, active_sec, power_mode)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
      )
      .run(
        device.orgId,
        device.id,
        now,
        wallWatts,
        cpuWatts,
        gpuWatts,
        Math.max(0, Number.isFinite(deltaKwh) ? deltaKwh : 0),
        safeTodayKwh,
        safeMonthKwh,
        safeActiveSec,
        input.powerMode?.trim() || 'balanced',
      );

    return { tamperFlagged: tamperReason };
  }

  toPublicDevice(
    row: DeviceInternalRow,
    policy: OrganizationPolicy,
    now: number,
    fleetEffectiveRateVnd?: number,
  ): DeviceRecordPublic {
    const offlineThresholdMs = Math.max(policy.offlineAlertMinutes * 60 * 1000, policy.telemetryIntervalSec * 3 * 1000);
    const seenAgeMs = row.lastSeenAt ? now - row.lastSeenAt : Number.MAX_SAFE_INTEGER;
    let presence: DevicePresence;
    if (row.tamperReason && row.tamperAt && now - row.tamperAt < 24 * 60 * 60 * 1000) {
      presence = 'tamper_alert';
    } else if (row.status !== 'active' || seenAgeMs > offlineThresholdMs) {
      presence = 'offline';
    } else if (row.lastWallWatts < 15 && row.activeSecToday === 0) {
      presence = 'idle';
    } else {
      presence = 'online';
    }

    const todayKey = localDateKey(now);
    const monthKey = localMonthKey(now);
    const todayKwh = row.todayDate === todayKey ? row.todayKwh : 0;
    const monthKwh = row.monthKey === monthKey ? row.monthKwh : 0;

    return {
      id: row.id,
      orgId: row.orgId,
      displayName: row.displayName,
      hostname: row.hostname,
      department: row.department,
      osPlatform: row.osPlatform,
      formFactor: row.formFactor,
      appVersion: row.appVersion,
      status: row.status,
      presence,
      enrolledAt: row.enrolledAt,
      lastSeenAt: row.lastSeenAt,
      lastWallWatts: presence === 'offline' ? 0 : row.lastWallWatts,
      lastCpuWatts: presence === 'offline' ? 0 : row.lastCpuWatts,
      lastGpuWatts: presence === 'offline' ? 0 : row.lastGpuWatts,
      lastPowerMode: row.lastPowerMode,
      onBattery: Boolean(row.onBattery),
      batteryPct: row.batteryPct,
      todayKwh,
      todayCostVnd:
        fleetEffectiveRateVnd !== undefined
          ? Math.round(todayKwh * fleetEffectiveRateVnd)
          : computeCompanyCostVnd(todayKwh, policy),
      monthKwh,
      monthCostVnd:
        fleetEffectiveRateVnd !== undefined
          ? Math.round(monthKwh * fleetEffectiveRateVnd)
          : computeCompanyCostVnd(monthKwh, policy),
      activeSecToday: row.todayDate === todayKey ? row.activeSecToday : 0,
      tamperReason: row.tamperReason,
    };
  }

  listDevices(orgId: string, now: number): DeviceRecordPublic[] {
    const bundle = this.getOrganization(orgId);
    if (!bundle) return [];
    const rows = this.db
      .prepare('SELECT * FROM devices WHERE org_id = ? ORDER BY enrolled_at DESC')
      .all(orgId);
    const parsed = rows
      .map((r) => this.mapDeviceRow(r))
      .filter((r): r is DeviceInternalRow => r !== null);
    const monthKey = localMonthKey(now);
    const fleetMonthKwh = parsed.reduce(
      (sum, r) => sum + (r.status !== 'unenrolled' && r.monthKey === monthKey ? r.monthKwh : 0),
      0,
    );
    const fleetEffRate =
      bundle.policy.tariffMode !== 'fixed' && fleetMonthKwh > 0.001
        ? computeCompanyCostVnd(fleetMonthKwh, bundle.policy) / fleetMonthKwh
        : undefined;
    return parsed.map((r) =>
      this.toPublicDevice(r, bundle.policy, now, r.status !== 'unenrolled' ? fleetEffRate : undefined),
    );
  }

  updateDeviceAdmin(
    orgId: string,
    deviceId: string,
    patch: { displayName?: string; department?: string; status?: DeviceStatus; clearTamper?: boolean },
  ): boolean {
    const existing = this.findDeviceById(orgId, deviceId);
    if (!existing) return false;
    this.db
      .prepare(
        `UPDATE devices SET
          display_name = ?,
          department = ?,
          status = ?,
          tamper_reason = ?,
          tamper_at = ?
         WHERE id = ? AND org_id = ?`,
      )
      .run(
        patch.displayName?.trim() || existing.displayName,
        patch.department?.trim() || existing.department,
        patch.status ?? existing.status,
        patch.clearTamper ? null : existing.tamperReason,
        patch.clearTamper ? null : existing.tamperAt,
        deviceId,
        orgId,
      );
    return true;
  }

  createUnenrollOtp(params: {
    orgId: string;
    deviceId: string;
    rawOtp: string;
    ttlMs: number;
    createdByEmail: string;
    now: number;
  }): { id: string; expiresAt: number } {
    const id = `otp_${crypto.randomBytes(6).toString('hex')}`;
    const expiresAt = params.now + params.ttlMs;
    this.db
      .prepare(
        `INSERT INTO unenroll_otps (id, org_id, device_id, otp_hash, expires_at, created_by_email, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?)`,
      )
      .run(
        id,
        params.orgId,
        params.deviceId,
        sha256Hex(params.rawOtp.trim().toUpperCase()),
        expiresAt,
        params.createdByEmail,
        params.now,
      );
    return { id, expiresAt };
  }

  consumeUnenrollOtp(orgId: string, deviceId: string, rawOtp: string, now: number): boolean {
    const hash = sha256Hex(rawOtp.trim().toUpperCase());
    const row = this.db
      .prepare(
        `SELECT id FROM unenroll_otps
         WHERE org_id = ? AND device_id = ? AND otp_hash = ? AND used_at IS NULL AND expires_at > ?
         LIMIT 1`,
      )
      .get(orgId, deviceId, hash, now) as { id: string } | undefined;
    if (!row) return false;
    this.db.prepare('UPDATE unenroll_otps SET used_at = ? WHERE id = ?').run(now, row.id);
    return true;
  }

  markDeviceUnenrolled(orgId: string, deviceId: string): void {
    // Rotate token_hash to an unmatchable dead value so old device_token is permanently unusable
    const deadHash = `revoked_${crypto.randomBytes(16).toString('hex')}`;
    this.db
      .prepare("UPDATE devices SET status = 'unenrolled', token_hash = ? WHERE id = ? AND org_id = ?")
      .run(deadHash, deviceId, orgId);
  }

  buildFleetOverview(orgId: string, now: number): FleetOverviewPayload {
    const bundle = this.getOrganization(orgId);
    if (!bundle) throw new Error('ORG_NOT_FOUND');
    const devices = this.listDevices(orgId, now).filter((d) => d.status !== 'unenrolled');

    let onlineDevices = 0;
    let idleDevices = 0;
    let offlineDevices = 0;
    let tamperAlerts = 0;
    let liveFleetWatts = 0;
    let todayKwh = 0;
    let monthKwh = 0;

    const deptMap = new Map<string, FleetDepartmentSummary>();
    const alerts: FleetAlertItem[] = [];

    for (const d of devices) {
      if (d.presence === 'online') onlineDevices++;
      else if (d.presence === 'idle') idleDevices++;
      else if (d.presence === 'tamper_alert') tamperAlerts++;
      else offlineDevices++;

      liveFleetWatts += d.lastWallWatts;
      todayKwh += d.todayKwh;
      monthKwh += d.monthKwh;

      const dept = deptMap.get(d.department) ?? {
        department: d.department,
        deviceCount: 0,
        onlineCount: 0,
        liveWatts: 0,
        todayKwh: 0,
        todayCostVnd: 0,
        monthKwh: 0,
        monthCostVnd: 0,
      };
      dept.deviceCount += 1;
      if (d.presence === 'online' || d.presence === 'idle' || d.presence === 'tamper_alert') {
        dept.onlineCount += 1;
      }
      dept.liveWatts += d.lastWallWatts;
      dept.todayKwh += d.todayKwh;
      dept.monthKwh += d.monthKwh;
      deptMap.set(d.department, dept);

      if (d.presence === 'tamper_alert' && d.tamperReason) {
        alerts.push({
          id: `tamper_${d.id}`,
          deviceId: d.id,
          deviceName: d.displayName,
          department: d.department,
          severity: 'critical',
          kind: 'tamper',
          message: d.tamperReason,
          ts: d.lastSeenAt ?? now,
        });
      } else if (d.presence === 'offline' && d.status === 'active') {
        const mins = d.lastSeenAt ? Math.round((now - d.lastSeenAt) / 60000) : 0;
        alerts.push({
          id: `offline_${d.id}`,
          deviceId: d.id,
          deviceName: d.displayName,
          department: d.department,
          severity: 'warning',
          kind: 'offline',
          message: mins > 0 ? `Mất tín hiệu ${mins} phút (có thể đã tắt máy hoặc tắt agent)` : 'Chưa gửi dữ liệu đầu tiên',
          ts: d.lastSeenAt ?? d.enrolledAt,
        });
      } else if (d.lastWallWatts >= 450) {
        alerts.push({
          id: `power_${d.id}`,
          deviceId: d.id,
          deviceName: d.displayName,
          department: d.department,
          severity: 'warning',
          kind: 'high_power',
          message: `Đang tiêu thụ cao (${Math.round(d.lastWallWatts)} W)`,
          ts: d.lastSeenAt ?? now,
        });
      }
    }

    const fleetMonthCostVnd = computeCompanyCostVnd(monthKwh, bundle.policy);
    const fleetEffRate =
      bundle.policy.tariffMode !== 'fixed' && monthKwh > 0.001
        ? fleetMonthCostVnd / monthKwh
        : undefined;

    const departments = Array.from(deptMap.values())
      .map((dept) => ({
        ...dept,
        todayCostVnd:
          fleetEffRate !== undefined
            ? Math.round(dept.todayKwh * fleetEffRate)
            : computeCompanyCostVnd(dept.todayKwh, bundle.policy),
        monthCostVnd:
          fleetEffRate !== undefined
            ? Math.round(dept.monthKwh * fleetEffRate)
            : computeCompanyCostVnd(dept.monthKwh, bundle.policy),
      }))
      .sort((a, b) => b.monthKwh - a.monthKwh);

    const nowDate = new Date(now);
    const daysInMonth = new Date(nowDate.getFullYear(), nowDate.getMonth() + 1, 0).getDate();
    const fractionalElapsedDays = Math.min(
      daysInMonth,
      Math.max(
        0.25,
        nowDate.getDate() - 1 + (nowDate.getHours() + nowDate.getMinutes() / 60) / 24,
      ),
    );
    const projectedMonthKwh = (monthKwh / fractionalElapsedDays) * daysInMonth;

    return {
      org: bundle.org,
      policy: bundle.policy,
      summary: {
        totalDevices: devices.length,
        onlineDevices,
        idleDevices,
        offlineDevices,
        tamperAlerts,
        liveFleetWatts: Math.round(liveFleetWatts * 10) / 10,
        todayKwh: Math.round(todayKwh * 1000) / 1000,
        todayCostVnd:
          fleetEffRate !== undefined
            ? Math.round(todayKwh * fleetEffRate)
            : computeCompanyCostVnd(todayKwh, bundle.policy),
        monthKwh: Math.round(monthKwh * 1000) / 1000,
        monthCostVnd: fleetMonthCostVnd,
        projectedMonthKwh: Math.round(projectedMonthKwh * 1000) / 1000,
        projectedMonthCostVnd: computeCompanyCostVnd(projectedMonthKwh, bundle.policy),
      },
      departments,
      alerts: alerts.sort((a, b) => (a.severity === 'critical' ? -1 : 1)),
      generatedAt: now,
    };
  }

  writeAuditLog(entry: Omit<AuditLogEntry, 'id'>): void {
    this.db
      .prepare(
        `INSERT INTO audit_logs (org_id, actor_type, actor_id, actor_label, action, target_id, details, ip, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)`,
      )
      .run(
        entry.orgId,
        entry.actorType,
        entry.actorId,
        entry.actorLabel,
        entry.action,
        entry.targetId,
        entry.details,
        entry.ip,
        entry.createdAt,
      );
  }

  listAuditLogs(orgId: string, limit = 100): AuditLogEntry[] {
    const rows = this.db
      .prepare(
        `SELECT id, org_id, actor_type, actor_id, actor_label, action, target_id, details, ip, created_at
         FROM audit_logs WHERE org_id = ? ORDER BY created_at DESC, id DESC LIMIT ?`,
      )
      .all(orgId, Math.max(1, Math.min(500, limit))) as Array<{
      id: number;
      org_id: string;
      actor_type: 'admin' | 'device' | 'anonymous';
      actor_id: string;
      actor_label: string;
      action: string;
      target_id: string | null;
      details: string;
      ip: string;
      created_at: number;
    }>;
    return rows.map((r) => ({
      id: r.id,
      orgId: r.org_id,
      actorType: r.actor_type,
      actorId: r.actor_id,
      actorLabel: r.actor_label,
      action: r.action,
      targetId: r.target_id,
      details: r.details,
      ip: r.ip,
      createdAt: r.created_at,
    }));
  }
}
