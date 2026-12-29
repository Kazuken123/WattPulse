<div align="center">

<img src="build/icon.png" alt="Logo WattPulse" width="84" height="84" />

# WattPulse

**Open-source PC power monitor and Vietnamese EVN electricity cost estimator**

Theo dõi công suất PC và laptop, ước tính tiền điện theo biểu giá EVN, đối chiếu tiêu thụ theo ứng dụng và tự động tiết kiệm điện với linh vật HUD pixel.

[![Latest release](https://img.shields.io/github/v/release/Kazuken123/WattPulse?style=flat-square&label=release)](https://github.com/Kazuken123/WattPulse/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/Kazuken123/WattPulse/total?style=flat-square)](https://github.com/Kazuken123/WattPulse/releases)
[![CI](https://img.shields.io/github/actions/workflow/status/Kazuken123/WattPulse/ci.yml?branch=main&style=flat-square&label=CI)](https://github.com/Kazuken123/WattPulse/actions/workflows/ci.yml)
[![MIT License](https://img.shields.io/badge/license-MIT-096841?style=flat-square)](LICENSE)

[**Tải Windows x64 · v2.2.0 (.exe)**](https://github.com/Kazuken123/WattPulse/releases/download/v2.2.0/WattPulse_2.2.0_x64-setup.exe) · [macOS và Linux (Beta)](#tải-về-và-bắt-đầu) · [English quick start](#english-quick-start) · [Đóng góp](#đóng-góp)

<img src="docs/screenshots/hud-pixel.gif" alt="Tám cảnh HUD WattPulse với mèo pixel tưới cây, ngủ, chơi game, dựng video, render và xem phim" width="704" />

</div>

## Tải về và bắt đầu

| Nền tảng | Tải WattPulse v2.2.0 |
|---|---|
| Windows 10/11 x64 | [Bộ cài (.exe)](https://github.com/Kazuken123/WattPulse/releases/download/v2.2.0/WattPulse_2.2.0_x64-setup.exe) · [Bản chạy trực tiếp · Portable (.exe)](https://github.com/Kazuken123/WattPulse/releases/download/v2.2.0/WattPulse-v2.2.0-Windows-x64-Portable.exe) |
| macOS · Beta | [Universal (.dmg) cho Apple Silicon và Intel](https://github.com/Kazuken123/WattPulse/releases/download/v2.2.0/WattPulse_2.2.0_universal.dmg) |
| Linux x64 · Beta | [Debian và Ubuntu (.deb)](https://github.com/Kazuken123/WattPulse/releases/download/v2.2.0/WattPulse_2.2.0_amd64.deb) · [AppImage](https://github.com/Kazuken123/WattPulse/releases/download/v2.2.0/WattPulse_2.2.0_amd64.AppImage) |

- **Trạng thái phát hành & chữ ký số:** Các tệp Windows `v2.2.0` hiện **chưa được ký số**. Bạn có thể kiểm tra toàn vẹn tệp tải về qua [SHA256SUMS.txt](https://github.com/Kazuken123/WattPulse/releases/download/v2.2.0/SHA256SUMS.txt) (đây là mã băm đối chiếu, không phải chữ ký số). Dự án đang chuẩn bị hồ sơ ký số mã nguồn mở qua SignPath Foundation; chưa được chấp thuận hoặc cấp chứng thư. Bản Microsoft Store đang được chuẩn bị, chưa có đường dẫn tải công khai được xác nhận. Xem [Chính sách ký số (dự thảo chờ duyệt)](docs/code-signing-policy.md) và [Chính sách quyền riêng tư](docs/privacy.md).
- **Cập nhật trên Windows:** Thoát WattPulse từ khay hệ thống trước khi cài đè bản cũ.

[Ghi chú phát hành v2.2.0](https://github.com/Kazuken123/WattPulse/releases/tag/v2.2.0) · [Bản trước v2.1.0](https://github.com/Kazuken123/WattPulse/releases/tag/v2.1.0) · [Tất cả bản phát hành](https://github.com/Kazuken123/WattPulse/releases) · [Nhật ký thay đổi](CHANGELOG.md)

1. Mở WattPulse lần đầu để xem **Hướng dẫn sử dụng** tự động (chỉ mở 1 lần cho người dùng mới; người dùng cũ nâng cấp không bị gián đoạn và có thể xem lại từng bài trong **Cài đặt → Hướng dẫn**).
2. Chọn biểu giá phù hợp trong **Cài đặt → Giá điện** (EVN 5 bậc, EVN 6 bậc hoặc giá cố định).
3. Xem công suất hiện tại, hạn mức hôm nay, dự báo cuối kỳ trong **Tổng quan** và đối chiếu điện năng từng ứng dụng trong **Ứng dụng**.
4. Nhấn **Ctrl + Shift + W** trên Windows (hoặc vào **Cài đặt → HUD**) để bật/tắt bảng nổi; dùng **Alt + Click**, kéo để di chuyển và cuộn chuột để chỉnh kích thước `340–540 px`.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/overview-dark.png" />
  <img src="docs/screenshots/overview-light.png" alt="Tổng quan WattPulse với biểu đồ điện năng theo giờ, hạn mức hôm nay và dự báo chi phí cuối kỳ" />
</picture>

*Dữ liệu minh họa · [Giao diện sáng](docs/screenshots/overview-light.png) · [Giao diện tối](docs/screenshots/overview-dark.png)*

## Điểm mới trong v2.2.0 & Tính năng chính

| Nhóm tính năng | Chi tiết |
|---|---|
| **Điện năng, hạn mức & đối chiếu** | Theo dõi W, kWh và dự báo tiền điện theo EVN 5 bậc, EVN 6 bậc hoặc giá cố định. Tách rõ trạng thái **Hạn mức hôm nay** với cảnh báo phụ (`Vượt giờ dùng` / `Vượt kỳ này`), đồng thời đối chiếu minh bạch `Điện ứng dụng` + `Màn hình, hệ thống & nền` = `Tổng cả máy` trên **Ứng dụng** và **Phần cứng**. |
| **Tiết kiệm thông minh (Smart Power) & Giữ sáng** | Chuỗi tự động `Tắt màn hình → Ngủ → Tắt máy` (`1–1440` phút) với 4 hồ sơ (**Mặc định**, **Game**, **Render**, **AI**) và ghi đè theo từng ứng dụng. Nhận diện giữ sáng theo hoạt động thật trên Windows (âm thanh WASAPI, media WinRT GSMTC, trình chiếu hoặc giải mã video GPU không phải game, lọc nhiễu tay cầm XInput), giữ sáng một lần (`30 phút / 1 giờ / 2 giờ / tùy chỉnh`) và lịch tuần qua đêm. |
| **An toàn nguồn điện & Dry-run** | Hỗ trợ chế độ diễn tập **Dry-run** (không thực thi lệnh nguồn thật), hộp thoại đếm ngược với nút **Hủy / Hoãn 15 phút**, và cảnh báo rõ giới hạn phần cứng khi máy dùng Modern Standby (`S0ix`) hoặc không hỗ trợ hẹn giờ đánh thức (`Wake Timers`). |
| **HUD pixel tách biệt** | Mascot chuyển giữa 8 hoạt ảnh theo chế độ và tác vụ đang chạy. Trên Windows, HUD chạy bằng Win32/GDI+ tách khỏi cửa sổ chính (không cướp tiêu điểm, dừng hoạt ảnh khi ẩn HUD hoặc bật giảm chuyển động). |
| **Thông báo góc màn hình & Âm thanh êm** | Thông báo từ linh vật mèo pixel ló nửa thân ở góc dưới-phải màn hình, đi kèm âm báo PCM tổng hợp nhẹ nhàng và giữ nguyên chế độ tôn trọng giảm chuyển động. |
| **Hướng dẫn trong ứng dụng** | Hướng dẫn tương tác gồm 5 phần ngắn gọn (Tổng quan, Ứng dụng & Phần cứng, Tiết kiệm thông minh, HUD, Thông báo) mở một lần khi bắt đầu và mở lại theo từng mục tại **Cài đặt → Hướng dẫn**. |
| **Ổ cắm thông minh LAN** | Đọc công suất đo thực tế tại ổ điện từ thiết bị tương thích (Shelly, TP-Link Tapo, Tasmota, Home Assistant) để phân biệt số đo tại ổ với ước tính phần mềm. |

![Bảng chọn tám hoạt ảnh trong Cài đặt HUD WattPulse](docs/screenshots/hud-settings.png)

## Nguồn số liệu & Khả năng theo nền tảng

Giao diện ứng dụng sử dụng **tiếng Việt**. WattPulse ước tính điện năng từ cảm biến phần cứng có sẵn trên máy hoặc đọc công suất đo trực tiếp nếu có ổ cắm thông minh tương thích.

| Khả năng | Windows | Linux (Beta) | macOS (Beta) |
|---|---|---|---|
| CPU | PDH, RAPL hoặc EMI (tùy phần cứng) | RAPL (nếu có) | AppleSmartBattery hoặc SystemPowerIn (nếu có) |
| GPU | NVIDIA NVML, DXGI hoặc PDH | NVIDIA NVML hoặc AMD/Intel DRM | Công suất hợp nhất SoC hoặc ước tính |
| Pin và sạc | GetSystemPowerStatus và IOCTL pin | `/sys/class/power_supply` | AppleSmartBattery |
| HUD | Win32/GDI+ gốc (`Ctrl + Shift + W`, `Alt + Click`) | Tauri WebView (Beta) | Tauri WebView (Beta) |
| Thông báo linh vật & Giữ sáng nâng cao | Native góc màn hình, WASAPI/GSMTC/XInput | Thông báo chuẩn | Thông báo chuẩn |

## Trạng thái các nhánh đang phát triển (chưa phát hành)

- Bản công khai hiện tại là **`v2.2.0`** từ nhánh `main` (chỉ có các gói ở mục tải về phía trên).
- Nhánh cô lập `feat/signpath-security-hardening` (chưa hợp nhất vào `main` và **chưa phát hành thành binary công khai**) đang thử nghiệm tăng cường bảo mật lưu trữ bí mật bằng keyring gốc của hệ điều hành (Windows DPAPI, macOS `Security.framework` Keychain, Linux Secret Service qua D-Bus) và đã đạt [4/4 job CI](https://github.com/Kazuken123/WattPulse/actions/runs/52472996433) kiểm thử kho thông tin xác thực của hệ điều hành; chưa thực hiện kiểm thử tương tác giao diện desktop trực tiếp trên bản build từ nhánh này.

## Build từ mã nguồn & Kiểm chứng toán học

Yêu cầu **Node.js 22**, **Rust stable** và các [thư viện cần thiết của Tauri v2](https://v2.tauri.app/start/prerequisites/).

```sh
npm ci
npm run verify:math
npm test
npm run build:renderer
cargo test --locked --manifest-path src-tauri/Cargo.toml
npm run tauri:build
```

`npm run verify:math` chạy bắt buộc 3 lớp kiểm chứng (chứng minh hình thức `Z3 SMT`, kiểm thử tính chất `fast-check`, và đối chiếu Rust ↔ TypeScript). Xem thêm [Tài liệu WattPulse Enterprise](enterprise/README.md).

## English quick start

WattPulse is a Vietnamese-interface PC/laptop power monitor and EVN electricity cost estimator, with hardware/app energy reconciliation, Smart Power & Keep-Awake automation profiles, an interactive first-run & Settings usage guide, a native Windows Win32/GDI+ pixel HUD, and corner mascot notices with soft synthesized audio.

1. [Download WattPulse v2.2.0](#tải-về-và-bắt-đầu) for Windows x64, macOS (Beta) or Linux x64 (Beta). Windows binaries are currently **unsigned** (verify downloads with [SHA256SUMS.txt](https://github.com/Kazuken123/WattPulse/releases/download/v2.2.0/SHA256SUMS.txt); SignPath Foundation open-source signing application is still being prepared and is neither submitted nor approved). A Microsoft Store edition is in preparation; public availability has not been confirmed. See [Privacy Policy](docs/privacy.md) and [Code Signing Policy](docs/code-signing-policy.md).
2. On first dashboard open, an interactive Vietnamese walkthrough appears once (existing users upgrading are not interrupted, and individual lessons remain available under **Cài đặt → Hướng dẫn**).
3. Configure EVN 5-tier, 6-tier, or fixed rates in **Cài đặt → Giá điện**, inspect reconciled app/hardware consumption under **Ứng dụng** and **Phần cứng**, and configure **Smart Power** schedules or **Dry-run** safety checks.
4. On Windows, toggle the floating HUD with **Ctrl + Shift + W**, drag or **Alt + Click** to interact, and scroll to resize (`340–540 px`). macOS and Linux builds are Beta and use a Tauri WebView HUD.

[Report an issue](https://github.com/Kazuken123/WattPulse/issues/new/choose) · [Contributing guide](CONTRIBUTING.md)

## Đóng góp

- Báo lỗi hoặc đề xuất qua [GitHub Issues](https://github.com/Kazuken123/WattPulse/issues/new/choose).
- Đọc [hướng dẫn đóng góp](CONTRIBUTING.md) và [quy tắc ứng xử](CODE_OF_CONDUCT.md) trước khi gửi Pull Request.
- **Báo cáo bảo mật:** Tính năng *GitHub Private Vulnerability Reporting* hiện đang tắt trên repository này. Vui lòng xem [SECURITY.md](SECURITY.md) để biết thông tin phiên bản hỗ trợ và kiến trúc bảo mật, và **không** đăng chi tiết lỗ hổng nhạy cảm lên Issue công khai.
- Nếu WattPulse hữu ích với bạn, hãy [tặng một sao hoặc chia sẻ repo](https://github.com/Kazuken123/WattPulse).

WattPulse dùng [giấy phép MIT](LICENSE). Xem [giấy phép thành phần bên thứ ba](THIRD_PARTY_NOTICES.md).
