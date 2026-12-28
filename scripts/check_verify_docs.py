#!/usr/bin/env python3
"""Keep AGENTS.md and verify-cofferly SKILL.md in sync with scripts/verify.sh steps."""
from __future__ import annotations

import argparse
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DEFAULT_ROOT = ROOT

STEP_CALL_RE = re.compile(r'^\s*step\s+(\d+)/(\d+)\s+"([^"]+)"')
NUMBERED_STEPS_RE = re.compile(r"(\d+)\s+numbered\s+steps", re.IGNORECASE)
STEP_ZERO_RE = re.compile(r"0/10|step\s+0/10", re.IGNORECASE)

VERIFY_SECTION_RE = re.compile(
    r"^##\s+Verify\s*\n([\s\S]*?)(?=^##\s+\S|\Z)",
    re.MULTILINE,
)

# Skill.md must mention each main step (1..N) by a short hint derived from verify.sh labels.
SKILL_STEP_HINTS: dict[int, tuple[str, ...]] = {
    1: ("vault guard",),
    2: ("ship-manifest",),
    3: ("license check",),
    4: ("docs self-check",),
    5: ("fmt",),
    6: ("clippy",),
    7: ("cargo audit",),
    8: ("tests",),
    9: ("coverage",),
    10: ("GUI smoke",),
}

# AGENTS.md Verify section must document every script/command wired in verify.sh per step.
AGENTS_STEP_MARKERS: dict[int, tuple[str, ...]] = {
    1: ("check-vault-paths.sh",),
    2: ("check_windows_ship_manifest",),
    3: ("check_licenses",),
    4: ("check-docs.sh", "check_verify_docs", "pr-body-check"),
    5: ("cargo fmt",),
    6: ("clippy",),
    7: ("cargo audit",),
    8: ("cargo test",),
    9: ("llvm-cov",),
    10: ("COFFERLY_CAPTURE", "xvfb"),
}


class ParsedStep:
    __slots__ = ("num", "total", "label")

    def __init__(self, num: int, total: int, label: str) -> None:
        self.num = num
        self.total = total
        self.label = label


def parse_verify_steps(verify_sh: Path) -> list[ParsedStep]:
    if not verify_sh.is_file():
        raise FileNotFoundError(f"missing {verify_sh}")
    steps: list[ParsedStep] = []
    for line in verify_sh.read_text().splitlines():
        m = STEP_CALL_RE.match(line)
        if not m:
            continue
        steps.append(ParsedStep(int(m.group(1)), int(m.group(2)), m.group(3)))
    return steps


def _main_step_totals(steps: list[ParsedStep]) -> tuple[int, int]:
    """Return (highest numbered main step, denominator) for steps 1..N."""
    if not steps:
        return 0, 0
    totals = {s.total for s in steps}
    if len(totals) != 1:
        raise ValueError(f"verify.sh steps use mixed denominators: {sorted(totals)}")
    total = totals.pop()
    main = [s for s in steps if s.num >= 1]
    if not main:
        raise ValueError("verify.sh has no main steps 1..N")
    nums = sorted(s.num for s in main)
    expected = list(range(1, total + 1))
    if nums != expected:
        raise ValueError(
            f"verify.sh main steps are {nums}, expected consecutive 1..{total}"
        )
    return total, total


def verify_section(agents_md: Path) -> str:
    if not agents_md.is_file():
        raise FileNotFoundError(f"missing {agents_md}")
    text = agents_md.read_text()
    m = VERIFY_SECTION_RE.search(text)
    if not m:
        raise ValueError("AGENTS.md has no ## Verify section")
    return m.group(1)


def check_skill(skill_md: Path, steps: list[ParsedStep], main_total: int) -> list[str]:
    errors: list[str] = []
    if not skill_md.is_file():
        return [f"missing {skill_md}"]

    body = skill_md.read_text()
    m = NUMBERED_STEPS_RE.search(body)
    if not m:
        errors.append(
            "SKILL.md must state the numbered step count "
            f'(e.g. "{main_total} numbered steps")'
        )
    else:
        stated = int(m.group(1))
        if stated != main_total:
            errors.append(
                f"SKILL.md says {stated} numbered steps but verify.sh defines "
                f"{main_total} main steps (1/{main_total} .. {main_total}/{main_total})"
            )

    has_zero = any(s.num == 0 for s in steps)
    if has_zero and not STEP_ZERO_RE.search(body):
        errors.append(
            "verify.sh defines step 0/10 (Linux preflight) but SKILL.md does not "
            'mention "0/10" or "step 0/10"'
        )

    for num in range(1, main_total + 1):
        hints = SKILL_STEP_HINTS.get(num)
        if not hints:
            label = next((s.label for s in steps if s.num == num), str(num))
            errors.append(
                f"internal: no SKILL_STEP_HINTS for verify step {num}/{main_total} ({label!r})"
            )
            continue
        if not any(h.lower() in body.lower() for h in hints):
            label = next(s.label for s in steps if s.num == num)
            errors.append(
                f"SKILL.md Full gate line missing hint for step {num}/{main_total} "
                f"({label!r}); expected one of: {', '.join(hints)}"
            )

    return errors


