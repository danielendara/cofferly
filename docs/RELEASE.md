# Release Checklist

Use this checklist when preparing a Cofferly release.

## Local Checks

Match what the Release workflow runs: advisory check in `.github/workflows/release.yml` lines 13–29 (`audit` on `ubuntu-latest`); Windows build at lines 31–33 (`needs: audit`) then fmt/test/Clippy (e.g. lines 62–69) before `cargo build --release`:

```powershell
cargo fmt -- --check
cargo test --locked
cargo clippy --all-targets --locked -- -D warnings
cargo audit
cargo build --release --locked
.\scripts\package-windows.ps1
```

The version defaults to the `Cargo.toml` version (the source of truth); pass `-Version x.y.z` to override it and `-SkipBuild` to skip the rebuild when `target\release\Cofferly.exe` is already fresh.

The portable zip will be created in `dist/`.

## README screenshots

Refresh README screenshots after meaningful UI changes (requires a graphical desktop):

```bash
cargo build --release
./scripts/capture-screenshots.sh
```

This runs Cofferly with `COFFERLY_CAPTURE` / `COFFERLY_DATA_DIR` (isolated vault).
`COFFERLY_DATA_DIR` is required whenever `COFFERLY_CAPTURE` is set: capture overwrites the vault, so Cofferly exits with code 2 without it. The script sets it for you. It overwrites:

- `docs/screenshots/cofferly-story-unlock.png`
- `docs/screenshots/cofferly-wallet-screen.png`
- `docs/screenshots/cofferly-settings-screen.png`


## Windows Installer

The repository includes `installer/Cofferly.iss` for Inno Setup.

### CI (preferred)

Pushing a `v*` tag runs `.github/workflows/release.yml`. Per lines 13–29 an `audit` job on `ubuntu-latest` runs the advisory check; lines 31–33 gate `windows` on `audit`. The `windows` job (workflow-level `contents: read` at line 10) runs format, test, and Clippy before the release build, then packages the portable zip and compiles the installer with Inno Setup and uploads workflow artifacts; a separate `publish` job (tag pushes only, `contents: write`) downloads those artifacts and attaches them to the GitHub Release. Starting the workflow manually via `workflow_dispatch` runs the build pipeline only (artifacts, no Release attach). The version is resolved once per run in the build job: a `v*` tag with the `v` stripped, otherwise the `Cargo.toml` version.

### Local

1. Install Inno Setup 6.
2. Build Cofferly with `cargo build --release`.
3. Compile with a version override if needed:

```powershell
& "C:\Program Files (x86)\Inno Setup 6\ISCC.exe" /DMyAppVersion=0.4.0 installer\Cofferly.iss
```

Output is written to `dist/` (`Cofferly-{version}-Setup.exe`).

## GitHub Release

1. `Cargo.toml` is the version source of truth. If the version changes, update `Cargo.toml`, `README.md`, the installer default version, and this checklist.
2. Refresh the README screenshots in `docs/screenshots/` if the UI changed.
3. Commit the release and merge to `main`.
4. Tag it, for example `v0.4.0`, and push the tag.
5. Confirm the Release workflow attached `Cofferly-*-windows-x64.zip` and `Cofferly-*-Setup.exe`.
6. After tagging, confirm GitHub Releases show the new tag and assets (`gh release view`).

## Repository Controls

Before announcing a release, review [GITHUB_SETTINGS.md](GITHUB_SETTINGS.md).

## Manual Smoke Test

Before publishing, open Cofferly and verify:

- The app launches as `Cofferly`.
- A first run offers Coffer Rotunda setup and saves nothing until the layout is entered from memory and the Recovery Code is typed back.
- Restart after setup and unlock with the same layout, then with the Recovery Code.
- A Coffer Story vault shows the upgrade card after unlock; **Not now** hides it until the next launch, and **Settings → Coffer Story → Upgrade…** stays.
- A completed upgrade opens with the new layout and Recovery Code and keeps `vault.pre-v4-<timestamp>.cofferly`; that copy is offered for removal in Settings only after a later unlock with the layout.
- A legacy v2 PIN file opens the Legacy PIN screen and migrates to the Rotunda only after both confirmations; **Cancel migration** returns to the PIN screen with the file unchanged.
- A second Cofferly started on the same data folder says it is already open and cannot unlock or save.
- The previous release opens an upgraded vault as "unsupported format" with changes disabled, and leaves the file untouched.
- Both default child wallets are visible.
- Settings opens from the top bar.
- The selected wallet can be renamed.
- The selected wallet starting balance can be changed.
- A new child wallet can be added.
- Wallet deletion asks for confirmation and keeps at least one wallet.
- Adding a deposit changes the running balance.
- Adding a deduction changes the running balance.
- Remove latest entry offers undo.
- Optional weekly allowance in Settings posts missed weeks on unlock (status line reports count; at most eight weeks per unlock).
- Optional savings goal in Settings shows progress on the wallet screen and on the printed ledger (not in CSV).
- Money-out that would leave the wallet below $0 asks for a second confirm before it is recorded.
- Entry description shows a live character count; invalid dates focus the Date field.
- With focus in the sidebar or ledger, ↑/↓ or `[`/`]` switch wallets and announce name and balance.
- Changing the Coffer Story saves and unlocks with the new story.
- A current encrypted `data.json` is copied to `vault.cofferly`, verifies successfully, and remains in place as a backup.
- When both data files exist, `vault.cofferly` takes precedence and neither file is modified during startup.
- Print this wallet opens a printable browser page.
- Print all wallets opens every wallet in one printable page.
- Printed pages show `Printed MM/DD/YYYY` under each balance, and the browser tab title includes that date.
- Export this wallet CSV and Export all wallets CSV open a local spreadsheet file (no `$` in amounts).
- Back up vault writes a verified `Cofferly-backup-YYYY-MM-DD.cofferly` and shows Last backup in Settings.
- Restore from backup accepts Rotunda and Coffer Story backups, previews wallets, confirms before replace, and keeps `vault.pre-restore-<timestamp>.cofferly`.
- The date field defaults to today; a past date is accepted; a future date is rejected.
- Remove latest entry removes the newest-dated row when the ledger is backdated.
- Settings shows the Cofferly version next to the save reminder.
- Starting-balance Save stays disabled until the opening amount actually changes.
- Parent mode shows a quiet “Locks in …” countdown in the last two minutes of inactivity.
- The first two wrong Coffer Story (or PIN) attempts do not start a cooldown; a third does.
- **Remove last** (undoes the most recent pick) and Cancel/Back work during a story change.
- Already-picked story objects are greyed out and ignored.
- Print recovery card opens a local HTML card during Rotunda setup (Recovery Code only) and during a story change.
- With three or more wallets, the selected wallet is the same after restart.
