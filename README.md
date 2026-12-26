# ⚡ WattPulse

[![Release](https://img.shields.io/github/v/release/Kazuken123/WattPulse?style=flat-square&color=2363c9)](https://github.com/Kazuken123/WattPulse/releases/latest)
[![Build & Test](https://img.shields.io/github/actions/workflow/status/Kazuken123/WattPulse/ci.yml?style=flat-square&label=CI)](https://github.com/Kazuken123/WattPulse/actions)
[![License: MIT](https://img.shields.io/badge/License-MIT-30D158?style=flat-square)](LICENSE)
[![Platforms](https://img.shields.io/badge/Platforms-Windows%20%7C%20macOS%20%7C%20Linux%20%7C%20Laptop-172439?style=flat-square)](#tải-về--cài-đặt--download)

**Theo dõi điện năng tiêu thụ (W, kWh), tính tiền điện theo bậc thang EVN, phân tích công suất từng ứng dụng & linh kiện, và tối ưu điện năng tự động cho PC & Laptop — không cần mua thêm thiết bị đo ngoài.**

*Real-time PC & Laptop power consumption monitor, electricity bill estimator, per-app & hardware energy breakdown, and smart power automation built with **Tauri v2 + Rust + React**.*

---

## Tải về & Cài đặt / Download

Tải bản cài đặt mới nhất tại trang [**GitHub Releases**](https://github.com/Kazuken123/WattPulse/releases/latest):

| Nền tảng / Platform | Gói tải về / Package | Ghi chú |
|---|---|---|
| **Windows 10 / 11 (PC & Laptop, x64)** | `WattPulse_*_x64-setup.exe` hoặc `WattPulse-*-Windows-x64-Portable.exe` | Đầy đủ cảm biến phần cứng + Native Win32 HUD siêu nhẹ (~35 MB RAM ở chế độ nền, 0 WebView2). |
| **macOS (Apple Silicon M1–M4 & Intel)** | `WattPulse_*_universal.dmg` | Bản Universal chạy native cả MacBook Apple Silicon lẫn Intel Mac (không cần `sudo`). |
| **Linux (PC & Laptop, x64)** | `WattPulse_*_amd64.deb` / `WattPulse_*_amd64.AppImage` | Hỗ trợ Ubuntu/Debian/Mint/Pop!_OS (`.deb`) và mọi bản phân phối khác (`.AppImage`). |

> [!NOTE]
> - **Windows:** Không cần cài thêm runtime hay phần cứng ngoài. Nếu dùng bản Portable, chỉ cần tải `.exe` về và chạy trực tiếp.
> - **macOS:** Do bản phát hành cộng đồng chưa ký Apple Developer notarization, lần mở đầu tiên có thể cần nhấn chuột phải → **Open** (hoặc `xattr -cr /Applications/WattPulse.app`).
> - **Linux (RAPL):** Để đọc trực tiếp bộ đếm năng lượng CPU `/sys/class/powercap/intel-rapl*` không cần quyền root trên một số distro, có thể cấp quyền đọc cho `energy_uj` hoặc dùng số đo xả pin thực trên laptop (`/sys/class/power_supply/BAT*`).

---

## Tính năng nổi bật

- **Đo công suất thực (W) & quy đổi tiền điện chính xác:**
  - Hỗ trợ biểu giá **EVN 5 bậc (QĐ 2892)**, **EVN 6 bậc (QĐ 1279)** (cộng VAT & điện nền hộ gia đình) và **Giá cố định** (phòng trọ / văn phòng).
  - Dự báo cuối kỳ theo đúng số ngày thực tế trong tháng (`28/29/30/31` ngày) và ngày bắt đầu kỳ điện tùy chỉnh.
- **Hỗ trợ cả PC Desktop lẫn Laptop:**
  - **PC Desktop:** Đường cong hiệu suất bộ nguồn 80+ theo mức tải thực + phân tách màn hình rời, ngoại vi USB/Bluetooth/tay cầm.
  - **Laptop (Windows / macOS / Linux):** Tự nhận diện trạng thái **dùng pin / cắm sạc**, đọc trực tiếp công suất xả/sạc pin (mW) hoặc `SystemPowerIn` trên Apple Silicon, tránh tính trùng màn hình tích hợp và dùng hiệu suất bộ sạc laptop thay vì nguồn ATX.
- **Phân tích theo ứng dụng & danh mục:**
  - Biểu đồ cột theo giờ / 60 phút / 7 ngày / kỳ thanh toán (chuyển đổi tức thì giữa **Điện năng kWh** và **Tiền điện ₫**).
  - Biểu đồ tròn theo danh mục (**Trò chơi**, **Trình duyệt**, **Sáng tạo & 3D**, **Lập trình & AI**, **Giao tiếp & Media**, **Hệ thống & Tiện ích**) có thể nhấn xem chi tiết từng ứng dụng và chỉnh lại danh mục thủ công.
- **4 Chế độ điện & Smart Auto-Boost:**
  - **Tự do · Cân bằng · Tiết kiệm · Siêu tiết kiệm**, tự động khôi phục hiệu năng tối đa khi chơi game / render / xem video toàn màn hình, giảm tải ứng dụng chạy nền ngốn điện và đối chuẩn tiết kiệm thực tế trong 12 giây.
- **Bảng nổi (Floating HUD) siêu nhẹ:**
  - Hiển thị góc màn hình, trong suốt khi chờ, hỗ trợ nhấp xuyên (`click-through`), trên Windows dựng bằng Win32/GDI+ thuần (~35 MB RAM, 0 tiến trình WebView2 khi đóng Dashboard xuống khay hệ thống).
- **Tùy chọn ổ cắm thông minh LAN (không bắt buộc):**
  - Nếu có sẵn ổ cắm **Shelly Gen2/Gen3**, **TP-Link Tapo P110/P115**, **Tasmota** hoặc **Home Assistant HTTP JSON**, WattPulse có thể đọc công suất thực tại ổ cắm để đối chiếu sai số.

---

## Ma trận hỗ trợ phần cứng theo Hệ điều hành

| Khả năng | Windows (PC & Laptop) | Linux (PC & Laptop — Beta) | macOS (Apple Silicon & Intel — Beta) |
|---|---|---|---|
| CPU Power | PDH RAPL/EMI thực + fallback TDP | `/sys/class/powercap/intel-rapl*` + fallback | `AppleSmartBattery` / `SystemPowerIn` + fallback |
| GPU Power | NVIDIA NVML thực + DXGI/PDH (AMD/Intel) | NVIDIA `libnvidia-ml.so.1` + AMD/Intel DRM `hwmon` | SoC Unified Power / ước tính |
| Laptop Battery & AC | `GetSystemPowerStatus` + `IOCTL_BATTERY_QUERY_STATUS` (mW) | `/sys/class/power_supply/BAT*/power_now` | `ioreg AppleSmartBattery` (mW + `SystemPowerIn`) |
| Floating HUD | Native Win32/GDI+ (0 WebView2) | Tauri floating transparent HUD | Tauri floating transparent HUD |
| Quản lý nguồn & Thông báo | Power Plans, EcoQoS, Refresh Rate, Win11 Toast, SRUM | `powerprofilesctl`, `renice`, `notify-send`, XDG Autostart | `pmset displaysleepnow`, `renice`, Notification, LaunchAgent |

---

## Tự build từ mã nguồn

Yêu cầu: **Node.js 20+**, **Rust (stable)** và thư viện hệ thống của [Tauri v2 Prerequisites](https://v2.tauri.app/start/prerequisites/).

```bash
# 1. Cài dependencies frontend
npm ci

# 2. Chạy unit tests (Frontend Vitest + Rust cargo test)
npm test
cargo test --manifest-path src-tauri/Cargo.toml

# 3. Build ứng dụng cho hệ điều hành hiện tại
npm run tauri:build
```

---

## Lộ trình phát triển / Roadmap

- [x] **v2.0.0:** Kiến trúc Tauri v2 + Rust siêu nhẹ, UI Bundle kế thừa (`src/ui/`), hỗ trợ PC & Laptop trên Windows, Linux, macOS, phát hành tự động đa nền tảng.
- [ ] **v2.1.0:** Tinh chỉnh cảm biến thực tế trên nhiều dòng laptop Linux/macOS (Wayland active window, Apple Silicon IOReport chi tiết CPU/GPU/ANE).
- [ ] **WattPulse Enterprise (Sắp ra mắt):** Phiên bản dành cho doanh nghiệp & văn phòng — quản trị viên giám sát công suất, số điện kWh và chi phí tiền điện của **toàn bộ đội máy PC/Laptop nhân viên** từ 1 bảng điều khiển tập trung (hỗ trợ cả **Self-hosted Docker LAN** và **Cloud SaaS**), không cần lắp phần cứng đo điện.

---

## Giấy phép

Phát hành theo giấy phép [MIT License](LICENSE).
