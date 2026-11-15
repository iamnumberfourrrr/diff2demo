import { PanelLeft } from 'lucide-react';
import { useProjects } from '../api/store.ts';
import { DEMO_STATE_LABEL, stateTone } from '../lib/format.ts';
import { useStoredFlag } from '../lib/stored.ts';
import { demoHref } from '../router.ts';

/** Left rail listing every Project with its Demos. Open by default on wide screens, a narrow rail otherwise. */
export function ProjectSidebar({ activeDemoId }: { activeDemoId: string | undefined }) {
  const { projects, error } = useProjects();
  const [open, setOpen] = useStoredFlag('diff2demo.sidebar.open', () => window.matchMedia('(min-width: 900px)').matches);

  return (
    <aside className={open ? 'sidebar open' : 'sidebar'} aria-label="Projects and Demos">
      <div className="sidebar-head">
        <button
          type="button"
          className="icon-btn"
          aria-expanded={open}
          aria-controls="sidebar-body"
          aria-label={open ? 'Collapse sidebar' : 'Expand sidebar'}
          onClick={() => setOpen(!open)}
        >
          <PanelLeft size={16} strokeWidth={1.75} aria-hidden="true" />
        </button>
        {open && <h2 className="sidebar-title">Projects</h2>}
      </div>
      <div id="sidebar-body" hidden={!open}>
        {error && <p className="error-text" role="alert">{error.message}</p>}
        {projects === null && !error && <div className="skeleton" aria-label="Loading projects" />}
        {projects?.length === 0 && <p className="muted meta">No projects yet.</p>}
        <ul className="sidebar-projects">
          {projects?.map((p) => (
            <li key={p.id}>
              <a className="sidebar-project" href="#/">
                {p.name}
              </a>
              {p.demos.length > 0 && (
                <ul className="sidebar-demos">
                  {p.demos.map((d) => (
                    <li key={d.id}>
                      <a
                        className="sidebar-demo"
                        href={demoHref(d.id)}
                        title={d.title}
                        aria-current={d.id === activeDemoId ? 'page' : undefined}
                      >
                        <span className="demo-title">{d.title}</span>
                        <span className="sidebar-demo-meta">
                          <span className="muted meta">{d.steps} {d.steps === 1 ? 'Step' : 'Steps'}</span>
                          <span className={`badge small ${d.state === 'rendered' ? 'done' : stateTone(d.state) ?? ''}`}>
                            {DEMO_STATE_LABEL[d.state]}
                          </span>
                        </span>
                      </a>
                    </li>
                  ))}
                </ul>
              )}
            </li>
          ))}
        </ul>
      </div>
    </aside>
  );
}
