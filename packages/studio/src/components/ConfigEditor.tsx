import { useEffect, useState, type FormEvent } from 'react';
import { ChevronRight, ScanSearch } from 'lucide-react';
import { Collapsible, CollapsiblePanel, CollapsibleTrigger } from '@ui-sdk/react/collapsible';
import type { AuthProfileInfo, ProjectConfigDTO, ProjectId, ProjectSummary } from '../../shared/api.ts';
import { api, failureOf, type Failure } from '../api/client.ts';
import { putProject } from '../api/store.ts';

type Browser = NonNullable<ProjectConfigDTO['browser']>;
type Voice = NonNullable<ProjectConfigDTO['voice']>;
type Planner = NonNullable<ProjectConfigDTO['planner']>;

const BROWSER_SOURCES: Browser['source'][] = ['launch', 'attach', 'remote'];
const VOICE_PROVIDERS: Voice['provider'][] = ['kokoro', 'say', 'openai', 'elevenlabs'];
const PLANNER_PROVIDERS: Planner['provider'][] = ['openrouter', 'claude-code', 'anthropic', 'openai'];

function pick<T extends string>(options: readonly T[], value: string, fallback: T): T {
  return options.find((o) => o === value) ?? fallback;
}

const text = (v: string): string | undefined => (v.trim() === '' ? undefined : v);
const num = (v: string): number | undefined => {
  if (v.trim() === '') return undefined;
  const n = Number(v);
  return Number.isFinite(n) ? n : undefined;
};

function compile(draft: ProjectConfigDTO, uiText: string, stageText: string): ProjectConfigDTO {
  const uiPaths = uiText
    .split('\n')
    .map((s) => s.trim())
    .filter((s) => s !== '');
  const stages: Record<string, string> = {};
  for (const line of stageText.split('\n')) {
    const i = line.indexOf('=');
    if (i < 0) continue;
    const name = line.slice(0, i).trim();
    const path = line.slice(i + 1).trim();
    if (name !== '' && path !== '') stages[name] = path;
  }
  return {
    ...draft,
    uiPaths: uiPaths.length > 0 ? uiPaths : undefined,
    stages: Object.keys(stages).length > 0 ? stages : undefined,
  };
}

function textOfLists(config: ProjectConfigDTO | null): { ui: string; stages: string } {
  return {
    ui: (config?.uiPaths ?? []).join('\n'),
    stages: Object.entries(config?.stages ?? {})
      .map(([name, path]) => `${name} = ${path}`)
      .join('\n'),
  };
}

