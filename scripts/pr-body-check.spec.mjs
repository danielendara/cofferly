import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { test } from 'node:test';
import { checkPrBody } from './pr-body-check.mjs';

// Embedded copy of phasmly-template-fixture.md for repos without a template.
const PHASMLY_TEMPLATE = `## Purpose
- Why: <one plain sentence; may carry over from the issue>
- Value: High | Medium | Low — <what we gain or avoid>
- Priority: P1 | P2 | P3
- Outcome achieved: <past tense, plain words>
- Human-readable proof: <what a person can now see or check: screenshot, header, short live check>
- Risk and rollback: <revert this PR, or migration/undo note>

## Why

<!-- The reasoning. What user need or technical debt prompted this? -->

## Verification
<!-- Paste the tail of npm run verify (same as scripts/verify.sh) in a fenced code block; it must end with ===== verify: ALL STEPS PASSED =====. Add a Mutation proof line (break → failing test/check → restore → pass). State "No migration" or "MIGRATION FIRST" (with the exact step). Docs/config-only PRs: replace this entire section body with exactly N/A: docs/config-only (no other text). -->

No migration.

## What changed

<!-- Brief description of the change. What problem does it solve? -->

## How tested

<!-- How did you verify this works? -->

- [ ] Tested locally with \`npm run dev\`
- [ ] Tested on the preview URL (Workers Builds preview)
- [ ] Mobile tested (if UI change)

## Checklist

- [ ] Type-check passes (\`npm run typecheck\`)
- [ ] Lint passes (\`npm run lint\`)
- [ ] Tests pass with coverage floors (\`npm run test:coverage\`)
- [ ] Production build + CSP/prerender/hydration guards pass (\`npm run build\`)
- [ ] Playwright runtime smoke passes when the change touches a cross-process user journey (\`npm run e2e\`)
- [ ] No secrets in the diff
- [ ] Conventional commit format on commits
- [ ] Updated relevant docs (README / INFRASTRUCTURE / DESIGN / CONTEXT / AGENTS) if needed
- [ ] **New schema migration?** Apply it to prod **before merging** — \`npm run db:migrate:remote\` (Workers Builds ships code but does NOT run migrations; merge-first means the new code 500s until the schema catches up). Involved/destructive? Back up + apply deliberately — see INFRASTRUCTURE.md §2.

## Screenshots / preview

<!-- For UI changes, drop a screenshot or paste the preview URL -->
`;
const specDir = new URL('./', import.meta.url);
const repoRoot = specDir.pathname.endsWith('/scripts/') ? new URL('../', specDir) : specDir;
const templatePath = [
  '.github/pull_request_template.md',
  '.github/PULL_REQUEST_TEMPLATE.md',
  '.github/PULL_REQUEST_TEMPLATE/pull_request_template.md',
].map((path) => new URL(path, repoRoot)).find((path) => existsSync(path));
const template = templatePath ? readFileSync(templatePath, 'utf8') : PHASMLY_TEMPLATE;

const body = (extra = '') =>
  '## Purpose\n' +
  '**Why:** Nothing fails a PR that skips the Purpose block.\n' +
  '**Value:** Medium · **Priority:** P3\n' +
  '**Outcome achieved:** CI now fails PRs missing the block.\n' +
  '**Proof:** node --test scripts/pr-body-check.spec.mjs, all passing.\n' +
  '**Risk and rollback:** Revert this PR.\n' +
  extra;
const ok = ['priority:P3', 'value:medium'];
const run = (o) => checkPrBody({ title: 'feat: x', author: 'danielendara', labels: ok, body: body(), ...o });

test('valid body with matching labels passes', () => {
  assert.deepEqual(run({}), { ok: true, errors: [] });
});

test('bullet-style fields pass', () => {
  const b = body().replace('**Value:** Medium · **Priority:** P3', '- Value: Medium\n- Priority: P3');
  assert.equal(run({ body: b }).ok, true);
});

for (const field of ['Why', 'Outcome achieved', 'Proof', 'Risk and rollback']) {
  test(`missing ${field} fails`, () => {
    const b = body().replace(new RegExp(`\\*\\*${field}:\\*\\*[^\\n]*\\n`), '');
    const r = run({ body: b });
    assert.equal(r.ok, false);
    assert.match(r.errors.join('\n'), new RegExp(field.split(' ')[0]));
  });
}

