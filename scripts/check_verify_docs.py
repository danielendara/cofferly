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
from typing import Callable, NamedTuple

ROOT = Path(__file__).resolve().parents[1]
DEFAULT_ROOT = ROOT
SKILL_REL = ".cursor/skills/verify-cofferly/SKILL.md"
FIXTURES_REL = "scripts/fixtures/verify_docs"

# The only accepted form of a step call. Anything else that invokes `step` is an error.
STEP_CALL_RE = re.compile(r'^\s*step\s+(\d+)/(\d+)\s+"([^"$`\\]*)"\s*$')
# A redirection operator, with its optional file descriptor. Its target is the next word.
REDIRECT_RE = re.compile(r"&>>?|(?:\d+|\{\w+\})?(?:<<<|<<-?|<>|<&|>>|>&|>\||<|>)")
ASSIGNMENT_RE = re.compile(r"[A-Za-z_]\w*(?:\[[^\]]*\])?\+?=")
FUNCTION_PARENS_RE = re.compile(r"\s*\(\s*\)")
# Reserved words after which the next word is still in command position.
SHELL_KEYWORDS = frozenset("then else elif if while until do time ! {".split())

NUMBERED_STEPS_RE = re.compile(r"(\d+)\s+numbered\s+steps", re.IGNORECASE)

VERIFY_SECTION_RE = re.compile(
    r"^##\s+Verify\s*\n([\s\S]*?)(?=^##\s+\S|\Z)",
    re.MULTILINE,
)
FULL_GATE_SECTION_RE = re.compile(
    r"^##\s+Full gate\s*\n([\s\S]*?)(?=^##\s+\S|\Z)",
    re.MULTILINE,
)
FULL_GATE_LIST_START = "`scripts/verify.sh` — "
FULL_GATE_LIST_END = ". Fails fast"
# A top-level bullet plus its indented continuation lines.
BULLET_RE = re.compile(r"^- (.*(?:\n[ \t]+\S.*)*)", re.MULTILINE)

STEP_ZERO_LABEL = "headless libs (libxkbcommon-x11, Vulkan ICD)"


class StepSpec(NamedTuple):
    label: str  # exact label in scripts/verify.sh
    skill_name: str  # its entry in the SKILL.md Full gate list, without parentheses
    agents_title: str  # title of its own bullet in AGENTS.md ## Verify
    agents_markers: tuple[str, ...]  # commands that bullet must name


# Main steps 1..N. Changing verify.sh means changing this table and both docs.
MAIN_STEPS: dict[int, StepSpec] = {
    1: StepSpec("vault guard", "vault guard", "Vault guard", ("check-vault-paths.sh",)),
    2: StepSpec(
        "Windows ship-manifest parity",
        "Windows ship-manifest parity",
        "Windows ship manifest",
        ("check_windows_ship_manifest",),
    ),
    3: StepSpec("license check", "license check", "License check", ("check_licenses",)),
    4: StepSpec(
        "docs self-check",
        "docs self-check",
        "Docs self-check",
        ("check-docs.sh", "check_verify_docs", "pr-body-check"),
    ),
    5: StepSpec("format", "fmt", "Format", ("cargo fmt",)),
    6: StepSpec("lint (clippy)", "clippy", "Lint", ("clippy",)),
    7: StepSpec(
        "security audit (cargo audit)", "cargo audit", "Security audit", ("cargo audit",)
    ),
    8: StepSpec("unit tests", "tests", "Unit tests", ("cargo test",)),
    9: StepSpec(
        "coverage gate (>=74% lines, views/capture excluded)",
        "coverage",
        "Coverage gate",
        ("llvm-cov",),
    ),
    10: StepSpec(
        "GUI smoke (capture story-unlock and the 3D rotunda-unlock, isolated data dirs)",
        "GUI smoke",
        "GUI smoke",
        ("COFFERLY_CAPTURE", "xvfb"),
    ),
}


