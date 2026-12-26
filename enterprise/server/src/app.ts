import crypto from 'node:crypto';
import Fastify, { type FastifyInstance, type FastifyReply, type FastifyRequest } from 'fastify';
import cors from '@fastify/cors';
import { EnterpriseStore, type DeviceInternalRow } from './store.js';
import {
  buildTotpUri,
  generateEnrollmentKey,
  generateSecureToken,
  generateTotpSecret,
  generateUnenrollOtp,
  hashPassword,
  signAdminJwt,
  verifyAdminJwt,
  verifyPassword,
  verifyTotpCode,
  type AdminJwtClaims,
} from './crypto.js';
import type {
  AdminRole,
  DeviceStatus,
  OrganizationPolicy,
  TelemetryHeartbeatInput,
} from './types.js';

export interface EnterpriseServerOptions {
  dbPath?: string;
  jwtSecret?: string;
  accessTokenTtlSec?: number;
  now?: () => number;
  logger?: boolean;
}

interface AuthedAdminContext {
  claims: AdminJwtClaims;
  ip: string;
}

const ADMIN_WRITE_ROLES: ReadonlySet<AdminRole> = new Set(['owner', 'admin']);

function extractBearer(req: FastifyRequest): string | null {
  const auth = req.headers.authorization;
  if (!auth || !auth.startsWith('Bearer ')) return null;
  return auth.slice('Bearer '.length).trim() || null;
}

