# WattPulse Microsoft Store updates

The consumer MSIX uses package name `JustanITguy.WattPulse`, publisher `CN=5FAEC72F-39C9-4351-BF46-8558CCAABE33`, application ID `WattPulse`, and architecture `x64`. Confirm these values in Partner Center before every submission. The checked-in manifest's version is a template value. The Store build takes the version from Tauri and checks it against the version supplied by the owner from Partner Center.

Windows and Microsoft Store manage this channel's automatic updates. **Cài đặt → Hệ thống → Cập nhật WattPulse → Kiểm tra trong Microsoft Store** opens the Store's Downloads and updates page. The package uses the existing consumer-only runtime with isolated Package Family Name storage, no Enterprise enrollment or credentialed LAN plug requests, and an opt-in StartupTask. The SQLite database, WAL, SHM and backups stay within the existing package data directory across an in-place update with the same identity.

## Build and check an unsigned package

Run on Windows x64 with Rust, Node dependencies and an x64 Windows SDK containing MakeAppx. Read the last accepted x64 package version from Partner Center first. Use `0.0.0.0` when Partner Center confirms this is the first submission.

```powershell
./packaging/msix/build-msix.ps1 -PreviousStoreVersion $previousStoreVersion -OutputPath $newMsixPath
```

The script builds the renderer and the `store-msix` executable, checks aligned version files and the x64 PE version, packs with MakeAppx validation, unpacks for identity verification and compares the packaged EXE hash. It stages only the application and its logos. Existing packages at the output path are protected. The package has no driver or thermal service and uses the system Evergreen WebView2 Runtime on supported Windows versions.

## Owner submission

1. Open the existing WattPulse product in Partner Center and confirm application identity and the latest accepted package version. Choose a higher version with a final component of zero. The GitHub release version and any local prototype version cannot establish the current Store version.
2. In an authorized Windows 11 VM and a standard-user profile, test the previous Store package and the candidate package with the same identity. Exercise startup preference retention, SQLite history and backups, dashboard open and close, the native HUD, Store updates, and the Windows App Certification Kit. Use the owner's authorized test signing and distribution procedure.
3. Start an update submission under the existing Store product. Upload the validated MSIX and complete the existing listing, privacy, system requirements and reviewer notes. Explain that the Win32 tray, native HUD and dashboard use the existing `runFullTrust` capability at standard-user integrity. Set publication timing or a rollout in Partner Center.
4. Review package validation and certification, then release through Partner Center when ready. Verify that an existing Store install offers the new version through Microsoft Store and retains the previous package data.

[Publish an update in Partner Center](https://learn.microsoft.com/en-gb/windows/apps/publish/publish-your-app/msix/publish-update-to-your-app-on-store)