test('missing Value or Priority fails', () => {
  const r = run({ body: body().replace('**Value:** Medium · **Priority:** P3\n', '') });
  assert.equal(r.ok, false);
  assert.equal(r.errors.length, 2);
});

test('missing ## Purpose heading fails', () => {
  assert.equal(run({ body: body().replace('## Purpose\n', '') }).ok, false);
});

test('missing label fails', () => {
  assert.equal(run({ labels: ['priority:P3'] }).ok, false);
  assert.equal(run({ labels: ['value:medium'] }).ok, false);
  assert.equal(run({ labels: [] }).ok, false);
});

test('label that does not match the block fails', () => {
  const v = run({ labels: ['priority:P3', 'value:high'] });
  assert.equal(v.ok, false);
  assert.match(v.errors.join('\n'), /does not match Purpose Value: medium/);
  const p = run({ labels: ['priority:P1', 'value:medium'] });
  assert.equal(p.ok, false);
  assert.match(p.errors.join('\n'), /does not match Purpose Priority: P3/);
});

test('two priority labels fail', () => {
  assert.equal(run({ labels: ['priority:P3', 'priority:P2', 'value:medium'] }).ok, false);
});

test('dependabot and renovate pass with no body or labels', () => {
  for (const author of ['dependabot[bot]', 'app/dependabot', 'renovate[bot]']) {
    assert.equal(run({ author, body: '', labels: [] }).ok, true);
  }
});

test('empty body fails; one-line chore Why passes', () => {
  assert.equal(run({ body: '  ' }).ok, false);
  assert.equal(run({ title: 'chore: bump', body: '**Why:** Version bump.', labels: [] }).ok, true);
});

test('template comments do not count as field text', () => {
  const b = body().replace('**Why:** Nothing fails a PR that skips the Purpose block.', '**Why:** <!-- fill in -->');
  assert.equal(run({ body: b }).ok, false);
});

test('unedited PR template fails with priority:P1 and value:high', () => {
  assert.ok(templatePath || template === PHASMLY_TEMPLATE);
  assert.match(template, /^## Purpose\b/m);
  assert.equal(run({ body: template, labels: ['priority:P1', 'value:high'] }).ok, false);
});

test('filled-in PR template passes with matching labels', () => {
  const filled = template
    .replace(/<(?!!--)[^<>\r\n]+>/g, 'Document the change for reviewers')
    .replace(/High\s*\|\s*Medium\s*\|\s*Low/gi, 'Medium')
    .replace(/P1\s*\|\s*P2\s*\|\s*P3/g, 'P3');
  assert.notEqual(filled, template);
  assert.deepEqual(run({ body: filled, labels: ['priority:P3', 'value:medium'] }), { ok: true, errors: [] });
});

test('Value and Priority on one line pass with matching labels', () => {
  for (const priority of ['**Priority:** P3', 'Priority: P3']) {
    const b = body().replace('**Value:** Medium · **Priority:** P3', '**Value:** Low — <rationale> ' + priority);
    assert.deepEqual(run({ body: b, labels: ['priority:P3', 'value:low'] }), { ok: true, errors: [] });
  }
});

test('one-line Why fails for a feat title', () => {
  assert.equal(run({ title: 'feat: add a feature', body: '**Why:** Explain the feature.', labels: [] }).ok, false);
});

test('a field containing only an angle-bracket placeholder fails', () => {
  const b = body().replace('Nothing fails a PR that skips the Purpose block.', '<one plain sentence>');
  assert.deepEqual(run({ body: b }).errors, ['Purpose field Why is missing or empty']);
  assert.equal(run({ title: 'chore: bump', body: '**Why:** <one plain sentence>', labels: [] }).ok, false);
});

test('Value option list fails', () => {
  for (const options of ['High | Medium | Low', 'High|Medium  | Low']) {
    const b = body().replace('**Value:** Medium', '**Value:** ' + options);
    assert.deepEqual(run({ body: b }).errors, ['Purpose field Value must be High, Medium, or Low']);
  }
});

test('Priority option list fails', () => {
  for (const options of ['P1 | P2 | P3', 'P1|P2  | P3']) {
    const b = body().replace('**Priority:** P3', '**Priority:** ' + options);
    assert.deepEqual(run({ body: b }).errors, ['Purpose field Priority must be P1, P2, or P3']);
  }
});