class ParsedStep(NamedTuple):
    num: int
    total: int
    label: str


def _scan_double_quoted(line: str, i: int, found: list[str]) -> int:
    """Return the index after the closing quote (-1 if none), scanning substitutions."""
    while i < len(line):
        if line[i] == '"':
            return i + 1
        if line[i] == "\\":
            i += 2
        elif line.startswith("$(", i):
            i = _scan_commands(line, i + 2, ")", found)
        elif line[i] == "`":
            i = _scan_commands(line, i + 1, "`", found)
        else:
            i += 1
    return -1


def _scan_commands(line: str, i: int, closer: str, found: list[str]) -> int:
    """Collect command names from `i` up to `closer`; return the index after it."""
    word: str | None = None  # current word with quotes removed
    start = i
    command_position = True
    redirect_target = False

    def end_word() -> None:
        nonlocal word, command_position, redirect_target
        if word is None:
            return
        if redirect_target:
            redirect_target = False
        elif command_position:
            raw = line[start:i]
            if raw not in SHELL_KEYWORDS and not ASSIGNMENT_RE.match(raw):
                command_position = False
                if not FUNCTION_PARENS_RE.match(line, i):
                    found.append(word)
        word = None

    def extend(text: str) -> None:
        nonlocal word, start
        if word is None:
            word, start = "", i
        word += text

    while i < len(line):
        char = line[i]
        redirect = REDIRECT_RE.match(line, i)
        if char == closer:
            end_word()
            return i + 1
        if char in " \t":
            end_word()
            i += 1
        elif char == "#" and word is None:
            break
        elif char == "\\":
            extend(line[i + 1 : i + 2])
            i += 2
        elif char == "'" and (close := line.find("'", i + 1)) >= 0:
            extend(line[i + 1 : close])
            i = close + 1
        elif char == '"' and (after := _scan_double_quoted(line, i + 1, found)) >= 0:
            extend(line[i + 1 : after - 1])
            i = after
        elif line.startswith(("$(", "<(", ">("), i):
            extend(char)
            i = _scan_commands(line, i + 2, ")", found)
        elif char == "`":
            extend("")
            i = _scan_commands(line, i + 1, "`", found)
        elif redirect and not (char.isdigit() and word is not None):
            end_word()
            redirect_target = True
            i = redirect.end()
        elif char in ";&|()":
            end_word()
            command_position, redirect_target = True, False
            i = _scan_commands(line, i + 1, ")", found) if char == "(" else i + 1
        else:
            extend(char)
            i += 1
    end_word()
    return len(line)


def _invokes_step(line: str) -> bool:
    found: list[str] = []
    _scan_commands(line, 0, "", found)
    return "step" in found


def parse_verify_steps(verify_sh: Path) -> list[ParsedStep]:
    """Return step calls in source order; raise on a `step` call in any other form."""
    if not verify_sh.is_file():
        raise FileNotFoundError(f"missing {verify_sh}")
    steps: list[ParsedStep] = []
    for lineno, line in enumerate(verify_sh.read_text().splitlines(), 1):
        if not _invokes_step(line):
            continue
        m = STEP_CALL_RE.match(line)
        if not m:
            raise ValueError(
                f"line {lineno}: unrecognized step call {line.strip()!r} "
                '(expected: step N/M "Label" on its own line)'
            )
        steps.append(ParsedStep(int(m.group(1)), int(m.group(2)), m.group(3)))
    return steps


