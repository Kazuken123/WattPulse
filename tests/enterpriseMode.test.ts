import { describe, expect, it } from 'vitest';
import {
  canRenderAdminConsole,
  describePrivacyTier,
  ENTERPRISE_SYNCED_FIELDS,
  isEmployeeModeLocked,
  isEmployeeTariffLocked,
  isEnterprisePolicyEqual,
  normalizeEnterpriseUrl,
  reconcilePolicyRefresh,
} from '../src/lib/enterpriseClient';
import {
  DEFAULT_ENTERPRISE_POLICY,
  DEFAULT_ENTERPRISE_SETTINGS,
  type AdminSessionState,
} from '../src/types/enterprise';

describe('Enterprise Mode State & Zero-Trust Client Gate', () => {
  const validAdminSession: AdminSessionState = {
    serverUrl: 'http://192.168.1.10:4780',
    accessToken: 'eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJhZG1fMSJ9.signature',
    expiresAt: 2_000_000_000_000,
    user: {
      id: 'adm_1',
      orgId: 'org_1',
      email: 'admin@acme.vn',
      displayName: 'IT Director',
      role: 'owner',
      totpEnabled: true,
      createdAt: 1_750_000_000_000,
      lastLoginAt: 1_750_000_000_000,
    },
    org: {
      id: 'org_1',
      name: 'Acme VN',
      createdAt: 1_750_000_000_000,
    },
    policy: DEFAULT_ENTERPRISE_POLICY,
  };

  it('refuses to render Admin Console without a live, non-expired, non-device Admin session', () => {
    expect(canRenderAdminConsole(null, 1_900_000_000_000)).toBe(false);
    expect(canRenderAdminConsole(validAdminSession, 1_900_000_000_000)).toBe(true);
    // Expired session -> blocked
    expect(canRenderAdminConsole(validAdminSession, 2_000_000_000_001)).toBe(false);
    // Employee device token masquerading in session -> blocked
    expect(
      canRenderAdminConsole(
        { ...validAdminSession, accessToken: 'wp_dev_1234567890abcdef' },
        1_900_000_000_000,
      ),
    ).toBe(false);
  });

  it('locks tariff and mode switching strictly for enrolled employee mode', () => {
    const personal = { ...DEFAULT_ENTERPRISE_SETTINGS, appMode: 'personal' as const };
    expect(isEmployeeTariffLocked(personal)).toBe(false);
    expect(isEmployeeModeLocked(personal)).toBe(false);

    const employeeLocked = {
      ...DEFAULT_ENTERPRISE_SETTINGS,
      appMode: 'enterprise_employee' as const,
      policy: {
        ...DEFAULT_ENTERPRISE_POLICY,
        lockEmployeeSettings: true,
        requireAdminToUnenroll: true,
      },
    };
    expect(isEmployeeTariffLocked(employeeLocked)).toBe(true);
    expect(isEmployeeModeLocked(employeeLocked)).toBe(true);

    const employeeRelaxed = {
      ...employeeLocked,
      policy: {
        ...DEFAULT_ENTERPRISE_POLICY,
        lockEmployeeSettings: false,
        requireAdminToUnenroll: false,
      },
    };
    expect(isEmployeeTariffLocked(employeeRelaxed)).toBe(false);
    expect(isEmployeeModeLocked(employeeRelaxed)).toBe(false);
  });

  it('validates and normalizes enterprise server URLs', () => {
    expect(normalizeEnterpriseUrl('  https://energy.company.vn/// ')).toBe(
      'https://energy.company.vn',
    );
    expect(() => normalizeEnterpriseUrl('')).toThrow();
    expect(() => normalizeEnterpriseUrl('javascript:alert(1)')).toThrow();
  });

  it('preserves unsaved admin policy edits across 15s background refreshes and flags server conflicts', () => {
    const base = { ...DEFAULT_ENTERPRISE_POLICY };
    const cleanState = {
      serverPolicy: base,
      draftPolicy: base,
      serverChangedWhileEditing: false,
    };

    // Clean draft silently accepts incoming server policy update
    const updatedFromServer = { ...base, fixedRateVnd: 3900 };
    const synced = reconcilePolicyRefresh(cleanState, updatedFromServer);
    expect(synced.draftPolicy.fixedRateVnd).toBe(3900);
    expect(synced.serverChangedWhileEditing).toBe(false);

    // Dirty draft keeps admin edits intact when polling returns unchanged server policy
    const editingState = {
      serverPolicy: updatedFromServer,
      draftPolicy: { ...updatedFromServer, fixedRateVnd: 4200 },
      serverChangedWhileEditing: false,
    };
    const afterSamePoll = reconcilePolicyRefresh(editingState, updatedFromServer);
    expect(afterSamePoll.draftPolicy.fixedRateVnd).toBe(4200);
    expect(afterSamePoll.serverChangedWhileEditing).toBe(false);
    expect(isEnterprisePolicyEqual(afterSamePoll.draftPolicy, afterSamePoll.serverPolicy)).toBe(false);

    // Dirty draft stays preserved AND raises conflict flag when another admin changed server policy
    const remoteChange = { ...updatedFromServer, vatPercent: 10 };
    const afterConflictPoll = reconcilePolicyRefresh(afterSamePoll, remoteChange);
    expect(afterConflictPoll.draftPolicy.fixedRateVnd).toBe(4200);
    expect(afterConflictPoll.serverPolicy.vatPercent).toBe(10);
    expect(afterConflictPoll.serverChangedWhileEditing).toBe(true);
  });

  it('discloses actual heartbeat telemetry fields accurately for every privacy tier', () => {
    expect(ENTERPRISE_SYNCED_FIELDS.length).toBeGreaterThanOrEqual(5);
    expect(describePrivacyTier('tier1_energy_only').shortLabel).not.toContain('Chỉ điện năng');
    expect(describePrivacyTier('tier2_categories').detail).toContain('chưa được thu thập');
    expect(describePrivacyTier('tier3_detailed').shortLabel).toContain('Vận hành IT');
  });
});
