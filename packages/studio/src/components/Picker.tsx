import { useEffect, useState, type MouseEvent } from 'react';
import { Crosshair, X } from 'lucide-react';
import type { PickerFrame } from '../../shared/api.ts';
import { api, errorText } from '../api/client.ts';
import { putDemo } from '../api/store.ts';
import { boxStyle } from './GuideShot.tsx';

/** Dialog that shows the Target App just before an Action and turns a clicked point into a selector. */
export function Picker({
  demoId,
  step,
  action,
  field,
  onClose,
}: {
  demoId: string;
  step: number;
  action: number;
  field: 'selector' | 'to';
  onClose: () => void;
}) {
  const [frame, setFrame] = useState<PickerFrame | null>(null);
  const [chosen, setChosen] = useState<string | undefined>(undefined);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  // Opening is async, so a session that resolves after unmount (StrictMode, fast close) is closed at once.
  useEffect(() => {
    let live = true;
    let sid: string | undefined;
    api.openPicker(demoId, step, action, field).then(
      (f) => {
        if (!live) {
          void api.closePicker(f.sessionId).catch(() => undefined);
          return;
        }
        sid = f.sessionId;
        setFrame(f);
      },
      (e: unknown) => {
        if (live) setError(errorText(e));
      },
    );
    return () => {
      live = false;
      if (sid !== undefined) void api.closePicker(sid).catch(() => undefined);
    };
  }, [demoId, step, action, field]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onClose]);

  async function pick(e: MouseEvent<HTMLButtonElement>): Promise<void> {
    if (!frame || busy) return;
    const rect = e.currentTarget.getBoundingClientRect();
    const x = ((e.clientX - rect.left) / rect.width) * frame.viewport.width;
    const y = ((e.clientY - rect.top) / rect.height) * frame.viewport.height;
    setBusy(true);
    setError(null);
    try {
      const next = await api.pickPoint(frame.sessionId, x, y);
      setFrame(next);
      setChosen(next.candidate?.selector);
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  }

  async function apply(): Promise<void> {
    if (!frame) return;
    setBusy(true);
    setError(null);
    try {
      putDemo(await api.applyPick(frame.sessionId, chosen));
      onClose();
    } catch (err) {
      setError(errorText(err));
      setBusy(false);
    }
  }

  const candidate = frame?.candidate;
  const options = candidate ? [...new Set([candidate.selector, ...candidate.alternatives])] : [];
  const title = field === 'to' ? 'Pick the drop target' : 'Pick the element';

  return (
    <div className="picker-scrim" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <section className="picker" role="dialog" aria-modal="true" aria-labelledby="picker-title">
        <header className="picker-head">
          <Crosshair size={18} strokeWidth={1.75} aria-hidden="true" />
          <h2 id="picker-title">{title}</h2>
          <button type="button" className="icon-btn" aria-label="Close picker" onClick={onClose}>
            <X size={16} strokeWidth={1.75} aria-hidden="true" />
          </button>
        </header>

        {error && (
          <div className="banner" role="alert">
            <div>
              <strong>The picker could not continue.</strong>
              <p>{error}</p>
            </div>
          </div>
        )}

        {!frame && !error && <div className="picker-loading skeleton" aria-label="Loading the page" />}

        {frame && (
          <div className="picker-body">
            <div className="picker-stage">
              <button
                type="button"
                className="picker-hit"
                disabled={busy}
                aria-label="Click the element on the page"
                onClick={(e) => void pick(e)}
                style={{ aspectRatio: `${frame.viewport.width} / ${frame.viewport.height}` }}
              >
                <img src={frame.imageUrl} alt="The Target App before this Action" draggable={false} />
                {candidate && <span className="fp-box selected" style={boxStyle(candidate.box, frame.viewport)} />}
              </button>
              <p className="muted">Click the element this Action should use. The page is not filmed.</p>
            </div>

            <aside className="picker-side">
              {candidate ? (
                <>
                  <fieldset className="picker-options">
                    <legend>Selector</legend>
                    {options.map((s) => (
                      <label key={s} className="picker-option">
                        <input
                          type="radio"
                          name="selector"
                          value={s}
                          checked={chosen === s}
                          onChange={() => setChosen(s)}
                        />
                        <code>{s}</code>
                      </label>
                    ))}
                  </fieldset>
                  <p className="fingerprint">
                    Fingerprint: {[candidate.fingerprint.role, candidate.fingerprint.name !== undefined && `"${candidate.fingerprint.name}"`, `<${candidate.fingerprint.tag}>`].filter(Boolean).join(' ')}
                  </p>
                </>
              ) : (
                <p className="muted">No element picked yet.</p>
              )}
              <div className="picker-actions">
                <button type="button" className="btn primary" disabled={busy || chosen === undefined} onClick={() => void apply()}>
                  Apply to Plan
                </button>
                <button type="button" className="btn" onClick={onClose}>
                  Cancel
                </button>
              </div>
            </aside>
          </div>
        )}
      </section>
    </div>
  );
}
