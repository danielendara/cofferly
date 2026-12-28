#!/usr/bin/env python3
"""Ensure scripts/package-windows.ps1 and installer/Cofferly.iss ship the same files."""
from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DEFAULT_PS1 = ROOT / "scripts/package-windows.ps1"
DEFAULT_ISS = ROOT / "installer/Cofferly.iss"

# Zip-only paths are generated in package-windows.ps1 and intentionally omitted from the installer.
ZIP_ONLY_REL: frozenset[str] = frozenset({"START-HERE.txt"})

COPY_ROOT_RE = re.compile(
    r'Copy-Item\s+-LiteralPath\s+\(Join-Path\s+\$root\s+"([^"]+)"\)\s+-Destination\s+\$packageDir\b'
)
COPY_DOCS_RE = re.compile(
    r'Copy-Item\s+-LiteralPath\s+\(Join-Path\s+\$root\s+"([^"]+)"\)\s+-Destination\s+\$shippedDocs\b'
)
COPY_STORY_RE = re.compile(
    r'Copy-Item\s+-LiteralPath\s+\(Join-Path\s+\$root\s+"([^"]+)"\)\s+-Destination\s+\$shippedStoryLicense\b'
)
COPY_DOCS_RECURSE_RE = re.compile(
    r'Copy-Item\s+-LiteralPath\s+\(Join-Path\s+\$root\s+"docs"\)\s+-Destination\s+\$packageDir\s+-Recurse\b'
)
START_HERE_RE = re.compile(
    r'Set-Content\s+-LiteralPath\s+\(Join-Path\s+\$packageDir\s+"START-HERE\.txt"\)'
)
# The only accepted writer: a double-quoted here-string piped into Set-Content.
# The body cannot run past a line starting with "@, and nothing may follow the path.
START_HERE_HEREDOC_RE = re.compile(
    r'@"[ \t]*\r?\n((?:(?!^"@).)*?)^"@[ \t]*\|[ \t]*'
    r'Set-Content[ \t]+-LiteralPath[ \t]+\(Join-Path[ \t]+\$packageDir[ \t]+"START-HERE\.txt"\)'
    r'[ \t\r]*$',
    re.DOTALL | re.MULTILINE,
)
START_HERE_NAME_RE = re.compile(r"START-HERE\.txt", re.IGNORECASE)
START_HERE_CANONICAL_FORM = (
    '@"<newline>...body...<newline>"@ | Set-Content -LiteralPath '
    '(Join-Path $packageDir "START-HERE.txt")'
)
RETIRED_START_HERE_RE = re.compile(r"six-object", re.IGNORECASE)

ISS_FILES_LINE_RE = re.compile(
    r'^Source:\s*"(?P<src>[^"]+)";\s*DestDir:\s*"(?P<dest>[^"]+)";\s*Flags:\s*(?P<flags>.*)$'
)


def _norm_slash(path: str) -> str:
    return path.replace("\\", "/")


def _basename_from_root(source: str) -> str:
    """Map repo-relative source path to package-root filename."""
    norm = _norm_slash(source)
    if norm.endswith("/{#MyAppExeName}") or norm.endswith("Cofferly.exe"):
        return "Cofferly.exe"
    return norm.rsplit("/", 1)[-1]


def paths_from_package_ps1(text: str) -> set[str]:
    paths: set[str] = set()
    for m in COPY_ROOT_RE.finditer(text):
        line = text[m.start() : text.find("\n", m.start())]
        if "-Recurse" in line:
            continue
        src = m.group(1)
        paths.add(_basename_from_root(src))
    for m in COPY_DOCS_RE.finditer(text):
        name = _norm_slash(m.group(1)).rsplit("/", 1)[-1]
        paths.add(f"docs/{name}")
    for m in COPY_STORY_RE.finditer(text):
        rel = _norm_slash(m.group(1))
        paths.add(rel)
    if COPY_DOCS_RECURSE_RE.search(text):
        paths.add("RECURSE:docs")
    if START_HERE_RE.search(text):
        paths.add("START-HERE.txt")
    return paths


def _dest_subdir(dest: str) -> str:
    dest = _norm_slash(dest)
    if dest == "{app}":
        return ""
    prefix = "{app}/"
    if dest.startswith(prefix):
        return dest[len(prefix) :]
    return dest


def paths_from_cofferly_iss(text: str) -> set[str]:
    paths: set[str] = set()
    in_files = False
    for line in text.splitlines():
        stripped = line.strip()
        if stripped == "[Files]":
            in_files = True
            continue
        if in_files and stripped.startswith("[") and stripped.endswith("]"):
            break
        if not in_files or not stripped.startswith("Source:"):
            continue
        m = ISS_FILES_LINE_RE.match(stripped)
        if not m:
            continue
        src_raw = m.group("src")
        dest_raw = m.group("dest")
        flags = m.group("flags")
        src = _norm_slash(src_raw.replace("..\\", "").replace("../", ""))
        sub = _dest_subdir(dest_raw)

        if "{#MyAppExeName}" in src_raw or src.endswith("Cofferly.exe"):
            paths.add("Cofferly.exe")
            continue

        if "*" in src:
            # e.g. Source "..\docs\*" + DestDir "{app}\docs" -> WILDCARD:docs
            if sub:
                token = f"WILDCARD:{sub}"
            else:
                token = "WILDCARD:."
            paths.add(token)
            continue

        name = src.rsplit("/", 1)[-1]
        if sub:
            paths.add(f"{sub}/{name}")
        else:
            paths.add(name)
    return paths


