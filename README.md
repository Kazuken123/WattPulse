<div align="center">

<img src="build/icon.png" alt="WattPulse Logo" width="84" height="84" />

# ⚡ WattPulse

**Real-time PC & Laptop Power Monitor · EVN Electricity Cost Estimator · Smart Auto-Boost · Native Floating HUD**

*Theo dõi điện năng tiêu thụ (W, kWh), tính tiền điện theo bậc thang EVN, phân tích công suất từng ứng dụng & linh kiện, và tối ưu điện năng tự động cho PC & Laptop — không cần mua thêm thiết bị đo ngoài.*

[![Release](https://img.shields.io/github/v/release/Kazuken123/WattPulse?style=flat-square&color=2363c9&label=Release)](https://github.com/Kazuken123/WattPulse/releases/latest)
[![Build & Test](https://img.shields.io/github/actions/workflow/status/Kazuken123/WattPulse/ci.yml?style=flat-square&label=CI)](https://github.com/Kazuken123/WattPulse/actions)
[![License: MIT](https://img.shields.io/badge/License-MIT-096841?style=flat-square)](LICENSE)
[![Tauri v2](https://img.shields.io/badge/Tauri_v2-Rust_+_React-1558b5?style=flat-square)](#tự-build-từ-mã-nguồn)
[![Platforms](https://img.shields.io/badge/Platforms-Windows_%7C_macOS_%7C_Linux-172439?style=flat-square)](#tải-về--cài-đặt--download)

[**⬇️ Tải bản mới nhất (Releases)**](https://github.com/Kazuken123/WattPulse/releases/latest) · [**🏢 Enterprise Edition**](enterprise/README.md) · [**📋 Changelog**](CHANGELOG.md)

</div>

---

## Giao diện trực quan · Light & Dark Mode

Thiết kế theo phong cách **Native Desktop Utility** gọn gàng, đưa 3 chỉ số quyết định (**Hạn mức hôm nay**, **Dự báo cuối kỳ**, **Ứng dụng tiêu thụ nhiều nhất lúc này**) lên ngay đầu trang cùng biểu đồ cột theo giờ/ngày/kỳ thanh toán.

| Light Mode | Dark Mode |
|---|---|
| ![WattPulse Overview Light Mode](docs/screenshots/overview-light.png) | ![WattPulse Overview Dark Mode](docs/screenshots/overview-dark.png) |

---

## Tải về & Cài đặt / Download

Tải gói cài đặt mới nhất tại [**GitHub Releases**](https://github.com/Kazuken123/WattPulse/releases/latest):

| Nền tảng / Platform | Gói tải về / Package | Ghi chú |
|---|---|---|
| **Windows 10 / 11 (PC & Laptop, x64)** | `WattPulse_*_x64-setup.exe` hoặc `WattPulse-*-Windows-x64-Portable.exe` | Đầy đủ cảm biến phần cứng + Native Win32 HUD siêu nhẹ (~35 MB RAM ở chế độ nền, 0 WebView2). |
| **macOS (Apple Silicon M1–M4 & Intel)** | `WattPulse_*_universal.dmg` | Bản Universal chạy native cả MacBook Apple Silicon lẫn Intel Mac (không cần `sudo`). |
| **Linux (PC & Laptop, x64)** | `WattPulse_*_amd64.deb` / `WattPulse_*_amd64.AppImage` | Hỗ trợ Ubuntu/Debian/Mint/Pop!_OS (`.deb`) và mọi bản phân phối khác (`.AppImage`). |

> [!NOTE]
> - **Windows:** Không cần cài thêm runtime hay phần cứng ngoài. Bản Portable chỉ cần tải `.exe` về và chạy trực tiếp.
> - **macOS:** Do bản phát hành cộng đồng chưa ký Apple Developer notarization, lần mở đầu tiên có thể nhấn chuột phải → **Open** (hoặc chạy `xattr -cr /Applications/WattPulse.app`).
> - **Linux (RAPL):** Để đọc trực tiếp bộ đếm năng lượng CPU `/sys/class/powercap/intel-rapl*` không cần `sudo` trên một số distro, có thể cấp quyền đọc cho `energy_uj` hoặc dùng số đo xả pin thực trên laptop (`/sys/class/power_supply/BAT*`).

---

## Tính năng nổi bật

### 1. Biểu đồ theo ứng dụng & danh mục
Phân tích tiêu thụ theo **Điện năng (kWh)**, **Tiền điện (₫)** hoặc **Thời gian sử dụng**, lọc nhanh tiến trình nền và nhấn vào từng danh mục để đối chiếu từng ứng dụng.

![Phân tích ứng dụng bằng biểu đồ tròn](docs/screenshots/apps-donut.png)

### 2. Chế độ nguồn thông minh, Auto-Boost & Hạn mức
4 chế độ **Tự do · Cân bằng · Tiết kiệm · Siêu tiết kiệm**, tự động bật **Auto-Boost** (Max Hz + High Performance) khi chơi game, dựng phim/render hoặc xem video toàn màn hình — và tự trả về chế độ tiết kiệm sau **4 giây** khi đóng game. Hỗ trợ đo đối chuẩn thực tế 12 giây và cảnh báo hạn mức ngày/tháng.

![Chế độ nguồn và hạn mức sử dụng](docs/screenshots/power-budget.png)

### 3. Theo dõi phần cứng PC & Pin Laptop
Phân tách rõ nguồn số liệu (**Cảm biến**, **Thông số USB**, **Ước tính**, **Ổ cắm LAN**), đường cong hiệu suất PSU 80+ cho PC Desktop và trạng thái sạc/xả pin thực tế (mW) cho Laptop.

![Chi tiết phần cứng và pin Laptop](docs/screenshots/hardware-laptop.png)

### 4. Floating HUD siêu nhẹ với Linh vật thích ứng tác vụ
Trên Windows, HUD được dựng bằng **Win32/GDI+ thuần** (0 WebView2, ~35 MB RAM ở chế độ nền), tự trong suốt khi chờ, hỗ trợ nhấp xuyên (`Alt + Click` để kéo hoặc cuộn đổi kích thước) và đổi trạng thái theo tác vụ (**Balanced · Freedom · Eco · Ultra · Game Mode · Render · Edit · Video**).

![Các trạng thái Floating HUD của WattPulse](docs/screenshots/hud-preview.png)

---

## Tóm tắt khả năng chính

- **Đo công suất & quy đổi tiền điện chính xác:** Hỗ trợ biểu giá **EVN 5 bậc (QĐ 2892)**, **EVN 6 bậc (QĐ 1279)** (cộng VAT & điện nền hộ gia đình) và **Giá cố định** (phòng trọ / văn phòng), dự báo cuối kỳ theo số ngày thực tế (`28/29/30/31` ngày).
- **Hỗ trợ PC Desktop & Laptop:** Tự nhận diện trạng thái dùng pin / cắm sạc, đọc trực tiếp công suất xả/sạc pin (mW) hoặc `SystemPowerIn` trên Apple Silicon, tránh tính trùng màn hình tích hợp.
- **Ổ cắm thông minh LAN (tùy chọn):** Hỗ trợ **Shelly Gen2/Gen3**, **TP-Link Tapo P110/P115**, **Tasmota** và **Home Assistant HTTP JSON**.
- **WattPulse Enterprise (Beta):** Chế độ doanh nghiệp tách biệt **Máy nhân viên** và **Admin Console** (Zero-Trust RAM session, Argon2id + 2FA TOTP, cấp Enrollment Key, Unenroll OTP, xuất báo cáo CSV toàn đội máy). Xem hướng dẫn tại [enterprise/README.md](enterprise/README.md).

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

## Đóng góp & Bảo mật / Contributing & Security

Mọi đóng góp mã nguồn, báo lỗi hoặc đề xuất tính năng đều được hoan nghênh!

- Hướng dẫn thiết lập môi trường và gửi Pull Request: [CONTRIBUTING.md](CONTRIBUTING.md)
- Quy tắc ứng xử cộng đồng: [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md)
- Báo cáo lỗ hổng bảo mật riêng tư: [SECURITY.md](SECURITY.md)

---

## Giấy phép / License

Phát hành theo giấy phép [MIT License](LICENSE). Thông tin giấy phép các thành phần bên thứ ba (bao gồm module PawnIO LGPL-2.1) được ghi nhận tại [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). Nếu thấy WattPulse hữu ích, hãy tặng repo một **⭐ Star** để nhiều người biết tới hơn!
