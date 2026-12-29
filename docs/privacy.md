# Chính sách quyền riêng tư / Privacy Policy — WattPulse (GitHub Release Edition)

- **Dự án / Project:** WattPulse (`https://github.com/Kazuken123/WattPulse`)
- **Người duy trì / Maintainer:** Kazuken123
- **Phạm vi / Scope:** Bản phát hành GitHub đa nền tảng (Windows NSIS/Portable, macOS Universal, Linux DEB/AppImage), bao gồm tùy chọn Enterprise Client, Smart Plug LAN và dịch vụ nhiệt độ tùy chọn `wattpulse-thermal`. Phiên bản Microsoft Store có chính sách riêng tại `docs/privacy-store.md`.

---

## Tiếng Việt

1. **Dữ liệu xử lý cục bộ trên máy:**
   - WattPulse đọc công suất/pin/nhiệt độ phần cứng, mức sử dụng CPU/GPU/RAM, tên và đường dẫn tệp thực thi ứng dụng, biểu tượng ứng dụng, trạng thái cửa sổ foreground, tiêu đề cửa sổ đang mở và tín hiệu phát media/âm thanh (không ghi âm, không đọc nội dung tài liệu) để đo/ước tính điện năng, tính tiền điện EVN và chạy tự động hóa tiết kiệm điện do người dùng cấu hình.
   - Lịch sử theo ngày (giữ tối đa **370 bản ghi ngày**), chuỗi 60 phút gần nhất, biểu tượng ứng dụng, cấu hình và cache được lưu cục bộ trong SQLite tại thư mục dữ liệu người dùng:
     - **Windows:** `%APPDATA%\wattpulse\data\wattpulse.db` (cùng các tệp WAL/SHM)
     - **macOS:** `~/Library/Application Support/wattpulse/data/wattpulse.db`
     - **Linux:** `$XDG_DATA_HOME/wattpulse/data/wattpulse.db` (hoặc `~/.local/share/wattpulse/data/wattpulse.db`)
   - Lưu trữ cục bộ dựa vào quyền cô lập tài khoản hệ điều hành; cơ sở dữ liệu SQLite **không tuyên bố mã hóa độc lập** và thông tin xác thực lưu trong cài đặt/SQLite hiện chưa được mã hóa riêng ở cấp ứng dụng.
   - Xem lịch sử trong ứng dụng, xuất CSV hoặc xóa lịch sử tại **Cài đặt → Dữ liệu** (tệp CSV đã xuất do bạn tự quản lý; thao tác xóa lịch sử không tự động xóa toàn bộ cài đặt/cache).

2. **Không có trình tự cập nhật nền (No Background Auto-Updater):**
   - Ứng dụng desktop WattPulse không tích hợp `tauri-plugin-updater` và không gửi yêu cầu kiểm tra cập nhật tự động ra internet.
   - Một script cài đặt riêng biệt, tùy chọn do người dùng tự chạy bằng quyền Administrator (`scripts/install-pawnio-thermal.ps1`), tải `PawnIO_setup.exe` đã ký số từ GitHub Releases chính thức của `namazso/PawnIO.Setup` để bật đọc nhiệt độ CPU qua `\Device\PawnIO`.

3. **Kết nối mạng tùy chọn do người dùng cấu hình:**
   - **Ổ cắm thông minh LAN (Smart Plug):** Chỉ kết nối khi bạn bật trong **Cài đặt → Thiết bị** và nhập địa chỉ IP/URL. Ứng dụng gửi yêu cầu đọc công suất tới địa chỉ bạn cấu hình; có thể gửi `username`/`password` hoặc `Authorization: Bearer` qua `http://` hoặc `https://` tùy URL bạn nhập (lưu ý: gửi thông tin xác thực qua `http://` là không mã hóa đường truyền; không gửi thông tin xác thực qua `http://`; chỉ sử dụng HTTPS cho kết nối có xác thực). Tắt kết nối bất kỳ lúc nào trong **Cài đặt → Thiết bị**.
   - **Chế độ Doanh nghiệp (Enterprise — tùy chọn):** Chỉ kích hoạt khi bạn chủ động chọn chế độ Doanh nghiệp, nhập URL máy chủ và mã kích hoạt. Khi tham gia, ứng dụng gửi metadata thiết bị (`displayName`, `hostname`, `department`, `osPlatform`, `formFactor`, `appVersion`), nhận và lưu `deviceToken` (`wp_dev_*`) dạng văn bản thường trong bảng `meta` của SQLite cục bộ, và gửi nhịp đồng bộ định kỳ (công suất, kWh ngày/tháng, trạng thái pin, `powerMode`). Gỡ thiết bị (unenroll) tại **Cài đặt → Tài khoản** (có thể yêu cầu mã OTP hoặc xác thực Quản trị viên). URL máy chủ hiện chấp nhận cả `http://` và `https://`; khuyến nghị chỉ dùng `https://` trên môi trường mạng thực tế để bảo vệ thông tin xác thực và token.

