import { createElement, type MouseEvent, type ReactNode } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { UsageGuideModal } from '../src/components/UsageGuideModal';
import { claimFirstGuide, GUIDE_STEPS, rememberGuide } from '../src/lib/tutorialGuide';
import { Button, Modal, type ButtonProps, type ModalProps } from '../src/ui';
import { DEFAULT_SETTINGS } from '../src/lib/tariff';
import { SettingsView } from '../src/views/SettingsView';

// Keep the real UI Bundle dialog and its ARIA relationships. Only substitute
// the portal destination for the server renderer, which has no DOM host.
vi.mock('react-dom', async (importOriginal) => ({
  ...await importOriginal<typeof import('react-dom')>(),
  createPortal: (children: ReactNode) => children,
}));

// Capture the same callbacks that the UI Bundle invokes in a browser.
vi.mock('../src/ui', async (importOriginal) => {
  const ui = await importOriginal<typeof import('../src/ui')>();
  return {
    ...ui,
    Button: vi.fn((props: ButtonProps) => createElement(ui.Button, props)),
    Modal: vi.fn((props: ModalProps) => createElement(ui.Modal, props)),
  };
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.clearAllMocks();
});

function testStorage() {
  const entries = new Map([['onboardingDone', 'true'], ['settings', 'unchanged']]);
  return {
    entries,
    getItem: (key: string) => entries.get(key) ?? null,
    setItem: (key: string, value: string) => { entries.set(key, value); },
  };
}

const actions = { onClose: vi.fn(), onJump: vi.fn() };
function renderPage(startIndex: number | null) {
  vi.stubGlobal('document', { body: {} });
  return renderToStaticMarkup(createElement(UsageGuideModal, { ...actions, startIndex }));
}

function renderSettings(section: 'guide' | 'hud', onReplayGuide: (index: number) => void) {
  return renderToStaticMarkup(createElement(SettingsView, {
    section, onSectionChange: vi.fn(), onReplayGuide,
    settings: DEFAULT_SETTINGS, onUpdateSettings: vi.fn(),
    history: { days: [], recentMinutes: [], appIcons: {}, taskManagerSync: null },
  }));
}

describe('First dashboard visit', () => {
  it.each(['personal', 'enterprise_employee'] as const)('claims once after setup, even if the %s dashboard exits mid-tour', mode => {
    const store = testStorage();
    expect(claimFirstGuide('unset', 'unset', store)).toBe(false);
    expect(claimFirstGuide('unset', 'enterprise_admin', store)).toBe(false);
    expect(store.entries.size).toBe(2);
    expect(claimFirstGuide('unset', mode, store)).toBe(true);
    expect([...store.entries.values()]).toEqual(['true', 'unchanged', 'offered']);
    // No close handler runs on a forced exit. The marker must already be sufficient.
    expect(claimFirstGuide('unset', mode, store)).toBe(false);
    expect(claimFirstGuide(mode, mode, store)).toBe(false);
  });

  it('does not interrupt upgrades, returning dashboards or an unknown initial load', () => {
    const store = testStorage();
    for (const mode of ['personal', 'enterprise_employee', 'enterprise_admin', undefined] as const) {
      expect(claimFirstGuide(mode, 'personal', store)).toBe(false);
      expect(claimFirstGuide(mode, 'enterprise_employee', store)).toBe(false);
    }
    expect(store.entries.size).toBe(2);
  });

  it.each(['later', 'offered', 'dismissed', 'completed', ''])('treats any prior marker including "%s" as already seen', marker => {
    const store = testStorage();
    store.setItem('wattpulse.usageGuide.v1', marker);
    expect(claimFirstGuide('unset', 'personal', store)).toBe(false);
    expect(claimFirstGuide('unset', 'enterprise_employee', store)).toBe(false);
    expect(store.getItem('wattpulse.usageGuide.v1')).toBe(marker);
  });

  it.each(['Bỏ qua', 'Đóng hướng dẫn', 'Escape'])('keeps the guide closed after %s', control => {
    const store = testStorage();
    const start = claimFirstGuide('unset', 'personal', store) ? 0 : null;
    actions.onClose.mockImplementationOnce(status => rememberGuide(status, store));
    expect(renderPage(start)).toContain('Bước 1 / 5');
    expect(store.getItem('wattpulse.usageGuide.v1')).toBe('offered');
    if (control === 'Escape') {
      // Escape and backdrop clicks are routed through the shared Modal callback.
      vi.mocked(Modal).mock.calls[0][0].onClose();
    } else {
      const button = vi.mocked(Button).mock.calls.find(([props]) => (props['aria-label'] ?? props.children) === control);
      button?.[0].onClick?.({} as MouseEvent<HTMLButtonElement>);
    }
    expect(actions.onClose).toHaveBeenCalledWith('dismissed');
    expect(store.getItem('wattpulse.usageGuide.v1')).toBe('dismissed');
    expect(claimFirstGuide('unset', 'personal', store)).toBe(false);
  });

  it('preserves completion when closing a manual replay', () => {
    const store = testStorage();
    rememberGuide('completed', store);
    rememberGuide('dismissed', store);
    expect(claimFirstGuide('unset', 'personal', store)).toBe(false);
    expect([...store.entries.values()]).toEqual(['true', 'unchanged', 'completed']);
  });

  it('works without a window and tolerates denied storage access and failed writes', () => {
    expect(() => rememberGuide('completed')).not.toThrow();
    expect(claimFirstGuide('unset', 'personal')).toBe(false);
    vi.stubGlobal('window', { get localStorage() { throw new Error('blocked'); } });
    expect(() => rememberGuide('dismissed')).not.toThrow();
    expect(claimFirstGuide('unset', 'personal')).toBe(false);
    const blocked = { getItem() { throw new Error('blocked'); }, setItem: vi.fn() };
    expect(claimFirstGuide('unset', 'personal', blocked)).toBe(false);
    const full = { ...testStorage(), setItem() { throw new Error('quota'); } };
    expect(claimFirstGuide('unset', 'personal', full)).toBe(false);
    expect(() => rememberGuide('dismissed', full)).not.toThrow();
  });
});

