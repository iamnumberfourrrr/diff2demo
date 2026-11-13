import { useEffect } from 'react';
import { startLive, useConnection } from './api/store.ts';
import { useRoute } from './router.ts';
import { DemoScreen } from './screens/DemoScreen.tsx';
import { ProjectsScreen } from './screens/ProjectsScreen.tsx';

export function App() {
  const route = useRoute();
  const connection = useConnection();
  useEffect(() => startLive(), []);

  return (
    <div className="app">
      {connection === 'reconnecting' && (
        <div className="net-bar" role="status">
          Connection to the Studio server lost. Reconnecting…
        </div>
      )}
      {route.name === 'demo' ? <DemoScreen key={route.demoId} demoId={route.demoId} /> : <ProjectsScreen />}
    </div>
  );
}
