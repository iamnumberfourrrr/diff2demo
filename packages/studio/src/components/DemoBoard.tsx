import type { DemoState, DemoSummary } from '../../shared/api.ts';
import { ago, DEMO_STATE_LABEL, stateTone } from '../lib/format.ts';
import { demoHref } from '../router.ts';

/** Failures first, then work in flight, then everything else; newest first inside each. */
const RANK: Record<DemoState, number> = {
  error: 0,
  'needs-repair-decision': 0,
  planning: 1,
  recording: 1,
  rendering: 1,
  draft: 2,
  recorded: 2,
  rendered: 2,
};

/** A project's Demos as storyboard sheets: the first Guide shot, the title, where it came from, its state. */
export function DemoBoard({ demos }: { demos: DemoSummary[] }) {
  if (demos.length === 0) {
    return (
      <div className="empty">
        <strong>No Demos yet</strong>
        Start one below, from commits, a Brief, or a blank page.
      </div>
    );
  }
  const sorted = [...demos].sort((a, b) => RANK[a.state] - RANK[b.state] || (a.updatedAt < b.updatedAt ? 1 : -1));
  return (
    <ul className="demo-board">
      {sorted.map((d) => (
        <li key={d.id}>
          <DemoSheet demo={d} />
        </li>
      ))}
    </ul>
  );
}

function DemoSheet({ demo }: { demo: DemoSummary }) {
  const tone = stateTone(demo.state);
  return (
    <a className={tone === 'failed' ? 'demo-sheet failed' : 'demo-sheet'} href={demoHref(demo.id)}>
      <span className="demo-sheet-shot">
        {demo.thumbUrl ? <img src={demo.thumbUrl} alt="" loading="lazy" /> : <span className="demo-sheet-blank">Not filmed yet</span>}
      </span>
      <span className="demo-sheet-body">
        <span className="demo-sheet-head">
          <span className="demo-title" title={demo.title}>{demo.title}</span>
          <span className={`badge small ${demo.state === 'rendered' ? 'done' : tone ?? ''}`}>{DEMO_STATE_LABEL[demo.state]}</span>
        </span>
        <span className="demo-sheet-source">{source(demo)}</span>
        <span className="muted meta">
          {demo.steps} {demo.steps === 1 ? 'Step' : 'Steps'} · updated {ago(demo.updatedAt)}
        </span>
      </span>
    </a>
  );
}

/** Where the Demo was planned from, in one line: the commits, the uncommitted work, the Brief, or nothing. */
function source(demo: DemoSummary) {
  if (demo.change?.uncommitted) return <><code className="sha-chip">uncommitted</code> {demo.change.subject}</>;
  if (demo.change) {
    const first = demo.change.shas[0]?.slice(0, 7);
    const more = demo.change.shas.length > 1 ? ` +${demo.change.shas.length - 1}` : '';
    return <><code className="sha-chip">{first}{more}</code> {demo.change.subject}</>;
  }
  if (demo.brief) return <><code className="sha-chip">Brief</code> {demo.brief}</>;
  return <span className="muted">Blank, taught on the Live Page</span>;
}
