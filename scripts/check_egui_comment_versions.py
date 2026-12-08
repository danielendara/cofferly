#!/usr/bin/env python3
"""Fail when a comment pins a stale egui minor version versus Cargo.toml.

Scans comment text in Cargo.toml and under src/ for ``egui 0.NN``. Matches the
direct ``egui`` dependency minor in Cargo.toml, or deliberate history notes
(since/from, or ``egui 0.NN made``-style changelog phrasing), are allowed.
"""
from __future__ import annotations

import argparse
import re
import shutil
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DEFAULT_ROOT = ROOT

CARGO_EGUI_VERSION_RE = re.compile(
    r"^egui\s*=\s*\{\s*version\s*=\s*\"(0\.\d+)",
    re.MULTILINE,
)
EGUI_VERSION_IN_TEXT_RE = re.compile(r"egui\s+(0\.\d+)", re.IGNORECASE)
# Deliberate history: "since egui 0.37", "from egui 0.37"
HISTORY_SINCE_FROM_RE = re.compile(
    r"\b(since|from)\s+egui\s+0\.\d+",
    re.IGNORECASE,
)
# Deliberate history: "egui 0.37 made the fonts opt-in"
HISTORY_MADE_RE = re.compile(
    r"egui\s+0\.\d+\s+made\b",
    re.IGNORECASE,
)

SCAN_PATHS = ("Cargo.toml", "src")


def read_egui_minor(cargo_toml: Path) -> str:
    text = cargo_toml.read_text()
    m = CARGO_EGUI_VERSION_RE.search(text)
    if not m:
        raise ValueError(f"{cargo_toml}: could not read direct egui dependency minor version")
    return m.group(1)


def is_history_note(line: str) -> bool:
    return bool(HISTORY_SINCE_FROM_RE.search(line) or HISTORY_MADE_RE.search(line))


def comment_segments_rs(line: str) -> list[str]:
    """Return comment portions of a Rust source line (// and ///)."""
    stripped = line.lstrip()
    if stripped.startswith("///") or stripped.startswith("//"):
        return [line]
    if "//" in line:
        return [line.split("//", 1)[1]]
    return []


def comment_segments_toml(line: str) -> list[str]:
    s = line.strip()
    if s.startswith("#"):
        return [line]
    return []


def scan_tree(repo_root: Path) -> list[str]:
    errors: list[str] = []
    cargo = repo_root / "Cargo.toml"
    if not cargo.is_file():
        return [f"missing {cargo}"]
    try:
        expected = read_egui_minor(cargo)
    except ValueError as exc:
        return [str(exc)]

    cargo_lines = cargo.read_text().splitlines()
    for i, line in enumerate(cargo_lines, 1):
        for seg in comment_segments_toml(line):
            errors.extend(_check_segment(seg, cargo, i, expected))

    src = repo_root / "src"
    if src.is_dir():
        for path in sorted(src.rglob("*.rs")):
            for i, line in enumerate(path.read_text().splitlines(), 1):
                for seg in comment_segments_rs(line):
                    errors.extend(_check_segment(seg, path, i, expected))
    return errors


def _check_segment(seg: str, path: Path, line_no: int, expected: str) -> list[str]:
    out: list[str] = []
    for m in EGUI_VERSION_IN_TEXT_RE.finditer(seg):
        found = m.group(1)
        rel = path
        try:
            rel = path.relative_to(ROOT)
        except ValueError:
            pass
        full_line = seg  # segment is enough for history check; use parent line context if needed
        if is_history_note(full_line):
            continue
        if found == expected:
            continue
        out.append(
            f"{rel}:{line_no}: stale egui version {found!r} in comment "
            f"(Cargo.toml has egui {expected}); "
            f"update or drop the egui version in this comment; Cargo.toml has {expected}"
        )
    return out


def run_spec(check_script: Path) -> int:
    """Build scratch trees and run this script against them (--repo-root)."""
    import subprocess

    py = sys.executable
    cases: list[tuple[str, dict[str, str], bool]] = [
        (
            "matching version in rs comment passes",
            {
                "Cargo.toml": _minimal_cargo("0.38"),
                "src/lib.rs": "// uses egui 0.38 widgets\n",
            },
            True,
        ),
        (
            "stale version in rs comment fails",
            {
                "Cargo.toml": _minimal_cargo("0.38"),
                "src/lib.rs": "/// egui 0.37 screenshot callback\n",
            },
            False,
        ),
        (
            "stale version in Cargo.toml comment fails",
            {
                "Cargo.toml": _minimal_cargo("0.38")
                + "# egui 0.37 emoji note\n",
                "src/lib.rs": "",
            },
            False,
        ),
        (
            "since egui history note passes",
            {
                "Cargo.toml": _minimal_cargo("0.38")
                + "# opt-in since egui 0.37\n",
                "src/lib.rs": "",
            },
            True,
        ),
        (
            "non-egui crate versions ignored",
            {
                "Cargo.toml": _minimal_cargo("0.38")
                + "# image 0.25 and serde 1.x\n",
                "src/lib.rs": "// chrono 0.4 only\n",
            },
            True,
        ),
    ]

    for name, files, should_pass in cases:
        tmp = Path(tempfile.mkdtemp(prefix="egui-comment-spec-"))
        try:
            for rel, body in files.items():
                p = tmp / rel
                p.parent.mkdir(parents=True, exist_ok=True)
                p.write_text(body)
            proc = subprocess.run(
                [py, str(check_script), "--repo-root", str(tmp)],
                capture_output=True,
                text=True,
            )
            if should_pass and proc.returncode != 0:
                print(f"spec FAIL {name}: expected pass, got {proc.returncode}", file=sys.stderr)
                print(proc.stderr or proc.stdout, file=sys.stderr)
                return 1
            if not should_pass and proc.returncode == 0:
                print(f"spec FAIL {name}: expected fail, got pass", file=sys.stderr)
                return 1
            if not should_pass and proc.returncode != 0:
                if "update or drop the egui version" not in (proc.stderr + proc.stdout):
                    print(
                        f"spec FAIL {name}: error must name the fix",
                        file=sys.stderr,
                    )
                    print(proc.stderr or proc.stdout, file=sys.stderr)
                    return 1
        finally:
            shutil.rmtree(tmp, ignore_errors=True)

    print("egui comment version spec OK")
    return 0


def _minimal_cargo(egui_minor: str) -> str:
    return (
        '[package]\nname = "cofferly"\nversion = "0.0.0"\nedition = "2021"\n\n'
        f'egui = {{ version = "{egui_minor}", default-features = false }}\n'
    )


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--repo-root",
        type=Path,
        default=DEFAULT_ROOT,
        help="repository root (default: parent of scripts/)",
    )
    parser.add_argument(
        "--spec",
        action="store_true",
        help="run temp-tree fixture cases for this check",
    )
    args = parser.parse_args()

    if args.spec:
        return run_spec(Path(__file__).resolve())

    errors = scan_tree(args.repo_root.resolve())
    if errors:
        for e in errors:
            print(e, file=sys.stderr)
        return 1
    print("egui comment versions OK")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())