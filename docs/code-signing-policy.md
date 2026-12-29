# Code Signing Policy — WattPulse

> **Pre-Approval Notice:** WattPulse is preparing to apply for free open-source code signing through SignPath Foundation. **No application approval or active SignPath signing is claimed.** Public Windows artifacts in `v2.2.0` (`WattPulse_2.2.0_x64-setup.exe`, `WattPulse-v2.2.0-Windows-x64-Portable.exe`) are currently **unsigned** (SHA-256 checksums are published in `SHA256SUMS.txt` for download integrity checking only, not as a cryptographic signature). Official SignPath signing and attribution will take effect only after formal acceptance by SignPath Foundation.

---

## Tiếng Việt

### Phạm vi & Giấy phép
- **Kho mã nguồn:** `https://github.com/Kazuken123/WattPulse`
- **Giấy phép dự án:** MIT License (`LICENSE`). Thông báo mã nguồn bên thứ ba và các mô-đun PawnIO (LGPL-2.1 tại `src-tauri/assets/pawnio/`, kèm `COPYING`) được liệt kê trong `THIRD_PARTY_NOTICES.md`. Trước khi ký phát hành qua SignPath, dự án khuyến nghị rà soát lại tính tương thích giấy phép của mọi mô-đun/thành phần phân phối kèm và không tuyên bố mọi thành phần bên thứ ba đều thuộc phạm vi chứng thư SignPath.
- **Tệp dự kiến ký số (chỉ áp dụng sau khi SignPath chấp thuận):** Chỉ các tệp thực thi và bộ cài Windows do chính WattPulse phát triển, được build trực tiếp từ các commit/tag phát hành trên nhánh `main` thông qua GitHub Actions (`.github/workflows/release.yml`):
  - `WattPulse_*_x64-setup.exe` (bộ cài đặt NSIS)
  - `WattPulse-*-Windows-x64-Portable.exe` (tệp thực thi độc lập)
  - Các thành phần bên thứ ba như `PawnIO_setup.exe` (do tác giả gốc ký số riêng và chỉ tải khi người dùng tự chạy script cài đặt tùy chọn) không nằm trong phạm vi ký của dự án.

### Vai trò & Kiểm soát bảo mật
- **Tác giả / Người gửi mã (Author / Committer):** `Kazuken123` (chỉ định đề xuất; áp dụng chính thức sau khi chủ sở hữu xác nhận cấu hình bảo mật tài khoản và vai trò).
- **Người phê duyệt thủ công (Manual Approver):** `Kazuken123` (đề xuất đảm nhiệm vai trò phê duyệt ký phát hành thủ công trên SignPath chỉ sau khi xác nhận bật xác thực hai yếu tố GitHub 2FA/MFA và hoàn tất chấp thuận từ SignPath Foundation).
- Mọi yêu cầu ký phát hành (khi được kích hoạt) sẽ chỉ thực hiện trên artifact build từ tag phát hành chính thức của `Kazuken123/WattPulse` và yêu cầu phê duyệt thủ công trước khi phát hành.

### Ghi nhận chính thức (Chỉ hiển thị sau khi được SignPath chấp thuận)
Sau khi hồ sơ được SignPath Foundation phê duyệt chính thức, trang tải về và README của dự án sẽ hiển thị ghi nhận theo quy định:
> Free code signing provided by [SignPath.io](https://signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

---

## English

### Scope & License
- **Repository:** `https://github.com/Kazuken123/WattPulse`
- **Project License:** MIT License (`LICENSE`). Third-party notices and bundled PawnIO modules (LGPL-2.1 under `src-tauri/assets/pawnio/` with `COPYING`) are documented in `THIRD_PARTY_NOTICES.md`. Upstream module license compatibility and third-party notices should be verified prior to signing integration; no blanket SignPath eligibility is claimed for third-party components.
- **Intended Signing Targets (effective only after SignPath approval):** Only first-party Windows binaries and installers built directly from release tags on `main` via GitHub Actions (`.github/workflows/release.yml`):
  - `WattPulse_*_x64-setup.exe` (NSIS installer)
  - `WattPulse-*-Windows-x64-Portable.exe` (standalone Windows executable)
  - Third-party installers such as `PawnIO_setup.exe` (upstream-signed by their author and fetched only by an optional user-run script) are excluded from WattPulse signing.

### Team Roles & Security Controls
- **Author / Committer:** `Kazuken123` (proposed; active upon owner confirmation of account security settings and role assignment).
- **Manual Approver:** `Kazuken123` (proposed manual release-signing approver, contingent upon owner confirmation of GitHub 2FA/MFA and formal SignPath Foundation approval).
- Signing requests (once enabled) will be restricted to tagged release builds from `Kazuken123/WattPulse` and will require manual approval.

### Required Attribution (Effective Only Upon Acceptance)
Upon formal acceptance by SignPath Foundation, the project README and release pages will display:
> Free code signing provided by [SignPath.io](https://signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).
