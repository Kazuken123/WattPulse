<div align="center">

<img src="build/icon.png" alt="Logo WattPulse" width="84" height="84" />

# WattPulse

**Theo dõi điện năng và chi phí sử dụng PC mỗi ngày**

WattPulse là ứng dụng miễn phí, mã nguồn mở giúp bạn biết máy tính đang tiêu thụ bao nhiêu điện, ước tính tiền điện theo biểu giá EVN và tự động tiết kiệm điện khi không cần sử dụng máy.

[![Latest release](https://img.shields.io/github/v/release/Kazuken123/WattPulse?style=flat-square&label=release)](https://github.com/Kazuken123/WattPulse/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/Kazuken123/WattPulse/total?style=flat-square)](https://github.com/Kazuken123/WattPulse/releases)
[![CI](https://img.shields.io/github/actions/workflow/status/Kazuken123/WattPulse/ci.yml?branch=main&style=flat-square&label=CI)](https://github.com/Kazuken123/WattPulse/actions/workflows/ci.yml)
[![MIT License](https://img.shields.io/badge/license-MIT-096841?style=flat-square)](LICENSE)

[**Tải Windows x64 · v2.2.0 (.exe)**](https://github.com/Kazuken123/WattPulse/releases/download/v2.2.0/WattPulse_2.2.0_x64-setup.exe) · [Tất cả bản tải](#tải-về) · [English quick start](#english-quick-start)

<img src="docs/screenshots/hud-pixel.gif" alt="Linh vật WattPulse thay đổi hoạt ảnh theo cách bạn dùng PC" width="704" />

</div>

## WattPulse giúp bạn làm gì?

### Hiểu rõ điện năng của máy tính

Xem công suất hiện tại (W), lượng điện đã dùng (kWh) và tiền điện ước tính theo ngày hoặc kỳ thanh toán. Bạn có thể đặt hạn mức, chọn biểu giá điện sinh hoạt EVN hoặc giá cố định, rồi xem dự báo chi phí.

WattPulse còn giúp bạn tìm ra những ứng dụng và nhóm hoạt động tiêu thụ nhiều điện. Bảng đối chiếu tách phần điện của ứng dụng khỏi màn hình, hệ thống và mức tiêu thụ nền để giải thích tổng chi phí của cả máy.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/overview-dark.png" />
  <img src="docs/screenshots/overview-light.png" alt="Tổng quan WattPulse, biểu đồ điện năng, hạn mức và dự báo tiền điện" />
</picture>

*Dữ liệu minh họa · [Giao diện sáng](docs/screenshots/overview-light.png) · [Giao diện tối](docs/screenshots/overview-dark.png)*

### Tiết kiệm điện mà không gián đoạn công việc

Bạn có thể đặt thời gian tắt màn hình, ngủ và tắt máy theo cách mình sử dụng PC. Các thiết lập có thể khác nhau giữa những lúc sử dụng bình thường, chơi game hoặc có công việc chạy nền.

Trên Windows, WattPulse có thể nhận biết hoạt động phát nội dung để giữ màn hình sáng khi cần. Bạn cũng có thể tự đặt lịch giữ sáng, chẳng hạn trong thời gian đọc tài liệu. Chế độ diễn tập cho phép xem trước hành động nguồn; khi có cảnh báo đếm ngược, bạn có thể hủy hoặc hoãn.

### Theo dõi nhanh với HUD và linh vật

Bảng nổi nhỏ hiển thị thông tin điện năng khi bạn đang dùng PC, thay vì phải mở cửa sổ chính. Linh vật pixel có các hoạt ảnh khác nhau; thông báo trên Windows xuất hiện ở góc màn hình với âm báo nhẹ. Bạn có thể tùy chỉnh HUD hoặc tắt nó bất cứ lúc nào.

![Bảng chọn hoạt ảnh HUD của WattPulse](docs/screenshots/hud-settings.png)

## Tải về

Bản công khai hiện tại: **v2.2.0**.

| Nền tảng | Tải WattPulse |
|---|---|
| Windows 10/11 x64 | [Bộ cài (.exe)](https://github.com/Kazuken123/WattPulse/releases/download/v2.2.0/WattPulse_2.2.0_x64-setup.exe) · [Bản chạy trực tiếp (.exe)](https://github.com/Kazuken123/WattPulse/releases/download/v2.2.0/WattPulse-v2.2.0-Windows-x64-Portable.exe) |
| macOS (Beta) | [Universal DMG, Apple Silicon và Intel](https://github.com/Kazuken123/WattPulse/releases/download/v2.2.0/WattPulse_2.2.0_universal.dmg) |
| Linux x64 (Beta) | [Debian và Ubuntu (.deb)](https://github.com/Kazuken123/WattPulse/releases/download/v2.2.0/WattPulse_2.2.0_amd64.deb) · [AppImage](https://github.com/Kazuken123/WattPulse/releases/download/v2.2.0/WattPulse_2.2.0_amd64.AppImage) |

Khi cập nhật Windows, hãy thoát WattPulse từ khay hệ thống trước khi cài đè bản mới. Các tệp Windows hiện chưa có chữ ký số; mã [SHA-256](https://github.com/Kazuken123/WattPulse/releases/download/v2.2.0/SHA256SUMS.txt) giúp đối chiếu tệp tải về, không thay thế chữ ký số. Microsoft Store chưa có bản công khai được xác nhận.

Người dùng GitHub v2.2.0 cần tự cài một lần khi bản đầu tiên có trình cập nhật được phát hành. Sau đó, bản NSIS và AppImage đủ điều kiện có mục kiểm tra cập nhật trong **Cài đặt → Hệ thống**. [Kênh cập nhật WattPulse](docs/updater-release.md)

[Ghi chú v2.2.0](https://github.com/Kazuken123/WattPulse/releases/tag/v2.2.0) · [Các bản phát hành](https://github.com/Kazuken123/WattPulse/releases) · [Nhật ký thay đổi](CHANGELOG.md)

## Bắt đầu sử dụng

1. Mở WattPulse. Hướng dẫn ngắn tự hiện một lần cho người dùng mới; về sau có thể xem lại từng phần trong **Cài đặt → Hướng dẫn**.
2. Chọn mức giá điện tại **Cài đặt → Giá điện**. Xem mức tiêu thụ, hạn mức và chi phí dự kiến trong **Tổng quan**.
3. Xem chi tiết theo ứng dụng hoặc linh kiện, rồi tùy chỉnh các quy tắc **Tiết kiệm thông minh** theo nhu cầu.
4. Trên Windows, nhấn **Ctrl + Shift + W** để bật hoặc tắt HUD. Dùng **Alt + Click**, kéo hoặc cuộn để tương tác, di chuyển và thay đổi kích thước bảng nổi.

## Số liệu được tính như thế nào?

WattPulse sử dụng cảm biến phần cứng và mô hình ước tính công suất. Số liệu có thể khác nhau tùy cấu hình, không phải lúc nào cũng là số đo trực tiếp từ ổ điện.

Nếu dùng ổ cắm thông minh tương thích (Shelly, TP-Link Tapo, Tasmota hoặc Home Assistant), bạn có thể đọc công suất đo tại ổ điện để đối chiếu với số ước tính phần mềm.

Windows là nền tảng chính. macOS và Linux đang ở giai đoạn beta; khả năng đọc cảm biến, điều khiển nguồn và HUD có thể khác nhau. Một số tính năng còn phụ thuộc vào phần cứng và hỗ trợ của hệ điều hành.

## Phiên bản đang phát triển

Mã nguồn trên GitHub có thể mới hơn bản cài công khai. Các thay đổi như biểu đồ nhiệt độ CPU/GPU và cơ chế bảo vệ lúc máy đang xử lý công việc đã có trong nhánh chính sau v2.2.0. Biểu đồ chi tiết theo từng giờ và cải thiện độ phản hồi HUD đang được kiểm thử trong [PR #21](https://github.com/Kazuken123/WattPulse/pull/21). Những thay đổi này chưa nằm trong bộ cài v2.2.0 phía trên.

## English quick start

WattPulse is a free, open-source PC power monitor and Vietnamese electricity cost estimator. It helps you understand daily energy use, manage power and idle time, and keep a small animated HUD visible while using your PC. The app interface is in Vietnamese.

Download [v2.2.0](https://github.com/Kazuken123/WattPulse/releases/tag/v2.2.0) for Windows or try the beta builds for macOS and Linux. Windows installers are currently unsigned; checksums are provided. Open the app, follow its first-run guide, configure your electricity rate in **Cài đặt → Giá điện**, and explore usage or Smart Power settings. Press **Ctrl + Shift + W** on Windows to toggle the HUD.

Readings are hardware-dependent estimates unless measured using a compatible smart plug. The latest source may include changes not yet packaged into a public release.

## Dành cho nhà phát triển

Yêu cầu Node.js 22, Rust stable và các [thư viện cần thiết của Tauri](https://v2.tauri.app/start/prerequisites/). Xem [hướng dẫn đóng góp và kiểm thử](CONTRIBUTING.md), [WattPulse Enterprise](enterprise/README.md) và [chính sách ký số](docs/code-signing-policy.md).

```sh
npm ci
npm run verify:math
npm test
npm run build:renderer
cargo test --locked --manifest-path src-tauri/Cargo.toml
npm run tauri:build
```

## Đóng góp và quyền riêng tư

[GitHub Issues](https://github.com/Kazuken123/WattPulse/issues/new/choose) · [Chính sách quyền riêng tư](docs/privacy.md) · [Quy tắc ứng xử](CODE_OF_CONDUCT.md) · [Báo cáo bảo mật](SECURITY.md)

Vui lòng không đăng thông tin nhạy cảm về lỗ hổng bảo mật lên Issue công khai.

WattPulse sử dụng [giấy phép MIT](LICENSE). Xem [giấy phép thành phần bên thứ ba](THIRD_PARTY_NOTICES.md).
