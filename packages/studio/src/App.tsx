import { lazy, Suspense, useEffect } from 'react';
import { startLive, useConnection } from './api/store.ts';
import { ProjectSidebar } from './components/ProjectSidebar.tsx';
import { openDemo } from './lib/openDemos.ts';
import { useRoute } from './router.ts';

// Each screen is its own chunk, so opening the Studio does not load the Live Page and Storyboard code up front.
const DemoScreen = lazy(() => import('./screens/DemoScreen.tsx').then((m) => ({ default: m.DemoScreen })));
const ProjectsScreen = lazy(() => import('./screens/ProjectsScreen.tsx').then((m) => ({ default: m.ProjectsScreen })));

/** Moves keyboard focus past the sidebar and top bar. A button, not a link: `#main` would change the route. */
function SkipLink() {
  return (
    <button type="button" className="skip-link" onClick={() => document.querySelector<HTMLElement>('main')?.focus()}>
      Skip to content
    </button>
  );
}

export function App() {
  const route = useRoute();
  const connection = useConnection();
  useEffect(() => startLive(), []);
  const demoId = route.name === 'demo' ? route.demoId : undefined;
  useEffect(() => {
    if (demoId !== undefined) openDemo(demoId);
  }, [demoId]);

  return (
    <div className="app">
      <SkipLink />
      {connection === 'reconnecting' && (
        <div className="net-bar" role="status">
          Connection to the Studio server lost. Reconnecting…
        </div>
      )}
      <div className="workspace">
        <ProjectSidebar activeDemoId={demoId} activeProjectId={route.name === 'projects' ? route.projectId : undefined} />
        <div className="workspace-main">
          <Suspense fallback={<div className="screen" aria-busy="true" />}>
            {route.name === 'demo' ? <DemoScreen key={route.demoId} demoId={route.demoId} /> : <ProjectsScreen projectId={route.projectId} />}
          </Suspense>
        </div>
      </div>
    </div>
  );
}
