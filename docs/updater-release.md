# WattPulse update channels

GitHub v2.2.0 predates the updater. Users need one manual upgrade to the first updater-enabled stable release. Windows users run the x64 NSIS installer from the official GitHub release and confirm the GitHub source in its interactive setup. Linux users replace their old x64 AppImage and launch the new one from a writable location with AppImage mounting available. Existing settings and history continue to use the same data directories.

In **Cài đặt → Hệ thống → Cập nhật WattPulse**, users can check manually or opt into automatic checks. The first automatic attempt is eligible after 30 seconds. A background check runs at most every 12 hours per process, with quiet retries for busy periods. **Để sau** hides the current version’s dashboard notice for the session. The updater never opens the dashboard or puts a modal over another app. **Cập nhật ngay** downloads and verifies in memory. **Cài đặt và khởi động lại** is a separate action and is deferred while the workstation is busy. WattPulse flushes pending SQLite history before handing off to the installer or replacing the AppImage.

Portable, MSI, package-manager and other unknown distributions use their own installation source. NSIS silent and passive first installs do not register the GitHub channel. An installer invoked interactively by a package manager is indistinguishable from a direct launch, so the source confirmation defaults to No. A signed NSIS update keeps the existing registration. Windows also requires the registration to match the current executable and its uninstaller. Linux requires the actual x64 AppImage runtime and a matching mounted executable. Extract-and-run AppImages use manual updates. The current macOS DMG pipeline has no Developer ID signing and notarization configuration. Enable macOS only after signing, notarization and an isolated upgrade are verified.

The updater contacts the public GitHub release feed after opt-in or a manual check. A separate user action requests the public release asset. Requests carry no WattPulse user ID, settings, history, app names or Enterprise credentials. GitHub receives ordinary request metadata. Release notes are displayed as plain text. The manifest selects an exact distribution and architecture. Tauri verifies the artifact signature and its signed version before installation. WattPulse checks the signature's authenticated filename against the expected asset as part of selecting the update.

## Workload and retry behavior

Only an explicit action in the focused dashboard can start installation. The
updater checks telemetry, native power holds, the existing optional monitor and
a fresh process list under the history writer lock. It checks again after
flushing SQLite and after restoring mitigations. A missing or stale sample,
unavailable process inventory, active work or uncertain enabled monitor defers
installation. The updater never starts an agent or requires Orca. On Windows
an enabled monitor must report idle. With monitoring off, other protections
still apply. Recognized agents can wait on remote work with no measurable local
load, so an open agent process can defer an update even when it appears idle.

After saving and finishing work, close any remaining agent processes and try
**Cài đặt và khởi động lại** or **Thử cài lại** again. The verified download
stays in process memory on deferral or a recoverable launch failure. There is
no queued install, automatic retry of installation or machine reboot.

## Disposable rehearsal

Use a clean x64 Windows or Linux build worktree with the pinned dependencies
and bundling tools. Keep production signing material out of the session.
Run `npm ci`, `npm run build:renderer`, then
`node scripts/rehearse-updater.mjs` (use `npm.cmd` on Windows).
The helper uses synthetic versions 2.2.1 and 2.2.2, a fresh test-only key,
the release configuration generator and a separate Cargo target under
`tmp/ab-*`. It removes the temporary key files after reading them and passes
the disposable key only to the bundle steps. Never publish the output or use
these versions to create tags. The URLs are fixture strings only.

The ignored Rust test `updater_offline_bundles` serves the manifests and
bundles over loopback, checks both version transitions and platform names,
and verifies each artifact with Tauri. It also tries a wrong key, a one-byte
change and a same-version replay. To repeat without rebuilding, set
`WATTPULSE_TEST_BUNDLES` to the printed directory and run
`cargo test --locked --manifest-path src-tauri/Cargo.toml --features github-updater --bin wattpulse updater_offline_bundles -- --ignored`.
A separate regular test injects a live monitor transition between the user's
action and the installer callback. Neither test executes an installer.

### Required isolated desktop evidence before rollout

1. Use fresh standard-user VM snapshots with no shared profile, registry, host
   app data, synced folders or production credentials. Record the VM image,
   source revision, installer hashes and process events. Start with a clean
   official v2.2.0 install. Create recognizable synthetic settings, dated history
   and a backup. Record the data directory and database integrity and row counts.
2. Upgrade manually in place to A, confirming the GitHub source in interactive
   NSIS setup, or replacing the writable AppImage. Confirm version, identity,
   settings, history, backup hash and disabled refresh switching. Open the
   native HUD or tray dashboard and go to **Cài đặt → Hệ thống → Cập nhật WattPulse**.
3. Use an isolated test build with fixture transport confined to the lab. The
   normal binaries still require the official GitHub URLs. Do not redirect
   production traffic, relax TLS or signature checks, or publish a rehearsal.
   Test interrupted transfer, wrong key, tampering and **Để sau** before a valid B.
   Record no installer launch on each failure. Trigger a synthetic quiet hold
   after download, request install, then clear the hold. Confirm no launch until
   the next explicit click and no second download.
