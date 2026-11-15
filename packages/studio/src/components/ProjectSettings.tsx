import { useState } from 'react';
import { Settings, Trash2, X } from 'lucide-react';
import { Dialog, DialogBackdrop, DialogClose, DialogContent, DialogDescription, DialogTitle, DialogTrigger } from '@ui-sdk/react/dialog';
import type { AuthProfileInfo, ProjectSummary } from '../../shared/api.ts';
import { api, errorText } from '../api/client.ts';
import { dropProject } from '../api/store.ts';
import { ConfigEditor } from './ConfigEditor.tsx';

/**
 * A project's config and removal, in a sheet from the right edge: set once, rarely revisited, so it stays off the
 * page until asked for. `open`/`onOpenChange` let the page open it from its own "set up" prompt.
 */
export function ProjectSettings({ project, profiles, open, onOpenChange }: {
  project: ProjectSummary;
  profiles: AuthProfileInfo[];
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  return (
    <Dialog open={open} onOpenChange={(next) => onOpenChange(next)}>
      <DialogTrigger className="btn small">
        <Settings size={16} strokeWidth={1.75} aria-hidden="true" /> Settings
      </DialogTrigger>
      <DialogBackdrop className="sheet-backdrop" />
      <DialogContent className="sheet">
        <header className="sheet-head">
          <div>
            <DialogTitle className="sheet-title">{project.name} settings</DialogTitle>
            <DialogDescription className="muted meta">Saved to diff2demo.config.json in the repository.</DialogDescription>
          </div>
          <DialogClose className="icon-btn" aria-label="Close settings">
            <X size={16} strokeWidth={1.75} aria-hidden="true" />
          </DialogClose>
        </header>
        <div className="sheet-body">
          {project.configError && (
            <div className="banner" role="alert">
              <div>
                <strong>This project's config cannot be read.</strong>
                <p>{project.configError}</p>
              </div>
            </div>
          )}
          <ConfigEditor pid={project.id} config={project.config} profiles={profiles} />
          <RemoveProject project={project} />
        </div>
      </DialogContent>
    </Dialog>
  );
}

function RemoveProject({ project }: { project: ProjectSummary }) {
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function remove() {
    setBusy(true);
    setError(null);
    try {
      await api.removeProject(project.id);
      dropProject(project.id);
    } catch (e) {
      setError(errorText(e));
      setBusy(false);
    }
  }

  return (
    <section className="sheet-danger" aria-labelledby={`remove-${project.id}`}>
      <h3 id={`remove-${project.id}`}>Remove from the Studio</h3>
      <p className="muted meta">Nothing in the repository is changed.</p>
      {confirming ? (
        <div className="confirm">
          <button type="button" className="btn danger small" onClick={remove} disabled={busy}>
            <Trash2 size={16} strokeWidth={1.75} aria-hidden="true" /> Remove {project.name}
          </button>
          <button type="button" className="btn small" onClick={() => setConfirming(false)} disabled={busy}>Keep</button>
        </div>
      ) : (
        <button type="button" className="btn danger small" onClick={() => setConfirming(true)}>
          <Trash2 size={16} strokeWidth={1.75} aria-hidden="true" /> Remove project
        </button>
      )}
      {error && <p className="error-text">{error}</p>}
    </section>
  );
}
