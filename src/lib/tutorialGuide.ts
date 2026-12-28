import type { AppDeploymentMode } from '../types/enterprise';
import type { HudPreviewId } from '../types/telemetry';
import type { BuiltinIconName } from '../ui';

export type GuideDestination = 'overview' | 'apps' | 'hardware' | 'power' | 'hud';

interface GuideStep {
  label: string;
  lesson: string;
  icon: BuiltinIconName;
  scene: Exclude<HudPreviewId, 'standard'>;
  title: string;
  summary: string;
  details: readonly { label: string; text: string }[];
  links: readonly { target: GuideDestination; label: string }[];
}

export const GUIDE_STEPS = [
  {
    label: 'Tổng quan',
    lesson: 'Tổng quan',
    icon: 'nav.overview',
    scene: 'balanced',
    title: 'Đọc số điện trên Tổng quan',
    summary: 'W là công suất lúc này. kWh là điện năng đã dùng. Chi phí (₫) tính theo biểu giá EVN hoặc giá cố định bạn chọn.',
    details: [
      { label: 'Đo tại ổ cắm', text: 'Khi có số đo qua mạng LAN, WattPulse dùng công suất tại ổ cắm. Cài đặt → Thiết bị hỗ trợ Shelly, Tapo, Tasmota và Home Assistant (HA).' },
      { label: 'Ước tính', text: 'Khi thiếu số đo tại ổ cắm, WattPulse ước tính điện cả máy từ cảm biến và mô hình phần cứng.' },
      { label: 'Hạn mức hôm nay', text: 'Thanh tiến độ cho biết phần ngân sách điện đã dùng trong ngày. Giới hạn số giờ hoạt động mỗi ngày được tính riêng.' },
    ],
    links: [{ target: 'overview', label: 'Mở tab Tổng quan' }],
  },
  {
    label: 'Ứng dụng',
    lesson: 'Ứng dụng & Phần cứng',
    icon: 'nav.apps',
    scene: 'edit',
    title: 'Ứng dụng & Phần cứng',
    summary: 'Điện ứng dụng + Màn hình, hệ thống & nền = Tổng cả máy.',
    details: [
      { label: 'Điện ứng dụng', text: 'WattPulse ước tính theo tải động CPU/GPU của từng ứng dụng. Windows tính điện RAM vào hệ thống. macOS và Linux phân bổ thêm một phần RAM cho ứng dụng.' },
      { label: 'Phần cứng', text: 'Đối chiếu điện màn hình, thiết bị ngoại vi và phần điện nền của CPU/GPU trong tab Phần cứng.' },
      { label: 'Ẩn tiến trình nền', text: 'Bộ lọc áp dụng cho cả danh sách và biểu đồ tròn. Tỷ trọng được tính lại sau lọc, còn tổng điện cả máy giữ nguyên.' },
    ],
    links: [
      { target: 'apps', label: 'Mở tab Ứng dụng' },
      { target: 'hardware', label: 'Mở tab Phần cứng' },
    ],
  },
  {
    label: 'Tiết kiệm',
    lesson: 'Tiết kiệm thông minh',
    icon: 'nav.power',
    scene: 'eco',
    title: 'Tiết kiệm thông minh & Lịch giữ sáng',
    summary: 'Chọn Tự do để ưu tiên hiệu năng, Cân bằng cho việc thường ngày, Tiết kiệm để giảm tải nền hoặc Siêu tiết kiệm để giảm tải mạnh hơn.',
    details: [
      { label: 'Auto-Boost', text: 'Tạm chuyển sang Tự do khi bạn chơi game hoặc chạy tác vụ đã chọn.' },
      { label: 'Giữ sáng', text: 'Dùng Giữ sáng nhanh cho một lần hoặc đặt Lịch giữ sáng theo tuần. Các quy tắc này cần bật tự động nghỉ.' },
      { label: 'Bảo vệ tác vụ', text: 'DisplayBlocker giữ màn hình sáng. SystemBlocker bảo vệ tác vụ render/AI bằng cách hoãn Ngủ và Tắt máy, dù màn hình có thể tắt.' },
      { label: 'Chế độ diễn tập (Dry-run)', text: 'Mở Chẩn đoán quy tắc & diễn tập để thử bộ đếm mà không gửi lệnh Ngủ hay Tắt máy thật.' },
      { label: 'Ngủ → Tắt máy', text: 'Modern Standby (S0ix) hoặc thiếu Wake Timers ngăn tự đánh thức. Ngay cả với S3, bản này chưa tự hẹn giờ đánh thức để tắt máy.' },
    ],
    links: [{ target: 'power', label: 'Mở tab Tiết kiệm' }],
  },
  {
    label: 'HUD',
    lesson: 'HUD nổi & Khay hệ thống',
    icon: 'eye',
    scene: 'game',
    title: 'HUD nổi & Khay hệ thống',
    summary: 'Trên Windows, HUD Win32/GDI+ mặc định cho nhấp xuyên để bạn vẫn điều khiển được ứng dụng và trò chơi toàn màn hình.',
    details: [
      { label: 'Ctrl + Shift + W', text: 'Ẩn hoặc hiện HUD trên Windows.' },
      { label: 'Alt + Click', text: 'Giữ Alt và nhấp để đánh thức HUD. Thả Alt, nhấp lần 2 khi HUD còn thức để mở Dashboard.' },
      { label: 'Kéo hoặc cuộn', text: 'Khi HUD đang thức, kéo rồi thả để lưu vị trí. Cuộn chuột để chỉnh chiều rộng trong khoảng 340–540 px.' },
      { label: 'Khay hệ thống', text: 'Nhấp trái biểu tượng WattPulse để mở Dashboard. Nhấp phải để đổi chế độ, ẩn/hiện HUD hoặc giữ sáng nhanh.' },
      { label: 'macOS / Linux (Beta)', text: 'HUD dùng Tauri WebView. Vào Cài đặt → HUD để chỉnh hiển thị và chiều rộng. Phím tắt trên dành cho Windows.' },
    ],
    links: [{ target: 'hud', label: 'Mở Cài đặt HUD' }],
  },
  {
    label: 'Thông báo',
    lesson: 'Thông báo & Mascot',
    icon: 'bell',
    scene: 'video',
    title: 'Thông báo & linh vật pixel',
    summary: 'Khi bật thông báo trên Windows, bạn có thể nhận cảnh báo ở mức 80% và 100% hạn mức điện ngày, khi hết giờ dùng máy và khi chạm hạn mức tháng.',
    details: [
      { label: 'Tắt lời nhắc (Dismiss)', text: 'Ngừng lặp lại cảnh báo đã chọn. Vào Tiết kiệm → Thông báo WattPulse để bật lại hoặc gửi thử.' },
      { label: 'Hoãn 15 phút (Snooze)', text: 'Khi máy đang đếm ngược để Ngủ hoặc Tắt máy, chọn Hoãn 15 phút để có thêm thời gian hoặc Hủy để dừng lần này.' },
      { label: 'Mèo robot', text: 'Hoạt ảnh linh vật trên HUD tạm dừng khi bạn ẩn HUD hoặc bật giảm chuyển động. Xem thử từng cảnh trong Cài đặt → HUD.' },
    ],
    links: [
      { target: 'power', label: 'Mở tab Tiết kiệm' },
      { target: 'hud', label: 'Mở Cài đặt HUD' },
    ],
  },
] as const satisfies readonly GuideStep[];