def check_agents(agents_md: Path, main_total: int) -> list[str]:
    errors: list[str] = []
    try:
        section = verify_section(agents_md)
    except (FileNotFoundError, ValueError) as exc:
        return [str(exc)]

    for num in range(1, main_total + 1):
        markers = AGENTS_STEP_MARKERS.get(num)
        if not markers:
            errors.append(f"internal: no AGENTS_STEP_MARKERS for step {num}/{main_total}")
            continue
        section_lower = section.lower()
        missing = [m for m in markers if m.lower() not in section_lower]
        if missing:
            errors.append(
                f"AGENTS.md Verify omits documentation for verify step {num}/{main_total}; "
                f"missing: {', '.join(missing)}"
            )

    return errors


def check_repo(repo_root: Path) -> list[str]:
    errors: list[str] = []
    verify_sh = repo_root / "scripts" / "verify.sh"
    skill_md = repo_root / ".cursor/skills/verify-cofferly/SKILL.md"
    agents_md = repo_root / "AGENTS.md"

    try:
        steps = parse_verify_steps(verify_sh)
    except FileNotFoundError as exc:
        return [str(exc)]

    if not steps:
        return [
            f"{verify_sh}: no step N/M calls found "
            '(expected lines like: step 1/10 "vault guard")'
        ]

    try:
        main_total, denom = _main_step_totals(steps)
    except ValueError as exc:
        errors.append(f"{verify_sh}: {exc}")
        return errors

    errors.extend(check_skill(skill_md, steps, main_total))
    errors.extend(check_agents(agents_md, main_total))

    # Helpful diff-style listing when step count drifts.
    if errors:
        listed = ", ".join(f"{s.num}/{s.total} {s.label!r}" for s in steps)
        errors.insert(0, f"verify.sh steps ({len(steps)} calls): {listed}")

    return errors


def run_fixtures() -> int:
    fix = ROOT / "scripts/fixtures/verify_docs"
    good = fix / "good"
    bad_skill = fix / "bad-skill-count"
    bad_agents = fix / "bad-agents-missing"

    if check_repo(good):
        print("fixture good/ should pass", file=sys.stderr)
        return 1

    err_skill = check_repo(bad_skill)
    if not err_skill:
        print("fixture bad-skill-count/ should fail", file=sys.stderr)
        return 1
    if not any("numbered steps" in e for e in err_skill):
        print("bad-skill-count fixture should mention numbered steps", file=sys.stderr)
        return 1

    err_agents = check_repo(bad_agents)
    if not err_agents:
        print("fixture bad-agents-missing/ should fail", file=sys.stderr)
        return 1
    if not any("AGENTS.md Verify omits" in e for e in err_agents):
        print("bad-agents-missing fixture should cite AGENTS.md", file=sys.stderr)
        return 1

    print("verify docs fixtures OK")
    return 0


def _minimal_verify_sh() -> str:
    lines = ['#!/usr/bin/env bash', "set -euo pipefail"]
    lines.append('if [[ "$(uname -s)" == Linux ]]; then')
    lines.append('  step 0/10 "headless libs (libxkbcommon-x11, Vulkan ICD)"')
    lines.append("fi")
    specs = [
        (1, "vault guard"),
        (2, "Windows ship-manifest parity"),
        (3, "license check"),
        (4, "docs self-check"),
        (5, "format"),
        (6, "lint (clippy)"),
        (7, "security audit (cargo audit)"),
        (8, "unit tests"),
        (9, "coverage gate (>=74% lines, views/capture excluded)"),
        (10, "GUI smoke (capture story-unlock and the 3D rotunda-unlock, isolated data dirs)"),
    ]
    for num, label in specs:
        lines.append(f'step {num}/10 "{label}"')
    lines.append("")
    return "\n".join(lines)


