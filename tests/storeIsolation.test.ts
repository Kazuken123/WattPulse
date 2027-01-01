import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { DEFAULT_SETTINGS } from '../src/lib/tariff';
import type { AppSettings, HistoryPayload } from '../src/types/telemetry';
import { OnboardingView } from '../src/views/OnboardingView';
import { SettingsView } from '../src/views/SettingsView';

const noop = async () => {};
const noopBool = async () => ({ ok: true });
const emptyHistory: HistoryPayload = {
  days: [],
  recentMinutes: [],
  appIcons: {},
  taskManagerSync: null,
};

describe('Microsoft Store Option A fail-closed isolation', () => {
  it('hides Enterprise onboarding paths when isPackagedStore is true', () => {
    const storeHtml = renderToStaticMarkup(
      createElement(OnboardingView, {
        initialStep: 'edition',
        isPackagedStore: true,
        theme: 'dark',
        onToggleTheme: () => {},
        onSelectPersonal: noop,
        onEnrollEmployee: noopBool,
        onAdminAuthenticated: noop,
      }),
    );

    expect(storeHtml).toContain('Máy cá nhân');
    expect(storeHtml).toContain('Dùng cá nhân');
    expect(storeHtml).toContain('Bản Microsoft Store dành cho máy cá nhân. Dữ liệu và cài đặt lưu riêng; không tự chuyển lịch sử từ bản GitHub. Không hỗ trợ Enterprise.');
    expect(storeHtml).not.toContain('Tham gia Doanh nghiệp');
    expect(storeHtml).not.toContain('Quản trị Doanh nghiệp');

    const desktopHtml = renderToStaticMarkup(
      createElement(OnboardingView, {
        initialStep: 'edition',
        isPackagedStore: false,
        theme: 'dark',
        onToggleTheme: () => {},
        onSelectPersonal: noop,
        onEnrollEmployee: noopBool,
        onAdminAuthenticated: noop,
      }),
    );

    expect(desktopHtml).toContain('Doanh nghiệp');
    expect(desktopHtml).not.toContain('Bản Microsoft Store dành cho máy cá nhân.');

    // Forced Enterprise steps must still fail closed to Personal-only in Store builds
    for (const forcedStep of ['enterprise-role', 'employee-enroll', 'admin-auth'] as const) {
      const forcedHtml = renderToStaticMarkup(
        createElement(OnboardingView, {
          initialStep: forcedStep,
          isPackagedStore: true,
          theme: 'dark',
          onToggleTheme: () => {},
          onSelectPersonal: noop,
          onEnrollEmployee: noopBool,
          onAdminAuthenticated: noop,
        }),
      );
      expect(forcedHtml).toContain('Máy cá nhân');
      expect(forcedHtml).not.toContain('Mã kích hoạt');
      expect(forcedHtml).not.toContain('Đăng nhập Quản trị');
    }
  });

  it('hides Enterprise account, SRUM UAC, and Smart Plug password fields in Store SettingsView', () => {
    const inheritedSettings: AppSettings = {
      ...DEFAULT_SETTINGS,
      enterprise: {
        ...DEFAULT_SETTINGS.enterprise!,
        appMode: 'enterprise_employee',
        orgName: 'Legacy Corp',
        serverUrl: 'https://legacy.example.com',
      },
      smartPlug: {
        ...DEFAULT_SETTINGS.smartPlug,
        enabled: true,
        provider: 'shelly',
        host: '192.168.1.55',
        port: 80,
        username: '[REDACTED]',
        password: '[REDACTED]',
        pollIntervalSec: 2,
      },
    };

    const storeDevicesHtml = renderToStaticMarkup(
      createElement(SettingsView, {
        section: 'devices',
        onSectionChange: () => {},
        onReplayGuide: () => {},
        settings: inheritedSettings,
        history: emptyHistory,
        isPackagedStore: true,
        onUpdateSettings: () => {},
        onOpenModeSelector: noop,
        onUnenrollEnterprise: noopBool,
        onSyncEnterpriseNow: noopBool,
      }),
    );

    expect(storeDevicesHtml).toContain('ổ cắm LAN nội bộ không cần mật khẩu/token qua HTTP');
    expect(storeDevicesHtml).toContain('Xóa mật khẩu đã lưu');
    expect(storeDevicesHtml).not.toContain('type="password"');

    const storeDataHtml = renderToStaticMarkup(
      createElement(SettingsView, {
        section: 'data',
        onSectionChange: () => {},
        onReplayGuide: () => {},
        settings: inheritedSettings,
        history: emptyHistory,
        isPackagedStore: true,
        onUpdateSettings: () => {},
        onOpenModeSelector: noop,
        onUnenrollEnterprise: noopBool,
        onSyncEnterpriseNow: noopBool,
      }),
    );

    expect(storeDataHtml).toContain('Đồng bộ nhanh');
    expect(storeDataHtml).toContain('Bản Microsoft Store dành cho máy cá nhân. Dữ liệu và cài đặt lưu riêng; không tự chuyển lịch sử từ bản GitHub. Không hỗ trợ Enterprise.');
    expect(storeDataHtml).not.toContain('Đồng bộ đầy đủ (UAC)');
    expect(storeDataHtml).not.toContain('Legacy Corp');

    const storeAccountHtml = renderToStaticMarkup(
      createElement(SettingsView, {
        section: 'account',
        onSectionChange: () => {},
        onReplayGuide: () => {},
        settings: inheritedSettings,
        history: emptyHistory,
        isPackagedStore: true,
        onUpdateSettings: () => {},
        onOpenModeSelector: noop,
        onUnenrollEnterprise: noopBool,
        onSyncEnterpriseNow: noopBool,
      }),
    );

    expect(storeAccountHtml).toContain('Máy cá nhân (lưu cục bộ)');
    expect(storeAccountHtml).toContain('Bản Microsoft Store dành cho máy cá nhân. Dữ liệu và cài đặt lưu riêng; không tự chuyển lịch sử từ bản GitHub. Không hỗ trợ Enterprise.');
    expect(storeAccountHtml).not.toContain('Legacy Corp');
    expect(storeAccountHtml).not.toContain('Đồng bộ ngay');
    expect(storeAccountHtml).not.toContain('Rời Doanh nghiệp');

    const desktopAccountHtml = renderToStaticMarkup(
      createElement(SettingsView, {
        section: 'account',
        onSectionChange: () => {},
        onReplayGuide: () => {},
        settings: inheritedSettings,
        history: emptyHistory,
        isPackagedStore: false,
        onUpdateSettings: () => {},
        onOpenModeSelector: noop,
        onUnenrollEnterprise: noopBool,
        onSyncEnterpriseNow: noopBool,
      }),
    );

    expect(desktopAccountHtml).toContain('Legacy Corp');
    expect(desktopAccountHtml).not.toContain('Bản Microsoft Store dành cho máy cá nhân.');
  });
});