export type GuideStatus = 'dismissed' | 'completed';
type GuideStorage = Pick<Storage, 'getItem' | 'setItem'>;
const GUIDE_KEY = 'wattpulse.usageGuide.v1';

function browserStorage(): GuideStorage | undefined {
  try {
    return typeof window === 'undefined' ? undefined : window.localStorage;
  } catch {
    return undefined;
  }
}

// Claim before opening, so even an interrupted first visit is never repeated.
// Any previous marker, including a deferred invitation from older builds, counts.
export function claimFirstGuide(
  initialMode: AppDeploymentMode | undefined,
  currentMode: AppDeploymentMode,
  storage = browserStorage(),
): boolean {
  if (!storage || initialMode !== 'unset') return false;
  if (currentMode !== 'personal' && currentMode !== 'enterprise_employee') return false;
  try {
    if (storage.getItem(GUIDE_KEY) !== null) return false;
    storage.setItem(GUIDE_KEY, 'offered');
    return true;
  } catch {
    // If persistence is unavailable, keep the guide manual-only.
    return false;
  }
}

export function rememberGuide(status: GuideStatus, storage = browserStorage()): void {
  try {
    // Closing a manual replay shouldn't downgrade an already completed guide.
    if (storage?.getItem(GUIDE_KEY) !== 'completed') storage?.setItem(GUIDE_KEY, status);
  } catch {
    // Manual replay must still work when browser storage is blocked.
  }
}
