import { MapPinOff } from 'lucide-react';

const WHY: Record<'unknown' | 'elsewhere' | 'url', string> = {
  unknown: 'The Studio does not know whether the Live Page is where the Plan would be here.',
  elsewhere: 'The Live Page was last in step with the Plan at another point, so filming may not find this page.',
  url: 'You browsed away from where the Plan leaves the page, so filming may not find it.',
};

/** Shown before writing at a point the Live Page may not match: offers to fix the Plan or the page first. */
export function OffPlanBanner({
  reason,
  gotoPath,
  doing,
  busy,
  onGoto,
  onReplay,
  onAnyway,
  onCancel,
}: {
  reason: 'unknown' | 'elsewhere' | 'url';
  /** The Live Page's address as a "Go to" would write it; absent when adding one would not help. */
  gotoPath?: string;
  /** What waits for the answer, e.g. "add this Action" or "Teach". */
  doing: string;
  busy: boolean;
  onGoto?: () => void;
  onReplay: () => void;
  onAnyway?: () => void;
  onCancel?: () => void;
}) {
  return (
    <div className="banner quiet off-plan" role="alert">
      <MapPinOff size={18} strokeWidth={1.75} aria-hidden="true" />
      <div>
        <strong>The Live Page is off the Plan.</strong>
        <p>{WHY[reason]}</p>
      </div>
      <div className="off-plan-actions">
        {onGoto && gotoPath && (
          <button type="button" className="btn small primary" disabled={busy} onClick={onGoto}>
            Add "Go to {gotoPath}" first
          </button>
        )}
        <button type="button" className="btn small" disabled={busy} onClick={onReplay}>Replay to here</button>
        {onAnyway && (
          <button type="button" className="btn small" disabled={busy} onClick={onAnyway}>{doing} anyway</button>
        )}
        {onCancel && (
          <button type="button" className="btn small" disabled={busy} onClick={onCancel}>Cancel</button>
        )}
      </div>
    </div>
  );
}