4. With synthetic pending history and a live WAL reader, install B. Confirm one
   installer handoff or AppImage replacement, app relaunch without OS reboot,
   B version, channel retention, native HUD, settings and all expected rows
   after reopening. Check SQLite integrity and backup hash. WAL and SHM may
   disappear after the last reader closes. Also exercise an unwritable AppImage
   destination and a recoverable launch failure. Revert snapshots after testing.
   Record Store in-place and certification checks separately per
   [the MSIX procedure](../packaging/msix/README.md).

## Production signing handoff (owner only)

Stop before generating or transferring production material. The owner must approve
the custodians, encrypted storage locations, independent reviewer and recovery
procedure. Record only their names, the public-key fingerprint, date and test
results in the release record. Never reuse a rehearsal key. This is Tauri update
trust. Authenticode and Microsoft Store signing are separate.

1. On an offline owner-controlled machine, use the reviewed lockfile's Tauri CLI
   and a new private directory on an encrypted, non-synced removable volume.
   Disable recording and shell transcripts. With the volume mounted as `X:`,
   run `npm.cmd run tauri -- signer generate -w X:\WattPulse\updater.key`.
   Use the interactive hidden password prompts with a unique nonempty random
   password from the owner's vault. Do not use `--ci`, `--force` or command-line
   passwords. Never display the private file. The matching public file is
   `updater.key.pub`. Record its SHA-256 using `Get-FileHash`.
2. Keep two independently encrypted offline copies of the key pair in separate
   physical locations. Keep password recovery separate from the media. Restore
   each backup on a clean offline machine. Compare public fingerprints and use
   the restored key to sign a harmless test file with the CLI's
   `signer sign --private-key-path X:\WattPulse\updater.key --app-version 2.2.1 payload`
   and interactive password prompt. Verify against the original public key
   with the pinned Tauri verifier, including rejection of changed bytes. Do not
   sign or distribute an installer as a recovery challenge. Stop on any mismatch.
3. In **Kazuken123/WattPulse → Settings → Environments**, create or inspect
   `github-updater-signing`. Under deployment branches and tags select **Selected
   branches and tags**, add exactly **Branch** `main`, and remove any other
   eligibility before provisioning. Require an independent maintainer reviewer,
   prevent self-review and disable administrator bypass. GitHub needs only one
   listed reviewer's approval. If protection cannot be enforced, stop. Restrict
   writes to main and review changes to workflows, build scripts and dependencies.
4. Only after approval, transfer via the owner's trusted admin session. In that
   environment add variable `WATTPULSE_UPDATER_PUBLIC_KEY` with the full encoded
   public file contents. Add **environment secrets**
   `TAURI_SIGNING_PRIVATE_KEY` (complete encrypted Tauri key contents, no path or
   extra encoding) and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` (vault password).
   Use secret fields or a vault's direct input, never chat, logs, arguments,
   repository secrets or artifacts. Check names and scope without reading back
   values. Clear any transient clipboard and unmount the media.
5. Leave the production switch and dispatch to the release coordinator. Before
   approving either signing job, verify the repository, main SHA, matching stable
   tag, reviewed workflow and public key fingerprint. Decline unexpected runs.
   If trust is lost, suspend signing, remove access and plan a manually verified
   replacement installer. Changing the embedded key alone strands existing clients.

See [Tauri update signing](https://v2.tauri.app/plugin/updater/#signing-updates)
and [GitHub environment protection](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/manage-environments).

## Owner steps for the first GitHub release

1. Complete the custody and environment checks above.
2. Set the repository variable `WATTPULSE_SIGNED_RELEASES=true` **before** tagging the first updater-enabled release. This skips automatic unsigned tag releases after rollout. Bump the stable version in the package manifests, Tauri config and Cargo lockfile. Tag the reviewed main commit and dispatch **Release** from that exact main revision with `signed_updater` enabled, the existing tag and Vietnamese plain-text `release_notes`. Only that explicit main-branch workflow path can sign.
3. Inspect the draft. It must have an NSIS installer, AppImage, their two signatures, one `latest.json` with both exact targets, the portable EXE, Debian package and DMG. Validate two successive builds with a disposable key in isolated environments before using production trust. Check clean install, interrupted download, wrong key, a changed artifact, postponement, upgrade and relaunch with test history, SQLite WAL and SHM, settings and backups. Verify that an AppImage placed on an unwritable filesystem fails with a recoverable error.
4. Add release notes and publish the approved stable draft as the latest GitHub release. Release assets are immutable for the updater contract. Keep the complete manifest and both signatures on every subsequent stable release. GitHub v2.2.0 users must still follow the one-time manual step.

[Official Tauri updater documentation](https://v2.tauri.app/plugin/updater/)
