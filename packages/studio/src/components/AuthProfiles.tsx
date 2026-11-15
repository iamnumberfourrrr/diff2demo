import { useState, type FormEvent } from 'react';
import { LogIn, Plus } from 'lucide-react';
import { Collapsible, CollapsiblePanel, CollapsibleTrigger } from '@ui-sdk/react/collapsible';
import type { AuthProfileInfo } from '../../shared/api.ts';
import { api, failureOf, type Failure } from '../api/client.ts';
import { ago, dateTime } from '../lib/format.ts';

/**
 * Saved sign-ins on this machine: one compact row each. The form for a new one stays folded behind "New" until
 * asked for, except when there are none yet.
 */
export function AuthProfiles({
  profiles,
  error,
  onChanged,
}: {
  profiles: AuthProfileInfo[] | null;
  error: string | null;
  onChanged: () => void;
}) {
  const [formOpen, setFormOpen] = useState(false);
  const [name, setName] = useState('');
  const [url, setUrl] = useState('');
  const [pending, setPending] = useState<{ loginId: string; name: string; url: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<Failure | null>(null);

  async function startSignIn(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    setFailure(null);
    try {
      const { loginId } = await api.startLogin(name.trim(), url.trim());
      setPending({ loginId, name: name.trim(), url: url.trim() });
    } catch (err) {
      setFailure(failureOf(err));
    } finally {
      setBusy(false);
    }
  }

  async function finishSignIn() {
    if (!pending) return;
    setBusy(true);
    setFailure(null);
    try {
      await api.finishLogin(pending.loginId);
      setPending(null);
      setFormOpen(false);
      setName('');
      setUrl('');
      onChanged();
    } catch (err) {
      setFailure(failureOf(err));
    } finally {
      setBusy(false);
    }
  }

  const none = profiles !== null && profiles.length === 0;

  return (
    <section className="side-section" aria-labelledby="auth-title">
      <Collapsible className="side-stack" open={formOpen || none || pending !== null} onOpenChange={setFormOpen}>
        <header className="side-title">
          <h2 id="auth-title">Auth Profiles</h2>
          {!none && pending === null && (
            <CollapsibleTrigger className="btn small">
              <Plus size={14} strokeWidth={1.75} aria-hidden="true" /> New
            </CollapsibleTrigger>
          )}
        </header>
        <p className="muted meta">Saved sign-ins, kept on this machine. A Project picks one in its settings.</p>

        {error && <div className="empty error" role="alert">{error}</div>}
        {profiles === null && !error && <div className="skeleton" aria-label="Loading Auth Profiles" />}
        {profiles !== null && profiles.length > 0 && (
          <ul className="profile-list">
            {profiles.map((p) => (
              <li key={p.name}>
                <span className="profile-name">{p.name}</span>
                <span className="muted meta" title={`Saved ${dateTime(p.savedAt)}`}>
                  {p.origins.length > 0 ? `${p.origins.join(', ')} · ` : ''}saved {ago(p.savedAt)}
                </span>
              </li>
            ))}
          </ul>
        )}

        <CollapsiblePanel className="disclosure-body">
          {pending ? (
            <div className="side-pending" role="status">
              <strong>A browser window is open on this machine.</strong>
              <p>Sign in to <span className="mono">{pending.url}</span> there, then press Finish to save it as “{pending.name}”.</p>
              <button type="button" className="btn primary small" onClick={finishSignIn} disabled={busy}>
                Finish sign-in
              </button>
            </div>
          ) : (
            <form className="profile-form" onSubmit={startSignIn}>
              <label className="field">
                <span>Profile name</span>
                <input className="input" value={name} placeholder="e.g. demo-user" onChange={(e) => setName(e.target.value)} required />
              </label>
              <label className="field">
                <span>Sign-in page URL</span>
                <input className="input mono" value={url} placeholder="http://localhost:3000/login" onChange={(e) => setUrl(e.target.value)} required />
              </label>
              <button type="submit" className="btn small" disabled={busy || name.trim() === '' || url.trim() === ''}>
                <LogIn size={14} strokeWidth={1.75} aria-hidden="true" />
                {busy ? 'Opening the browser…' : 'Open browser to sign in'}
              </button>
            </form>
          )}
        </CollapsiblePanel>

        {failure && (
          <div className="empty error" role="alert">
            {failure.message}
            {failure.details.map((d) => <div key={d}>{d}</div>)}
          </div>
        )}
      </Collapsible>
    </section>
  );
}