def check_steps(steps: list[ParsedStep]) -> int:
    """Validate numbering, source order and labels; return the main step count N."""
    totals = {s.total for s in steps}
    if len(totals) != 1:
        raise ValueError(f"verify.sh steps use mixed denominators: {sorted(totals)}")
    total = totals.pop()
    nums = [s.num for s in steps]
    zeros = nums.count(0)
    if zeros != 1:
        raise ValueError(f"verify.sh must call step 0/{total} exactly once, found {zeros}")
    main = sorted(n for n in nums if n != 0)
    if main != list(range(1, total + 1)):
        raise ValueError(
            f"verify.sh main steps are {main}, expected consecutive 1..{total}"
        )
    if nums != list(range(total + 1)):
        raise ValueError(
            f"verify.sh steps are out of order in the source: {nums}, expected 0..{total}"
        )
    if total != len(MAIN_STEPS):
        raise ValueError(
            f"verify.sh has {total} main steps but check_verify_docs.py knows {len(MAIN_STEPS)}"
        )
    for s in steps:
        expected = MAIN_STEPS[s.num].label if s.num else STEP_ZERO_LABEL
        if s.label != expected:
            raise ValueError(
                f"step {s.num}/{total} label is {s.label!r}, expected {expected!r}"
            )
    return total


def verify_section(agents_md: Path) -> str:
    if not agents_md.is_file():
        raise FileNotFoundError(f"missing {agents_md}")
    text = agents_md.read_text()
    m = VERIFY_SECTION_RE.search(text)
    if not m:
        raise ValueError("AGENTS.md has no ## Verify section")
    return m.group(1)


def full_gate_entries(section: str) -> list[str]:
    """Split the Full gate step list at commas outside parentheses and backticks."""
    start = section.find(FULL_GATE_LIST_START)
    if start < 0:
        raise ValueError(
            f"SKILL.md Full gate has no step list starting with {FULL_GATE_LIST_START!r}"
        )
    text = section[start + len(FULL_GATE_LIST_START) :]
    entries: list[str] = []
    current = ""
    depth = 0
    in_code = False
    for i, char in enumerate(text):
        if not in_code and depth == 0 and text.startswith(FULL_GATE_LIST_END, i):
            entries.append(current)
            return [e.replace("**", "").strip() for e in entries]
        if char == "`":
            in_code = not in_code
        elif not in_code:
            depth += {"(": 1, ")": -1}.get(char, 0)
            if char == "," and depth == 0:
                entries.append(current)
                current = ""
                continue
        current += char
    raise ValueError(f"SKILL.md Full gate step list must end with {FULL_GATE_LIST_END!r}")


def _without_parentheses(entry: str) -> str:
    """Drop parenthetical annotations; keep the text of backtick spans outside them."""
    kept = ""
    depth = 0
    in_code = False
    for char in entry:
        if char == "`":
            in_code = not in_code
            continue
        if not in_code and char == "(":
            depth += 1
        elif not in_code and char == ")" and depth:
            depth -= 1
        elif not depth:
            kept += char
    return " ".join(kept.split())


def check_skill(skill_md: Path, main_total: int) -> list[str]:
    if not skill_md.is_file():
        return [f"missing {skill_md}"]
    m = FULL_GATE_SECTION_RE.search(skill_md.read_text())
    if not m:
        return ["SKILL.md has no ## Full gate section"]
    section = m.group(1)
    errors: list[str] = []

    counts = [int(n) for n in NUMBERED_STEPS_RE.findall(section)]
    if not counts:
        errors.append(
            "SKILL.md must state the numbered step count "
            f'(e.g. "{main_total} numbered steps")'
        )
    for stated in counts:
        if stated != main_total:
            errors.append(
                f"SKILL.md says {stated} numbered steps but verify.sh defines "
                f"{main_total} main steps (1/{main_total} .. {main_total}/{main_total})"
            )

    preflight = f"Linux adds step 0/{main_total} headless preflight"
    fractions = len(re.findall(rf"(?<!\d)0/{main_total}(?!\d)", section))
    phrases = len(re.findall(rf"\b{re.escape(preflight)}(?![\w-])", section))
    if (fractions, phrases) != (1, 1):
        errors.append(
            f"SKILL.md Full gate does not mention step 0/{main_total} (Linux preflight) "
            f"exactly once as {preflight!r} "
            f"(found 0/{main_total} {fractions} time(s), the phrase {phrases})"
        )

    try:
        entries = full_gate_entries(section)
    except ValueError as exc:
        return errors + [str(exc)]
    if len(entries) != main_total:
        errors.append(
            f"SKILL.md Full gate lists {len(entries)} entries, "
            f"expected one per main step ({main_total})"
        )
    for num, entry in enumerate(entries[:main_total], 1):
        expected = MAIN_STEPS[num].skill_name
        if _without_parentheses(entry).lower() != expected.lower():
            errors.append(
                f"SKILL.md Full gate entry {num} is {_without_parentheses(entry)!r}, "
                f"expected {expected!r} (step {num}/{main_total})"
            )

    return errors