describe('Settings lesson replay', () => {
  it('opens the exact selected lesson or starts over from the first step', () => {
    const onReplay = vi.fn<(index: number) => void>();
    const settings = renderSettings('guide', onReplay);
    expect(settings).toContain('Hướng dẫn sử dụng &amp; HUD');
    const controls = vi.mocked(Button).mock.calls.map(([props]) => props)
      .filter(props => props['aria-haspopup'] === 'dialog');
    expect(controls.map(props => props['aria-label'] ?? props.children)).toEqual([
      'Xem từ đầu', 'Tổng quan', 'Ứng dụng & Phần cứng', 'Tiết kiệm thông minh',
      'HUD nổi & Khay hệ thống', 'Thông báo & Mascot',
    ]);
    controls.forEach((props, i) => {
      props.onClick?.({} as MouseEvent<HTMLButtonElement>);
      const expected = [0, 0, 1, 2, 3, 4][i];
      const selected = onReplay.mock.calls[i][0];
      expect(selected).toBe(expected);
      const html = renderPage(selected);
      expect(html).toContain(`Bước ${expected + 1} / 5`);
      expect(html).toContain(`aria-label="${GUIDE_STEPS[expected].title.replaceAll('&', '&amp;')}"`);
    });
  });

  it('also keeps the original replay shortcut in HUD settings', () => {
    const settings = renderSettings('hud', vi.fn());
    expect(settings).toContain('Xem lại hướng dẫn sử dụng &amp; HUD');
    expect(settings).toContain('aria-haspopup="dialog"');
  });
});

