#!/usr/bin/env python3
"""Check dependency and bundled asset licenses. Standard library only.

Usage:
  python3 scripts/check_licenses.py                   # check the current tree
  python3 scripts/check_licenses.py --metadata FILE   # check saved `cargo metadata` JSON
  python3 scripts/check_licenses.py --write-baseline  # refresh the package baseline
  python3 -m unittest scripts/check_licenses.py       # unit tests

Every package in the resolved graph, for all platforms, is checked, so the result
does not depend on the OS running the script.

Rules:
  1. Each package's SPDX expression must be satisfied by ALLOWED plus that
     package's own EXCEPTIONS. OR needs one allowed side, AND needs both.
  2. A package whose name is not in scripts/license_baseline.txt is new, and its
     expression may name only MIT and Apache-2.0.
  3. assets/story-icons/LICENSE.txt must declare CC-BY 4.0.

To refresh the baseline (after a dependency is removed, or after a new one passes
this check), run with --write-baseline and review the diff. It refuses to write
while any check fails, so it cannot be used to admit a new non-MIT/Apache package.
"""
from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
BASELINE = ROOT / "scripts/license_baseline.txt"

ALLOWED: frozenset[str] = frozenset(
    {
        "MIT",
        "Apache-2.0",
        "Apache-2.0 WITH LLVM-exception",
        "BSD-2-Clause",
        "BSD-3-Clause",
        "ISC",
        "Zlib",
        "Unicode-3.0",
        "0BSD",
        "Unlicense",
        # Permissive (Boost). Not in the spec list; used by the Windows-only crates
        # clipboard-win and error-code.
        "BSL-1.0",
    }
)

# Licenses allowed for the named package only.
EXCEPTIONS: dict[str, frozenset[str]] = {
    "option-ext": frozenset({"MPL-2.0"}),
    "epaint_default_fonts": frozenset({"OFL-1.1", "Ubuntu-font-1.0"}),
}

NEW_PACKAGE_ALLOWED: frozenset[str] = frozenset({"MIT", "Apache-2.0"})

# Bundled assets: the Twemoji story icons are CC-BY 4.0, an asset-only exception.
ASSET_LICENSE = "assets/story-icons/LICENSE.txt"
ASSET_DECLARATION = "Licensed under CC-BY 4.0: https://creativecommons.org/licenses/by/4.0/"

TOKEN_RE = re.compile(r"\s*(\(|\)|/|[A-Za-z0-9.+-]+)")


def _tokens(expression: str) -> list[str]:
    tokens, pos, text = [], 0, expression.strip()
    while pos < len(text):
        match = TOKEN_RE.match(text, pos)
        if not match:
            raise ValueError(f"unreadable license expression: {expression!r}")
        tokens.append("OR" if match.group(1) == "/" else match.group(1))
        pos = match.end()
    return tokens


def evaluate(expression: str, allowed: frozenset[str]) -> set[str] | None:
    """Return the license ids relied on to satisfy `expression`, or None if it fails."""
    tokens = _tokens(expression)

    def take() -> str:
        if not tokens:
            raise ValueError(f"incomplete license expression: {expression!r}")
        return tokens.pop(0)

    def term() -> set[str] | None:
        token = take()
        if token == "(":
            result = either()
            if take() != ")":
                raise ValueError(f"unbalanced license expression: {expression!r}")
            return result
        if token in {")", "AND", "OR", "WITH"}:
            raise ValueError(f"malformed license expression: {expression!r}")
        if tokens and tokens[0] == "WITH":
            take()
            token = f"{token} WITH {take()}"
        return {token} if token in allowed else None

    def both() -> set[str] | None:
        result = term()
        while tokens and tokens[0] == "AND":
            take()
            right = term()
            result = None if result is None or right is None else result | right
        return result

    def either() -> set[str] | None:
        result = both()
        while tokens and tokens[0] == "OR":
            take()
            right = both()
            if result is None:
                result = right
        return result

    result = either()
    if tokens:
        raise ValueError(f"malformed license expression: {expression!r}")
    return result


def only_mit_apache(expression: str) -> bool:
    words = {t for t in _tokens(expression) if t not in {"(", ")", "AND", "OR"}}
    return bool(words) and words <= NEW_PACKAGE_ALLOWED


def resolved_packages(metadata: dict) -> list[dict]:
    ids = {node["id"] for node in metadata["resolve"]["nodes"]}
    return [package for package in metadata["packages"] if package["id"] in ids]