def check_agents(agents_md: Path, main_total: int) -> list[str]:
    try:
        section = verify_section(agents_md)
    except (FileNotFoundError, ValueError) as exc:
        return [str(exc)]

    errors: list[str] = []
    bullets = BULLET_RE.findall(section)
    for num in range(1, main_total + 1):
        spec = MAIN_STEPS[num]
        own = [b for b in bullets if b.startswith(f"{spec.agents_title}:")]
        if len(own) != 1:
            errors.append(
                f'AGENTS.md Verify needs exactly one "- {spec.agents_title}:" bullet '
                f"for step {num}/{main_total}, found {len(own)}"
            )
            continue
        missing = [m for m in spec.agents_markers if m.lower() not in own[0].lower()]
        if missing:
            errors.append(
                f'AGENTS.md "- {spec.agents_title}:" bullet (step {num}/{main_total}) '
                f"is missing: {', '.join(missing)}"
            )

    return errors


def check_repo(repo_root: Path) -> list[str]:
    verify_sh = repo_root / "scripts" / "verify.sh"
    skill_md = repo_root / SKILL_REL
    agents_md = repo_root / "AGENTS.md"

    try:
        steps = parse_verify_steps(verify_sh)
        if not steps:
            return [
                f"{verify_sh}: no step N/M calls found "
                '(expected lines like: step 1/10 "vault guard")'
            ]
        main_total = check_steps(steps)
    except FileNotFoundError as exc:
        return [str(exc)]
    except ValueError as exc:
        return [f"{verify_sh}: {exc}"]

    errors = check_skill(skill_md, main_total) + check_agents(agents_md, main_total)

    # Helpful diff-style listing when the docs drift.
    if errors:
        listed = ", ".join(f"{s.num}/{s.total} {s.label!r}" for s in steps)
        errors.insert(0, f"verify.sh steps ({len(steps)} calls): {listed}")

    return errors


def run_fixtures() -> int:
    fix = ROOT / FIXTURES_REL
    # fixture name -> the diagnostic it must produce (None: must pass)
    cases: dict[str, str | None] = {
        "good": None,
        "bad-skill-count": "SKILL.md says 9 numbered steps but verify.sh defines 10 main steps",
        "bad-agents-missing": 'needs exactly one "- License check:" bullet for step 3/10, found 0',
    }
    for name, expected in cases.items():
        errors = check_repo(fix / name)
        ok = not errors if expected is None else any(expected in e for e in errors)
        if not ok:
            want = "no errors" if expected is None else repr(expected)
            print(f"fixture {name}/: expected {want}, got {errors}", file=sys.stderr)
            return 1

    print("verify docs fixtures OK")
    return 0


Mutation = Callable[[str], str]


def _replace(old: str, new: str, count: int = 1) -> Mutation:
    """Replace text that must be present, so a stale spec case cannot go vacuous."""

    def mutate(text: str) -> str:
        if old not in text:
            raise ValueError(f"mutation target not found: {old!r}")
        return text.replace(old, new, count)

    return mutate


def _drop_line(prefix: str) -> Mutation:
    def mutate(text: str) -> str:
        lines = text.splitlines(keepends=True)
        kept = [line for line in lines if not line.startswith(prefix)]
        if len(kept) == len(lines):
            raise ValueError(f"mutation target not found: {prefix!r}")
        return "".join(kept)

    return mutate


