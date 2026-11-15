import { useEffect, useState } from 'react';
import { MonitorPlay, X } from 'lucide-react';
import type { LiveInstance, LiveState } from '../../shared/api.ts';
import { api, errorText } from '../api/client.ts';
import { putLive, useLives, useProjects } from '../api/store.ts';
import { demoHref } from '../router.ts';
import { usePopover } from '../lib/usePopover.ts';

const STATE_LABEL: Record<LiveState, string> = {
  opening: 'Opening', live: 'Live', frozen: 'Filming', replaying: 'Replaying', closed: 'Closed', error: 'Error',
};
const STATE_TONE: Record<LiveState, string> = {
  opening: 'live', live: 'passed', frozen: 'live', replaying: 'live', closed: '', error: 'failed',
};
/** While the menu is open, viewers and close-in times are refreshed this often. */
const REFRESH_MS = 10_000;

/**
 * Top-bar menu of every open Live Page (ADR 0009): each is a browser running on this machine, so the author can see
 * which Demos hold one, who watches it, when an unwatched one closes on its own, and close any of them.
 * `currentDemoId`: the Demo on screen, whose Live Page is tagged Current and listed first.
 */
export function LivePagesIndicator({ currentDemoId }: { currentDemoId?: string }) {
  const { open, setOpen, root } = usePopover<HTMLDivElement>();
  const lives = useLives();
  const { projects } = useProjects();
  const [details, setDetails] = useState<ReadonlyMap<string, LiveInstance>>(new Map());
  const [error, setError] = useState<string | null>(null);
  const [now, setNow] = useState(() => Date.now());

  // Viewers and close times come from the server; states come from the live event stream (fresher).
  async function refresh(): Promise<void> {
    try {
      const list = await api.liveList();
      setDetails(new Map(list.map((l) => [l.demoId, l])));
      setNow(Date.now());
      setError(null);
    } catch (e) {
      setError(errorText(e));
    }
  }

  // Pages opened before this tab loaded are not in the event stream: seed the store from the server once.
  useEffect(() => {
    void api.liveList().then((list) => list.forEach(putLive), () => {});
  }, []);
  // While the menu is open: refresh on every page opening, closing or changing state, and every REFRESH_MS.
  const signature = [...lives.values()].map((l) => `${l.demoId}:${l.state}`).join(',');
  useEffect(() => {
    if (!open) return;
    void refresh();
    const t = setInterval(() => void refresh(), REFRESH_MS);
    return () => clearInterval(t);
  }, [open, signature]);

  const pages = [...lives.values()]
    .filter((l) => l.state !== 'closed')
    .sort((a, b) => Number(b.demoId === currentDemoId) - Number(a.demoId === currentDemoId));
  const demos = new Map(projects?.flatMap((p) => p.demos.map((d) => [d.id, { title: d.title, project: p.name }] as const)) ?? []);

  async function close(did: string): Promise<void> {
    try {
      await api.closeLive(did);
      await refresh();
    } catch (e) {
      setError(errorText(e));
    }
  }

  return (
    <div className="jobs" ref={root}>
      <button type="button" className="btn small jobs-btn" aria-expanded={open} aria-haspopup="dialog" onClick={() => setOpen((o) => !o)}>
        <MonitorPlay size={16} strokeWidth={1.75} aria-hidden="true" />
        <span className="btn-text">Live Pages</span>
        {pages.length > 0 && <span className="count" aria-label={`${pages.length} open`}>{pages.length}</span>}
      </button>
      {open && (
        <div className="jobs-pop" role="dialog" aria-label="Live Pages">
          <header>
            <span>Live Pages</span>
            <span className="live-pop-tools">
              {pages.length > 1 && (
                <button type="button" className="btn small" onClick={() => void Promise.all(pages.map((p) => close(p.demoId)))}>
                  Close all
                </button>
              )}
              <button type="button" className="icon-btn" aria-label="Close Live Pages" onClick={() => setOpen(false)}>
                <X size={16} strokeWidth={1.75} aria-hidden="true" />
              </button>
            </span>
          </header>
          {error && <p className="job-err live-pop-error">{error}</p>}
          {pages.length === 0 && (
            <p className="jobs-empty">No Live Pages open. A Demo opens one when you view it; one nobody watches closes after 10 minutes.</p>
          )}
          {pages.map((p) => {
            const d = demos.get(p.demoId);
            const info = details.get(p.demoId);
            const closesIn = info?.closesAt ? Math.max(1, Math.ceil((Date.parse(info.closesAt) - now) / 60_000)) : undefined;
            return (
              <article key={p.demoId} className="job">
                <div className="job-head">
                  <a className="label" href={demoHref(p.demoId)} title={d?.title} onClick={() => setOpen(false)}>
                    {d?.title ?? 'Demo'}
                  </a>
                  {p.demoId === currentDemoId && <span className="badge small current">Current</span>}
                  <span className={`badge small ${STATE_TONE[p.state]}`}>{STATE_LABEL[p.state]}</span>
                </div>
                <p className="job-msg mono live-pop-url" title={p.url}>{p.url}</p>
                <p className="job-msg">
                  {[
                    d?.project,
                    p.source === 'attach' ? 'your Chrome' : p.source === 'remote' ? 'remote browser' : 'launched browser',
                    info && (info.viewers > 0
                      ? `watched in ${info.viewers} ${info.viewers === 1 ? 'tab' : 'tabs'}`
                      : closesIn !== undefined ? `not watched · closes in ${closesIn} min` : 'not watched'),
                  ].filter(Boolean).join(' · ')}
                </p>
                {p.error && <p className="job-err">{p.error}</p>}
                <div className="job-head">
                  <a className="btn small" href={demoHref(p.demoId)} onClick={() => setOpen(false)}>Open Demo</a>
                  <button type="button" className="btn small" onClick={() => void close(p.demoId)}>Close</button>
                </div>
              </article>
            );
          })}
        </div>
      )}
    </div>
  );
}
