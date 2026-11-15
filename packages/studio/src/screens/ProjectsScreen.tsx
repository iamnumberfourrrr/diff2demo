import { useEffect, useState, type FormEvent } from 'react';
import { Plus, RefreshCw } from 'lucide-react';
import type { AuthProfileInfo } from '../../shared/api.ts';
import { api, errorText, failureOf, type Failure } from '../api/client.ts';
import { loadProjects, putProject, useProjects } from '../api/store.ts';
import { AuthProfiles } from '../components/AuthProfiles.tsx';
import { ProjectWorkspace } from '../components/ProjectWorkspace.tsx';
import { ProjectTabs } from '../components/ProjectTabs.tsx';
import { TopBar } from '../components/TopBar.tsx';
import { projectHref } from '../router.ts';

/** One Project at a time, picked from the tab row (or the sidebar); adding projects and Auth Profiles sit beside it. */
export function ProjectsScreen({ projectId }: { projectId: string | undefined }) {
  const { projects, error } = useProjects();
  const [profiles, setProfiles] = useState<AuthProfileInfo[] | null>(null);
  const [profilesError, setProfilesError] = useState<string | null>(null);
  // An unknown or removed id falls back to the first project rather than an empty page.
  const project = projects?.find((p) => p.id === projectId) ?? projects?.[0];

  useEffect(() => {
    void loadProfilesInto(setProfiles, setProfilesError);
  }, []);

  return (
    <div className="screen">
      <TopBar active="projects" />
      <div className="projects">
        <main className="projects-main">
          {projects !== null && projects.length > 0 && <ProjectTabs projects={projects} current={project} />}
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
              <strong>No Projects yet</strong>
              A Project is a repository on this machine. Add one with its path on the right.
            </div>
          )}
          {project && <ProjectWorkspace key={project.id} project={project} profiles={profiles ?? []} />}
        </main>

        <aside className="projects-side" aria-label="Add a Project and Auth Profiles">
          <AddProject />
          <AuthProfiles
            profiles={profiles}
            error={profilesError}
            onChanged={() => void loadProfilesInto(setProfiles, setProfilesError)}
          />
        </aside>
      </div>
    </div>
  );
}

function AddProject() {
  const [path, setPath] = useState('');
  const [adding, setAdding] = useState(false);
  const [failure, setFailure] = useState<Failure | null>(null);

  async function add(e: FormEvent) {
    e.preventDefault();
    setAdding(true);
    setFailure(null);
    try {
      const project = await api.addProject(path.trim());
      putProject(project);
      setPath('');
      location.hash = projectHref(project.id);
    } catch (err) {
      setFailure(failureOf(err));
    } finally {
      setAdding(false);
    }
  }

  return (
    <section className="panel" aria-labelledby="add-title">
      <header className="panel-head">
        <h2 id="add-title">Add a Project</h2>
        <p className="muted">The absolute path to a repository on this machine.</p>
      </header>
      <form className="add-form" onSubmit={add}>
        <label className="field">
          <span className="sr-only">Repository path</span>
          <input className="input mono" value={path} placeholder="/Users/you/code/my-app" onChange={(e) => setPath(e.target.value)} required />
        </label>
        <button type="submit" className="btn" disabled={adding || path.trim() === ''}>
          <Plus size={16} strokeWidth={1.75} aria-hidden="true" />
          {adding ? 'Adding…' : 'Add Project'}
        </button>
      </form>
      {failure && (
        <div className="empty error" role="alert">
          {failure.message}
          {failure.details.map((d) => <div key={d}>{d}</div>)}
        </div>
      )}
    </section>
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
