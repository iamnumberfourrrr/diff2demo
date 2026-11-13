import type { Plan } from './plan/types.ts';
import type { RecordReport } from './takes.ts';

/** Markdown account of a recording run: which Steps were filmed, what failed, what Fingerprints and Repairs changed. */
export function renderReport(plan: Plan, r: RecordReport): string {
  const lines = [`# Recording: ${plan.title}`, '', `**Result:** ${r.passed ? 'every Step filmed' : 'stopped: a Step could not be filmed'}`, ''];
  const filmed = new Set(r.filmed);
  plan.steps.forEach((_, i) => {
    const status = filmed.has(i) ? '✓ filmed' : r.failure?.step === i ? '✗ failed (not filmed)' : '· not filmed in this run';
    lines.push(`- Step ${i + 1}: ${status}`);
  });
  if (r.failure?.step === -1) lines.push('- Setup: ✗ failed');
  lines.push('');
  for (const fix of r.fingerprintFixes) lines.push(`- Fingerprint: ${fix}`);
  if (r.fingerprintFixes.length) lines.push('');
  const strip = (v: unknown) => JSON.stringify(v, (k, x) => (k === 'fingerprint' || k === 'toFingerprint' ? undefined : x), 2);
  for (const rep of r.repairs) {
    lines.push(`**Repair** of ${rep.step < 0 ? 'Setup' : `Step ${rep.step + 1}`} (${rep.accepted ? 'accepted' : 'rejected'}):`, '',
      'Before:', '```json', strip(rep.before), '```', 'After:', '```json', strip(rep.after), '```', '');
  }
  if (r.failure) {
    const f = r.failure;
    lines.push(`**Failure** in ${f.step < 0 ? 'Setup' : `Step ${f.step + 1}`}, action ${f.action + 1}: ${f.error}`, '', `Page: ${f.url}`, '');
  }
  if (r.repairError) lines.push(`**Repair failed:** ${r.repairError}`, '');
  return lines.join('\n');
}
