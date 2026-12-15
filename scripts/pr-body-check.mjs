#!/usr/bin/env node
/**
 * PR body lint: the ## Purpose block (Why, Value, Priority, Outcome achieved, Proof, Risk and rollback)
 * plus exactly one priority:P1|P2|P3 and one value:high|medium|low label that match the block.
 * Ported from phasmly scripts/pr-body-check.mjs (phasmly PR #899), minus phasmly's verify/template checks.
 * Dependabot / Renovate PRs and one-line chores are exempt. Inputs come from env (set by the workflow):
 * PR_BODY, PR_TITLE, PR_AUTHOR, PR_LABELS (JSON array of label names).
 * Run the test: node --test scripts/pr-body-check.spec.mjs
 */
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const BOT_AUTHORS = new Set(['dependabot[bot]', 'app/dependabot', 'renovate[bot]']);

export function stripHtmlComments(text) {
  let out = '';
  let i = 0;
  while (i < text.length) {
    const start = text.indexOf('<!--', i);
    if (start === -1) {
      out += text.slice(i);
      break;
    }
    out += text.slice(i, start);
    const end = text.indexOf('-->', start + 4);
    if (end === -1) break;
    i = end + 3;
  }
  return out;
}

function purposeSection(body) {
  const m = body.match(/^##\s+Purpose\s*\n([\s\S]*?)(?=^##\s+\S)/im);
  return m ? m[1] : (body.match(/^##\s+Purpose\s*\n([\s\S]*)$/im)?.[1] ?? '');
}

function fieldText(text) {
  const value = text.trim();
  return /^<[^<>]*>$/.test(value) ? '' : value;
}

function fieldLine(section, label) {
  const esc = label.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const m = section.match(
    new RegExp(
      `(?:^|[\\n·])\\s*(?:[-*]\\s+)?\\*{0,2}${esc}\\*{0,2}:\\*{0,2}[ \\t]*([^\\n·]*)`,
      'i'
    )
  );
  return m ? fieldText(m[1]) : '';
}

function valueAndPriority(section) {
  const valueLine = fieldLine(section, 'Value');
  const inline = valueLine.match(/^(?:(.*)\s+)?\*{0,2}Priority\*{0,2}:\*{0,2}\s*(.*)$/i);
  const value = inline ? (inline[1] ?? '') : valueLine;
  const priority = fieldLine(section, 'Priority') || inline?.[2] || '';
  return {
    value: /^High\s*\|\s*Medium\s*\|\s*Low\b/i.test(value)
      ? undefined
      : value.match(/^(High|Medium|Low)\b/i)?.[1].toLowerCase(),
    priority: /^P1\s*\|\s*P2\s*\|\s*P3$/.test(priority)
      ? undefined
      : priority.match(/^(P[123])\b/)?.[1],
  };
}

export function purposeFieldErrors(body) {
  const s = purposeSection(stripHtmlComments(body));
  const errors = [];
  const why = fieldLine(s, 'Why');
  const { value, priority } = valueAndPriority(s);
  if (!/\S/.test(why)) errors.push('Purpose field Why is missing or empty');
  if (!value) {
    errors.push('Purpose field Value must be High, Medium, or Low');
  }
  if (!priority) {
    errors.push('Purpose field Priority must be P1, P2, or P3');
  }
  if (!/\S/.test(fieldLine(s, 'Outcome achieved'))) {
    errors.push('Purpose field Outcome achieved is missing or empty');
  }
  const proof = fieldLine(s, 'Human-readable proof') || fieldLine(s, 'Proof');
  if (!/\S/.test(proof)) {
    errors.push('Purpose field Human-readable proof (or Proof) is missing or empty');
  }
  if (!/\S/.test(fieldLine(s, 'Risk and rollback'))) {
    errors.push('Purpose field Risk and rollback is missing or empty');
  }
  return errors;
}

/** Exactly one priority:P1|P2|P3 and one value:high|medium|low label, matching the Purpose block. */
export function labelErrors(body, labels) {
  const errors = [];
  const names = (labels ?? []).map((l) => (typeof l === 'string' ? l : l?.name)).filter(Boolean);
  const s = purposeSection(stripHtmlComments(body ?? ''));
  const { value: blockValue, priority: blockPriority } = valueAndPriority(s);
  const pick = (prefix, allowed, expected) => {
    const found = names.filter((n) => n.toLowerCase().startsWith(`${prefix}:`));
    if (found.length !== 1) {
      errors.push(
        `PR needs exactly one ${prefix}:* label (${allowed}); found ${found.length ? found.join(', ') : 'none'}`
      );
      return;
    }
    const got = found[0].slice(prefix.length + 1);
    if (!allowed.split('|').some((a) => a.toLowerCase() === got.toLowerCase())) {
      errors.push(`label ${found[0]} is not one of ${allowed}`);
    } else if (expected && got.toLowerCase() !== expected.toLowerCase()) {
      errors.push(`label ${found[0]} does not match Purpose ${prefix === 'value' ? 'Value' : 'Priority'}: ${expected}`);
    }
  };
  pick('priority', 'P1|P2|P3', blockPriority);
  pick('value', 'high|medium|low', blockValue);
  return errors;
}

export function isExemptFromFullBody({ author, title, body }) {
  if (BOT_AUTHORS.has(author ?? '')) return true;
  if (!/^chore:/i.test(title ?? '')) return false;
  const lines = (body ?? '')
    .split('\n')
    .map((l) => l.trim())
    .filter((l) => l && !l.startsWith('<!--') && !/^#/.test(l));
  const why = lines.length === 1 && lines[0].match(/^\*{0,2}Why\*{0,2}:\*{0,2}\s+(\S.*)/);
  return Boolean(why && fieldText(stripHtmlComments(why[1])));
}

export function checkPrBody({ body, author, title, labels }) {
  if (BOT_AUTHORS.has(author ?? '')) return { ok: true, errors: [] };
  if (!body?.trim()) return { ok: false, errors: ['PR body is empty'] };
  if (isExemptFromFullBody({ author, title, body })) return { ok: true, errors: [] };

  const errors = [];
  if (!/^##\s+Purpose\s*$/im.test(body)) errors.push('missing heading: ## Purpose');
  errors.push(...purposeFieldErrors(body));
  errors.push(...labelErrors(body, labels));
  return { ok: errors.length === 0, errors };
}

function main() {
  const labels = JSON.parse(process.env.PR_LABELS || '[]');
  const result = checkPrBody({
    body: process.env.PR_BODY ?? '',
    title: process.env.PR_TITLE ?? '',
    author: process.env.PR_AUTHOR ?? '',
    labels,
  });
  if (!result.ok) {
    for (const e of result.errors) console.error(`pr-body-check: ${e}`);
    process.exit(1);
  }
  console.log('pr-body-check: ok');
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main();
