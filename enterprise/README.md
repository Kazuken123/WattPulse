# WattPulse Enterprise Server

Máy chủ quản trị tập trung cho **WattPulse Enterprise** — giám sát công suất (W), điện năng (kWh) và tiền điện (₫) của toàn bộ PC/Laptop trong công ty **không cần phần cứng đo điện**, hỗ trợ triển khai Self-Hosted trên mạng LAN nội bộ, VPS riêng hoặc Cloud.

## Mô hình bảo mật Zero-Trust

- **Tách biệt hoàn toàn token Nhân viên & Quản trị viên:**
  - Máy Nhân viên nhận `device_token` (`wp_dev_*`, lưu dạng băm SHA-256 trên server) chỉ có quyền **ghi telemetry một chiều** và đọc chính sách cho đúng thiết bị đó. Mọi truy cập vào `/api/admin/*` bằng `device_token` bị chặn cứng ở tầng server (`403 Forbidden`).
  - Tài khoản Quản trị viên (`owner` / `admin` / `viewer`) xác thực trực tiếp trên server bằng mật khẩu băm **Argon2id**, hỗ trợ **2FA TOTP (RFC 6238)**, khóa chống dò mật khẩu (**brute-force lockout**) và phiên JWT có thể thu hồi tức thì khi đăng xuất (`/api/auth/logout`).
- **Khóa chế độ Nhân viên & Phát hiện bất thường:**
  - Chính sách công ty (biểu giá điện doanh nghiệp, VAT, mức riêng tư, khóa cài đặt) do server quyết định; toàn bộ chi phí VND toàn công ty được tính ở phía server.
  - Gỡ máy nhân viên khỏi doanh nghiệp yêu cầu **Mã gỡ 1 lần (Unenroll OTP)** cấp riêng cho đúng thiết bị đó hoặc xác thực tài khoản Admin trực tiếp qua server.
  - Server tự phát hiện máy mất tín hiệu quá ngưỡng (`offline`) và hành vi lùi bộ đếm điện (`tamper_alert`), ghi đủ vào **Nhật ký kiểm toán (Audit Log)**.

## Chạy nhanh cục bộ (Development / LAN)

```bash
cd enterprise/server
npm install
npm run dev
```

Mặc định server lắng nghe tại `http://0.0.0.0:4780` và lưu dữ liệu SQLite WAL tại `enterprise/server/data/enterprise.sqlite`.

## Triển khai sản xuất bằng Docker Compose

```bash
cd enterprise
# Tạo secret ngẫu nhiên 64 ký tự và lưu vào .env
# WATTPULSE_JWT_SECRET=<your-64-char-hex-secret>
docker compose up -d --build
```

Sau khi server chạy, mở ứng dụng **WattPulse** → chọn **Doanh nghiệp (Enterprise)** → **Quản trị viên (Admin)** → nhập địa chỉ server (ví dụ `http://192.168.1.10:4780`) để khởi tạo Tổ chức & tài khoản Owner đầu tiên, tạo **Mã kích hoạt (Enrollment Key)** và cấp cho các máy Nhân viên.
