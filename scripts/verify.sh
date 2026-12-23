#!/usr/bin/env bash
# Single local verify entrypoint (mirrors and extends GitHub Actions CI). Fails fast, in order:
# vault guard, Windows ship-manifest parity, license check, docs self-check, fmt, clippy (lint),
# cargo audit, unit tests, coverage gate, GUI smoke (capture under a virtual display).
# Usage: scripts/verify.sh
# Audit step needs network (RustSec advisory DB). Install: cargo install cargo-audit --locked
# Step 10/10 on Linux needs xkbcommon-x11 + a Vulkan ICD (lavapipe). If missing, see the verify-cofferly skill "Headless libs".
# On macOS it opens the app window for a moment (it uses the real window server).
set -euo pipefail
cd "$(dirname "$0")/.."

step() { printf '\n=== [%s] %s ===\n' "$1" "$2"; }

headless_preflight() {
  local missing=()
  local found=0
  if ldconfig -p 2>/dev/null | grep -qE 'libxkbcommon-x11\.so'; then
    found=1
  elif [[ -n "${LD_LIBRARY_PATH:-}" ]]; then
    local d
    local IFS=:
    for d in $LD_LIBRARY_PATH; do
      [[ -z "$d" ]] && continue
      if compgen -G "$d/libxkbcommon-x11.so"* >/dev/null 2>&1; then
        found=1
        break
      fi
    done
  fi
  [[ "$found" -eq 1 ]] || missing+=("libxkbcommon-x11")

  found=0
  if [[ -n "${VK_ICD_FILENAMES:-}" ]]; then
    local icd
    local IFS=:
    for icd in $VK_ICD_FILENAMES; do
      [[ -z "$icd" ]] && continue
      if [[ -f "$icd" ]]; then
        found=1
        break
      fi
    done
  elif compgen -G "/usr/share/vulkan/icd.d/"*.json >/dev/null 2>&1; then
    found=1
  fi
  [[ "$found" -eq 1 ]] || missing+=("Vulkan ICD (lavapipe / mesa-vulkan-drivers)")

  if ((${#missing[@]})); then
    local joined
    joined=$(IFS=', '; echo "${missing[*]}")
    printf 'verify preflight: missing %s for GUI smoke (step 10/10).\n' "$joined"
    echo 'Install system packages or use the headless scratch-dir workaround in'
    echo '`.cursor/skills/verify-cofferly/SKILL.md` → "Headless libs".'
    exit 1
  fi
}

if [[ "$(uname -s)" == Linux ]]; then
  step 0/10 "headless libs (libxkbcommon-x11, Vulkan ICD)"
  headless_preflight
fi

step 1/10 "vault guard"
./scripts/check-vault-paths.sh

step 2/10 "Windows ship-manifest parity"
python3 scripts/check_windows_ship_manifest.py
python3 scripts/check_windows_ship_manifest.py --fixtures

step 3/10 "license check"
python3 -m unittest scripts/check_licenses.py
python3 scripts/check_licenses.py

step 4/10 "docs self-check"
./scripts/check-docs.sh
if command -v node >/dev/null; then
  node --test scripts/pr-body-check.spec.mjs
else
  echo "node not found; skipping the PR body lint test"
fi

step 5/10 "format"
cargo fmt -- --check

step 6/10 "lint (clippy)"
cargo clippy --all-targets --locked -- -D warnings

step 7/10 "security audit (cargo audit)"
command -v cargo-audit >/dev/null || {
  echo "cargo-audit not found; install with: cargo install cargo-audit --locked"
  exit 1
}
cargo audit

step 8/10 "unit tests"
cargo test --locked

step 9/10 "coverage gate (>=74% lines, views/capture excluded)"
cargo llvm-cov --locked --fail-under-lines 74 \
  --ignore-filename-regex '(^|/)src/(views|capture)\.rs$'

step 10/10 "GUI smoke (capture story-unlock and the 3D rotunda-unlock, isolated data dirs)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
cargo build --release --locked
run=("target/release/Cofferly")
# macOS and Windows have a window server without DISPLAY/WAYLAND_DISPLAY; only Linux needs
# a virtual display when neither is set.
if [[ "$(uname -s)" == Linux && -z "${DISPLAY:-}" && -z "${WAYLAND_DISPLAY:-}" ]]; then
  command -v xvfb-run >/dev/null || { echo "no display and no xvfb-run"; exit 1; }
  run=(xvfb-run -a "${run[@]}")
fi
# `timeout` is GNU coreutils: absent on stock macOS (`gtimeout` with Homebrew coreutils).
# perl ships with macOS and gives the same hard limit.
if command -v timeout >/dev/null; then
  limit=(timeout 180)
elif command -v gtimeout >/dev/null; then
  limit=(gtimeout 180)
else
  limit=(perl -e 'alarm shift; exec @ARGV or die "exec failed: $!"' 180)
fi
mkdir -p "$tmp/data" "$tmp/out"
COFFERLY_DATA_DIR="$tmp/data" COFFERLY_CAPTURE=story-unlock COFFERLY_CAPTURE_DIR="$tmp/out" \
  "${limit[@]}" "${run[@]}"
test -s "$tmp/out/cofferly-story-unlock.png" || { echo "screenshot missing"; exit 1; }
# `wc -c` instead of `stat -c %s`: the stat flags differ between GNU and BSD.
echo "smoke OK: $(wc -c <"$tmp/out/cofferly-story-unlock.png" | tr -d ' ') byte screenshot"

# The 3D view must draw even on a software adapter; the frame time line proves it was in use.
mkdir -p "$tmp/rotunda"
COFFERLY_DATA_DIR="$tmp/rotunda" COFFERLY_CAPTURE=rotunda-unlock COFFERLY_CAPTURE_DIR="$tmp/out" \
  COFFERLY_ROTUNDA_RENDERER=gpu "${limit[@]}" "${run[@]}" 2>"$tmp/rotunda.log" ||
  { cat "$tmp/rotunda.log"; echo "3D capture failed"; exit 1; }
cat "$tmp/rotunda.log"
grep -q 'triangles: cpu' "$tmp/rotunda.log" || { echo "3D view was not in use"; exit 1; }
test -s "$tmp/out/cofferly-rotunda-unlock.png" || { echo "3D screenshot missing"; exit 1; }
echo "3D smoke OK: $(wc -c <"$tmp/out/cofferly-rotunda-unlock.png" | tr -d ' ') byte screenshot"

echo; echo "VERIFY PASSED"