def _chain(*mutations: Mutation) -> Mutation:
    def mutate(text: str) -> str:
        for m in mutations:
            text = m(text)
        return text

    return mutate


def _spec_cases() -> list[tuple[str, str, Mutation, str]]:
    """(name, file, mutation of the good fixture, diagnostic it must produce)."""
    sh, skill, agents = "scripts/verify.sh", SKILL_REL, "AGENTS.md"
    step0 = f'  step 0/10 "{STEP_ZERO_LABEL}"\n'
    fmt_block = 'step 5/10 "format"\ncargo fmt -- --check\n'
    lint_block = (
        'step 6/10 "lint (clippy)"\n'
        "cargo clippy --all-targets --locked -- -D warnings\n"
    )
    swapped = lint_block.replace("6/10", "5/10") + "\n" + fmt_block.replace("5/10", "6/10")

    def append(line: str) -> Mutation:
        return lambda text: f"{text}\n{line}\n"

    appended_line = len((ROOT / FIXTURES_REL / "good" / sh).read_text().splitlines()) + 2

    def bad_call(name: str, line: str) -> tuple[str, str, Mutation, str]:
        return (
            name,
            sh,
            append(line),
            f"line {appended_line}: unrecognized step call {line!r} "
            '(expected: step N/M "Label" on its own line)',
        )

    def no_bullet(title: str, num: int) -> tuple[str, str, Mutation, str]:
        return (
            f"AGENTS drops {title} bullet",
            agents,
            _drop_line(f"- {title}:"),
            f'needs exactly one "- {title}:" bullet for step {num}/10, found 0',
        )

    return [
        ("SKILL wrong step count", skill,
         _replace("10 numbered steps", "11 numbered steps"),
         "SKILL.md says 11 numbered steps"),
        ("SKILL drops tests", skill, _replace(" tests, coverage", " coverage"),
         "lists 9 entries, expected one per main step (10)"),
        ("SKILL swaps fmt and clippy", skill, _replace("fmt, clippy", "clippy, fmt"),
         "entry 5 is 'clippy', expected 'fmt'"),
        ("SKILL adds deploy", skill, _replace("fmt, clippy", "fmt, deploy, clippy"),
         "entry 6 is 'deploy', expected 'clippy'"),
        ("SKILL step 10/10 for step 0/10", skill, _replace("step 0/10", "step 10/10"),
         "does not mention step 0/10"),
        no_bullet("License check", 3),
        no_bullet("Unit tests", 8),
        no_bullet("Lint", 6),
        ("AGENTS removes check_licenses", agents,
         _replace("check_licenses", "", count=-1),
         '"- License check:" bullet (step 3/10) is missing: check_licenses'),
        ("AGENTS renames Verify heading", agents, _replace("## Verify\n", "## Checks\n"),
         "AGENTS.md has no ## Verify section"),
        ("verify.sh has no steps", sh, lambda _: "#!/bin/bash\necho hi\n",
         "no step N/M calls found"),
        ("verify.sh renames step 1", sh,
         _replace('"vault guard"', '"vault path check"'),
         "step 1/10 label is 'vault path check', expected 'vault guard'"),
        ("verify.sh swaps format and clippy", sh,
         _replace(f"{fmt_block}\n{lint_block}", swapped),
         "step 5/10 label is 'lint (clippy)', expected 'format'"),
        ("verify.sh moves step 0 last", sh,
         _chain(_replace(step0, "  :\n"), append(step0.strip())),
         "out of order in the source"),
        ("verify.sh comments out step 0", sh, _replace("  step 0/10", "  : # step 0/10"),
         "must call step 0/10 exactly once, found 0"),
        ("verify.sh deletes step 0", sh, _replace(step0, "  :\n"),
         "must call step 0/10 exactly once, found 0"),
        ("verify.sh duplicates step 0", sh, _replace(step0, step0 * 2),
         "must call step 0/10 exactly once, found 2"),
        ("verify.sh drops step 3", sh, _drop_line("step 3/10"),
         "main steps are [1, 2, 4, 5, 6, 7, 8, 9, 10]"),
        ("verify.sh duplicates step 1", sh, append('step 1/10 "vault guard"'),
         "main steps are [1, 1, 2,"),
        ("verify.sh mixes denominators", sh, _replace("step 3/10", "step 3/11"),
         "mixed denominators: [10, 11]"),
        ("verify.sh single-quoted extra step", sh, append("step 11/10 'extra'"),
         "unrecognized step call \"step 11/10 'extra'\""),
        ("verify.sh step after &&", sh, append('true && step 11/10 "extra"'),
         "unrecognized step call 'true && step 11/10"),
        ("verify.sh step after then", sh, append('if true; then step 11/10 "x"; fi'),
         "unrecognized step call 'if true; then step"),
        bad_call("verify.sh step in subshell", "(step 11/10 'extra')"),
        bad_call("verify.sh step after assignment", 'FOO=1 step 11/10 "extra"'),
        bad_call("verify.sh step after redirect", '>/dev/null step 11/10 "extra"'),
        ("SKILL adds backticked deploy to an entry", skill,
         _replace("fmt, clippy", "fmt `deploy`, clippy"),
         "SKILL.md Full gate entry 5 is 'fmt deploy', expected 'fmt' (step 5/10)"),
        ("SKILL detaches 0/10 from the preflight phrase", skill,
         _replace("step 0/10 headless preflight", "step 10/10 headless preflight; see 0/10"),
         "SKILL.md Full gate does not mention step 0/10 (Linux preflight) exactly once as "
         "'Linux adds step 0/10 headless preflight' (found 0/10 1 time(s), the phrase 0)"),
    ]


