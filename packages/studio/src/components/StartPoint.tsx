import { useEffect, useState } from 'react';
import { Flag, LogIn } from 'lucide-react';
import { Select, SelectContent, SelectItem, SelectLabel, SelectTrigger, SelectValue } from '@ui-sdk/react/select';
import type { AuthProfileInfo, DemoDetail, Plan } from '../../shared/api.ts';
import { api, errorText } from '../api/client.ts';
import { putDemo } from '../api/store.ts';
import { TextField } from './Fields.tsx';
import { projectHref } from '../router.ts';

/** Select value for "the Project's Auth Profile": a colon never appears in a profile name. */
const PROJECT = ':project';

/**
 * Where the Demo begins and as whom (GLOSSARY: Start Point): its start path, its Auth Profile, and a way to sign in on
 * the Live Page and keep that sign-in as an Auth Profile. Browser source and viewport belong to the Project config.
 */
export function StartPoint({
  demo,
  plan,
  projectProfile,
  locked,
  edit,
}: {
  demo: DemoDetail;
  plan: Plan;
  /** The Project config's Auth Profile, used when the Demo sets none. */
  projectProfile?: string;
  locked: boolean;
  edit: (change: (p: Plan) => Plan) => void;
}) {
  const [profiles, setProfiles] = useState<AuthProfileInfo[] | null>(null);
  const [saveAs, setSaveAs] = useState(demo.settings.authProfile ?? 'demo-user');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [saved, setSaved] = useState<string | null>(null);
  const own = demo.settings.authProfile !== undefined && demo.settings.authProfile !== projectProfile ? demo.settings.authProfile : undefined;
  const value = own ?? PROJECT;
  const attach = demo.settings.browser.source === 'attach';

  useEffect(() => {
    let live = true;
    api.authProfiles().then((list) => { if (live) setProfiles(list); }, (e: unknown) => { if (live) setError(errorText(e)); });
    return () => { live = false; };
  }, [demo.settings.authProfile]);

  async function run(fn: () => Promise<void>): Promise<void> {
    setBusy(true);
    setError(null);
    try {
      await fn();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  }

  const choose = (v: string) => run(async () => putDemo(await api.setAuthProfile(demo.id, v === PROJECT ? null : v)));
  const start = () => run(async () => putDemo(await api.setStartPoint(demo.id, value === PROJECT ? null : value)));
  const saveSignIn = () => run(async () => {
    putDemo(await api.saveLiveAuthProfile(demo.id, saveAs.trim()));
    setSaved(saveAs.trim());
  });

  return (
    <section className={demo.startPointSet ? 'start-point' : 'start-point unset'} aria-labelledby="start-point-title">
      <header className="start-point-head">
        <Flag size={16} strokeWidth={1.75} aria-hidden="true" />
        <h3 id="start-point-title">Start Point</h3>
        {!demo.startPointSet && <span className="muted">Set where the Demo begins, then Start.</span>}
      </header>

      {error && <div className="banner" role="alert"><div><strong>That did not work.</strong><p>{error}</p></div></div>}

      <TextField label="Start path" mono value={plan.startPath} disabled={locked} placeholder="/" onChange={(startPath) => edit((p) => ({ ...p, startPath }))} />

      {attach ? (
        <p className="muted">The Live Page and filming use a tab in your own Chrome, signed in as you are there.</p>
      ) : (
        <>
          <Select value={value} disabled={locked || busy || profiles === null} onValueChange={(v) => { if (typeof v === 'string') void choose(v); }}>
            <div className="field">
              <SelectLabel>Signed in as</SelectLabel>
              <SelectTrigger className="select ui-select"><SelectValue /></SelectTrigger>
            </div>
            <SelectContent className="menu">
              <SelectItem value={PROJECT} className="menu-item">{`Project default (${projectProfile ?? 'nobody'})`}</SelectItem>
              {(profiles ?? []).map((p) => (
                <SelectItem key={p.name} value={p.name} className="menu-item">{p.name}</SelectItem>
              ))}
              {own && !profiles?.some((p) => p.name === own) && <SelectItem value={own} className="menu-item">{`${own} (not saved)`}</SelectItem>}
            </SelectContent>
          </Select>
          <form className="sign-in" onSubmit={(e) => { e.preventDefault(); void saveSignIn(); }}>
            <p className="muted">Need to sign in? Do it on the Live Page, then keep it:</p>
            <div className="selector-row">
              <TextField label="Save the sign-in as" mono value={saveAs} disabled={locked || busy} onChange={setSaveAs} />
              <button type="submit" className="btn small" disabled={locked || busy || !/^[\w.-]+$/.test(saveAs.trim())}>
                <LogIn size={16} strokeWidth={1.75} aria-hidden="true" /> Save
              </button>
            </div>
            {saved && <p className="muted">Saved as {saved}; this Demo now starts signed in as {saved}.</p>}
          </form>
        </>
      )}

      <p className="start-point-facts muted">
        Browser: {demo.settings.browser.source} · Viewport {demo.viewport.width}×{demo.viewport.height} · <a href={projectHref(demo.projectId)}>change in the Project settings</a>
      </p>

      {!demo.startPointSet && (
        <button type="button" className="btn primary" disabled={locked || busy} onClick={() => void start()}>Start</button>
      )}
    </section>
  );
}
