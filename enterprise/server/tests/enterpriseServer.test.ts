import { afterEach, describe, expect, it } from 'vitest';
import type { FastifyInstance } from 'fastify';
import { createEnterpriseApp } from '../src/app.js';
import { computeTotpCode } from '../src/crypto.js';

describe('WattPulse Enterprise Server — Zero-Trust Security & Fleet Seam', () => {
  const apps: FastifyInstance[] = [];

  afterEach(async () => {
    while (apps.length) {
      const a = apps.pop();
      if (a) await a.close();
    }
  });

  async function spawnTestServer(startMs = 1_750_000_000_000) {
    let clock = startMs;
    const { app } = await createEnterpriseApp({
      dbPath: ':memory:',
      jwtSecret: 'test-secret-key-at-least-32-characters-long-123456',
      accessTokenTtlSec: 1800,
      now: () => clock,
    });
    apps.push(app);
    return {
      app,
      advanceMs: (delta: number) => {
        clock += delta;
      },
      now: () => clock,
    };
  }

  async function bootstrapOrg(app: FastifyInstance) {
    const res = await app.inject({
      method: 'POST',
      url: '/api/auth/bootstrap',
      payload: {
        orgName: 'Acme Vietnam Tech',
        email: 'admin@acme.vn',
        displayName: 'IT Director',
        password: 'SuperStrongAdminPassword#2026',
      },
    });
    expect(res.statusCode).toBe(201);
    return res.json() as {
      accessToken: string;
      org: { id: string; name: string };
      user: { id: string; email: string; role: string };
    };
  }

  it('allows one-time org bootstrap and permanently blocks subsequent bootstrap attempts', async () => {
    const { app } = await spawnTestServer();

    const healthBefore = await app.inject({ method: 'GET', url: '/api/health' });
    expect(healthBefore.json().initialized).toBe(false);

    await bootstrapOrg(app);

    const healthAfter = await app.inject({ method: 'GET', url: '/api/health' });
    expect(healthAfter.json()).toMatchObject({
      ok: true,
      initialized: true,
      orgName: 'Acme Vietnam Tech',
    });

    const secondBootstrap = await app.inject({
      method: 'POST',
      url: '/api/auth/bootstrap',
      payload: {
        orgName: 'Attacker Corp',
        email: 'hacker@evil.com',
        password: 'AnotherLongPassword123',
      },
    });
    expect(secondBootstrap.statusCode).toBe(409);
  });

  it('strictly blocks employee device_token from reading or modifying ANY admin endpoint', async () => {
    const { app } = await spawnTestServer();
    const { accessToken: adminToken } = await bootstrapOrg(app);

    // Admin creates enrollment key
    const keyRes = await app.inject({
      method: 'POST',
      url: '/api/admin/enrollment-keys',
      headers: { authorization: `Bearer ${adminToken}` },
      payload: { label: 'Engineering Key', department: 'Kỹ thuật', maxUses: 10 },
    });
    expect(keyRes.statusCode).toBe(201);
    const { key: enrollKey } = keyRes.json() as { key: string };

    // Employee enrolls device
    const enrollRes = await app.inject({
      method: 'POST',
      url: '/api/enroll',
      payload: {
        enrollmentKey: enrollKey,
        displayName: 'PC-Dev-01',
        hostname: 'DEV-WIN11-01',
        osPlatform: 'windows',
        formFactor: 'desktop',
      },
    });
    expect(enrollRes.statusCode).toBe(201);
    const { deviceToken } = enrollRes.json() as { deviceToken: string };
    expect(deviceToken.startsWith('wp_dev_')).toBe(true);

    // Employee attempts to access every sensitive admin endpoint with deviceToken
    const adminEndpoints: Array<{ method: 'GET' | 'PUT' | 'POST'; url: string; payload?: unknown }> = [
      { method: 'GET', url: '/api/admin/overview' },
      { method: 'GET', url: '/api/admin/devices' },
      { method: 'GET', url: '/api/admin/policy' },
      { method: 'PUT', url: '/api/admin/policy', payload: { fixedRateVnd: 1000, requireAdminToUnenroll: false } },
      { method: 'GET', url: '/api/admin/enrollment-keys' },
      { method: 'POST', url: '/api/admin/enrollment-keys', payload: { label: 'Rogue' } },
      { method: 'GET', url: '/api/admin/audit-logs' },
      { method: 'GET', url: '/api/admin/export.csv' },
    ];

    for (const ep of adminEndpoints) {
      const attempt = await app.inject({
        method: ep.method,
        url: ep.url,
        headers: { authorization: `Bearer ${deviceToken}` },
        payload: ep.payload,
      });
      expect(attempt.statusCode).toBe(403);
      expect(attempt.json().error).toBe('DEVICE_TOKEN_FORBIDDEN_ON_ADMIN_ROUTE');
    }

    // Also reject unauthenticated & forged JWT attempts
    const noAuth = await app.inject({ method: 'GET', url: '/api/admin/overview' });
    expect(noAuth.statusCode).toBe(401);

    const forged = await app.inject({
      method: 'GET',
      url: '/api/admin/overview',
      headers: { authorization: 'Bearer eyJhbGciOiJub25lIn0.eyJyb2xlIjoib3duZXIifQ.' },
    });
    expect(forged.statusCode).toBe(401);
  });

  it('revokes admin session immediately on logout and locks brute-force attempts', async () => {
    const { app } = await spawnTestServer();
    const { accessToken } = await bootstrapOrg(app);

    const okBefore = await app.inject({
      method: 'GET',
      url: '/api/admin/overview',
      headers: { authorization: `Bearer ${accessToken}` },
    });
    expect(okBefore.statusCode).toBe(200);

    const logoutRes = await app.inject({
      method: 'POST',
      url: '/api/auth/logout',
      headers: { authorization: `Bearer ${accessToken}` },
    });
    expect(logoutRes.statusCode).toBe(200);

    // Replaying revoked token MUST fail immediately
    const replayAfterLogout = await app.inject({
      method: 'GET',
      url: '/api/admin/overview',
      headers: { authorization: `Bearer ${accessToken}` },
    });
    expect(replayAfterLogout.statusCode).toBe(401);

    // Brute-force 5 wrong logins triggers 429 lockout
    for (let i = 0; i < 5; i++) {
      const bad = await app.inject({
        method: 'POST',
        url: '/api/auth/login',
        payload: { email: 'admin@acme.vn', password: `WrongPass${i}` },
      });
      expect(bad.statusCode).toBe(401);
    }

    const locked = await app.inject({
      method: 'POST',
      url: '/api/auth/login',
      payload: { email: 'admin@acme.vn', password: 'SuperStrongAdminPassword#2026' },
    });
    expect(locked.statusCode).toBe(429);
    expect(locked.json().error).toBe('TOO_MANY_ATTEMPTS');
  });

  it('enforces real RFC-6238 TOTP 2FA on admin login once enabled', async () => {
    const { app, now } = await spawnTestServer();
    const { accessToken } = await bootstrapOrg(app);

    const setup = await app.inject({
      method: 'POST',
      url: '/api/auth/totp/setup',
      headers: { authorization: `Bearer ${accessToken}` },
    });
    expect(setup.statusCode).toBe(200);
    const { secret, otpauthUri } = setup.json() as { secret: string; otpauthUri: string };
    expect(otpauthUri).toContain('otpauth://totp/');

    const validCode = computeTotpCode(secret, Math.floor(now() / 1000 / 30));
    const enable = await app.inject({
      method: 'POST',
      url: '/api/auth/totp/enable',
      headers: { authorization: `Bearer ${accessToken}` },
      payload: { code: validCode },
    });
    expect(enable.statusCode).toBe(200);

    // Login without TOTP must be rejected with TOTP_REQUIRED
    const noTotp = await app.inject({
      method: 'POST',
      url: '/api/auth/login',
      payload: { email: 'admin@acme.vn', password: 'SuperStrongAdminPassword#2026' },
    });
    expect(noTotp.statusCode).toBe(401);
    expect(noTotp.json().error).toBe('TOTP_REQUIRED');

    // Login with wrong TOTP must fail
    const wrongTotp = await app.inject({
      method: 'POST',
      url: '/api/auth/login',
      payload: {
        email: 'admin@acme.vn',
        password: 'SuperStrongAdminPassword#2026',
        totpCode: '000000',
      },
    });
    expect(wrongTotp.statusCode).toBe(401);
    expect(wrongTotp.json().error).toBe('INVALID_TOTP');

    // Login with valid TOTP succeeds
    const okLogin = await app.inject({
      method: 'POST',
      url: '/api/auth/login',
      payload: {
        email: 'admin@acme.vn',
        password: 'SuperStrongAdminPassword#2026',
        totpCode: validCode,
      },
    });
    expect(okLogin.statusCode).toBe(200);
    expect(okLogin.json().user.totpEnabled).toBe(true);
  });

  it('prevents employee self-unenroll without device-scoped Admin OTP or Admin credentials', async () => {
    const { app } = await spawnTestServer();
    const { accessToken: adminToken } = await bootstrapOrg(app);

    const keyRes = await app.inject({
      method: 'POST',
      url: '/api/admin/enrollment-keys',
      headers: { authorization: `Bearer ${adminToken}` },
      payload: { label: 'Office', department: 'Vận hành', maxUses: 5 },
    });
    const { key } = keyRes.json() as { key: string };

    const dev1 = (
      await app.inject({
        method: 'POST',
        url: '/api/enroll',
        payload: { enrollmentKey: key, displayName: 'PC-Ops-1', hostname: 'OPS-1', osPlatform: 'windows' },
      })
    ).json() as { deviceId: string; deviceToken: string };

    const dev2 = (
      await app.inject({
        method: 'POST',
        url: '/api/enroll',
        payload: { enrollmentKey: key, displayName: 'PC-Ops-2', hostname: 'OPS-2', osPlatform: 'macos', formFactor: 'laptop' },
      })
    ).json() as { deviceId: string; deviceToken: string };

    // Employee tries to self-unenroll with nothing -> 403
    const selfAttempt = await app.inject({
      method: 'POST',
      url: '/api/device/unenroll',
      headers: { authorization: `Bearer ${dev1.deviceToken}` },
      payload: {},
    });
    expect(selfAttempt.statusCode).toBe(403);
    expect(selfAttempt.json().error).toBe('ADMIN_APPROVAL_REQUIRED');

    // Admin generates OTP scoped strictly to dev1
    const otpRes = await app.inject({
      method: 'POST',
      url: `/api/admin/devices/${dev1.deviceId}/unenroll-otp`,
      headers: { authorization: `Bearer ${adminToken}` },
    });
    expect(otpRes.statusCode).toBe(200);
    const { otp } = otpRes.json() as { otp: string };

    // dev2 CANNOT hijack dev1's OTP!
    const crossDeviceAttempt = await app.inject({
      method: 'POST',
      url: '/api/device/unenroll',
      headers: { authorization: `Bearer ${dev2.deviceToken}` },
      payload: { unenrollOtp: otp },
    });
    expect(crossDeviceAttempt.statusCode).toBe(403);

    // dev1 uses its own OTP -> succeeds and permanently kills old device_token
    const validUnenroll = await app.inject({
      method: 'POST',
      url: '/api/device/unenroll',
      headers: { authorization: `Bearer ${dev1.deviceToken}` },
      payload: { unenrollOtp: otp },
    });
    expect(validUnenroll.statusCode).toBe(200);

    // Old device_token is permanently dead after unenroll
    const postUnenrollHb = await app.inject({
      method: 'POST',
      url: '/api/telemetry/heartbeat',
      headers: { authorization: `Bearer ${dev1.deviceToken}` },
      payload: { wallWatts: 95, todayKwh: 0.5, monthKwh: 10 },
    });
    expect(postUnenrollHb.statusCode).toBe(401);
  });

  it('computes authoritative company VND cost server-side, detects rollback tampering, and enforces Viewer read-only RBAC', async () => {
    const { app, advanceMs } = await spawnTestServer();
    const { accessToken: ownerToken } = await bootstrapOrg(app);

    // Owner updates company rate to 4,000 VND + 10% VAT (= 4,400 VND/kWh)
    const polRes = await app.inject({
      method: 'PUT',
      url: '/api/admin/policy',
      headers: { authorization: `Bearer ${ownerToken}` },
      payload: { tariffMode: 'fixed', fixedRateVnd: 4000, vatPercent: 10, offlineAlertMinutes: 5 },
    });
    expect(polRes.statusCode).toBe(200);

    // Create Viewer account and verify Viewer cannot mutate policy
    const viewerRes = await app.inject({
      method: 'POST',
      url: '/api/admin/admins',
      headers: { authorization: `Bearer ${ownerToken}` },
      payload: {
        email: 'finance@acme.vn',
        displayName: 'Kế toán trưởng',
        password: 'ViewerPassword#2026',
        role: 'viewer',
      },
    });
    expect(viewerRes.statusCode).toBe(201);

    const viewerLogin = (
      await app.inject({
        method: 'POST',
        url: '/api/auth/login',
        payload: { email: 'finance@acme.vn', password: 'ViewerPassword#2026' },
      })
    ).json() as { accessToken: string };

    const viewerWriteAttempt = await app.inject({
      method: 'PUT',
      url: '/api/admin/policy',
      headers: { authorization: `Bearer ${viewerLogin.accessToken}` },
      payload: { fixedRateVnd: 1000 },
    });
    expect(viewerWriteAttempt.statusCode).toBe(403);

    // Enroll a device and report 2.0 kWh today, 20.0 kWh month
    const { key } = (
      await app.inject({
        method: 'POST',
        url: '/api/admin/enrollment-keys',
        headers: { authorization: `Bearer ${ownerToken}` },
        payload: { label: 'Design', department: 'Thiết kế', maxUses: 5 },
      })
    ).json() as { key: string };

    const { deviceToken } = (
      await app.inject({
        method: 'POST',
        url: '/api/enroll',
        payload: { enrollmentKey: key, displayName: 'Workstation-3D', hostname: 'DES-01', osPlatform: 'windows' },
      })
    ).json() as { deviceToken: string };

    const hb1 = await app.inject({
      method: 'POST',
      url: '/api/telemetry/heartbeat',
      headers: { authorization: `Bearer ${deviceToken}` },
      payload: { wallWatts: 245, cpuWatts: 82, gpuWatts: 110, todayKwh: 2.0, monthKwh: 20.0, activeSec: 7200 },
    });
    expect(hb1.statusCode).toBe(200);

    // Employee tries to roll back todayKwh to 0.2 kWh -> server must keep 2.0 kWh AND raise tamper alert!
    advanceMs(60_000);
    const hbTamper = await app.inject({
      method: 'POST',
      url: '/api/telemetry/heartbeat',
      headers: { authorization: `Bearer ${deviceToken}` },
      payload: { wallWatts: 180, todayKwh: 0.2, monthKwh: 20.0, activeSec: 7260 },
    });
    expect(hbTamper.statusCode).toBe(200);

    const overview = (
      await app.inject({
        method: 'GET',
        url: '/api/admin/overview',
        headers: { authorization: `Bearer ${viewerLogin.accessToken}` },
      })
    ).json();

    expect(overview.summary.todayKwh).toBe(2);
    expect(overview.summary.todayCostVnd).toBe(8800); // 2 kWh * 4000 * 1.10
    expect(overview.summary.monthCostVnd).toBe(88000); // 20 kWh * 4000 * 1.10
    expect(overview.summary.tamperAlerts).toBe(1);
    expect(overview.alerts[0].kind).toBe('tamper');

    // CSV export works for authenticated viewer/admin
    const csvRes = await app.inject({
      method: 'GET',
      url: '/api/admin/export.csv',
      headers: { authorization: `Bearer ${viewerLogin.accessToken}` },
    });
    expect(csvRes.statusCode).toBe(200);
    expect(csvRes.body).toContain('Workstation-3D');
    expect(csvRes.body).toContain('88000');

    // Switch to progressive evn-5-tier and enroll a second department device:
    // sum of department month costs must reconcile with fleet monthCostVnd!
    await app.inject({
      method: 'PUT',
      url: '/api/admin/policy',
      headers: { authorization: `Bearer ${ownerToken}` },
      payload: { tariffMode: 'evn-5-tier', vatPercent: 8 },
    });
    const { key: keyEng } = (
      await app.inject({
        method: 'POST',
        url: '/api/admin/enrollment-keys',
        headers: { authorization: `Bearer ${ownerToken}` },
        payload: { label: 'Eng', department: 'Kỹ thuật', maxUses: 5 },
      })
    ).json() as { key: string };
    const { deviceToken: tok2 } = (
      await app.inject({
        method: 'POST',
        url: '/api/enroll',
        payload: { enrollmentKey: keyEng, displayName: 'Build-Box', hostname: 'ENG-01', osPlatform: 'windows' },
      })
    ).json() as { deviceToken: string };
    await app.inject({
      method: 'POST',
      url: '/api/telemetry/heartbeat',
      headers: { authorization: `Bearer ${tok2}` },
      payload: { wallWatts: 180, todayKwh: 5.0, monthKwh: 180.0, activeSec: 7200 },
    });

    const tieredOverview = (
      await app.inject({
        method: 'GET',
        url: '/api/admin/overview',
        headers: { authorization: `Bearer ${viewerLogin.accessToken}` },
      })
    ).json();
    const sumDeptCost = tieredOverview.departments.reduce(
      (s: number, d: { monthCostVnd: number }) => s + d.monthCostVnd,
      0,
    );
    expect(Math.abs(sumDeptCost - tieredOverview.summary.monthCostVnd)).toBeLessThanOrEqual(2);

    // Unenrolled devices must NOT inflate the progressive fleet rate of active devices
    const { key: keyTemp } = (
      await app.inject({
        method: 'POST',
        url: '/api/admin/enrollment-keys',
        headers: { authorization: `Bearer ${ownerToken}` },
        payload: { label: 'Temp', department: 'Tạm', maxUses: 5 },
      })
    ).json() as { key: string };
    const { deviceId: tempDevId, deviceToken: tokTemp } = (
      await app.inject({
        method: 'POST',
        url: '/api/enroll',
        payload: { enrollmentKey: keyTemp, displayName: 'Retired-Node', hostname: 'RET-01', osPlatform: 'windows' },
      })
    ).json() as { deviceId: string; deviceToken: string };
    await app.inject({
      method: 'POST',
      url: '/api/telemetry/heartbeat',
      headers: { authorization: `Bearer ${tokTemp}` },
      payload: { wallWatts: 250, todayKwh: 10.0, monthKwh: 200.0, activeSec: 7200 },
    });
    const unenrollRes = await app.inject({
      method: 'PATCH',
      url: `/api/admin/devices/${tempDevId}`,
      headers: { authorization: `Bearer ${ownerToken}` },
      payload: { status: 'unenrolled' },
    });
    expect(unenrollRes.statusCode).toBe(200);

    const afterUnenrollOverview = (
      await app.inject({
        method: 'GET',
        url: '/api/admin/overview',
        headers: { authorization: `Bearer ${viewerLogin.accessToken}` },
      })
    ).json();
    const afterUnenrollDevices = (
      await app.inject({
        method: 'GET',
        url: '/api/admin/devices',
        headers: { authorization: `Bearer ${viewerLogin.accessToken}` },
      })
    ).json() as { devices: Array<{ id: string; status: string; monthCostVnd: number }> };
    const activeCostSum = afterUnenrollDevices.devices
      .filter((d) => d.status !== 'unenrolled')
      .reduce((s, d) => s + d.monthCostVnd, 0);
    expect(Math.abs(activeCostSum - afterUnenrollOverview.summary.monthCostVnd)).toBeLessThanOrEqual(2);
    expect(afterUnenrollOverview.summary.monthCostVnd).toBe(tieredOverview.summary.monthCostVnd);
  });
});
