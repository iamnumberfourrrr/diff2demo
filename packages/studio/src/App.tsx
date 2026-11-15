import { useEffect } from 'react';
import { startLive, useConnection } from './api/store.ts';
import { DemoTabs } from './components/DemoTabs.tsx';
import { ProjectSidebar } from './components/ProjectSidebar.tsx';
import { openDemo } from './lib/openDemos.ts';
import { useRoute } from './router.ts';
import { DemoScreen } from './screens/DemoScreen.tsx';
import { ProjectsScreen } from './screens/ProjectsScreen.tsx';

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
      {connection === 'reconnecting' && (
        <div className="net-bar" role="status">
          Connection to the Studio server lost. Reconnecting…
        </div>
      )}
      <div className="workspace">
        <ProjectSidebar activeDemoId={demoId} activeProjectId={route.name === 'projects' ? route.projectId : undefined} />
        <div className="workspace-main">
          <DemoTabs activeId={demoId} />
          {route.name === 'demo' ? <DemoScreen key={route.demoId} demoId={route.demoId} /> : <ProjectsScreen projectId={route.projectId} />}
        </div>
      </div>
    </div>
  );
}