describe('Guide dialog and actual dashboard destinations', () => {
  it('is absent in SSR without a document and keeps art unmounted when closed', () => {
    expect(renderToStaticMarkup(createElement(UsageGuideModal, { ...actions, startIndex: 0 }))).toBe('');
    expect(renderPage(null)).toBe('');
  });

  it('labels the real dialog and allows manual replay even after completion', () => {
    const store = testStorage();
    rememberGuide('completed', store);
    vi.stubGlobal('window', Object.assign(new EventTarget(), { localStorage: store }));
    const html = renderPage(0);
    expect(html).toContain('role="dialog"');
    expect(html).toContain('aria-modal="true"');
    const titleId = html.match(/aria-labelledby="([^"]+)"/)?.[1];
    expect(html).toContain(`<h2 id="${titleId}"`);
    expect(html).toContain('Hướng dẫn sử dụng &amp; HUD');
    expect(html).toContain('Tiếp theo');
    expect(html).toContain('aria-label="Đóng hướng dẫn"');
    expect(html).not.toContain('Để sau');
    expect(claimFirstGuide('unset', 'personal')).toBe(false);
  });

  it('renders five distinct accessible steps with quick links, a live heading and an active chip', () => {
    expect(GUIDE_STEPS.map(step => step.links.map(link => link.target))).toEqual([
      ['overview'], ['apps', 'hardware'], ['power'], ['hud'], ['power', 'hud'],
    ]);
    GUIDE_STEPS.forEach((step, i) => {
      const html = renderPage(i);
      expect(html).toContain('aria-label="Chọn bước hướng dẫn"');
      expect(html.match(/aria-current="step"/g)).toHaveLength(1);
      expect(html.match(/aria-pressed="true"/g)).toHaveLength(1);
      expect(html.match(/data-modal-initial-focus="true"/g)).toHaveLength(1);
      expect(html).toContain(`aria-label="Bước ${i + 1} · ${step.label}"`);
      expect(html).toContain('aria-live="polite"');
      expect(html).toContain(`Bước ${i + 1} / 5`);
      expect(html).toContain('activity-art');
      for (const link of step.links) expect(html).toContain(link.label);
    });
    expect(renderPage(4)).toContain('Xem lại');
    expect(renderPage(4)).toContain('Hoàn tất');
  });
});

describe('Guide facts', () => {
  it('distinguishes wall readings, modeled totals, time caps and platform-specific RAM attribution', () => {
    const overview = renderPage(0);
    for (const term of ['W là công suất', 'kWh', 'EVN', '₫', 'LAN', 'Shelly', 'Tapo', 'Tasmota', 'Home Assistant',
      'Ước tính', 'cảm biến', 'Hạn mức hôm nay', 'số giờ hoạt động']) expect(overview).toContain(term);
    const apps = renderPage(1);
    expect(apps).toContain('Điện ứng dụng + Màn hình, hệ thống &amp; nền = Tổng cả máy');
    expect(apps).toContain('tải động CPU/GPU');
    expect(apps).toContain('Windows tính điện RAM vào hệ thống');
    expect(apps).toContain('Ẩn tiến trình nền');
  });

  it('describes protection and dry-run without promising automatic shutdown after sleep', () => {
    const power = renderPage(2);
    for (const term of ['Tự do', 'Cân bằng', 'Siêu tiết kiệm', 'Auto-Boost', 'Giữ sáng nhanh', 'Lịch giữ sáng',
      'DisplayBlocker giữ màn hình sáng', 'SystemBlocker', 'render/AI', 'Dry-run', 'không gửi lệnh Ngủ',
      'Modern Standby (S0ix)', 'Wake Timers', 'chưa tự hẹn giờ đánh thức']) expect(power).toContain(term);
  });

  it('keeps native Windows gestures scoped separately from the beta WebView', () => {
    const hud = renderPage(3);
    for (const term of ['Windows', 'Win32/GDI+', 'mặc định cho nhấp xuyên', 'toàn màn hình', 'Ctrl + Shift + W',
      'Alt + Click', 'đánh thức HUD', 'nhấp lần 2', 'mở Dashboard', 'kéo rồi thả để lưu vị trí', 'Cuộn chuột',
      '340–540 px', 'Khay hệ thống', 'Nhấp phải', 'macOS / Linux (Beta)', 'Tauri WebView']) expect(hud).toContain(term);
  });

  it('separates budget dismissal from power countdown snooze and explains reduced motion', () => {
    const alerts = renderPage(4);
    for (const term of ['Windows', '80%', '100%', 'hết giờ dùng máy', 'hạn mức tháng', 'Tắt lời nhắc (Dismiss)',
      'Hoãn 15 phút (Snooze)', 'đếm ngược để Ngủ hoặc Tắt máy', 'ẩn HUD hoặc bật giảm chuyển động']) {
      expect(alerts).toContain(term);
    }
  });
});
