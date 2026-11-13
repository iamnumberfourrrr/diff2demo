import { X } from 'lucide-react';
import { useProjects } from '../api/store.ts';
import { closeDemo, useOpenDemos } from '../lib/openDemos.ts';
import { demoHref } from '../router.ts';

/** Strip of open Demos. Each tab is a Demo kept open in this browser; the active one mirrors the route. */
export function DemoTabs({ activeId }: { activeId: string | undefined }) {
  const openIds = useOpenDemos();
  const { projects } = useProjects();
  if (openIds.length === 0) return null;
  const demos = projects?.flatMap((p) => p.demos) ?? [];

  function close(did: string) {
    const at = openIds.indexOf(did);
    const next = openIds[at + 1] ?? openIds[at - 1];
    closeDemo(did);
    if (did === activeId) location.hash = next === undefined ? '#/' : demoHref(next);
  }

  return (
    <nav className="demo-tabs" aria-label="Open Demos">
      <ul>
        {openIds.map((id) => {
          const active = id === activeId;
          const title = demos.find((d) => d.id === id)?.title ?? 'Demo';
          return (
            <li key={id} className={active ? 'demo-tab active' : 'demo-tab'}>
              <a href={demoHref(id)} className="demo-tab-link" aria-current={active ? 'page' : undefined}>
                {title}
              </a>
              <button type="button" className="icon-btn demo-tab-close" aria-label={`Close ${title}`} onClick={() => close(id)}>
                <X size={14} strokeWidth={1.75} aria-hidden="true" />
              </button>
            </li>
          );
        })}
      </ul>
    </nav>
  );
}
