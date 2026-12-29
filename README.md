<div align="center">

<img src="build/icon.png" alt="Logo WattPulse" width="84" height="84" />

# WattPulse

**Open-source PC power monitor and Vietnamese EVN electricity cost estimator**

Theo dõi công suất PC và laptop, ước tính tiền điện theo biểu giá EVN và xem ứng dụng nào đang dùng nhiều điện nhất.

[![Latest release](https://img.shields.io/github/v/release/Kazuken123/WattPulse?style=flat-square&label=release)](https://github.com/Kazuken123/WattPulse/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/Kazuken123/WattPulse/total?style=flat-square)](https://github.com/Kazuken123/WattPulse/releases)
[![CI](https://img.shields.io/github/actions/workflow/status/Kazuken123/WattPulse/ci.yml?branch=main&style=flat-square&label=CI)](https://github.com/Kazuken123/WattPulse/actions/workflows/ci.yml)
[![MIT License](https://img.shields.io/badge/license-MIT-096841?style=flat-square)](LICENSE)

[**Tải Windows x64 (.exe)**](https://github.com/Kazuken123/WattPulse/releases/download/v2.2.0/WattPulse_2.2.0_x64-setup.exe) · [macOS và Linux](#tải-về-và-bắt-đầu) · [English quick start](#english-quick-start) · [Đóng góp](#đóng-góp)

<img src="docs/screenshots/hud-pixel.gif" alt="Tám cảnh HUD WattPulse với mèo pixel tưới cây, ngủ, chơi game, dựng video, render và xem phim" width="704" />

</div>

## Tải về và bắt đầu

| Nền tảng | Tải WattPulse v2.2.0 |
|---|---|
| Windows 10/11 x64 | [Bộ cài (.exe)](https://github.com/Kazuken123/WattPulse/releases/download/v2.2.0/WattPulse_2.2.0_x64-setup.exe) · [Bản chạy trực tiếp](https://github.com/Kazuken123/WattPulse/releases/download/v2.2.0/WattPulse-v2.2.0-Windows-x64-Portable.exe) |
| macOS · Beta | [Universal (.dmg) cho Apple Silicon và Intel](https://github.com/Kazuken123/WattPulse/releases/download/v2.2.0/WattPulse_2.2.0_universal.dmg) |
| Linux x64 · Beta | [Debian và Ubuntu (.deb)](https://github.com/Kazuken123/WattPulse/releases/download/v2.2.0/WattPulse_2.2.0_amd64.deb) · [AppImage](https://github.com/Kazuken123/WattPulse/releases/download/v2.2.0/WattPulse_2.2.0_amd64.AppImage) |

Các tệp Windows `v2.2.0` hiện **chưa được ký số**. Bạn có thể đối chiếu mã băm toàn vẹn tệp trong [SHA256SUMS.txt](https://github.com/Kazuken123/WattPulse/releases/download/v2.2.0/SHA256SUMS.txt) (đây là mã kiểm tra toàn vẹn, không phải chữ ký số). Dự án đang chuẩn bị hồ sơ đề nghị ký số mã nguồn mở miễn phí qua SignPath Foundation (chưa nộp hoặc được duyệt; chưa được cấp chứng thư). Xem thêm [Chính sách ký số (dự thảo chờ duyệt)](docs/code-signing-policy.md) và [Chính sách quyền riêng tư](docs/privacy.md).

[Ghi chú v2.2.0](https://github.com/Kazuken123/WattPulse/releases/tag/v2.2.0) · [Bản trước v2.1.0](https://github.com/Kazuken123/WattPulse/releases/tag/v2.1.0) · [Tất cả bản phát hành](https://github.com/Kazuken123/WattPulse/releases) · [Nhật ký thay đổi](CHANGELOG.md)

1. Mở WattPulse và chọn biểu giá phù hợp trong **Cài đặt → Giá điện**.
2. Xem công suất hiện tại, điện năng theo ngày và dự báo chi phí cuối kỳ trong **Tổng quan**.
3. Vào **Cài đặt → HUD** để bật bảng nổi và xem thử từng hoạt ảnh. Trên Windows, dùng **Ctrl + Shift + W** để hiện hoặc ẩn HUD.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/overview-dark.png" />
  <img src="docs/screenshots/overview-light.png" alt="Tổng quan WattPulse với biểu đồ điện năng theo giờ, hạn mức hôm nay và dự báo chi phí cuối kỳ" />
</picture>

*Dữ liệu minh họa · [Giao diện sáng](docs/screenshots/overview-light.png) · [Giao diện tối](docs/screenshots/overview-dark.png)*

## Tính năng

| Công cụ | Bạn có thể làm gì |
|---|---|
| **Điện năng và tiền điện** | Theo dõi W, kWh và xu hướng sử dụng. Tính chi phí theo EVN 5 bậc, EVN 6 bậc hoặc giá cố định. |
| **Phân tích thiết bị và ứng dụng** | Xem mức tiêu thụ ước tính theo ứng dụng, danh mục và phần cứng. Kiểm tra trạng thái pin, sạc và các nguồn số liệu có sẵn. |
| **HUD pixel** | Mascot chuyển giữa 8 hoạt ảnh và lặp theo chế độ đang dùng. Khi hết xem thử, HUD tự quay về hoạt ảnh hiện tại. |
| **Chế độ nguồn và Auto-Boost** | Chọn Tự do, Cân bằng, Tiết kiệm hoặc Siêu tiết kiệm. Auto-Boost hỗ trợ tác vụ game, render và xem video toàn màn hình theo thiết lập. |
| **Ổ cắm thông minh LAN** | Dùng số đo từ thiết bị tương thích của Shelly, TP-Link Tapo, Tasmota hoặc Home Assistant. |

Trên Windows, HUD dùng Win32/GDI+ và chỉ cập nhật vùng mascot giữa các lần vẽ dữ liệu. Hoạt ảnh dừng khi ẩn HUD hoặc khi hệ điều hành bật giảm chuyển động.

![Bảng chọn tám hoạt ảnh trong Cài đặt HUD WattPulse](docs/screenshots/hud-settings.png)

## Nguồn số liệu theo nền tảng

WattPulse ước tính điện năng và chi phí từ cảm biến mà máy cung cấp và mô hình phần cứng. Bạn có thể dùng ổ cắm thông minh tương thích để lấy công suất đo tại ổ điện.

| Khả năng | Windows | Linux (Beta) | macOS (Beta) |
|---|---|---|---|
| CPU | PDH, RAPL hoặc EMI nếu có | RAPL nếu có | AppleSmartBattery hoặc SystemPowerIn nếu có |
| GPU | NVIDIA NVML, DXGI hoặc PDH | NVIDIA NVML hoặc AMD/Intel DRM | Công suất hợp nhất của SoC hoặc ước tính |
| Pin và sạc | GetSystemPowerStatus và IOCTL pin | `/sys/class/power_supply` | AppleSmartBattery |
| HUD | Win32/GDI+ | Tauri WebView | Tauri WebView |

## Build từ mã nguồn

Dùng **Node.js 22**, **Rust stable** và các [thư viện cần thiết của Tauri v2](https://v2.tauri.app/start/prerequisites/).

```sh
npm ci
npm test
npm run build:renderer
cargo test --locked --manifest-path src-tauri/Cargo.toml
npm run tauri:build
```

[Tài liệu WattPulse Enterprise](enterprise/README.md)

## English quick start

WattPulse estimates PC and laptop power use in watts, tracks energy in kWh and forecasts electricity costs in Vietnamese đồng. Hardware sensors vary by device. A compatible smart plug can provide readings at the wall.

1. [Download WattPulse](#tải-về-và-bắt-đầu) for Windows x64, macOS (beta) or Linux x64 (beta). The `v2.2.0` Windows binaries are currently unsigned (free open-source signing via SignPath Foundation is planned; not yet approved). See [Privacy Policy](docs/privacy.md) and [Code Signing Policy](docs/code-signing-policy.md). The app interface is in Vietnamese.
2. Open **Cài đặt → Giá điện** (Settings → Electricity rates). Choose a tiered EVN tariff or **Giá cố định** for a flat rate in ₫/kWh.
3. Check **Tổng quan** (Overview) for daily energy use and **Ứng dụng** (Apps) for estimated usage by app.
4. Open **Cài đặt → HUD** to enable the floating monitor. Each preview lasts 10 seconds, then the pixel mascot resumes the animation for your current activity. On Windows, **Ctrl + Shift + W** toggles the HUD.

[Report an issue](https://github.com/Kazuken123/WattPulse/issues/new/choose) · [Contributing guide](CONTRIBUTING.md)

## Đóng góp

- Gửi lỗi hoặc ý tưởng qua [GitHub Issues](https://github.com/Kazuken123/WattPulse/issues/new/choose).
- Đọc [hướng dẫn đóng góp](CONTRIBUTING.md) và [quy tắc ứng xử](CODE_OF_CONDUCT.md) trước khi gửi Pull Request.
- Gửi báo cáo bảo mật riêng tư theo [SECURITY.md](SECURITY.md).
- Nếu WattPulse hữu ích với bạn, hãy [tặng một sao hoặc chia sẻ repo](https://github.com/Kazuken123/WattPulse).

WattPulse dùng [giấy phép MIT](LICENSE). Xem [giấy phép thành phần bên thứ ba](THIRD_PARTY_NOTICES.md).
