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

Ledger data is encrypted at rest with XChaCha20-Poly1305 (authenticated encryption). The 32-byte key is derived from the canonical Coffer Story encoding using Argon2id (64 MiB memory, 3 iterations, 1 parallelism lane). The salt and nonce are random per file and stored alongside the ciphertext. Derived keys and plaintext serialization/decryption buffers are zeroized when dropped.

Rotunda vaults encrypt the ledger with a random data key. The layout and the Recovery Code each unlock that key separately through Argon2id, with the cost stored in the file. Upgrading an older vault creates a fresh data key.

### Upgrades, copies and file safety

- An upgrade happens only when a parent asks for it and has confirmed both new keys. The old vault is kept as `vault.pre-v4-<timestamp>.cofferly` and still opens with the old Coffer Story or PIN until a parent removes it in Settings. Backups made earlier also keep the key they were made with.
- One running copy of Cofferly holds `vault.cofferly.lock` and may write. Every write first checks that the vault on disk is the one that was read.

### Story guessing and cooldowns

The first two wrong unlock attempts are free (a grace period for an honest misclick). After that, consecutive failures receive escalating in-app cooldowns of 1, 2, 5, 15, 30, and then 60 minutes. The delay resets after a successful unlock and never becomes a permanent lockout. It is an interface-level deterrent: restarting the app resets it, and it cannot restrict an attacker testing a copied data file offline.

Six ordered, distinct objects selected from 30 yield 427,518,000 possibilities (about 28.7 bits). Argon2id makes each guess cost CPU time and 64 MiB of memory. This remains a family-use control, not a claim of absolute security: parallel or optimized offline attacks can be faster, and shoulder surfing is a practical risk.