export function ConfigEditor({
  pid,
  config,
  profiles,
}: {
  pid: ProjectId;
  config: ProjectSummary['config'];
  profiles: AuthProfileInfo[];
}) {
  const [draft, setDraft] = useState<ProjectConfigDTO>(config ?? { url: '' });
  const [lists, setLists] = useState(() => textOfLists(config));
  const [dirty, setDirty] = useState(false);
  const [status, setStatus] = useState<'idle' | 'saving' | 'saved' | 'detected' | 'error'>('idle');
  const [failure, setFailure] = useState<Failure | null>(null);

  // Adopt the server's copy whenever it changes and the form has no unsaved edits of its own.
  const serverKey = JSON.stringify(config);
  useEffect(() => {
    if (dirty) return;
    setDraft(config ?? { url: '' });
    setLists(textOfLists(config));
  }, [serverKey, dirty, config]);

  function edit(next: ProjectConfigDTO) {
    setDraft(next);
    setDirty(true);
    setStatus('idle');
  }

  const browser: Browser = draft.browser ?? { source: 'launch' };
  const voice: Voice = draft.voice ?? { provider: 'kokoro' };
  const planner: Planner = draft.planner ?? { provider: 'openrouter' };
  // The engine's default, so an unset viewport shows what filming will actually use.
  const viewport = draft.viewport ?? { width: 1920, height: 1080 };

  async function save(e: FormEvent) {
    e.preventDefault();
    setStatus('idle');
    setFailure(null);
    try {
      const saved = await api.saveConfig(pid, compile(draft, lists.ui, lists.stages));
      putProject(saved);
      setDirty(false);
      setStatus('saved');
    } catch (err) {
      setStatus('error');
      setFailure(failureOf(err));
    }
  }

  async function detect() {
    setStatus('idle');
    setFailure(null);
    try {
      const found = await api.detectConfig(pid);
      setDraft(found);
      setLists(textOfLists(found));
      setDirty(true);
      setStatus('detected');
    } catch (err) {
      setStatus('error');
      setFailure(failureOf(err));
    }
  }

  return (
    <form className="config" onSubmit={save} aria-label="Project configuration">
      <fieldset>
        <legend>Target App</legend>
        <label className="field wide">
          <span>URL</span>
          <input
            className="input"
            value={draft.url}
            placeholder="http://localhost:3000"
            onChange={(e) => edit({ ...draft, url: e.target.value })}
          />
        </label>
        <label className="field">
          <span>Start command</span>
          <input
            className="input mono"
            value={draft.start ?? ''}
            placeholder="npm run dev"
            onChange={(e) => edit({ ...draft, start: text(e.target.value) })}
          />
        </label>
        <label className="field">
          <span>Auth Profile</span>
          <select
            className="select"
            value={draft.authProfile ?? ''}
            onChange={(e) => edit({ ...draft, authProfile: text(e.target.value) })}
          >
            <option value="">None</option>
            {profiles.map((p) => (
              <option key={p.name} value={p.name}>
                {p.name}
              </option>
            ))}
          </select>
        </label>
      </fieldset>

      <Collapsible className="config-more">
        <CollapsibleTrigger className="disclosure-trigger small">
          <ChevronRight size={14} strokeWidth={1.75} aria-hidden="true" />
          More settings: browser, viewport, pages, voice, planner, render
        </CollapsibleTrigger>
        <CollapsiblePanel className="disclosure-body">
        <div className="config">
      <fieldset>
        <legend>Browser</legend>
        <div className="field pair">
          <span>Viewport</span>
          <div>
            <input
              className="input narrow"
              inputMode="numeric"
              aria-label="Viewport width"
              value={viewport.width}
              onChange={(e) => edit({ ...draft, viewport: { ...viewport, width: num(e.target.value) ?? viewport.width } })}
            />
            <span aria-hidden="true">×</span>
            <input
              className="input narrow"
              inputMode="numeric"
              aria-label="Viewport height"
              value={viewport.height}
              onChange={(e) => edit({ ...draft, viewport: { ...viewport, height: num(e.target.value) ?? viewport.height } })}
            />
          </div>
        </div>
        <label className="field">
          <span>Browser</span>
          <select
            className="select"
            value={browser.source}
            onChange={(e) => edit({ ...draft, browser: { ...browser, source: pick(BROWSER_SOURCES, e.target.value, 'launch') } })}
          >
            <option value="launch">Launch a browser</option>
            <option value="attach">Attach to a running browser</option>
            <option value="remote">Remote browser</option>
          </select>
        </label>
        {browser.source !== 'launch' && (
          <label className="field">
            <span>Endpoint</span>
            <input
              className="input mono"
              value={browser.endpoint ?? ''}
              placeholder={browser.source === 'attach' ? 'auto' : 'ws://… or http://…'}
              onChange={(e) => edit({ ...draft, browser: { ...browser, endpoint: text(e.target.value) } })}
            />
            <small className="muted">
              {browser.source === 'attach'
                ? 'Leave empty or “auto” for your own Chrome: open chrome://inspect/#remote-debugging there, turn remote debugging on, and click Allow when Chrome asks. Or give a debugging Chrome’s address, e.g. http://127.0.0.1:9222. The omp browser-relay can’t be used.'
                : 'A Playwright browser server (ws://…) or a Chrome DevTools endpoint (http://…).'}
            </small>
          </label>
        )}
        {browser.source === 'launch' && (
          <label className="check">
            <input
              type="checkbox"
              checked={browser.headed ?? false}
              onChange={(e) => edit({ ...draft, browser: { ...browser, headed: e.target.checked } })}
            />
            <span>Show the browser window while filming</span>
          </label>
        )}
      </fieldset>

      <fieldset>
        <legend>Changes</legend>
        <label className="field wide">
          <span>UI files (globs), one per line: Changes and planning read only these</span>
          <textarea
            className="textarea mono"
            rows={3}
            value={lists.ui}
            placeholder={'src/**/*.tsx\napp/**/*.css'}
            onChange={(e) => {
              setLists({ ...lists, ui: e.target.value });
              setDirty(true);
              setStatus('idle');
            }}
          />
        </label>
        <label className="field wide">
          <span>Stages: name = path, one per line</span>
          <textarea
            className="textarea mono"
            rows={2}
            value={lists.stages}
            placeholder="settings-modal = /settings?modal=1"
            onChange={(e) => {
              setLists({ ...lists, stages: e.target.value });
              setDirty(true);
              setStatus('idle');
            }}
          />
        </label>
      </fieldset>

      <fieldset>
        <legend>Narration and planning</legend>
        <label className="field">
          <span>Voice</span>
          <select
            className="select"
            value={voice.provider}
            onChange={(e) => edit({ ...draft, voice: { ...voice, provider: pick(VOICE_PROVIDERS, e.target.value, 'kokoro') } })}
          >
            {VOICE_PROVIDERS.map((p) => (
              <option key={p} value={p}>
                {p}
              </option>
            ))}
          </select>
        </label>
        <label className="field">
          <span>Voice name</span>
          <input
            className="input"
            value={voice.voice ?? ''}
            onChange={(e) => edit({ ...draft, voice: { ...voice, voice: text(e.target.value) } })}
          />
        </label>
        <label className="field">
          <span>Planner</span>
          <select
            className="select"
            value={planner.provider}
            onChange={(e) =>
              edit({ ...draft, planner: { ...planner, provider: pick(PLANNER_PROVIDERS, e.target.value, 'openrouter') } })
            }
          >
            {PLANNER_PROVIDERS.map((p) => (
              <option key={p} value={p}>
                {p}
              </option>
            ))}
          </select>
        </label>
        <label className="field">
          <span>Planner model</span>
          <input
            className="input mono"
            value={planner.model ?? ''}
            onChange={(e) => edit({ ...draft, planner: { ...planner, model: text(e.target.value) } })}
          />
        </label>
      </fieldset>

      <fieldset>
        <legend>Render</legend>
        <label className="field">
          <span>Repair attempts</span>
          <input
            className="input narrow"
            inputMode="numeric"
            value={draft.repairAttempts ?? ''}
            placeholder="2"
            onChange={(e) => edit({ ...draft, repairAttempts: num(e.target.value) })}
          />
        </label>
        <label className="field">
          <span>Output width (px)</span>
          <input
            className="input narrow"
            inputMode="numeric"
            value={draft.outWidth ?? ''}
            placeholder="1920"
            onChange={(e) => edit({ ...draft, outWidth: num(e.target.value) })}
          />
        </label>
      </fieldset>
        </div>
        </CollapsiblePanel>
      </Collapsible>

      {failure && (
        <div className="banner" role="alert">
          <div>
            <strong>{failure.message}</strong>
            {failure.details.length > 0 && (
              <ul>
                {failure.details.map((d) => (
                  <li key={d}>{d}</li>
                ))}
              </ul>
            )}
          </div>
        </div>
      )}

      <div className="config-actions">
        <button type="button" className="btn" onClick={detect}>
          <ScanSearch size={16} strokeWidth={1.75} aria-hidden="true" />
          Detect from repository
        </button>
        <button type="submit" className="btn primary" disabled={status === 'saving' || !dirty}>
          {status === 'saving' ? 'Saving…' : 'Save config'}
        </button>
        <span className="config-status" role="status">
          {status === 'detected' && 'Detected. Review, then save.'}
          {status === 'saved' && !dirty && 'Saved.'}
          {dirty && status !== 'detected' && 'Unsaved changes.'}
        </span>
      </div>
    </form>
  );
}
