import { useEffect, useState, type FormEvent } from 'react';
import { Plus, RefreshCw } from 'lucide-react';
import type { AuthProfileInfo } from '../../shared/api.ts';
import { api, errorText, failureOf, type Failure } from '../api/client.ts';
import { loadProjects, putProject, useProjects } from '../api/store.ts';
import { AuthProfiles } from '../components/AuthProfiles.tsx';
import { ProjectCard } from '../components/ProjectCard.tsx';
import { TopBar } from '../components/TopBar.tsx';

export function ProjectsScreen() {
  const { projects, error } = useProjects();
  const [profiles, setProfiles] = useState<AuthProfileInfo[] | null>(null);
  const [profilesError, setProfilesError] = useState<string | null>(null);
  const [path, setPath] = useState('');
  const [adding, setAdding] = useState(false);
  const [addFailure, setAddFailure] = useState<Failure | null>(null);

  useEffect(() => {
    void loadProfilesInto(setProfiles, setProfilesError);
  }, []);

  async function add(e: FormEvent) {
    e.preventDefault();
    setAdding(true);
    setAddFailure(null);
    try {
      const project = await api.addProject(path.trim());
      putProject(project);
      setPath('');
    } catch (err) {
      setAddFailure(failureOf(err));
    } finally {
      setAdding(false);
    }
  }

  return (
    <div className="screen">
      <TopBar active="projects" />
      <main className="projects">
        <section className="projects-main" aria-labelledby="projects-title">
          <header className="page-head">
            <div>
              <h1 id="projects-title">Projects</h1>
              <p className="muted">Each Project is a repository. Plan a Demo from one of its Changes.</p>
            </div>
          </header>

          {error && (
            <div className="empty error" role="alert">
              <span>Could not load projects: {error.message}</span>
              <button type="button" className="btn small" onClick={() => void loadProjects()}>
                <RefreshCw size={16} strokeWidth={1.75} aria-hidden="true" />
                Retry
              </button>
            </div>
          )}
          {!error && projects === null && <div className="skeleton tall" aria-label="Loading projects" />}
          {!error && projects !== null && projects.length === 0 && (
            <div className="empty">
              <p>No Projects yet. Add a repository on the right to start.</p>
            </div>
          )}
          {projects?.map((p) => (
            <ProjectCard key={p.id} project={p} profiles={profiles ?? []} />
          ))}
        </section>

        <aside className="projects-side" aria-label="Add and sign in">
          <section className="panel" aria-labelledby="add-title">
            <header className="panel-head">
              <h2 id="add-title">Add a Project</h2>
              <p className="muted">Paste the absolute path to a repository on this machine.</p>
            </header>
            <form className="add-form" onSubmit={add}>
              <label className="field wide">
                <span>Repository path</span>
                <input
                  className="input mono"
                  value={path}
                  placeholder="/Users/you/code/my-app"
                  onChange={(e) => setPath(e.target.value)}
                  required
                />
              </label>
              <button type="submit" className="btn primary" disabled={adding || path.trim() === ''}>
                <Plus size={16} strokeWidth={1.75} aria-hidden="true" />
                {adding ? 'Adding…' : 'Add Project'}
              </button>
            </form>
            {addFailure && (
              <div className="empty error" role="alert">
                {addFailure.message}
                {addFailure.details.map((d) => (
                  <div key={d}>{d}</div>
                ))}
              </div>
            )}

            <fieldset className="later" disabled>
              <legend>Coming in M3</legend>
              <label className="field wide">
                <span>From a Brief</span>
                <textarea className="textarea" rows={2} placeholder="Describe the feature to demo" />
              </label>
              <label className="field wide">
                <span>From a pull request URL</span>
                <input className="input mono" placeholder="https://github.com/owner/repo/pull/123" />
              </label>
            </fieldset>
          </section>

          <AuthProfiles
            profiles={profiles}
            error={profilesError}
            onChanged={() => void loadProfilesInto(setProfiles, setProfilesError)}
          />
        </aside>
      </main>
    </div>
  );
}

async function loadProfilesInto(
  setProfiles: (p: AuthProfileInfo[]) => void,
  setError: (e: string | null) => void,
): Promise<void> {
  try {
    setProfiles(await api.authProfiles());
    setError(null);
  } catch (e) {
    setError(errorText(e));
  }
}
