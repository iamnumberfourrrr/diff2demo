import { useEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type PointerEvent, type ReactNode } from 'react';
import { useLiveFrames } from './useLiveFrames.ts';
import type { Box, LiveInput, LivePageView } from '../../../shared/api.ts';

const BUTTONS = ['left', 'middle', 'right'] as const;
/** Hover feedback in Pick mode asks the server at most this often. */
const HOVER_MS = 100;

/** A box on the Live Page as CSS percentages of the stage, so overlays scale with the stream. */
export function boxPercent(b: Box, viewport: { width: number; height: number }) {
  return {
    left: `${(b.x / viewport.width) * 100}%`,
    top: `${(b.y / viewport.height) * 100}%`,
    width: `${(b.width / viewport.width) * 100}%`,
    height: `${(b.height / viewport.height) * 100}%`,
  };
}

/**
 * The streamed page. In browse mode the author's pointer, wheel and keys go to the page; in Pick mode the pointer
 * asks what is under it and a click picks it. Overlays (boxes, menus) are drawn by the caller as children.
 */
export function LiveSurface({
  live,
  streaming,
  epoch,
  picking,
  onInput,
  onHoverAt,
  onPickAt,
  onEscape,
  onCopy,
  children,
}: {
  live: LivePageView;
  /** Whether to load the stream: the stage is shown and the browser tab is visible. */
  streaming: boolean;
  /** Changes each time the Live Page opens, so the <img> reconnects to the new stream. */
  epoch: number;
  picking: boolean;
  onInput: (e: LiveInput) => void;
  onHoverAt: (x: number, y: number) => void;
  onPickAt: (x: number, y: number) => void;
  onEscape: () => void;
  /** Cmd/Ctrl+C: put the Live Page's selected text on the clipboard. */
  onCopy: () => void;
  children?: ReactNode;
}) {
  const frameRef = useRef<HTMLDivElement>(null);
  const lastHover = useRef(0);
  const composing = useRef(false);
  /** Pencil rings where the author pressed: red while Teach records it, blue otherwise. Each removes itself when drawn. */
  const [marks, setMarks] = useState<{ id: number; x: number; y: number; teach: boolean }[]>([]);
  const markId = useRef(0);
  const { viewport } = live;
  const interactive = live.state === 'live';

  /** Client coordinates → Live Page CSS px. */
  const at = (clientX: number, clientY: number) => {
    const r = frameRef.current!.getBoundingClientRect();
    return {
      x: Math.round(((clientX - r.left) / r.width) * viewport.width),
      y: Math.round(((clientY - r.top) / r.height) * viewport.height),
    };
  };

  // React's wheel listener is passive: a native one can keep the Studio itself from scrolling.
  useEffect(() => {
    const el = frameRef.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      if (!interactive || picking) return;
      e.preventDefault();
      const p = at(e.clientX, e.clientY);
      // Firefox and some mice report lines or pages, not pixels.
      const unit = e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? viewport.height : 1;
      onInput({ type: 'wheel', ...p, dx: e.deltaX * unit, dy: e.deltaY * unit });
    };
    el.addEventListener('wheel', onWheel, { passive: false });
    return () => el.removeEventListener('wheel', onWheel);
  });

  function pointerDown(e: PointerEvent<HTMLDivElement>): void {
    e.currentTarget.focus();
    if (!interactive) return;
    const p = at(e.clientX, e.clientY);
    if (picking) {
      if (e.button === 0) onPickAt(p.x, p.y);
      return;
    }
    e.currentTarget.setPointerCapture(e.pointerId);
    if (e.button === 0) setMarks((m) => [...m, { id: ++markId.current, ...p, teach: live.teach }]);
    onInput({ type: 'down', ...p, button: BUTTONS[e.button] ?? 'left', clickCount: Math.max(1, e.detail) });
  }

  function pointerUp(e: PointerEvent<HTMLDivElement>): void {
    if (!interactive || picking) return;
    onInput({ type: 'up', ...at(e.clientX, e.clientY), button: BUTTONS[e.button] ?? 'left', clickCount: Math.max(1, e.detail) });
  }

  function pointerMove(e: PointerEvent<HTMLDivElement>): void {
    if (!interactive) return;
    const p = at(e.clientX, e.clientY);
    if (!picking) return onInput({ type: 'move', ...p });
    const now = performance.now();
    if (now - lastHover.current < HOVER_MS) return;
    lastHover.current = now;
    onHoverAt(p.x, p.y);
  }

  function key(e: KeyboardEvent<HTMLDivElement>, phase: 'down' | 'up'): void {
    if (e.key === 'Escape' && picking) {
      e.preventDefault();
      if (phase === 'down') onEscape();
      return;
    }
    if (!interactive || picking || composing.current || e.key === 'Process' || e.key === 'Dead' || e.key === 'Unidentified') return;
    // Paste arrives as its own event with the clipboard text; let the browser fire it.
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'v') return;
    // Copy reads the Live Page's selection: the stream is a picture, so the browser has nothing to copy itself.
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'c') {
      e.preventDefault();
      if (phase === 'down') onCopy();
      return;
    }
    e.preventDefault();
    e.stopPropagation();
    onInput({ type: 'key', phase, key: e.key });
  }

  const showStream = streaming && (live.state === 'live' || live.state === 'frozen' || live.state === 'replaying');
  const src = useLiveFrames(showStream ? `${live.streamUrl}?e=${epoch}` : null);

  return (
    <div
      className={['live-surface', picking && 'picking', !interactive && 'inert'].filter(Boolean).join(' ')}
      tabIndex={0}
      role="application"
      aria-label="Live Page: the Target App. Click to use it; keys go to the page."
      onPointerDown={pointerDown}
      onPointerUp={pointerUp}
      onPointerMove={pointerMove}
      onKeyDown={(e) => key(e, 'down')}
      onKeyUp={(e) => key(e, 'up')}
      onCompositionStart={() => { composing.current = true; }}
      onCompositionEnd={(e) => {
        composing.current = false;
        if (e.data && interactive && !picking) onInput({ type: 'text', text: e.data });
      }}
      onPaste={(e) => {
        const text = e.clipboardData.getData('text/plain');
        if (!text || !interactive || picking) return;
        e.preventDefault();
        onInput({ type: 'text', text });
      }}
      onContextMenu={(e) => e.preventDefault()}
    >
      <div className="live-frame" ref={frameRef} style={{ '--ar': viewport.width / viewport.height } as CSSProperties}>
        {src && <img className="live-img" src={src} alt="" draggable={false} />}
        {marks.map((m) => (
          <span
            key={m.id}
            className={m.teach ? 'live-mark teach' : 'live-mark'}
            style={{ left: `${(m.x / viewport.width) * 100}%`, top: `${(m.y / viewport.height) * 100}%` }}
            onAnimationEnd={() => setMarks((all) => all.filter((x) => x.id !== m.id))}
            aria-hidden="true"
          />
        ))}
        {children}
      </div>
    </div>
  );
}
