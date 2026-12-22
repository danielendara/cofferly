# First-run Coffer Rotunda setup

## Sub-features
Show a layout, show a different one, confirm it from memory, print and confirm the Recovery Code, restore from backup.

## How to get to it (user POV)
Launch the app with no vault; the setup card appears.

## Driving it
Headless journeys: `cargo test enrollment -- --nocapture` (`src/rotunda_enroll_ui_tests.rs`). Upgrades of older vaults: `cargo test upgrade -- --nocapture` (`src/rotunda_upgrade_ui_tests.rs`). Live launch with empty `COFFERLY_DATA_DIR`, wait ~12 s, `import -window root`. Proof: screenshot shows "Set up the Coffer Rotunda" and "Show my layout".

## Gotchas
The layout is random (throwaway). Print/backup open native dialogs; not drivable headless. `COFFERLY_CAPTURE=story-setup` still draws the older "Your new Coffer Story" screen for the docs; a first run no longer shows it.
