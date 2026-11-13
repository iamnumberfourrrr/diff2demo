import { useState } from 'react';
import { Film } from 'lucide-react';
import type { DemoDetail } from '../../shared/api.ts';
import { api, errorText } from '../api/client.ts';
import { putJob } from '../api/store.ts';
import { bytes, seconds } from '../lib/format.ts';

const KIND_LABEL: Record<NonNullable<DemoDetail['outputs']>[number]['kind'], string> = {
  demo: 'Demo',
  captions: 'Captions',
  preview: 'Preview',
  guide: 'Guide',
  report: 'Report',
  plan: 'Plan',
};

/** Rendered files and the timeline of the last render. Rendering is available once every Step has a fresh Take. */
export function OutputsTab({
  demo,
  locked,
  onError,
}: {
  demo: DemoDetail;
  locked: boolean;
  onError: (message: string) => void;
}) {
  const [busy, setBusy] = useState(false);
  const canRender = demo.state === 'recorded' || demo.state === 'rendered';

  async function render(): Promise<void> {
    setBusy(true);
    try {
      putJob(await api.render(demo.id));
    } catch (e) {
      onError(errorText(e));
    } finally {
      setBusy(false);
    }
  }

  const outputs = demo.outputs ?? [];
  const timeline = demo.timeline ?? [];

  return (
    <div className="outputs">
      <div className="outputs-head">
        <div>
          <h2>Outputs</h2>
          <p className="muted">
            {canRender
              ? 'Render joins the Takes with their Narration and writes the files below. Nothing is filmed again.'
              : 'Render is available once every Step has a current Take.'}
          </p>
        </div>
        <button
          type="button"
          className="btn primary"
          disabled={!canRender || locked || busy}
          onClick={() => void render()}
        >
          <Film size={16} strokeWidth={1.75} aria-hidden="true" />
          {demo.state === 'rendered' ? 'Render again' : 'Render'}
        </button>
      </div>

      {outputs.length === 0 ? (
        <div className="empty">
          <strong>Nothing rendered yet.</strong>
          <p>The Demo, captions and the last recording report appear here.</p>
        </div>
      ) : (
        <ul className="output-list">
          {outputs.map((f) => (
            <li key={f.url}>
              <span className="output-kind">{KIND_LABEL[f.kind]}</span>
              <a href={f.url} download={f.name} target="_blank" rel="noreferrer">
                {f.name}
              </a>
              <span className="muted">{bytes(f.bytes)}</span>
            </li>
          ))}
        </ul>
      )}

      {timeline.length > 0 && (
        <table className="timeline">
          <caption>Placement in the rendered Demo</caption>
          <thead>
            <tr>
              <th scope="col">Step</th>
              <th scope="col">Start</th>
              <th scope="col">End</th>
              <th scope="col">Length</th>
            </tr>
          </thead>
          <tbody>
            {timeline.map((t, i) => (
              <tr key={i}>
                <th scope="row">Step {i + 1}</th>
                <td>{seconds(t.start)}</td>
                <td>{seconds(t.end)}</td>
                <td>{seconds(t.duration)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </div>
  );
}
