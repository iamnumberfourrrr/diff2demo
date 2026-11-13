import type { CSSProperties } from 'react';
import { LoaderCircle } from 'lucide-react';
import type { StepStatus } from '../../shared/api.ts';

/** Check drawn inside a boxed corner stamp when the Step passed. */
export function CheckMark() {
  return (
    <svg className="mark mark-check" viewBox="0 0 24 24" aria-hidden="true">
      <path d="M4.5 12.8 9.6 18 19.5 6.2" pathLength={1} />
    </svg>
  );
}

/** Red-pencil ring drawn around a failed sheet, outside its border. */
export function PencilRing() {
  return (
    <svg className="ring" viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true">
      <rect x="2" y="2" width="96" height="96" vectorEffect="non-scaling-stroke" />
    </svg>
  );
}

/** Corner brackets marking a frame whose Repair was accepted. */
export function CorrectionBrackets() {
  return (
    <svg className="brackets" viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true">
      <path
        d="M1.5 14 V1.5 H14 M86 1.5 H98.5 V14 M98.5 86 V98.5 H86 M14 98.5 H1.5 V86"
        vectorEffect="non-scaling-stroke"
      />
    </svg>
  );
}

/** Red cross stamped on a failed frame. */
export function FailX() {
  return (
    <svg className="fail-x mark" viewBox="0 0 24 24" aria-label="Failed" role="img">
      <path d="M6 6 18 18" pathLength={1} />
      <path d="M18 6 6 18" pathLength={1} />
    </svg>
  );
}

/** Status dot for the floor tally: filled when the Steps are settled, outlined when not reached. */
export function StatusDot({ filled = false }: { filled?: boolean }) {
  return (
    <svg className={filled ? 'dot filled' : 'dot'} viewBox="0 0 8 8" aria-hidden="true">
      <circle cx="4" cy="4" r="3" />
    </svg>
  );
}

export function Spinner() {
  return <LoaderCircle className="spin" size={22} strokeWidth={1.75} aria-label="Running" role="img" />;
}

/** Marks drawn over a frame's shot. A not-reached frame gets a hatch class instead; see FrameGrid.
 *  `index` is the frame's place on the sheet order; it staggers the check draw. */
export function ShotMarks({
  status,
  rehearsing,
  index = 0,
}: {
  status: StepStatus | undefined;
  rehearsing: boolean;
  index?: number;
}) {
  if (status === undefined) return null;
  const delay = { '--i': index } as CSSProperties;
  switch (status) {
    case 'running':
      return <span className="mark-slot" key={status}><Spinner /></span>;
    case 'pending':
      return rehearsing ? <span className="mark-slot" key={status}><Spinner /></span> : null;
    case 'passed':
      return (
        <span className="stamp" style={delay} key={status}>
          <CheckMark />
        </span>
      );
    case 'repaired':
      return (
        <>
          <span className="mark-slot" key={status}>
            <CorrectionBrackets />
          </span>
          <span className="stamp" style={delay} key={status}>
            <CheckMark />
          </span>
        </>
      );
    case 'failed':
      return (
        <span className="stamp stamp-fail" style={delay} key={status}>
          <FailX />
        </span>
      );
    case 'not-reached':
      return null;
  }
}

/** Marks drawn around a whole sheet: the red-pencil ring and its "Repair ready" tab. */
export function SheetMarks({ status, repairReady }: { status: StepStatus | undefined; repairReady: boolean }) {
  if (status !== 'failed') return null;
  return (
    <span className="sheet-mark" key={status}>
      <PencilRing />
      {repairReady && <span className="repair-tab">Repair ready</span>}
    </span>
  );
}