4. **Tác vụ thay đổi trạng thái nguồn & Gỡ cài đặt:**
   - Tác vụ tắt màn hình (`TriggerMonitorOff`) thực thi trực tiếp khi đạt ngưỡng không thao tác người dùng đã cấu hình (không có thông báo đếm ngược riêng trước khi tắt màn hình).
   - Tác vụ ngủ (`SetSuspendState`) và tắt máy không ép buộc (`shutdown.exe /s /t 0`) chỉ chạy khi bạn bật và có thông báo đếm ngược cho phép hủy hoặc hoãn trước khi thực thi.
   - Gỡ cài đặt bản Windows NSIS qua **Settings → Apps → Installed apps** (hoặc xóa tệp Portable) **không tự động xóa** thư mục dữ liệu và cài đặt `%APPDATA%\wattpulse\data` của bạn. Nếu đã cài dịch vụ tùy chọn `WattPulseThermal`, bạn có thể dừng và xóa dịch vụ bằng `sc.exe stop WattPulseThermal` và `sc.exe delete WattPulseThermal` với quyền Administrator.

5. **Liên hệ hỗ trợ:**
   - Gửi yêu cầu hỗ trợ hoặc báo lỗi công khai (không đăng token, mật khẩu hay dữ liệu cá nhân) tại `https://github.com/Kazuken123/WattPulse/issues`.

---

## English

1. **Local Processing, Storage Paths & Retention:**
   - WattPulse reads hardware power/battery/thermal metrics, CPU/GPU/RAM usage, application names and executable paths, app icons, foreground window state, active window titles, and media/audio playback signals (without recording audio or reading document contents) for energy/cost estimation and user-configured power automation.
   - Daily records (retained up to **370 days**), recent 60-minute series, icons, settings, and caches are stored locally in SQLite at:
     - **Windows:** `%APPDATA%\wattpulse\data\wattpulse.db` (plus WAL/SHM files)
     - **macOS:** `~/Library/Application Support/wattpulse/data/wattpulse.db`
     - **Linux:** `$XDG_DATA_HOME/wattpulse/data/wattpulse.db` (or `~/.local/share/wattpulse/data/wattpulse.db`)
   - Storage relies on OS user-account permissions; SQLite is **not independently encrypted by the app**, and stored credentials/tokens in settings or SQLite `meta` are not app-level encrypted.
   - View history, export CSV, or clear history in **Cài đặt → Dữ liệu** (Settings → Data). Exported CSVs remain under your control; clearing history does not erase all settings/caches.

2. **No Background Auto-Updater:**
   - The WattPulse desktop app has no built-in auto-updater (`tauri-plugin-updater`) and makes no automatic background update checks.
   - A separate external installer fetch is the optional, user-initiated Administrator script `scripts/install-pawnio-thermal.ps1`, which downloads the upstream-signed `PawnIO_setup.exe` from `namazso/PawnIO.Setup` GitHub Releases.

3. **Optional User-Configured Network Connections:**
   - **LAN Smart Plug:** Disabled unless enabled in **Cài đặt → Thiết bị** (Settings → Devices) with a user-supplied IP/URL. Queries only the configured address; optional `username`/`password` or `Authorization: Bearer` may be sent over `http://` or `https://` depending on your URL (sending credentials over `http://` is unencrypted in transit; use HTTPS for authenticated connections; do not send credentials via HTTP). Disable anytime in **Cài đặt → Thiết bị**.
   - **Enterprise Mode (Optional):** Inactive unless explicitly enrolled with an organization server URL and enrollment key. Transmits device metadata (`displayName`, `hostname`, `department`, `osPlatform`, `formFactor`, `appVersion`), stores `deviceToken` (`wp_dev_*`) in local SQLite `meta`, and sends periodic aggregate power/energy heartbeats. Unenroll via **Cài đặt → Tài khoản** (Settings → Account), which may require an Admin OTP or credentials. Server URLs currently allow `http://` and `https://`; `https://` is recommended to protect credentials and tokens in transit.

4. **Power Actions & Uninstall:**
   - Display-off (`TriggerMonitorOff`) runs directly when the configured idle threshold is reached without a separate pre-action countdown toast.
   - Sleep (`SetSuspendState`) and non-forced shutdown (`shutdown.exe /s /t 0`) run only when enabled and present a pre-action countdown allowing cancel or snooze.
   - Uninstalling the Windows NSIS package via **Settings → Apps → Installed apps** (or deleting the Portable executable) **does not automatically delete** `%APPDATA%\wattpulse\data` settings or history. If you installed the optional `WattPulseThermal` service, remove it as Administrator via `sc.exe stop WattPulseThermal` and `sc.exe delete WattPulseThermal`.

5. **Support:**
   - Public issues and support (do not post tokens, passwords, or personal data): `https://github.com/Kazuken123/WattPulse/issues`.