def run_spec(check_script: Path) -> int:
    py = sys.executable
    good = ROOT / FIXTURES_REL / "good"
    unchanged = ("unchanged good tree", "AGENTS.md", lambda text: text, None)
    for name, rel, mutate, expected in [unchanged, *_spec_cases()]:
        tmp = Path(tempfile.mkdtemp(prefix="verify-docs-spec-"))
        try:
            shutil.copytree(good, tmp, dirs_exist_ok=True)
            target = tmp / rel
            target.write_text(mutate(target.read_text()))
            proc = subprocess.run(
                [py, str(check_script), "--repo-root", str(tmp)],
                capture_output=True,
                text=True,
            )
        except ValueError as exc:
            print(f"spec FAIL {name}: {exc}", file=sys.stderr)
            return 1
        finally:
            shutil.rmtree(tmp, ignore_errors=True)
        if expected is None:
            ok = proc.returncode == 0
        else:
            ok = proc.returncode == 1 and expected in proc.stderr
        if not ok:
            print(
                f"spec FAIL {name}: expected {expected or 'pass'!r}, "
                f"got exit {proc.returncode}",
                file=sys.stderr,
            )
            print(proc.stderr or proc.stdout, file=sys.stderr)
            return 1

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

    def test_step_detection_ignores_definitions_comments_and_strings(self) -> None:
        for line in (
            "step() { printf '%s' \"$1\"; }",
            "# then; step 1/10",
            "true # && step 1/10",
            "echo 'a; step 1/10'",
            'echo "run && step 1/10"',
            "echo step >/dev/null 2>&1",
        ):
            self.assertFalse(_invokes_step(line), line)
        for line in ("step 11/10 'x'", "x; step", "a || step 1/10", "then step 1/10",
                     'echo "$(step 1/10)"', 'echo "`step 1/10`"', 'x="a b" 2>&1 step'):
            self.assertTrue(_invokes_step(line), line)
        self.assertIsNone(STEP_CALL_RE.match('step "1/10 "x"'))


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