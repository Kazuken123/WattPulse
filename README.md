<div align="center">

<img src="build/icon.png" alt="Logo WattPulse" width="84" height="84" />

# WattPulse

**Open-source PC power monitor and Vietnamese EVN electricity cost estimator**

Theo dõi công suất PC và laptop, ước tính tiền điện theo biểu giá EVN và xem ứng dụng nào đang dùng nhiều điện nhất.

[![Latest release](https://img.shields.io/github/v/release/Kazuken123/WattPulse?style=flat-square&label=release)](https://github.com/Kazuken123/WattPulse/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/Kazuken123/WattPulse/total?style=flat-square)](https://github.com/Kazuken123/WattPulse/releases)
[![CI](https://img.shields.io/github/actions/workflow/status/Kazuken123/WattPulse/ci.yml?branch=main&style=flat-square&label=CI)](https://github.com/Kazuken123/WattPulse/actions/workflows/ci.yml)
[![MIT License](https://img.shields.io/badge/license-MIT-096841?style=flat-square)](LICENSE)

[**Tải bộ cài Windows x64**](https://github.com/Kazuken123/WattPulse/releases/latest) · [Tất cả bản phát hành](https://github.com/Kazuken123/WattPulse/releases) · [Tính năng](#tính-năng) · [Đóng góp](#đóng-góp)

<img src="docs/screenshots/hud-pixel.gif" alt="Tám cảnh HUD WattPulse với mèo pixel tưới cây, ngủ, chơi game, dựng video, render và xem phim" width="704" />

</div>

## Tải về và bắt đầu

| Nền tảng | Gói cài đặt |
|---|---|
| Windows 10/11 x64 | [WattPulse v2.1.0 cho Windows](https://github.com/Kazuken123/WattPulse/releases/tag/v2.1.0) dùng bộ cài NSIS `_x64-setup.exe` |
| macOS (Apple Silicon và Intel) | [WattPulse v2.0.0](https://github.com/Kazuken123/WattPulse/releases/tag/v2.0.0) có `_universal.dmg` |
| Linux x64 | [WattPulse v2.0.0](https://github.com/Kazuken123/WattPulse/releases/tag/v2.0.0) có `_amd64.deb` và `_amd64.AppImage` |

1. Mở WattPulse và chọn biểu giá phù hợp trong **Cài đặt → Giá điện**.
2. Xem công suất hiện tại, điện năng theo ngày và dự báo chi phí cuối kỳ trong **Tổng quan**.
3. Vào **Cài đặt → HUD** để bật bảng nổi và xem thử từng hoạt ảnh. Trên Windows, dùng **Ctrl + Shift + W** để hiện hoặc ẩn HUD.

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

<details>
<summary>Xem bảng điều khiển sáng và tối</summary>

| Giao diện sáng | Giao diện tối |
|---|---|
| ![WattPulse Tổng quan sáng](docs/screenshots/overview-light.png) | ![WattPulse Tổng quan tối](docs/screenshots/overview-dark.png) |

</details>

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

[Nhật ký thay đổi](CHANGELOG.md) · [Tài liệu WattPulse Enterprise](enterprise/README.md)

## Đóng góp

- Gửi lỗi hoặc ý tưởng qua [GitHub Issues](https://github.com/Kazuken123/WattPulse/issues/new/choose).
- Đọc [hướng dẫn đóng góp](CONTRIBUTING.md) và [quy tắc ứng xử](CODE_OF_CONDUCT.md) trước khi gửi Pull Request.
- Gửi báo cáo bảo mật riêng tư theo [SECURITY.md](SECURITY.md).
- Nếu WattPulse hữu ích với bạn, hãy [tặng một sao hoặc chia sẻ repo](https://github.com/Kazuken123/WattPulse).

WattPulse dùng [giấy phép MIT](LICENSE). Xem [giấy phép thành phần bên thứ ba](THIRD_PARTY_NOTICES.md).
