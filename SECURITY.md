# Security Policy

## Supported Versions

Cofferly is early-stage software. Security fixes target the latest released version.

## Reporting a Vulnerability

Please do not open a public issue for vulnerabilities that could expose private family data or weaken parent-mode behavior.

Report security concerns privately through [GitHub private vulnerability reporting](https://github.com/danielendara/cofferly/security/advisories/new). Do not open a public issue for those reports.

## Dependency advisories

CI runs [`cargo audit`](https://github.com/rustsec/rustsec) on every pull request and push to `main` (see `.github/workflows/ci.yml`).

- **Vulnerabilities** fail the audit job and should be fixed by updating the lockfile or direct dependencies before merge.
- **Warnings** (for example unmaintained transitive crates such as `ttf-parser` via the font stack) may remain until an upstream egui/eframe release removes them. Do not suppress real vulnerabilities to clear noise; prefer upgrading the parent crate.
- Locally: `cargo install cargo-audit --locked && cargo audit` (also part of `scripts/verify.sh`).

## Security Scope

Cofferly uses a generated key as both a family-use editing lock and the input for local data-file encryption: a Coffer Rotunda layout with a printed Recovery Code for new and upgraded vaults, or a six-object Coffer Story for older ones. It should not be treated as absolute security.

Private ledger data is stored locally on the user's machine.

### Data at rest

Ledger data is encrypted at rest with XChaCha20-Poly1305 (authenticated encryption). Keys are derived with Argon2id, using a random salt. Derived keys, Argon2id working memory and plaintext serialization/decryption buffers are zeroized after use.

**Coffer Rotunda vaults** encrypt the ledger with a random 32-byte data key. The Rotunda layout and the Recovery Code each unlock that key through their own slot in the file. The Recovery Code is printed; the Rotunda layout is never printed. Upgrading an older vault creates a fresh data key.

- Each slot stores its Argon2id parameters and salt. The parameters are authenticated, and the ledger's authentication covers the whole file header.
- New and upgraded vaults use 3 iterations, 1 lane and, chosen for the computer that sets them up, 256, 192, 128, 96 or 64 MiB of memory (256 MiB is the default).
- Cofferly rejects a file, before deriving any key, if its stored parameters are below 64 MiB, 3 iterations or 1 lane, or above 1 GiB, 10 iterations or 4 lanes.
- A layout is four distinct objects from 30 on four of 36 pedestals, in no particular order: 38,742,996,600 possibilities (about 35.2 bits). A Recovery Code holds 128 random bits.

**Coffer Story vaults** (older) derive the key from the story itself with Argon2id (64 MiB memory, 3 iterations, 1 parallelism lane), with a random salt stored alongside the ciphertext.

### Upgrades, copies and file safety

- An upgrade happens only when a parent asks for it and has confirmed both new keys. The old vault is kept as `vault.pre-v4-<timestamp>.cofferly` and still opens with the old Coffer Story or PIN until a parent removes it in Settings. Old backups keep the key that was in use when they were made; make a fresh backup after upgrading or changing a key.
- One running copy of Cofferly holds `vault.cofferly.lock` and may write. Every write first checks that the vault on disk is the one that was read.

### Unlock guessing and cooldowns

The first two wrong unlock attempts are free (a grace period for an honest misclick). After that, consecutive failures receive escalating in-app cooldowns of 1, 2, 5, 15, 30, and then 60 minutes. The delay resets after a successful unlock and never becomes a permanent lockout. It is an interface-level deterrent: restarting the app resets it, and it cannot restrict an attacker testing a copied data file offline.

For Coffer Story vaults:

Six ordered, distinct objects selected from 30 yield 427,518,000 possibilities (about 28.7 bits). Argon2id makes each guess cost CPU time and 64 MiB of memory. This remains a family-use control, not a claim of absolute security: parallel or optimized offline attacks can be faster, and shoulder surfing is a practical risk.