def check_packages(packages: list[dict], baseline: set[str]) -> tuple[list[str], set[str]]:
    """Return (failures, exceptions used)."""
    failures: list[str] = []
    used: set[str] = set()
    for package in sorted(packages, key=lambda p: (p["name"], p["version"])):
        name, expression = package["name"], package.get("license") or ""
        label = f"{name} {package['version']}: {expression or '(no license)'}"
        extra = EXCEPTIONS.get(name, frozenset())
        try:
            relied_on = evaluate(expression, ALLOWED | extra)
        except ValueError:
            relied_on = None
        if relied_on is None:
            failures.append(f"{label} [not allowed]")
            continue
        used.update(f"{license_id}@{name}" for license_id in relied_on & extra)
        if name not in baseline and not only_mit_apache(expression):
            failures.append(f"{label} [new package: must be MIT and/or Apache-2.0]")
    return failures, used


def check_asset_license(text: str) -> list[str]:
    declared = [line.strip() for line in text.splitlines() if line.strip().startswith("Licensed under")]
    if declared == [ASSET_DECLARATION]:
        return []
    return [f"{ASSET_LICENSE}: must declare exactly {ASSET_DECLARATION!r}, found {declared}"]


def load_metadata(path: Path | None) -> dict:
    if path:
        return json.loads(path.read_text(encoding="utf-8"))
    output = subprocess.run(
        ["cargo", "metadata", "--locked", "--format-version", "1"],
        cwd=ROOT,
        check=True,
        stdout=subprocess.PIPE,
        encoding="utf-8",
    ).stdout
    return json.loads(output)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--metadata", type=Path, help="saved cargo metadata JSON")
    parser.add_argument("--write-baseline", action="store_true", help="refresh the baseline")
    args = parser.parse_args()

    packages = resolved_packages(load_metadata(args.metadata))
    names = {p["name"] for p in packages}
    baseline = set(BASELINE.read_text(encoding="utf-8").split()) if BASELINE.exists() else set()

    failures, used = check_packages(packages, baseline)
    asset = ROOT / ASSET_LICENSE
    failures += check_asset_license(asset.read_text(encoding="utf-8") if asset.exists() else "")

    if failures:
        print("License check FAILED:", file=sys.stderr)
        for failure in failures:
            print(f"  {failure}", file=sys.stderr)
        return 1
    if args.write_baseline:
        BASELINE.write_text("".join(f"{n}\n" for n in sorted(names)), encoding="utf-8", newline="\n")
        print(f"wrote {len(names)} names to {BASELINE.relative_to(ROOT)}")
        return 0
    print(f"License check passed: {len(packages)} packages; story icons CC-BY 4.0 (asset exception).")
    print(f"Package exceptions used: {', '.join(sorted(used)) or 'none'}")
    return 0


def _pkg(name: str, license_id: str | None) -> dict:
    return {"name": name, "version": "1.0.0", "license": license_id}


class LicenseCheckTests(unittest.TestCase):
    def failures(self, name: str, license_id: str | None, new: bool = False) -> list[str]:
        return check_packages([_pkg(name, license_id)], set() if new else {name})[0]

    def test_or_needs_one_allowed_option(self) -> None:
        for expression in (
            "Apache-2.0 OR GPL-2.0-only",
            "MIT OR Apache-2.0 OR LGPL-2.1-or-later",
            "MIT / Apache-2.0",
            "Unlicense/MIT",
        ):
            self.assertEqual(self.failures("a", expression), [], expression)

    def test_and_needs_every_part(self) -> None:
        self.assertTrue(self.failures("a", "MIT AND GPL-2.0-only"))
        self.assertTrue(self.failures("a", "(MIT OR Apache-2.0) AND GPL-2.0-only"))
        self.assertEqual(self.failures("a", "(GPL-2.0-only OR MIT) AND Unicode-3.0"), [])

    def test_exception_only_for_named_package(self) -> None:
        fonts = "(MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0"
        self.assertEqual(self.failures("option-ext", "MPL-2.0"), [])
        self.assertEqual(self.failures("epaint_default_fonts", fonts), [])
        self.assertTrue(self.failures("other", "MPL-2.0"))
        self.assertTrue(self.failures("other", fonts))
        self.assertTrue(self.failures("option-ext", "OFL-1.1"))

    def test_disallowed_missing_or_malformed_fails(self) -> None:
        for expression in ("GPL-3.0-only", None, "", "MIT OR", "(MIT", "MIT Apache-2.0"):
            self.assertTrue(self.failures("a", expression), expression)

    def test_new_package_must_be_mit_or_apache(self) -> None:
        self.assertEqual(self.failures("a", "MIT OR Apache-2.0", new=True), [])
        self.assertTrue(self.failures("a", "Zlib", new=True))
        self.assertTrue(self.failures("a", "Zlib OR MIT", new=True))
        self.assertTrue(self.failures("a", "Apache-2.0 WITH LLVM-exception", new=True))

    def test_asset_declaration(self) -> None:
        self.assertEqual(check_asset_license(f"Icons\n{ASSET_DECLARATION}\n"), [])
        self.assertTrue(check_asset_license(""))
        self.assertTrue(check_asset_license("Licensed under CC-BY-NC 4.0: x\n"))


if __name__ == "__main__":
    sys.exit(main())
