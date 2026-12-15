import assert from 'node:assert/strict';
import { test } from 'node:test';
import { checkPrBody } from './pr-body-check.mjs';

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
