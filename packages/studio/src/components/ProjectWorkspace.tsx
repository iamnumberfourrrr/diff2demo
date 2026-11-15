import { useState } from 'react';
import { Settings } from 'lucide-react';
import type { AuthProfileInfo, ProjectSummary } from '../../shared/api.ts';
import { useProject } from '../api/store.ts';
import { DemoBoard } from './DemoBoard.tsx';
import { GitControls } from './GitControls.tsx';
import { NewDemo } from './NewDemo.tsx';
import { ProjectSettings } from './ProjectSettings.tsx';

/** One Project: who it is (name, path, git, settings), its Demos as a board, then where a new Demo starts. */
export function ProjectWorkspace({ project, profiles }: { project: ProjectSummary; profiles: AuthProfileInfo[] }) {
  const { project: detail, error: detailError } = useProject(project.id);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const canPlan = project.config !== null;
  const needsSetup = project.config === null || project.configError !== undefined;

  return (
    <article className="workspace-project" aria-labelledby={`project-${project.id}`}>
      <header className="project-head">
        <div className="project-id">
          <h1 id={`project-${project.id}`}>{project.name}</h1>
          <p className="mono path" title={project.path}>{project.path}</p>
        </div>
        <div className="project-tools">
          {detail?.git && <GitControls pid={project.id} git={detail.git} />}
          <ProjectSettings project={project} profiles={profiles} open={settingsOpen} onOpenChange={setSettingsOpen} />
        </div>
      </header>

      {needsSetup && (
        <div className="banner" role="alert">
          <Settings size={20} strokeWidth={1.75} aria-hidden="true" />
          <div>
            <strong>{project.configError ? 'The config cannot be read' : 'Set up this project first'}</strong>
            <p>{project.configError ?? 'Tell the Studio where the Target App runs; then Demos can be planned and filmed.'}</p>
          </div>
          <button type="button" className="btn primary" onClick={() => setSettingsOpen(true)}>Open settings</button>
        </div>
      )}

      <section className="project-demos" aria-labelledby={`demos-${project.id}`}>
        <h2 id={`demos-${project.id}`}>
          Demos <span className="count-chip">{project.demos.length}</span>
        </h2>
        <DemoBoard demos={project.demos} />
      </section>

      <NewDemo project={project} detail={detail} detailError={detailError} canPlan={canPlan} />
    </article>
  );
}
