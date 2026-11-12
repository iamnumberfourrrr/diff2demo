import type { Plan } from './plan/types.ts';
import type { RehearsalReport } from './rehearse.ts';

/** Markdown account of every Rehearsal round: what failed, what Fingerprints and Repairs changed. */
export function renderReport(plan: Plan, r: RehearsalReport): string {
  const lines = [`# Rehearsal: ${plan.title}`, '', `**Result:** ${r.passed ? 'passed' : 'failed — no Recording was made'}`, ''];
  r.rounds.forEach((round, n) => {
    const run = round.run;
    lines.push(`## Round ${n + 1}`, '');
    plan.steps.forEach((_, i) => {
      const status = i < run.completed ? '✓ passed' : run.failure?.step === i ? '✗ failed' : '· not reached';
      lines.push(`- Step ${i + 1}: ${status}`);
    });
    if (run.failure?.step === -1) lines.push('- Setup: ✗ failed');
    lines.push('');
    for (const fix of run.fingerprintFixes) lines.push(`- Fingerprint: ${fix}`);
    if (run.fingerprintFixes.length) lines.push('');
    if (run.failure) {
      const f = run.failure;
      lines.push(`**Failure** in ${f.step < 0 ? 'Setup' : `Step ${f.step + 1}`}, action ${f.action + 1}: ${f.error}`, '', `Page: ${f.url}`, '');
    }
    if (round.repair) {
      const strip = (v: unknown) => JSON.stringify(v, (k, x) => (k === 'fingerprint' || k === 'toFingerprint' ? undefined : x), 2);
      lines.push(`**Repair** of ${round.repair.step < 0 ? 'Setup' : `Step ${round.repair.step + 1}`}:`, '',
        'Before:', '```json', strip(round.repair.before), '```', 'After:', '```json', strip(round.repair.after), '```', '');
    }
    if (round.repairError) lines.push(`**Repair failed:** ${round.repairError}`, '');
  });
  return lines.join('\n');
}
