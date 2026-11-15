import { useEffect, useState } from 'react';

/** `projects` shows one Project at a time; without an id it shows the first. */
export type Route = { name: 'projects'; projectId?: string } | { name: 'demo'; demoId: string };

export function parseRoute(hash: string): Route {
  const demo = /^#\/demo\/([^/]+)$/.exec(hash);
  if (demo?.[1]) return { name: 'demo', demoId: decodeURIComponent(demo[1]) };
  const project = /^#\/project\/([^/]+)$/.exec(hash);
  if (project?.[1]) return { name: 'projects', projectId: decodeURIComponent(project[1]) };
  return { name: 'projects' };
}

export function demoHref(demoId: string): string {
  return `#/demo/${encodeURIComponent(demoId)}`;
}

export function projectHref(projectId: string): string {
  return `#/project/${encodeURIComponent(projectId)}`;
}

export function useRoute(): Route {
  const [route, setRoute] = useState<Route>(() => parseRoute(window.location.hash));
  useEffect(() => {
    const onHash = () => setRoute(parseRoute(window.location.hash));
    window.addEventListener('hashchange', onHash);
    return () => window.removeEventListener('hashchange', onHash);
  }, []);
  return route;
}
