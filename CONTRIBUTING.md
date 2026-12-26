# Contributing to WattPulse

Thank you for your interest in contributing to **WattPulse**! Whether you are fixing a sensor bug on Windows/Linux/macOS, improving EVN tariff accuracy, refining the UI, or updating documentation, your contributions are welcome.

## Project Structure

- `src/` — React 19 + TypeScript + Tailwind CSS frontend and floating HUD renderer
- `src/ui/` — Shared UI component bundle (`Popover`, `Select`, `Switch`, `Modal`, `SegmentedControl`, icons, motion primitives)
- `src-tauri/` — Tauri v2 + Rust core backend, per-OS hardware telemetry adapters (`sensors/`), Win32/GDI+ floating HUD (`hud/`), EVN tariff engine, SQLite storage, and smart plug client
- `src-tauri/thermal-service/` — Standalone optional Windows LocalSystem helper service (`wattpulse-thermal`) for PawnIO CPU package temperature telemetry
- `enterprise/server/` — Fastify + SQLite Zero-Trust Enterprise control plane server
- `tests/` — Vitest unit tests for frontend models, UI bundle, and tariff logic
- `scripts/` — Build helpers and asset generators

## Prerequisites

- **Node.js** 20+ (CI uses Node 22)
- **Rust** (stable toolchain via `rustup`)
- Platform dependencies required by [Tauri v2 Prerequisites](https://v2.tauri.app/start/prerequisites/)
  - **Linux (Debian/Ubuntu):** `libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev patchelf libgtk-3-dev libssl-dev`

## Getting Started

1. Fork the repository and clone your fork:

   ```bash
   git clone https://github.com/<your-username>/WattPulse.git
   cd WattPulse
   ```

2. Install dependencies:

   ```bash
   npm ci
   npm --prefix enterprise/server ci
   ```

3. Run the application in development mode:

   ```bash
   npm run tauri:dev
   ```

## Running Tests & Checks

Before opening a pull request, please verify that all checks pass locally:

```bash
# Frontend typecheck, unit tests, and production bundle
npx tsc --noEmit
npm test
npm run build:renderer

# Rust unit tests
cargo test --manifest-path src-tauri/Cargo.toml

# Enterprise server build and tests
npm --prefix enterprise/server run build
npm --prefix enterprise/server test
```

## Pull Request Guidelines

- Keep pull requests focused on a single bug fix or feature.
- Add or update unit tests in `tests/`, `src-tauri/`, or `enterprise/server/tests/` when changing logic.
- Do not commit build artifacts, local databases, `.env` files, or editor scratch files.
- Follow existing code style and conventions in the files you modify.
- Reference any related issue in your PR description (for example, `Fixes #123`).

## Reporting Bugs & Requesting Features

- Use the [Bug Report](https://github.com/Kazuken123/WattPulse/issues/new?template=bug_report.yml) template for defects and include your OS, hardware (CPU/GPU/Laptop model), and reproduction steps.
- Use the [Feature Request](https://github.com/Kazuken123/WattPulse/issues/new?template=feature_request.yml) template for new ideas.
- For security vulnerabilities, please follow [SECURITY.md](SECURITY.md) instead of opening a public issue.

## License

By contributing to WattPulse, you agree that your contributions will be licensed under the [MIT License](LICENSE).