function csvEscape(v: string | number | null | undefined): string {
  const s = v === null || v === undefined ? '' : String(v);
  if (/[",\r\n]/.test(s)) return `"${s.replace(/"/g, '""')}"`;
  return s;
}

export async function createEnterpriseApp(
  options: EnterpriseServerOptions = {},
): Promise<{ app: FastifyInstance; store: EnterpriseStore }> {
  const dbPath = options.dbPath ?? './data/enterprise.sqlite';
  const jwtSecret =
    options.jwtSecret ??
    process.env.WATTPULSE_JWT_SECRET ??
    crypto.randomBytes(32).toString('hex');
  const accessTokenTtlSec = options.accessTokenTtlSec ?? 30 * 60; // 30 minutes
  const nowFn = options.now ?? (() => Date.now());

  const store = new EnterpriseStore(dbPath);
  const app = Fastify({ logger: options.logger ?? false });

  await app.register(cors, {
    origin: true,
    methods: ['GET', 'POST', 'PUT', 'PATCH', 'DELETE', 'OPTIONS'],
    allowedHeaders: ['Content-Type', 'Authorization'],
  });

  app.addHook('onClose', async () => {
    store.close();
  });

  const requireAdmin = (
    req: FastifyRequest,
    reply: FastifyReply,
    requireWrite = false,
  ): AuthedAdminContext | null => {
    const token = extractBearer(req);
    if (!token) {
      reply.code(401).send({ error: 'ADMIN_AUTH_REQUIRED', message: 'Yêu cầu đăng nhập tài khoản Quản trị viên.' });
      return null;
    }
    // Hard defense-in-depth: employee device tokens are ALWAYS forbidden on admin endpoints.
    if (token.startsWith('wp_dev_')) {
      reply.code(403).send({
        error: 'DEVICE_TOKEN_FORBIDDEN_ON_ADMIN_ROUTE',
        message: 'Token máy nhân viên không có quyền truy cập khu vực Quản trị.',
      });
      return null;
    }
    const now = nowFn();
    const claims = verifyAdminJwt(token, jwtSecret, now);
    if (!claims || !store.isSessionActive(claims.jti, now)) {
      reply.code(401).send({
        error: 'ADMIN_SESSION_INVALID',
        message: 'Phiên Quản trị đã hết hạn hoặc đã đăng xuất. Vui lòng đăng nhập lại.',
      });
      return null;
    }
    if (requireWrite && !ADMIN_WRITE_ROLES.has(claims.role)) {
      reply.code(403).send({
        error: 'INSUFFICIENT_ADMIN_ROLE',
        message: 'Tài khoản Viewer chỉ có quyền xem, không có quyền thay đổi.',
      });
      return null;
    }
    return { claims, ip: req.ip || 'unknown' };
  };

  const requireDevice = (req: FastifyRequest, reply: FastifyReply): DeviceInternalRow | null => {
    const token = extractBearer(req);
    if (!token || !token.startsWith('wp_dev_')) {
      reply.code(401).send({
        error: 'DEVICE_TOKEN_REQUIRED',
        message: 'Thiếu hoặc sai token thiết bị.',
      });
      return null;
    }
    const device = store.findDeviceByToken(token);
    if (!device) {
      reply.code(401).send({
        error: 'DEVICE_TOKEN_INVALID',
        message: 'Token thiết bị không hợp lệ hoặc đã bị thu hồi.',
      });
      return null;
    }
    if (device.status !== 'active') {
      reply.code(403).send({
        error: 'DEVICE_NOT_ACTIVE',
        message: `Thiết bị đang ở trạng thái ${device.status}.`,
      });
      return null;
    }
    return device;
  };

  // --- Public health / discovery ---
  app.get('/api/health', async () => {
    const firstOrg = store.getFirstOrganization();
    return {
      ok: true,
      service: 'wattpulse-enterprise',
      version: '2.0.0',
      initialized: Boolean(firstOrg),
      orgName: firstOrg?.name ?? null,
    };
  });

  // --- First-time Organization + Owner Admin Bootstrap (one-time only!) ---
  app.post('/api/auth/bootstrap', async (req, reply) => {
    const body = (req.body ?? {}) as {
      orgName?: string;
      email?: string;
      displayName?: string;
      password?: string;
    };
    if (store.hasAnyOrganization()) {
      return reply.code(409).send({
        error: 'ALREADY_INITIALIZED',
        message: 'Máy chủ đã được khởi tạo quản trị viên. Vui lòng đăng nhập.',
      });
    }
    const orgName = (body.orgName ?? '').trim();
    const email = (body.email ?? '').trim().toLowerCase();
    const displayName = (body.displayName ?? 'Quản trị viên').trim();
    const password = body.password ?? '';

    if (orgName.length < 2) {
      return reply.code(400).send({ error: 'INVALID_ORG_NAME', message: 'Tên công ty tối thiểu 2 ký tự.' });
    }
    if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email)) {
      return reply.code(400).send({ error: 'INVALID_EMAIL', message: 'Email quản trị viên không hợp lệ.' });
    }
    if (password.length < 10) {
      return reply.code(400).send({
        error: 'WEAK_PASSWORD',
        message: 'Mật khẩu quản trị viên phải dài tối thiểu 10 ký tự.',
      });
    }

    const now = nowFn();
    const passwordHash = hashPassword(password);
    try {
      const created = store.bootstrapOrganization({
        orgName,
        email,
        displayName,
        passwordHash,
        now,
      });
      const jti = `ses_${crypto.randomBytes(12).toString('hex')}`;
      const { token, exp } = signAdminJwt(
        { sub: created.user.id, orgId: created.org.id, email: created.user.email, role: created.user.role, jti },
        jwtSecret,
        accessTokenTtlSec,
        now,
      );
      store.createAdminSession({
        jti,
        userId: created.user.id,
        orgId: created.org.id,
        expiresAt: exp,
        now,
        ip: req.ip || 'unknown',
      });
      store.writeAuditLog({
        orgId: created.org.id,
        actorType: 'admin',
        actorId: created.user.id,
        actorLabel: created.user.email,
        action: 'org.bootstrap',
        targetId: created.org.id,
        details: `Khởi tạo tổ chức "${created.org.name}"`,
        ip: req.ip || 'unknown',
        createdAt: now,
      });
      return reply.code(201).send({
        accessToken: token,
        expiresAt: exp,
        user: created.user,
        org: created.org,
        policy: created.policy,
      });
    } catch (err) {
      if (err instanceof Error && err.message === 'ALREADY_INITIALIZED') {
        return reply.code(409).send({ error: 'ALREADY_INITIALIZED', message: 'Máy chủ đã có quản trị viên.' });
      }
      throw err;
    }
  });

  // --- Admin Login (Argon2id + Optional TOTP 2FA + Brute-force Lockout) ---
  app.post('/api/auth/login', async (req, reply) => {
    const body = (req.body ?? {}) as { email?: string; password?: string; totpCode?: string };
    const email = (body.email ?? '').trim().toLowerCase();
    const password = body.password ?? '';
    const totpCode = (body.totpCode ?? '').trim();
    const ip = req.ip || 'unknown';
    const now = nowFn();

    const rateKey = `login:${ip}:${email || 'empty'}`;
    const limit = store.checkLoginRateLimit(rateKey, now);
    if (limit.blocked) {
      return reply.code(429).send({
        error: 'TOO_MANY_ATTEMPTS',
        retryAfterSec: limit.retryAfterSec,
        message: `Đăng nhập sai quá nhiều lần. Thử lại sau ${limit.retryAfterSec} giây.`,
      });
    }

    const admin = store.findAdminByEmail(email);
    const validPass = admin ? verifyPassword(password, admin.passwordHash) : false;
    if (!admin || !validPass) {
      const fail = store.recordLoginFailure(rateKey, now);
      if (admin) {
        store.writeAuditLog({
          orgId: admin.orgId,
          actorType: 'anonymous',
          actorId: ip,
          actorLabel: email || ip,
          action: 'admin.login_failed',
          targetId: admin.id,
          details: `Sai mật khẩu (lần ${fail.failures})`,
          ip,
          createdAt: now,
        });
      }
      return reply.code(401).send({
        error: 'INVALID_CREDENTIALS',
        message: 'Email hoặc mật khẩu Quản trị viên không đúng.',
      });
    }

    if (admin.totpEnabled && admin.totpSecret) {
      if (!totpCode) {
        return reply.code(401).send({
          error: 'TOTP_REQUIRED',
          requiresTotp: true,
          message: 'Tài khoản bật xác thực 2 lớp (2FA). Nhập mã 6 số từ ứng dụng Authenticator.',
        });
      }
      if (!verifyTotpCode(admin.totpSecret, totpCode, now)) {
        const fail = store.recordLoginFailure(rateKey, now);
        store.writeAuditLog({
          orgId: admin.orgId,
          actorType: 'anonymous',
          actorId: ip,
          actorLabel: admin.email,
          action: 'admin.totp_failed',
          targetId: admin.id,
          details: `Sai mã 2FA TOTP (lần ${fail.failures})`,
          ip,
          createdAt: now,
        });
        return reply.code(401).send({
          error: 'INVALID_TOTP',
          requiresTotp: true,
          message: 'Mã xác thực 2FA không đúng hoặc đã hết hạn.',
        });
      }
    }

    store.clearLoginFailures(rateKey);
    store.touchAdminLogin(admin.id, now);
    const orgBundle = store.getOrganization(admin.orgId);
    if (!orgBundle) {
      return reply.code(500).send({ error: 'ORG_NOT_FOUND' });
    }

    const jti = `ses_${crypto.randomBytes(12).toString('hex')}`;
    const { token, exp } = signAdminJwt(
      { sub: admin.id, orgId: admin.orgId, email: admin.email, role: admin.role, jti },
      jwtSecret,
      accessTokenTtlSec,
      now,
    );
    store.createAdminSession({
      jti,
      userId: admin.id,
      orgId: admin.orgId,
      expiresAt: exp,
      now,
      ip,
    });
    store.writeAuditLog({
      orgId: admin.orgId,
      actorType: 'admin',
      actorId: admin.id,
      actorLabel: admin.email,
      action: 'admin.login',
      targetId: jti,
      details: admin.totpEnabled ? 'Đăng nhập thành công (có 2FA)' : 'Đăng nhập thành công',
      ip,
      createdAt: now,
    });

    return {
      accessToken: token,
      expiresAt: exp,
      user: {
        id: admin.id,
        orgId: admin.orgId,
        email: admin.email,
        displayName: admin.displayName,
        role: admin.role,
        totpEnabled: admin.totpEnabled,
        createdAt: admin.createdAt,
        lastLoginAt: now,
      },
      org: orgBundle.org,
      policy: orgBundle.policy,
    };
  });

  app.post('/api/auth/logout', async (req, reply) => {
    const ctx = requireAdmin(req, reply);
    if (!ctx) return;
    const now = nowFn();
    store.revokeSession(ctx.claims.jti, now);
    store.writeAuditLog({
      orgId: ctx.claims.orgId,
      actorType: 'admin',
      actorId: ctx.claims.sub,
      actorLabel: ctx.claims.email,
      action: 'admin.logout',
      targetId: ctx.claims.jti,
      details: 'Đăng xuất và thu hồi phiên quản trị trên server',
      ip: ctx.ip,
      createdAt: now,
    });
    return { ok: true };
  });

  app.get('/api/auth/me', async (req, reply) => {
    const ctx = requireAdmin(req, reply);
    if (!ctx) return;
    const admin = store.findAdminById(ctx.claims.sub);
    const orgBundle = store.getOrganization(ctx.claims.orgId);
    if (!admin || !orgBundle) {
      return reply.code(401).send({ error: 'ADMIN_SESSION_INVALID' });
    }
    return {
      user: {
        id: admin.id,
        orgId: admin.orgId,
        email: admin.email,
        displayName: admin.displayName,
        role: admin.role,
        totpEnabled: admin.totpEnabled,
        createdAt: admin.createdAt,
        lastLoginAt: admin.lastLoginAt,
      },
      org: orgBundle.org,
      policy: orgBundle.policy,
    };
  });

  // --- Admin 2FA TOTP Setup / Enable / Disable ---
  app.post('/api/auth/totp/setup', async (req, reply) => {
    const ctx = requireAdmin(req, reply);
    if (!ctx) return;
    const secret = generateTotpSecret();
    store.setPendingTotpSecret(ctx.claims.sub, secret);
    return {
      secret,
      otpauthUri: buildTotpUri(secret, ctx.claims.email),
    };
  });

  app.post('/api/auth/totp/enable', async (req, reply) => {
    const ctx = requireAdmin(req, reply);
    if (!ctx) return;
    const body = (req.body ?? {}) as { code?: string };
    const admin = store.findAdminById(ctx.claims.sub);
    if (!admin?.pendingTotpSecret) {
      return reply.code(400).send({ error: 'TOTP_NOT_INITIALIZED', message: 'Chưa khởi tạo bí mật 2FA.' });
    }
    const now = nowFn();
    if (!verifyTotpCode(admin.pendingTotpSecret, body.code ?? '', now)) {
      return reply.code(400).send({ error: 'INVALID_TOTP', message: 'Mã xác thực 6 số không khớp.' });
    }
    store.enableTotp(admin.id, admin.pendingTotpSecret);
    store.writeAuditLog({
      orgId: admin.orgId,
      actorType: 'admin',
      actorId: admin.id,
      actorLabel: admin.email,
      action: 'admin.totp_enabled',
      targetId: admin.id,
      details: 'Bật xác thực 2 lớp TOTP',
      ip: ctx.ip,
      createdAt: now,
    });
    return { ok: true, totpEnabled: true };
  });

  app.post('/api/auth/totp/disable', async (req, reply) => {
    const ctx = requireAdmin(req, reply);
    if (!ctx) return;
    const body = (req.body ?? {}) as { password?: string };
    const admin = store.findAdminById(ctx.claims.sub);
    if (!admin || !verifyPassword(body.password ?? '', admin.passwordHash)) {
      return reply.code(401).send({ error: 'INVALID_PASSWORD', message: 'Mật khẩu xác nhận không đúng.' });
    }
    store.disableTotp(admin.id);
    store.writeAuditLog({
      orgId: admin.orgId,
      actorType: 'admin',
      actorId: admin.id,
      actorLabel: admin.email,
      action: 'admin.totp_disabled',
      targetId: admin.id,
      details: 'Tắt xác thực 2 lớp TOTP',
      ip: ctx.ip,
      createdAt: nowFn(),
    });
    return { ok: true, totpEnabled: false };
  });

  // --- Employee Device Enrollment (Write-only device_token issued) ---
  app.post('/api/enroll', async (req, reply) => {
    const body = (req.body ?? {}) as {
      enrollmentKey?: string;
      displayName?: string;
      hostname?: string;
      department?: string;
      osPlatform?: string;
      formFactor?: 'desktop' | 'laptop';
      appVersion?: string;
    };
    const rawKey = (body.enrollmentKey ?? '').trim();
    if (!rawKey) {
      return reply.code(400).send({ error: 'ENROLLMENT_KEY_REQUIRED', message: 'Vui lòng nhập Mã kích hoạt công ty.' });
    }

    const now = nowFn();
    const rawDeviceToken = generateSecureToken('wp_dev_', 32);
    try {
      const enrolled = store.enrollDevice({
        rawEnrollmentKey: rawKey,
        displayName: body.displayName ?? body.hostname ?? 'Workstation',
        hostname: body.hostname ?? 'unknown-host',
        departmentOverride: body.department,
        osPlatform: body.osPlatform ?? 'unknown',
        formFactor: body.formFactor === 'laptop' ? 'laptop' : 'desktop',
        appVersion: body.appVersion ?? '2.0.0',
        rawDeviceToken,
        now,
      });

      store.writeAuditLog({
        orgId: enrolled.org.id,
        actorType: 'device',
        actorId: enrolled.deviceId,
        actorLabel: body.displayName || body.hostname || enrolled.deviceId,
        action: 'device.enrolled',
        targetId: enrolled.deviceId,
        details: `Kích hoạt máy nhân viên (${enrolled.department}, ${body.osPlatform ?? 'unknown'})`,
        ip: req.ip || 'unknown',
        createdAt: now,
      });

      return reply.code(201).send({
        deviceId: enrolled.deviceId,
        deviceToken: rawDeviceToken,
        orgId: enrolled.org.id,
        orgName: enrolled.org.name,
        department: enrolled.department,
        policy: enrolled.policy,
      });
    } catch (err) {
      const code = err instanceof Error ? err.message : 'ENROLL_FAILED';
      const messages: Record<string, string> = {
        INVALID_ENROLLMENT_KEY: 'Mã kích hoạt không tồn tại.',
        ENROLLMENT_KEY_REVOKED: 'Mã kích hoạt đã bị quản trị viên thu hồi.',
        ENROLLMENT_KEY_EXPIRED: 'Mã kích hoạt đã hết hạn.',
        ENROLLMENT_KEY_EXHAUSTED: 'Mã kích hoạt đã đạt số máy tối đa.',
      };
      return reply.code(403).send({
        error: code,
        message: messages[code] ?? 'Không thể kích hoạt thiết bị.',
      });
    }
  });

  // --- Employee Telemetry Heartbeat (Device-Scoped Write-Only) ---
  app.post('/api/telemetry/heartbeat', async (req, reply) => {
    const device = requireDevice(req, reply);
    if (!device) return;
    const body = (req.body ?? {}) as TelemetryHeartbeatInput;
    const now = nowFn();
    const res = store.recordHeartbeat(device, body, now);
    const orgBundle = store.getOrganization(device.orgId);

    if (res.tamperFlagged) {
      store.writeAuditLog({
        orgId: device.orgId,
        actorType: 'device',
        actorId: device.id,
        actorLabel: device.displayName,
        action: 'device.tamper_alert',
        targetId: device.id,
        details: res.tamperFlagged,
        ip: req.ip || 'unknown',
        createdAt: now,
      });
    }

    return {
      ok: true,
      serverTs: now,
      status: device.status,
      policy: orgBundle?.policy ?? null,
    };
  });

  app.get('/api/device/policy', async (req, reply) => {
    const device = requireDevice(req, reply);
    if (!device) return;
    const orgBundle = store.getOrganization(device.orgId);
    return {
      deviceId: device.id,
      displayName: device.displayName,
      department: device.department,
      status: device.status,
      orgName: orgBundle?.org.name ?? '',
      policy: orgBundle?.policy ?? null,
    };
  });

  // --- Protected Employee Unenroll (Requires Admin Unenroll OTP OR Live Admin Credentials!) ---
  app.post('/api/device/unenroll', async (req, reply) => {
    const device = requireDevice(req, reply);
    if (!device) return;
    const orgBundle = store.getOrganization(device.orgId);
    if (!orgBundle) return reply.code(500).send({ error: 'ORG_NOT_FOUND' });

    const body = (req.body ?? {}) as {
      unenrollOtp?: string;
      adminEmail?: string;
      adminPassword?: string;
      totpCode?: string;
    };
    const ip = req.ip || 'unknown';
    const now = nowFn();

    let authorizedBy = 'self_policy_allowed';
    if (orgBundle.policy.requireAdminToUnenroll) {
      const rateKey = `unenroll:${ip}:${device.id}`;
      const limit = store.checkLoginRateLimit(rateKey, now);
      if (limit.blocked) {
        return reply.code(429).send({
          error: 'TOO_MANY_ATTEMPTS',
          retryAfterSec: limit.retryAfterSec,
          message: `Xác thực gỡ thiết bị sai quá nhiều lần. Thử lại sau ${limit.retryAfterSec} giây.`,
        });
      }

      let authorized = false;
      if (body.unenrollOtp && body.unenrollOtp.trim()) {
        if (store.consumeUnenrollOtp(device.orgId, device.id, body.unenrollOtp, now)) {
          authorized = true;
          authorizedBy = 'admin_unenroll_otp';
        }
      } else if (body.adminEmail && body.adminPassword) {
        const admin = store.findAdminByEmail(body.adminEmail);
        if (
          admin &&
          admin.orgId === device.orgId &&
          ADMIN_WRITE_ROLES.has(admin.role) &&
          verifyPassword(body.adminPassword, admin.passwordHash)
        ) {
          if (admin.totpEnabled && admin.totpSecret) {
            if (!body.totpCode || !verifyTotpCode(admin.totpSecret, body.totpCode, now)) {
              store.recordLoginFailure(rateKey, now);
              return reply.code(403).send({
                error: 'ADMIN_TOTP_REQUIRED',
                requiresTotp: true,
                message: 'Tài khoản Admin bật 2FA. Cần nhập mã 6 số Authenticator để gỡ máy.',
              });
            }
          }
          authorized = true;
          authorizedBy = `admin:${admin.email}`;
        }
      }

      if (!authorized) {
        store.recordLoginFailure(rateKey, now);
        store.writeAuditLog({
          orgId: device.orgId,
          actorType: 'device',
          actorId: device.id,
          actorLabel: device.displayName,
          action: 'device.unenroll_denied',
          targetId: device.id,
          details: 'Từ chối yêu cầu gỡ máy nhân viên do thiếu hoặc sai xác thực Admin',
          ip,
          createdAt: now,
        });
        const specificMsg = body.unenrollOtp?.trim()
          ? 'Mã gỡ (Unenroll OTP) không đúng, đã hết hạn hoặc không thuộc thiết bị này.'
          : body.adminEmail?.trim()
          ? 'Email hoặc mật khẩu Quản trị viên không đúng hoặc không đủ quyền gỡ máy.'
          : 'Chính sách công ty yêu cầu Mã gỡ (Unenroll OTP) hoặc tài khoản Admin hợp lệ để rời khỏi Doanh nghiệp.';
        return reply.code(403).send({
          error: 'ADMIN_APPROVAL_REQUIRED',
          message: specificMsg,
        });
      }
      store.clearLoginFailures(rateKey);
    }

    store.markDeviceUnenrolled(device.orgId, device.id);
    store.writeAuditLog({
      orgId: device.orgId,
      actorType: 'device',
      actorId: device.id,
      actorLabel: device.displayName,
      action: 'device.unenrolled',
      targetId: device.id,
      details: `Đã gỡ thiết bị khỏi doanh nghiệp (xác nhận bởi ${authorizedBy})`,
      ip,
      createdAt: now,
    });

    return { ok: true, deviceId: device.id };
  });

  // =========================================================================
  // ADMIN-ONLY ENDPOINTS (Strict RBAC — Zero access for employee device tokens)
  // =========================================================================

  app.get('/api/admin/overview', async (req, reply) => {
    const ctx = requireAdmin(req, reply, false);
    if (!ctx) return;
    return store.buildFleetOverview(ctx.claims.orgId, nowFn());
  });

  app.get('/api/admin/devices', async (req, reply) => {
    const ctx = requireAdmin(req, reply, false);
    if (!ctx) return;
    return {
      devices: store.listDevices(ctx.claims.orgId, nowFn()),
    };
  });

  app.patch('/api/admin/devices/:id', async (req, reply) => {
    const ctx = requireAdmin(req, reply, true);
    if (!ctx) return;
    const { id } = req.params as { id: string };
    const body = (req.body ?? {}) as {
      displayName?: string;
      department?: string;
      status?: DeviceStatus;
      clearTamper?: boolean;
    };
    const updated = store.updateDeviceAdmin(ctx.claims.orgId, id, body);
    if (!updated) {
      return reply.code(404).send({ error: 'DEVICE_NOT_FOUND' });
    }
    store.writeAuditLog({
      orgId: ctx.claims.orgId,
      actorType: 'admin',
      actorId: ctx.claims.sub,
      actorLabel: ctx.claims.email,
      action: 'device.updated',
      targetId: id,
      details: JSON.stringify(body),
      ip: ctx.ip,
      createdAt: nowFn(),
    });
    return { ok: true };
  });

  app.post('/api/admin/devices/:id/unenroll-otp', async (req, reply) => {
    const ctx = requireAdmin(req, reply, true);
    if (!ctx) return;
    const { id } = req.params as { id: string };
    const device = store.findDeviceById(ctx.claims.orgId, id);
    if (!device) return reply.code(404).send({ error: 'DEVICE_NOT_FOUND' });

    const now = nowFn();
    const rawOtp = generateUnenrollOtp();
    const otp = store.createUnenrollOtp({
      orgId: ctx.claims.orgId,
      deviceId: device.id,
      rawOtp,
      ttlMs: 15 * 60 * 1000,
      createdByEmail: ctx.claims.email,
      now,
    });
    store.writeAuditLog({
      orgId: ctx.claims.orgId,
      actorType: 'admin',
      actorId: ctx.claims.sub,
      actorLabel: ctx.claims.email,
      action: 'device.unenroll_otp_issued',
      targetId: device.id,
      details: `Cấp mã gỡ 1 lần cho ${device.displayName} (hết hạn sau 15 phút)`,
      ip: ctx.ip,
      createdAt: now,
    });
    return {
      otp: rawOtp,
      deviceId: device.id,
      deviceName: device.displayName,
      expiresAt: otp.expiresAt,
    };
  });

  app.get('/api/admin/enrollment-keys', async (req, reply) => {
    const ctx = requireAdmin(req, reply, false);
    if (!ctx) return;
    return { keys: store.listEnrollmentKeys(ctx.claims.orgId) };
  });

  app.post('/api/admin/enrollment-keys', async (req, reply) => {
    const ctx = requireAdmin(req, reply, true);
    if (!ctx) return;
    const body = (req.body ?? {}) as {
      label?: string;
      department?: string;
      maxUses?: number;
      expiresInDays?: number | null;
    };
    const now = nowFn();
    const rawKey = generateEnrollmentKey();
    const expiresAt =
      typeof body.expiresInDays === 'number' && body.expiresInDays > 0
        ? now + Math.round(body.expiresInDays * 24 * 60 * 60 * 1000)
        : null;
    const record = store.createEnrollmentKey({
      orgId: ctx.claims.orgId,
      label: body.label ?? 'Đội máy công ty',
      department: body.department ?? 'Chung',
      rawKey,
      maxUses: Number(body.maxUses ?? 50),
      expiresAt,
      createdByEmail: ctx.claims.email,
      now,
    });
    store.writeAuditLog({
      orgId: ctx.claims.orgId,
      actorType: 'admin',
      actorId: ctx.claims.sub,
      actorLabel: ctx.claims.email,
      action: 'enrollment_key.created',
      targetId: record.id,
      details: `Tạo mã ${record.keyPrefix}*** (${record.department}, tối đa ${record.maxUses} máy)`,
      ip: ctx.ip,
      createdAt: now,
    });
    return reply.code(201).send({
      key: rawKey, // Returned ONCE at creation time
      record,
    });
  });

  app.delete('/api/admin/enrollment-keys/:id', async (req, reply) => {
    const ctx = requireAdmin(req, reply, true);
    if (!ctx) return;
    const { id } = req.params as { id: string };
    const now = nowFn();
    const ok = store.revokeEnrollmentKey(ctx.claims.orgId, id, now);
    if (!ok) return reply.code(404).send({ error: 'ENROLLMENT_KEY_NOT_FOUND' });
    store.writeAuditLog({
      orgId: ctx.claims.orgId,
      actorType: 'admin',
      actorId: ctx.claims.sub,
      actorLabel: ctx.claims.email,
      action: 'enrollment_key.revoked',
      targetId: id,
      details: 'Thu hồi mã kích hoạt',
      ip: ctx.ip,
      createdAt: now,
    });
    return { ok: true };
  });

  app.get('/api/admin/policy', async (req, reply) => {
    const ctx = requireAdmin(req, reply, false);
    if (!ctx) return;
    const bundle = store.getOrganization(ctx.claims.orgId);
    if (!bundle) return reply.code(404).send({ error: 'ORG_NOT_FOUND' });
    return { policy: bundle.policy };
  });

  app.put('/api/admin/policy', async (req, reply) => {
    const ctx = requireAdmin(req, reply, true);
    if (!ctx) return;
    const patch = (req.body ?? {}) as Partial<OrganizationPolicy>;
    const now = nowFn();
    const policy = store.updateOrganizationPolicy(ctx.claims.orgId, patch, now);
    store.writeAuditLog({
      orgId: ctx.claims.orgId,
      actorType: 'admin',
      actorId: ctx.claims.sub,
      actorLabel: ctx.claims.email,
      action: 'policy.updated',
      targetId: ctx.claims.orgId,
      details: `Giá=${policy.tariffMode}/${policy.fixedRateVnd}₫, VAT=${policy.vatPercent}%, Privacy=${policy.privacyTier}, Lock=${policy.lockEmployeeSettings}`,
      ip: ctx.ip,
      createdAt: now,
    });
    return { policy };
  });

  app.get('/api/admin/admins', async (req, reply) => {
    const ctx = requireAdmin(req, reply, false);
    if (!ctx) return;
    return { admins: store.listAdmins(ctx.claims.orgId) };
  });

  app.post('/api/admin/admins', async (req, reply) => {
    const ctx = requireAdmin(req, reply, true);
    if (!ctx) return;
    if (ctx.claims.role !== 'owner') {
      return reply.code(403).send({
        error: 'OWNER_ONLY',
        message: 'Chỉ tài khoản Owner mới có quyền tạo thêm Quản trị viên.',
      });
    }
    const body = (req.body ?? {}) as {
      email?: string;
      displayName?: string;
      password?: string;
      role?: AdminRole;
    };
    const email = (body.email ?? '').trim().toLowerCase();
    const password = body.password ?? '';
    const role: AdminRole = body.role === 'viewer' ? 'viewer' : 'admin';
    if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email)) {
      return reply.code(400).send({ error: 'INVALID_EMAIL', message: 'Email không hợp lệ.' });
    }
    if (password.length < 10) {
      return reply.code(400).send({ error: 'WEAK_PASSWORD', message: 'Mật khẩu tối thiểu 10 ký tự.' });
    }
    if (store.findAdminByEmail(email)) {
      return reply.code(409).send({ error: 'EMAIL_EXISTS', message: 'Email này đã tồn tại.' });
    }
    const now = nowFn();
    const user = store.createAdminUser({
      orgId: ctx.claims.orgId,
      email,
      displayName: body.displayName?.trim() || email.split('@')[0],
      passwordHash: hashPassword(password),
      role,
      now,
    });
    store.writeAuditLog({
      orgId: ctx.claims.orgId,
      actorType: 'admin',
      actorId: ctx.claims.sub,
      actorLabel: ctx.claims.email,
      action: 'admin.created',
      targetId: user.id,
      details: `Thêm tài khoản ${user.email} (${user.role})`,
      ip: ctx.ip,
      createdAt: now,
    });
    return reply.code(201).send({ user });
  });

  app.get('/api/admin/audit-logs', async (req, reply) => {
    const ctx = requireAdmin(req, reply, false);
    if (!ctx) return;
    return { logs: store.listAuditLogs(ctx.claims.orgId, 120) };
  });

  app.get('/api/admin/export.csv', async (req, reply) => {
    const ctx = requireAdmin(req, reply, false);
    if (!ctx) return;
    const devices = store.listDevices(ctx.claims.orgId, nowFn());
    const header = [
      'Device ID',
      'Display Name',
      'Hostname',
      'Department',
      'OS',
      'Form Factor',
      'Status',
      'Presence',
      'Live Watts',
      'Today kWh',
      'Today Cost VND',
      'Month kWh',
      'Month Cost VND',
      'Last Seen ISO',
    ];
    const lines = [
      header.join(','),
      ...devices.map((d) =>
        [
          d.id,
          d.displayName,
          d.hostname,
          d.department,
          d.osPlatform,
          d.formFactor,
          d.status,
          d.presence,
          d.lastWallWatts.toFixed(1),
          d.todayKwh.toFixed(3),
          d.todayCostVnd,
          d.monthKwh.toFixed(3),
          d.monthCostVnd,
          d.lastSeenAt ? new Date(d.lastSeenAt).toISOString() : '',
        ]
          .map(csvEscape)
          .join(','),
      ),
    ];
    reply.header('Content-Type', 'text/csv; charset=utf-8');
    reply.header('Content-Disposition', 'attachment; filename="wattpulse-fleet-report.csv"');
    return '\uFEFF' + lines.join('\r\n');
  });

  return { app, store };
}
