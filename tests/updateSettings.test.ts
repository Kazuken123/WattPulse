import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import type { Updates } from '../src/components/UpdateSettings';
import { DEFAULT_SETTINGS } from '../src/lib/tariff';
import { SettingsView } from '../src/views/SettingsView';

function systemSettings(
  channel: 'github' | 'store' | 'manual',
  phase: 'available' | 'ready' = 'available',
  error: string | null = null,
) {
  const updates: Updates = {
    pending: false,
    error: '',
    run: async () => {},
    status: {
      channel,
      currentVersion: '2.2.0',
      phase,
      version: '2.2.1',
      notes: '<script>alert("test")</script>',
      downloaded: 0,
      total: null,
      postponed: false,
      error,
    },
  };
  return renderToStaticMarkup(createElement(SettingsView, {
    section: 'system',
    settings: DEFAULT_SETTINGS,
    isPackagedStore: channel === 'store',
    history: { days: [], recentMinutes: [], appIcons: {}, taskManagerSync: null },
    updates,
    onUpdateSettings() {},
    onSectionChange() {},
    onReplayGuide() {},
  }));
}

describe('Cài đặt hệ thống update entry point', () => {
  it('offers a separate Microsoft Store action', () => {
    const html = systemSettings('store');
    expect(html).toContain('Kiểm tra trong Microsoft Store');
    expect(html).not.toContain('Cập nhật ngay');
    expect(html).not.toContain('Tự động kiểm tra cập nhật từ GitHub');
  });

  it('suppresses GitHub actions on a manual distribution', () => {
    const html = systemSettings('manual');
    expect(html).toContain('nguồn cài đặt hiện tại');
    expect(html).not.toContain('Cập nhật ngay');
  });

  it('shows safe notes and a postponement action on the GitHub channel', () => {
    const html = systemSettings('github');
    expect(html).toContain('2.2.0');
    expect(html).toContain('2.2.1');
    expect(html).toContain('Cập nhật ngay');
    expect(html).toContain('Để sau');
    expect(html).toContain('&lt;script&gt;');
    expect(html).not.toContain('<script>');
    expect(html).not.toContain('Cài đặt và khởi động lại');
  });

  it('keeps a deferred verified update available for manual retry or postponement', () => {
    const message = 'Máy đang bận. Hãy thử lại khi tác vụ đang chạy kết thúc.';
    const html = systemSettings('github', 'ready', message);
    expect(html).toContain(message);
    expect(html).toContain('Thử cài lại');
    expect(html).toContain('Để sau');
    expect(html).not.toContain('Thử tải lại');
    expect(html).not.toContain('Đang đóng WattPulse');
  });

  it('requires a separate restart action after download', () => {
    const html = systemSettings('github', 'ready');
    expect(html).toContain('Cài đặt và khởi động lại');
    expect(html).not.toContain('Cập nhật ngay');
  });
});
