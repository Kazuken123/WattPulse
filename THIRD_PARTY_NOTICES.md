# Third-Party Notices

WattPulse is licensed under the [MIT License](LICENSE), except where third-party components or bundled binaries carry their own licenses as listed below.

## Bundled Hardware Telemetry Modules

### PawnIO Modules (`IntelMSR.bin`, `AMDFamily17.bin`)
- **Location:** `src-tauri/assets/pawnio/`
- **Upstream:** [namazso/PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) & [namazso/PawnIO](https://github.com/namazso/PawnIO)
- **License:** GNU Lesser General Public License v2.1 (LGPL-2.1) — full license text included at [src-tauri/assets/pawnio/COPYING](src-tauri/assets/pawnio/COPYING).
- **Usage:** `scripts/install-pawnio-thermal.ps1` optionally downloads and installs the signed official `PawnIO_setup.exe` driver from upstream GitHub Releases. The compiled PawnIO modules are loaded by `wattpulse-thermal` via IOCTL at runtime when the optional CPU temperature helper is enabled on Windows.

## Major Open-Source Libraries & Fonts

- **Tauri** (`@tauri-apps/api`, `@tauri-apps/cli`, `tauri`) — MIT / Apache-2.0
- **React & React DOM** (`react`, `react-dom`) — MIT
- **Motion** (`motion`) — MIT
- **Phosphor Icons** (`@phosphor-icons/react`) — MIT
- **Tailwind CSS** (`tailwindcss`, `@tailwindcss/vite`) — MIT
- **Be Vietnam Pro** (`@fontsource/be-vietnam-pro`) — SIL Open Font License 1.1
- **JetBrains Mono** (`@fontsource/jetbrains-mono`) — SIL Open Font License 1.1
- **Fastify & @fastify/cors** (`fastify`, `@fastify/cors`) — MIT
- **rusqlite** (with bundled SQLite) — MIT (SQLite is Public Domain)
- **windows-rs** (`windows`) — MIT / Apache-2.0

Complete dependency license trees can be inspected via `npm ls` and `cargo metadata` (or `cargo-license`).
