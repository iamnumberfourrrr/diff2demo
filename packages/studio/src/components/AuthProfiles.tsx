import { useState, type FormEvent } from 'react';
import { LogIn } from 'lucide-react';
import type { AuthProfileInfo } from '../../shared/api.ts';
import { api, failureOf, type Failure } from '../api/client.ts';
import { dateTime } from '../lib/format.ts';

export function AuthProfiles({
  profiles,
  error,
  onChanged,
}: {
  profiles: AuthProfileInfo[] | null;
  error: string | null;
  onChanged: () => void;
}) {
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
      setName('');
      setUrl('');
      onChanged();
    } catch (err) {
      setFailure(failureOf(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="panel" aria-labelledby="auth-title">
      <header className="panel-head">
        <h2 id="auth-title">Auth Profiles</h2>
        <p className="muted">
          Saved sign-ins for pages behind a login. Stored on this machine; a Demo uses one through its Project's config.
        </p>
      </header>

      {error && (
        <div className="empty error" role="alert">
          {error}
        </div>
      )}
      {profiles === null && !error && <div className="skeleton" aria-label="Loading Auth Profiles" />}
      {profiles !== null && profiles.length === 0 && <p className="muted">No Auth Profiles yet.</p>}
      {profiles !== null && profiles.length > 0 && (
        <ul className="profile-list">
          {profiles.map((p) => (
            <li key={p.name}>
              <span className="profile-name">{p.name}</span>
              <span className="muted">
                Saved {dateTime(p.savedAt)}
                {p.origins.length > 0 ? ` · ${p.origins.join(', ')}` : ''}
              </span>
            </li>
          ))}
        </ul>
      )}

      {pending ? (
        <div className="banner run" role="status">
          <div>
            <strong>A browser window is open on this machine.</strong>
            <span>Sign in to <span className="mono">{pending.url}</span> there, then come back and press Finish to save it as “{pending.name}”.</span>
          </div>
          <button type="button" className="btn primary" onClick={finishSignIn} disabled={busy}>
            Finish sign-in
          </button>
        </div>
      ) : (
        <form className="profile-form" onSubmit={startSignIn}>
          <label className="field">
            <span>Profile name</span>
            <input className="input" value={name} onChange={(e) => setName(e.target.value)} required />
          </label>
          <label className="field wide">
            <span>Sign-in page URL</span>
            <input
              className="input mono"
              value={url}
              placeholder="http://localhost:3000/login"
              onChange={(e) => setUrl(e.target.value)}
              required
            />
          </label>
          <button type="submit" className="btn" disabled={busy || name.trim() === '' || url.trim() === ''}>
            <LogIn size={16} strokeWidth={1.75} aria-hidden="true" />
            {busy ? 'Opening the browser…' : 'Open browser to sign in'}
          </button>
        </form>
      )}

      {failure && (
        <div className="empty error" role="alert">
          {failure.message}
          {failure.details.map((d) => (
            <div key={d}>{d}</div>
          ))}
        </div>
      )}
    </section>
  );
}
