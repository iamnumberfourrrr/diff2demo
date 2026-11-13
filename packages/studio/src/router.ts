import { useEffect, useState } from 'react';

export type Route = { name: 'projects' } | { name: 'demo'; demoId: string };

export function parseRoute(hash: string): Route {
  const m = /^#\/demo\/([^/]+)$/.exec(hash);
  if (m?.[1]) return { name: 'demo', demoId: decodeURIComponent(m[1]) };
  return { name: 'projects' };
}

export function demoHref(demoId: string): string {
  return `#/demo/${encodeURIComponent(demoId)}`;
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
