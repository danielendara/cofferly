# Cofferly

Cofferly is a small Windows-friendly Rust desktop app for tracking money held for kids.

Parent Coffer Story unlock (older vaults):

![Cofferly Coffer Story unlock screen](docs/screenshots/cofferly-story-unlock.png)

Unlocked wallet ledger:

![Cofferly child wallet ledger](docs/screenshots/cofferly-wallet-screen.png)

Parent settings:

![Cofferly parent settings](docs/screenshots/cofferly-settings-screen.png)

Cofferly starts with two neutral child wallets. Each wallet keeps a local ledger of deposits and deductions, similar to a handwritten allowance sheet:

- Starting balance
- Money added
- Money spent
- Description for each entry (up to 100 characters)
- Date
- Automatic running balance
- A second confirm before money-out that would drop the balance below $0
- Parent unlock with a Coffer Rotunda layout, or a Coffer Story for older vaults
- Printable ledgers
- Custom child wallet names
- Local encrypted data file

## Download

**Latest release (recommended):** [Cofferly releases on GitHub](https://github.com/danielendara/cofferly/releases/latest)

GitHub’s **Latest** release is still **v0.2.0** (verify with `gh release list`); this README tracks **main**, which is **0.4.0** and not yet tagged.

| Asset | What it is |
|-------|------------|
| `Cofferly-*-windows-x64.zip` | Portable app — unzip and run `Cofferly.exe` |
| `Cofferly-*-Setup.exe` | Windows installer (when published with the release) |

No account, no cloud — data stays on your PC as an encrypted `vault.cofferly` file.

### Build from source

```powershell
cargo build --release
# → target\release\Cofferly.exe

.\scripts\package-windows.ps1 -Version 0.4.0
# → dist\Cofferly-0.4.0-windows-x64.zip
```

## Unlocking parent mode

Cofferly opens to a lock screen so kids cannot add, remove, rename, or print entries without a parent unlocking the app first. New vaults use the Coffer Rotunda. Vaults made with a Coffer Story keep working, and upgrading them is your choice.

### Coffer Rotunda

On a first run Cofferly shows you a layout: four objects, each standing on its own pedestal. Remember which object goes where; the order does not matter. Cofferly never prints or exports the layout. At setup you can ask for a different layout up to two times before you choose one.

The layout is entered in a chamber of pedestals, or from a list with **List view**. The chamber is drawn in 3D where the graphics adapter allows it and in 2.5D elsewhere; **Settings → Coffer Rotunda → Simple view** always uses 2.5D. When unlocking, placed objects stay hidden until you hold **Space** or **Hold to peek**, for up to 5 seconds at a time.

You also get a printed **Recovery Code**. It opens the vault if you forget the layout, and Cofferly then has you learn a new one. Print it or fill in a [recovery card](docs/recovery-card.md), and store it **away from the computer**. Nothing is saved until you have entered the layout from memory and typed the code back. **The Recovery Code is printed; the Rotunda layout is never printed.**

To replace the code, choose **Settings → Coffer Rotunda → Issue a new Recovery Code**. Old backups keep the key that was in use when they were made; make a fresh backup.

> **There is no local bypass.** If both the layout and the Recovery Code are lost, the encrypted ledger **cannot be recovered**.

### Coffer Story

Older vaults open with six distinct objects chosen in order from a shuffled grid of 30. Keep the written copy or [recovery card](docs/recovery-card.md) **away from the computer**. If both the story and that copy are lost, the encrypted ledger **cannot be recovered**.

The story is also the input used to encrypt the local data file. Six ordered, distinct objects from 30 provide 427,518,000 possible sequences (about 28.7 bits). This does not protect against someone watching the objects as they are entered.

### Upgrading to the Coffer Rotunda

After a Coffer Story unlock, Cofferly offers the upgrade on a card you can dismiss with **Not now**. It stays available as **Settings → Coffer Story → Upgrade…**. A vault that still uses a parent PIN shows the **Legacy PIN** screen, and a successful PIN unlock leads to the same upgrade; **Cancel migration** goes back to the PIN screen.

- The vault file does not change until you have confirmed both the layout and the Recovery Code. Cancelling before that leaves it exactly as it was.
- Cofferly first keeps a verified copy of the old vault next to it, as `vault.pre-v4-<YYYYMMDD-HHMMSS>.cofferly`. If anything goes wrong while the new vault is written, Cofferly puts the original back; if it cannot, it tells you where the copy is.
- The copy still opens with the old Coffer Story or PIN. After you have unlocked the upgraded vault with your layout, **Settings → Coffer Rotunda** offers to remove it. Cofferly never removes it by itself.
- Old backups keep the key that was in use when they were made; make a fresh backup after upgrading.
- Versions of Cofferly from before the Coffer Rotunda cannot open a Rotunda vault.

## Child Wallets

Cofferly starts with `Child 1` and `Child 2` so the public app does not include anyone's real names.

After unlocking parent mode, open **Settings** to rename the selected wallet, update its starting balance, add another child wallet, or delete a wallet. Wallet deletion uses a confirm/cancel step and keeps at least one wallet available.

To fix a mistake, choose **Edit** on a ledger row. The entry form switches to **Correct an entry**, where you can change the amount, description, or date, or **Remove this entry** (with Undo).

Use **Remove latest entry** in Settings to delete the **newest-dated** row for the selected wallet (not necessarily the last one you added when the ledger is backdated). Settings shows a **Next to remove:** preview (date, description, amount) so you know which row will go. The app offers a short undo window before the next change.

### Weekly allowance

In **Settings**, each wallet has an optional **Weekly allowance** amount. Leave it blank to keep it off. Saving an amount turns it on, and the day you save it becomes the posting weekday (shown in Settings). That first day doesn't post; the first entry is added one week later.

Each time parent mode is unlocked, Cofferly adds one "Weekly allowance" deposit for every posting weekday you missed, dated on those weekdays, and says how many it added in the status line. It never adds future dates, and it catches up at most 8 weeks; if more were missed, the status line says how many older weeks were skipped. The entries and the date of the last one posted are saved together in the encrypted vault, so unlocking again, relaunching, or restoring a backup never adds the same week twice. If saving fails, nothing is added and the next unlock tries again.

Changing the amount only affects future weeks. Turning it off and back on starts fresh from the new day; the weeks it was off are not posted. Allowance entries can be edited or removed like any other entry. Cofferly doesn't post while it's locked or closed.

### Savings goal

In **Settings**, each wallet has an optional **Savings goal** amount. Leave it blank for no goal. When a goal is set, the wallet screen shows a progress bar next to the balance (`$45.00 of $120.00 · $75.00 to go`, or **Goal reached**). A negative balance shows an empty bar. The goal is stored in the encrypted vault with the wallet, so it is included in backup and restore. The printed ledger includes the goal line; CSV export does not.

## Printing and CSV export

Use **Print this wallet** to print the selected child's ledger, or **Print all wallets** to print every child wallet together. Each printed page shows `Printed MM/DD/YYYY` under the balance, and the browser tab title includes that date so saved copies are easy to tell apart.

Use **Export this wallet CSV** or **Export all wallets CSV** for a spreadsheet backup. Amounts are plain decimals (no `$`) so Excel, Numbers, and LibreOffice can sum them.

Cofferly writes these files in your OS temp folder and opens them. Previous Cofferly HTML and CSV temp files are cleaned up when the app starts. Nothing is uploaded.

## Back up and move to a new PC

All wallets live in one encrypted `vault.cofferly` file, so a lost or reimaged disk loses them even if you still have your key. Keep a backup somewhere else, like a USB stick or another drive.

- **Back up:** in parent mode, open **Settings → Backup → Back up vault…** and pick a folder. Cofferly saves a byte-for-byte encrypted copy named `Cofferly-backup-YYYY-MM-DD.cofferly`, reads it back to verify it, and shows **Last backup** in Settings. It never replaces an existing file without asking.
- **Restore or move:** on the new PC, choose **Restore from backup…**. It's on the first-run screen, or in **Settings → Backup** once parent mode is unlocked. Pick the `.cofferly` file and unlock it with the key that was in use when the backup was made: its Rotunda layout or Recovery Code, or its Coffer Story. Cofferly shows the wallets in the backup and asks you to confirm before replacing anything. The vault that was on this PC is kept next to it as `vault.pre-restore-<timestamp>.cofferly`.

A backup is as private as the vault: without its key it can't be opened. Old backups keep the key that was in use when they were made; if you change your key or upgrade to the Coffer Rotunda, make a fresh backup.

## Windows Installer

See [Windows Installer](docs/RELEASE.md#windows-installer) in the release checklist for CI, local Inno Setup steps, and where the setup executable is written.

## Development

Install Rust from [rustup.rs](https://rustup.rs).

Optional pre-push checks (format, clippy, tests): `git config core.hooksPath .githooks`

**Windows**

```powershell
cargo run
cargo build --release
```

**macOS / Linux**

```bash
cargo run
cargo build --release
```

On Debian/Ubuntu, install GUI packages before the first build:

```bash
sudo apt-get install -y libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev
```

The binary is `target/release/Cofferly` (or `Cofferly.exe` on Windows). There is no macOS/Linux installer yet; run the release binary from that path.

The app stores data locally as `vault.cofferly` in your operating system's Cofferly app data folder.

Data files are encrypted at rest with a key that your Rotunda layout, Recovery Code or Coffer Story unlocks (Argon2id key derivation + XChaCha20-Poly1305 authenticated encryption). This protects against casual tampering with the ledger file.

Only one running copy of Cofferly can change the vault. A second one says that Cofferly is already open and stays locked; `vault.cofferly.lock` next to the vault is how they tell. If another program, such as a sync tool, changes the vault while Cofferly has it open, Cofferly refuses to save over it and asks you to reopen the app.

Cofferly reads only its own encrypted data formats. The custom filename accurately identifies an encrypted Cofferly vault; security does not depend on hiding the filename or format.

### Upgrading from `data.json`

On the first launch after this filename change, Cofferly safely transitions an existing encrypted `data.json`:

1. If `vault.cofferly` already exists, Cofferly uses it and does not modify either file.
2. Otherwise, Cofferly validates that `data.json` has the current encrypted format.
3. It atomically creates `vault.cofferly` and verifies that every byte matches the source.
4. It keeps `data.json` untouched as a recovery backup.

After unlocking, verify every wallet and recent entry, close and reopen Cofferly, and verify the vault again. Only then should you archive or manually delete `data.json`. If verification fails, close Cofferly, move `vault.cofferly` aside, and keep the original `data.json` for recovery.

Plaintext and unsupported files are never converted or overwritten automatically.

The encryption key is derived once per unlock (envelope encryption); subsequent saves reuse a session data key so the UI does not stall on Argon2id for every transaction. Parent mode also locks automatically after a period of inactivity.

Derived keys and plaintext serialization/decryption buffers are zeroized when dropped. The app's goal is family-use privacy and tamper resistance, not absolute protection against a determined attacker who has the data file.

If `cargo` is not on PATH on Windows, add Rust's Cargo folder to PATH:

```powershell
$env:Path += ";$env:USERPROFILE\.cargo\bin"
cargo run
```

## Release Checklist

See [docs/RELEASE.md](https://github.com/danielendara/cofferly/blob/main/docs/RELEASE.md).

## Project Goals

- Simple enough for a family to use without setup
- Local-first, no accounts or cloud service required
- Easy to open source and maintain
- Friendly interface for parents and kids

## Contributing

This is a maintainer-led family app. Contributions are welcome when they fit the project goals, but all changes must go through issues or pull requests and maintainer review.

See [CONTRIBUTING.md](https://github.com/danielendara/cofferly/blob/main/CONTRIBUTING.md) before opening a pull request.

Repository protection recommendations are documented in [docs/GITHUB_SETTINGS.md](https://github.com/danielendara/cofferly/blob/main/docs/GITHUB_SETTINGS.md).

## Third-party assets

Story icons in `assets/story-icons/` are [Twemoji](https://github.com/twitter/twemoji) (CC-BY 4.0). In the Coffer Rotunda 3D chamber they are drawn on a dark disc with a teal rim and tinted amber on hover or focus (the PNG files themselves are unmodified). See [assets/story-icons/LICENSE.txt](assets/story-icons/LICENSE.txt).

## License

MIT