def _minimal_skill(numbered: int = 10) -> str:
    return (
        "# verify-cofferly\n\n"
        "## Full gate\n"
        "`scripts/verify.sh` — vault guard, Windows ship-manifest parity, "
        "license check, docs self-check, fmt, clippy, cargo audit, tests, "
        f"coverage (>=74%), GUI smoke ({numbered} numbered steps; "
        "Linux adds step 0/10 headless preflight).\n"
    )


def _minimal_agents(*, omit_markers: tuple[str, ...] = ()) -> str:
    body = """# AGENTS.md

## Verify
**Run `scripts/verify.sh` before every PR.**

Single steps:
- Vault guard: `scripts/check-vault-paths.sh`
- Windows ship manifest: `scripts/check_windows_ship_manifest.py`
- License check: `scripts/check_licenses.py`
- Docs self-check: `scripts/check-docs.sh`, `scripts/check_verify_docs.py`, `pr-body-check`
- Format: `cargo fmt -- --check`
- Lint: `cargo clippy --all-targets --locked -- -D warnings`
- Security audit: `cargo audit`
- Unit tests: `cargo test --locked`
- Coverage gate: `cargo llvm-cov --locked --fail-under-lines 74`
- GUI smoke: `COFFERLY_CAPTURE` under `xvfb-run`

## Purpose and proof (required)
"""
    for marker in omit_markers:
        body = body.replace(marker, "")
    return body


def run_spec(check_script: Path) -> int:
    py = sys.executable
    cases: list[tuple[str, dict[str, str], bool]] = [
        (
            "matching docs pass",
            {
                "scripts/verify.sh": _minimal_verify_sh(),
                ".cursor/skills/verify-cofferly/SKILL.md": _minimal_skill(10),
                "AGENTS.md": _minimal_agents(),
            },
            True,
        ),
        (
            "zero verify steps fails",
            {
                "scripts/verify.sh": "#!/bin/bash\nset -e\necho hi\n",
                ".cursor/skills/verify-cofferly/SKILL.md": _minimal_skill(10),
                "AGENTS.md": _minimal_agents(),
            },
            False,
        ),
        (
            "wrong skill step count fails",
            {
                "scripts/verify.sh": _minimal_verify_sh(),
                ".cursor/skills/verify-cofferly/SKILL.md": _minimal_skill(9),
                "AGENTS.md": _minimal_agents(),
            },
            False,
        ),
        (
            "missing agents marker fails",
            {
                "scripts/verify.sh": _minimal_verify_sh(),
                ".cursor/skills/verify-cofferly/SKILL.md": _minimal_skill(10),
                "AGENTS.md": _minimal_agents(omit_markers=("check_licenses",)),
            },
            False,
        ),
    ]

    for name, files, should_pass in cases:
        tmp = Path(tempfile.mkdtemp(prefix="verify-docs-spec-"))
        try:
            for rel, content in files.items():
                p = tmp / rel
                p.parent.mkdir(parents=True, exist_ok=True)
                p.write_text(content)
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
        finally:
            shutil.rmtree(tmp, ignore_errors=True)

    print("verify docs spec OK")
    return 0


class ParseTests(unittest.TestCase):
    def test_parse_verify_steps_finds_calls(self) -> None:
        text = 'step 1/10 "vault guard"\n  step 0/10 "preflight"\n'
        path = Path(tempfile.mkdtemp()) / "verify.sh"
        path.write_text(text)
        steps = parse_verify_steps(path)
        self.assertEqual(len(steps), 2)
        self.assertEqual(steps[0].num, 1)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--repo-root",
        type=Path,
        default=DEFAULT_ROOT,
        help="repository root (default: parent of scripts/)",
    )
    parser.add_argument(
        "--fixtures",
        action="store_true",
        help="run good/bad trees under scripts/fixtures/verify_docs/",
    )
    parser.add_argument(
        "--spec",
        action="store_true",
        help="run temp-tree spec cases for this check",
    )
    args = parser.parse_args()

    if args.fixtures:
        return run_fixtures()

    if args.spec:
        return run_spec(Path(__file__).resolve())

    errors = check_repo(args.repo_root.resolve())
    if errors:
        for e in errors:
            print(e, file=sys.stderr)
        return 1
    print("verify docs OK")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())