def check_start_here_copy(text: str) -> list[str]:
    """Require exactly one canonical START-HERE.txt writer; reject anything else."""
    matches = list(START_HERE_HEREDOC_RE.finditer(text))
    if len(matches) != 1:
        return [
            f"scripts/package-windows.ps1 must write START-HERE.txt exactly once, "
            f"found {len(matches)} writers in the expected form: "
            f"{START_HERE_CANONICAL_FORM}"
        ]
    m = matches[0]
    body = m.group(1)
    errors: list[str] = []
    if not body.strip():
        errors.append(
            f"START-HERE.txt body is empty; expected text in the form: "
            f"{START_HERE_CANONICAL_FORM}"
        )
    outside = text[: m.start()] + text[m.end() :]
    if START_HERE_NAME_RE.search(outside):
        errors.append(
            f"START-HERE.txt is referenced outside its writer block; the only "
            f"allowed reference is: {START_HERE_CANONICAL_FORM}"
        )
    if RETIRED_START_HERE_RE.search(body):
        errors.append(
            "START-HERE.txt copy in scripts/package-windows.ps1 must not mention "
            "the retired six-object Coffer Story; describe Coffer Rotunda setup "
            "and the Recovery Code (see README.md)"
        )
    return errors


def compare_manifests(ps1_paths: set[str], iss_paths: set[str]) -> list[str]:
    ps1_cmp = ps1_paths - ZIP_ONLY_REL
    extra_zip_only = iss_paths & ZIP_ONLY_REL
    errors: list[str] = []
    if extra_zip_only:
        for p in sorted(extra_zip_only):
            errors.append(
                f"{p!r} is zip-only and must not appear in installer/Cofferly.iss [Files]"
            )

    only_ps1 = ps1_cmp - iss_paths
    only_iss = iss_paths - ps1_cmp
    for p in sorted(only_ps1):
        errors.append(_fix_message(p, side="ps1"))
    for p in sorted(only_iss):
        errors.append(_fix_message(p, side="iss"))
    return errors


def _fix_message(path: str, *, side: str) -> str:
    if side == "ps1":
        return (
            f"shipped only in scripts/package-windows.ps1: {path!r}; "
            f"add {path!r} to installer/Cofferly.iss [Files] or remove it from "
            f"scripts/package-windows.ps1, or list it as zip-only"
        )
    return (
        f"shipped only in installer/Cofferly.iss: {path!r}; "
        f"add {path!r} to scripts/package-windows.ps1 or remove it from "
        f"installer/Cofferly.iss [Files], or list it as zip-only"
    )


def check_files(ps1_path: Path, iss_path: Path) -> list[str]:
    if not ps1_path.is_file():
        return [f"missing package script: {ps1_path}"]
    if not iss_path.is_file():
        return [f"missing installer script: {iss_path}"]
    ps1_text = ps1_path.read_text()
    ps1_paths = paths_from_package_ps1(ps1_text)
    iss_paths = paths_from_cofferly_iss(iss_path.read_text())
    errors = compare_manifests(ps1_paths, iss_paths)
    errors.extend(check_start_here_copy(ps1_text))
    return errors


def run_fixture_checks(fix: Path) -> int:
    cases = [
        ("ship-manifest-good", True),
        ("ship-manifest-ps1-only", False),
        ("ship-manifest-iss-only", False),
        ("ship-manifest-zip-only-ok", True),
        ("ship-manifest-iss-wildcard", False),
        ("ship-manifest-matching-explicit", True),
        ("ship-manifest-start-here-retired", False),
        ("ship-manifest-start-here-singlequote", False),
        ("ship-manifest-start-here-value", False),
        ("ship-manifest-start-here-missing", False),
    ]
    for name, should_pass in cases:
        ps1 = fix / f"{name}.ps1"
        iss = fix / f"{name}.iss"
        errs = check_files(ps1, iss)
        if should_pass and errs:
            print(f"fixture {name} should pass, got: {errs}", file=sys.stderr)
            return 1
        if not should_pass and not errs:
            print(f"fixture {name} should fail", file=sys.stderr)
            return 1
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--ps1",
        type=Path,
        default=DEFAULT_PS1,
        help="package-windows.ps1 path (default: repo script)",
    )
    parser.add_argument(
        "--iss",
        type=Path,
        default=DEFAULT_ISS,
        help="Cofferly.iss path (default: repo installer)",
    )
    parser.add_argument(
        "--fixtures",
        action="store_true",
        help="run good/bad fixture checks under scripts/fixtures/ship-manifest/",
    )
    args = parser.parse_args()

    if args.fixtures:
        fix = ROOT / "scripts/fixtures/ship-manifest"
        if run_fixture_checks(fix):
            return 1
        return 0

    errors = check_files(args.ps1, args.iss)
    if errors:
        for e in errors:
            print(e, file=sys.stderr)
        return 1
    print("ok")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())