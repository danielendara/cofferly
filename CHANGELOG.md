# Changelog

## Unreleased

### Features

- New vaults use the Coffer Rotunda: a layout of four objects on their own pedestals to remember, and a printed Recovery Code. (#339, #341)
- At setup you can see up to three layouts, and nothing is saved until you have entered the layout from memory and typed the Recovery Code back. (#341)
- The Recovery Code opens the vault if you forget the layout, and Cofferly then has you learn a new one. **Settings → Coffer Rotunda → Issue a new Recovery Code** replaces the code. (#337, #341)
- Unlock a Rotunda vault from a list of pedestals, with placed objects hidden until you hold **Space** or **Hold to peek**. (#340)
- On computers with a graphics adapter the Rotunda unlock screen shows the 3D chamber: click a pedestal, drag or use the arrow keys to look around. **List view** switches to the list. (#343)
- Without a usable graphics adapter, after a graphics error, or with **Settings → Coffer Rotunda → Simple view**, the chamber is drawn in 2.5D and works the same way. Switching views keeps what you have placed. (#344)
- Existing Coffer Story vaults can be upgraded to the Coffer Rotunda from a dismissible card or **Settings → Coffer Story → Upgrade…**. A legacy PIN unlock now leads to the Rotunda instead of a Coffer Story. The old vault is kept as `vault.pre-v4-<YYYYMMDD-HHMMSS>.cofferly` until you remove it in Settings, and an upgrade that fails or is cancelled leaves the vault as it was. (#342)
- Backups of Rotunda vaults can be restored with their layout or Recovery Code; Coffer Story backups still restore. (#342)
- Only one running copy of Cofferly can change the vault, and a vault changed by another program is not saved over. (#342)
- Printed ledgers say the date they were printed (`Printed MM/DD/YYYY` under each child's balance) and the page title includes it, so saved copies get distinct names. (#227)

### Fixes

- Reject amounts like `1,50` instead of saving them as $150.00; use a period for cents. (#249)
- Reject entry dates with a two- or three-digit year (e.g. `10/08/26`) instead of saving them as the year 0026. (#217)
- Roll back a new entry and keep the typed form when the vault save fails, so the ledger never shows an entry that is not on disk. (#213)
- Roll back every other vault change (wallet edits, removals, Settings changes) when the save fails, so memory always matches the file on disk. (#230)
- Remove latest entry and its Undo end any open correction first, and a correction refuses to save or remove if its row has changed underneath it. (#252)
- Switching from one correction to another keeps the half-typed new-entry draft instead of replacing it. (#253)
- The auto-filled entry date moves to the new day when the app stays open past midnight. (#254)

### Security

- Rotunda vaults encrypt the ledger with a random data key that the layout and the Recovery Code each unlock, and the stored key-derivation settings are authenticated. (#337)
- New and upgraded Rotunda vaults pick an Argon2id memory cost for your computer, from 64 to 256 MiB, and Argon2id working memory is wiped after each use. (#338, #341)
- Update `ctutils` to 0.4.5 (RUSTSEC-2026-0385, a timing leak in constant-time helpers used through argon2 and chacha20poly1305). (#260)
- `scripts/verify.sh` now runs `cargo audit`; accepted advisory ignores live in `.cargo/audit.toml`. (#241)

### Accessibility

- Name each digit field on the Legacy PIN screen for screen readers. (#342)
- Name the savings goal progress bar for screen readers (child, amount saved, goal, and amount to go). (#218)

### UX

- Locking now ends an in-progress "Correct an entry" session and drops the pending Undo, so neither survives to the next unlock. (#214)
- Settings shows which entry "Remove latest entry" will remove (date, description, amount), so backdated entries don't cause surprise removals. (#219)
- Long ledger descriptions are cut off with "…" to fit the Description column, and hovering shows the full text. (#224)
- The correction form can remove any single ledger entry, not just the latest, and the removal can be undone. (#233)

### Dependencies

- Update eframe, egui_extras, and egui_kittest to egui 0.37 together; Dependabot now groups the egui crates. (#248)

### Tests

- Headless `egui_kittest` UI harness with three driven journeys. (#243)

## 0.4.0 — 2026-10-06

### Features

- Optional per-wallet **weekly allowance** with weekday catch-up on parent unlock (at most eight missed weeks per unlock). Older vaults load unchanged (serde default).
- Optional per-wallet **savings goal** with a progress bar on the wallet screen and a line on the printed ledger. Older vaults load unchanged (serde default). CSV export is unchanged.

### Fixes

- Accept pasted negative currency amounts such as `-$5.00`. (#202)
- Refuse capture mode without an explicit `COFFERLY_DATA_DIR`, preventing accidental vault overwrite. (#205)
- Compute running balances in transaction-date order so backdated entries show correct balances. (#206)
- Clear stale backup-overwrite prompts when locking or opening Settings. (#207)
- Reject duplicate wallet names. (#208)

### UX

- Print and Export report success in the status chip, and opener failures tell the parent the file was saved and how to open it from the file manager.
- With focus in the sidebar or main ledger, ↑/↓ or `[`/`]` switch wallets and announce the child's name and balance.
- Money-out that would leave a wallet below $0 asks for a second confirm (or Cancel) before it is recorded. Deposits are unchanged.
- Entry form **Today** fills the local date. Date errors mention both MM/DD/YYYY and ISO `%Y-%m-%d`, and focus still moves to Date on failure.
- Entry description shows a live `N/100` remaining count (and an AccessKit name) while submit still enforces the 100-character maximum.
- Label filtered printouts so their reduced scope is clear. (#204)

### Docs

- `scripts/capture-screenshots.sh` refreshes the three README screenshots under `docs/screenshots/` (one `COFFERLY_CAPTURE` target per process).

### Accessibility

- Ledger amounts keep their sign in the cell and expose Money in / Money out in the AccessKit name so polarity is not color-only.
- Entry-form Money in/out uses a stronger selected fill and stroke, and AccessKit names include “selected”. Enter still submits the transaction.
- Selected wallet cards use a thicker dark stroke; keyboard focus paints a 3px ring that stays visible on both white and teal fills, without changing 1280×800 card size.
- Add accessible labels for Amount, Date, the ledger filter, and Settings inputs. (#209)
- Give story tiles a visible focus ring and AA-contrast step numbers. (#210)

### Tests

- Cover the launch-time temporary-file sweep through an injectable directory. (#203)

## 0.3.0 — 2026-09-09

CSV export, backdated entries, grouped money, and Coffer Story / Settings hardening after the 0.2.0 cut.

### Features

- CSV export for one wallet or all wallets (temp file, local open, no cloud). Amounts are unformatted decimals so spreadsheets can sum them.
- Money amounts use thousands separators (`$1,234.56`); typed input is unchanged. Pasted grouped money (`$1,234.56`) is accepted by ignoring thousands separators.
- Amount and starting-balance validation copy mentions grouped/$ examples the parser already accepts.
- Transactions can be backdated (MM/DD/YYYY, default today; future dates are rejected).
- Parent mode shows a quiet “Locks in …” countdown for the last two minutes of inactivity.
- Settings shows the Cofferly version next to the save reminder.
- Adds printable [docs/recovery-card.md](docs/recovery-card.md) template for Coffer Stories, plus an in-app **Print recovery card** action during story setup.

### Coffer Story

- First two wrong unlock attempts are free (grace), then the existing 1-to-60-minute cooldown ladder starts.
- Undo-last-pick and Cancel/Back on Coffer Story setup, change, and PIN migration.
- Already-picked objects are ignored and greyed out so a duplicate tap cannot count as a failed unlock.
- Unlock grid is exposed to screen readers.
- Story setup crypto (Argon2id) runs on a background thread so the window stays responsive.

### Security

- CSV text fields that start with `=`, `+`, `-`, `@`, tab, or CR are prefixed with `'` so spreadsheets treat them as text, not formulas.
- Recovery-card and ledger export temp files use private, random names and are deleted on lock and exit (with a launch-time sweep as backup).

### UX and accessibility

- Widens the main status chip and unlocked chrome wallet picker/sidebar to 300px so long export/unlock messages stay readable.
- Tightens left-panel vertical density for 1280×800.
- Entry-form validation failures move keyboard focus to the first invalid field.
- Renaming a wallet keeps the Settings name field filled.
- Settings starting-balance field prefills and hints the wallet's opening balance, not the running total, and Save stays disabled until the value actually changes.
- Adding or deleting a wallet from Settings resets name/starting-balance fields so Save cannot write the previous kid's prefill.
- Remove latest entry deletes the date-newest row (not last-appended), matching backdated ledgers.
- Switching wallets from the sidebar clears a pending undo from the previous wallet.
- Selected wallet is preserved across restart for families with more than two wallets.

### CI and packaging

- Multi-OS test/clippy/fmt workflow plus `cargo audit` on PRs and `main`.
- Coverage report and a line-coverage floor enforced in CI (excluding UI-only `views.rs` and screenshot `capture.rs`).
- Release workflow compiles the Inno Setup installer and attaches zip + Setup.exe to the GitHub Release.
- README: macOS/Linux `cargo run` / `cargo build --release` notes; primary Download links to GitHub Releases; recovery-card guidance and PIN→Story upgrade notes.
- Refreshes README screenshots for Coffer Story unlock, sample ledger, and Settings; removes the obsolete PIN-screen asset.
- Adds maintainer screenshot helper (`scripts/capture-screenshots.sh` + `COFFERLY_CAPTURE` env).

### Dependencies

- Bump `eframe` / `egui_extras` to 0.36.
- Bump `argon2` to 0.6 (Argon2id parameters unchanged: 64 MiB, 3 iterations, 1 lane).

## 0.2.0 — 2026-08-06

First feature release after the initial public cut: stronger parent unlock, vault file naming, and a pile of security/UX hardening.

### Security

- Replaces new-install parent PINs with generated six-object **Coffer Stories**, encrypted-envelope v3, shuffled object grids, confirmation, and legacy PIN migration.
- Escalating **1-to-60-minute UI cooldowns** after consecutive wrong unlock attempts (no permanent lockout).
- Removes plaintext and pre-Cofferly import paths. Unsupported data files stay locked and are never overwritten automatically.
- Envelope encryption: Argon2id once per unlock with a session data-key cache so saves stay responsive; unlock work runs off the UI thread.
- Local data at rest: Argon2id + XChaCha20-Poly1305; derived keys and plaintext buffers are zeroized on drop.

### Data file

- Renames the encrypted data file from `data.json` to **`vault.cofferly`**. Existing current-format files are copied atomically, verified byte-for-byte, and kept as an untouched recovery backup.

### UX and accessibility

- Settings window for wallet management, Coffer Story / PIN updates, starting balance, wallet deletion confirmation, and remove-entry undo.
- Parent mode auto-locks after 10 minutes of inactivity.
- Keyboard ergonomics: Enter submits the entry form, Esc closes Settings.
- Window geometry, selected wallet, and ledger sort order restore between launches (unlock state is never persisted).
- Status area distinguishes Info / Success / Error (color plus a non-color error prefix).
- Sidebar wallet cards expose name and balance to screen readers via AccessKit labels.
- Ledger table caches sorted rows and uses virtualized row layout.
- Printable ledgers go to the OS temp directory and are cleaned up on launch (no plaintext HTML next to the vault).
- Refreshed README screenshots and docs for the current UI and security model.
- App branding, installer, and packaging aligned under the **Cofferly** name.

### Dependencies

- Cargo lockfile refresh (including `quick-xml` advisory fix via transitive Wayland path).

## 0.1.0

- Initial desktop app, later renamed Cofferly.
- Adds two default child wallets.
- Tracks deposits, deductions, and running balances.
- Adds parent PIN unlock with first-run PIN `1234`.
- Adds child wallet renaming and adding custom child wallets.
- Adds printable ledger export for one wallet or both wallets.
- Adds Windows portable packaging script.
- Adds Inno Setup installer script.
- Adds GitHub Actions release workflow.
- Updates GitHub Actions and Rust dependencies after first Dependabot scan.
