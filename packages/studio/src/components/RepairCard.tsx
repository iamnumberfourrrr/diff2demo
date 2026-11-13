import { Check, TriangleAlert, X } from 'lucide-react';
import type { DemoDetail } from '../../shared/api.ts';
import { activeFailure } from '../lib/rehearsal.ts';
import { type RepairRow, repairRows, repairSide } from '../lib/plan.ts';

/** One side of the Repair: Before shows the replaced values struck through, After shows the new ones in blue. */
function RepairSide({ rows, side }: { rows: RepairRow[]; side: 'before' | 'after' }) {
  return (
    <ol className="diff">
      {rows.map((r, i) => {
        const value = side === 'before' ? r.was : r.now;
        if (value === undefined) return null;
        const changed = r.was !== r.now;
        if (!changed) return <li key={i} className="same">{value}</li>;
        return (
          <li key={i} className="changed">
            {side === 'before' ? <s className="was">{value}</s> : <span className="now">{value}</span>}
          </li>
        );
      })}
    </ol>
  );
}

export function RepairCard({
  demo,
  busy,
  onDecide,
}: {
  demo: DemoDetail;
  busy: boolean;
  onDecide: (accept: boolean) => void;
}) {
  const rehearsal = demo.rehearsal;
  const proposal = rehearsal?.proposal;
  if (!rehearsal || !proposal) return null;
  const failure = activeFailure(rehearsal);
  const where = proposal.step < 0 ? 'Setup' : `Step ${proposal.step + 1}`;
  const beforeNarration = repairSide(proposal.before).narration;
  const afterNarration = repairSide(proposal.after).narration;
  const narrationChanged = beforeNarration !== undefined && beforeNarration !== afterNarration;
  const rows = repairRows(proposal.before, proposal.after);

  return (
    <section className="repair" aria-labelledby="repair-title">
      <header>
        <TriangleAlert size={20} strokeWidth={1.75} aria-hidden="true" />
        <h2 id="repair-title" tabIndex={-1}>Repair proposed for {where}</h2>
        <span className="repair-by">by {proposal.by}</span>
      </header>
      {failure && (
        <div className="repair-error">
          <span className="mono">{failure.error}</span>
          <span className="mono muted">{failure.url}</span>
        </div>
      )}
      <div className="repair-compare">
        <div className="repair-row before">
          <span className="repair-label">Before</span>
          <div className="repair-body">
            {narrationChanged && <p className="narration-was">{beforeNarration}</p>}
            <RepairSide rows={rows} side="before" />
          </div>
        </div>
        <div className="repair-row after">
          <span className="repair-label">After</span>
          <div className="repair-body">
            {narrationChanged && <p className="narration-now">{afterNarration}</p>}
            <RepairSide rows={rows} side="after" />
          </div>
        </div>
      </div>
      <p className="muted">Accept to change your Plan, or reject it and fix the {where} yourself.</p>
      <div className="repair-actions">
        <button type="button" className="btn primary" disabled={busy} onClick={() => onDecide(true)}>
          <Check size={16} strokeWidth={1.75} aria-hidden="true" /> Accept Repair
        </button>
        <button type="button" className="btn" disabled={busy} onClick={() => onDecide(false)}>
          <X size={16} strokeWidth={1.75} aria-hidden="true" /> Reject
        </button>
      </div>
    </section>
  );
}
