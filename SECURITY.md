# Security Policy

## Supported Versions

Security updates are provided for the latest release on the `main` branch:

| Version | Supported |
|---|---|
| `2.0.x` | Yes |
| `< 2.0.0` | No |

## Reporting a Vulnerability

**Please do not report security vulnerabilities through public GitHub issues.**

If you discover a security vulnerability in WattPulse, the optional `wattpulse-thermal` Windows service, or WattPulse Enterprise Server, please report it privately using **GitHub Private Vulnerability Reporting**:

- Navigate to [Security Advisories](https://github.com/Kazuken123/WattPulse/security/advisories/new) and submit a private report.

Please include as much detail as possible:

- Affected component (`WattPulse Desktop`, `wattpulse-thermal`, `Enterprise Server`, or `Smart Plug client`)
- Steps to reproduce or proof-of-concept
- Potential impact and suggested remediation (if known)

You can expect an initial acknowledgment within 72 hours and coordinated disclosure once a fix is ready.

## Security Architecture Notes

- **Desktop App & Thermal Telemetry:** `WattPulse.exe` runs unprivileged as a standard user. The optional Windows `wattpulse-thermal` service opens `\Device\PawnIO` as `LocalSystem`, executes only bundled signed PawnIO modules (`IntelMSR.bin` / `AMDFamily17.bin`), and exposes a 64-byte read-only shared memory mapping (`Global\WattPulseCpuTempV1`) to authenticated users.
- **Enterprise Server:** Employee devices authenticate with scoped `device_token` credentials (`wp_dev_*`, stored as SHA-256 hashes) that are denied access to `/api/admin/*`. Admin accounts use Argon2id password hashing, optional RFC 6238 TOTP 2FA, brute-force lockouts, and revocable JWT sessions.
