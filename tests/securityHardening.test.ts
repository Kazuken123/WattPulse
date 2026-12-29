import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it, vi } from 'vitest';
import {
  EnterpriseApiError,
  checkServerHealth,
  enrollEmployeeViaHttp,
  normalizeEnterpriseUrl,
} from '../src/lib/enterpriseClient';
import { DEFAULT_SETTINGS } from '../src/lib/tariff';
import type { AppSettings, HistoryPayload } from '../src/types/telemetry';
import { SettingsView } from '../src/views/SettingsView';

const emptyHistory: HistoryPayload = {
  days: [],
  recentMinutes: [],
  appIcons: {},
  taskManagerSync: null,
};
const noop = async () => {};
const noopBool = async () => ({ ok: true });

describe('SignPath security hardening', () => {
  it('enforces https:// and redirect: error on frontend Enterprise requests without calling fetch on http://', async () => {
    expect(normalizeEnterpriseUrl(' https://energy.corp.example:4780/ ')).toBe(
      'https://energy.corp.example:4780',
    );
    expect(() => normalizeEnterpriseUrl('http://192.168.1.10:4780')).toThrow(EnterpriseApiError);
    expect(() => normalizeEnterpriseUrl('https://user:pass@energy.corp.example')).toThrow(
      EnterpriseApiError,
    );

    const mockFetch = vi.fn();
    await expect(checkServerHealth('http://127.0.0.1:4780', mockFetch as unknown as typeof fetch)).rejects.toThrow(
      /https:\/\//,
    );
    await expect(
      enrollEmployeeViaHttp(
        'http://127.0.0.1:4780',
        {
          enrollmentKey: 'KEY-1',
          displayName: 'PC-1',
          hostname: 'PC-1',
          department: 'IT',
          osPlatform: 'windows',
          formFactor: 'desktop',
        },
        mockFetch as unknown as typeof fetch,
      ),
    ).rejects.toThrow(/https:\/\//);
    expect(mockFetch).not.toHaveBeenCalled();

    const okFetch = vi.fn().mockResolvedValue({
      ok: true,
      headers: new Headers({ 'content-type': 'application/json' }),
      json: async () => ({ ok: true, initialized: true, version: '2.2.0' }),
    });
    await checkServerHealth('https://energy.corp.example', okFetch as unknown as typeof fetch);
    expect(okFetch).toHaveBeenCalledWith(
      'https://energy.corp.example/api/health',
      expect.objectContaining({ redirect: 'error' }),
    );
  });

  it('warns on insecure legacy Smart Plug & Enterprise settings while preserving data and offering local opt-out', () => {
    const legacyInsecure: AppSettings = {
      ...DEFAULT_SETTINGS,
      enterprise: {
        ...DEFAULT_SETTINGS.enterprise!,
        appMode: 'enterprise_employee',
        orgName: 'Legacy Corp',
        serverUrl: 'http://192.168.1.50:4780',
      },
      smartPlug: {
        ...DEFAULT_SETTINGS.smartPlug,
        enabled: true,
        provider: 'shelly',
        host: '192.168.1.55',
        port: 80,
        username: 'admin',
        hasPassword: true,
        pollIntervalSec: 2,
      },
    };

    const devicesHtml = renderToStaticMarkup(
      createElement(SettingsView, {
        section: 'devices',
        onSectionChange: () => {},
        onReplayGuide: () => {},
        settings: legacyInsecure,
        history: emptyHistory,
        onUpdateSettings: () => {},
        onOpenModeSelector: noop,
        onUnenrollEnterprise: noopBool,
        onSyncEnterpriseNow: noopBool,
        onLocalEnterpriseOptOut: noopBool,
      }),
    );
    expect(devicesHtml).toContain('Xóa thông tin xác thực');
    expect(devicesHtml).toContain('Đã lưu bảo mật');
    expect(devicesHtml).not.toContain('[REDACTED]');
    expect(devicesHtml).toContain('https://');

    const accountHtml = renderToStaticMarkup(
      createElement(SettingsView, {
        section: 'account',
        onSectionChange: () => {},
        onReplayGuide: () => {},
        settings: legacyInsecure,
        history: emptyHistory,
        onUpdateSettings: () => {},
        onOpenModeSelector: noop,
        onUnenrollEnterprise: noopBool,
        onSyncEnterpriseNow: noopBool,
        onLocalEnterpriseOptOut: noopBool,
      }),
    );
    expect(accountHtml).toContain('Ngừng đồng bộ &amp; xóa cấu hình cục bộ');
    expect(accountHtml).toContain('mọi lượt đồng bộ mới sẽ bị chặn ngay lập tức');
    expect(accountHtml).toContain('không khôi phục kết nối');
    expect(accountHtml).toContain('http://');
  });
});
