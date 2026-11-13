import type { CSSProperties } from 'react';
import type { Action, Box, DemoDetail } from '../../shared/api.ts';

export type Viewport = DemoDetail['viewport'];

/** Position a viewport-pixel box as percentages of the viewport. */
export function boxStyle(box: Box, viewport: Viewport): CSSProperties {
  return {
    left: `${(box.x / viewport.width) * 100}%`,
    top: `${(box.y / viewport.height) * 100}%`,
    width: `${(box.width / viewport.width) * 100}%`,
    height: `${(box.height / viewport.height) * 100}%`,
  };
}

/** Fingerprint box of an Action, if it has one. */
export function boxOf(a: Action): Box | undefined {
  return 'fingerprint' in a ? a.fingerprint?.box : undefined;
}

export function GuideShot({
  viewport,
  shot,
  actions,
  selected,
  failed,
  onSelect,
}: {
  viewport: Viewport;
  shot: string | null | undefined;
  actions: Action[];
  selected?: number;
  failed?: number;
  onSelect?: (action: number) => void;
}) {
  return (
    <figure className="guide">
      <div className="guide-frame" style={{ aspectRatio: `${viewport.width} / ${viewport.height}` }}>
        {shot ? (
          <img src={shot} alt="Guide shot of this Step" />
        ) : (
          <div className="guide-empty">No Guide shot yet. Rehearse the Demo to capture one.</div>
        )}
        {actions.map((a, j) => {
          const box = boxOf(a);
          if (!box) return null;
          const cls = ['fp-box', selected === j && 'selected', failed === j && 'failed'].filter(Boolean).join(' ');
          return (
            <button
              key={j}
              type="button"
              className={cls}
              style={boxStyle(box, viewport)}
              aria-label={`Action ${j + 1}`}
              onClick={() => onSelect?.(j)}
            />
          );
        })}
      </div>
      <figcaption>Guide shot. Boxes mark each Action's Fingerprint.</figcaption>
    </figure>
  );
}
