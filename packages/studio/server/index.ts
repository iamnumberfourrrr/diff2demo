// `diff2demo studio`: the Studio's local HTTP server (API, events, media, built UI). Binds 127.0.0.1 only.
import { createServer } from 'node:http';
import path from 'node:path';
import { HttpError, dispatch, sendJson, serveFile, serveUi } from './http.ts';
import { ConfigWatcher } from './config-watch.ts';
import { Bus, Queue } from './jobs.ts';
import { configChanged, type Env } from './pipelines.ts';
import { routes, type Server } from './routes.ts';
import { readRegistry, recoverInterrupted, studioDir, writeRegistry } from './store.ts';

export interface StudioOptions {
  port: number;
  /** Repositories to register on start. */
  repos?: string[];
  log?: (line: string) => void;
}

export async function startStudio(o: StudioOptions): Promise<{ url: string; close(): Promise<void> }> {
  const log = o.log ?? ((l: string) => console.log(l));
  if (o.repos?.length) {
    const reg = readRegistry();
    writeRegistry([...reg, ...o.repos.map((r) => path.resolve(r)).filter((r) => !reg.includes(r))]);
  }
  const bus = new Bus();
  const env: Env = { bus, apps: new Map(), decisions: new Map() };
  const s: Server = {
    bus,
    queue: new Queue(bus),
    env,
    watcher: new ConfigWatcher((repo) => configChanged(env, repo)),
    pickers: new Map(),
    logins: new Map(),
  };
  for (const repo of readRegistry()) s.watcher.watch(repo);
  const recovered = recoverInterrupted();
  if (recovered) log(`  ${recovered} Demo(s) were mid-job when the Studio last stopped; their state was settled.`);
  const table = routes(s);
  const media = studioDir();

  const server = createServer((req, res) => {
    const url = new URL(req.url ?? '/', 'http://127.0.0.1');
    void (async () => {
      try {
        if (url.pathname.startsWith('/api/')) {
          if (!(await dispatch(table, req, res, url))) throw new HttpError(404, `No route ${req.method} ${url.pathname}`);
        } else if (url.pathname.startsWith('/media/')) {
          serveFile(req, res, media, url.pathname.slice('/media/'.length));
        } else {
          serveUi(req, res, url);
        }
      } catch (e) {
        if (res.headersSent) { res.end(); return; }
        if (e instanceof HttpError) sendJson(res, e.status, { error: e.message, ...(e.details?.length && { details: e.details }) });
        else {
          log(`✗ ${req.method} ${url.pathname}: ${(e as Error).stack ?? e}`);
          sendJson(res, 500, { error: (e as Error).message });
        }
      }
    })();
  });

  const ready = Promise.withResolvers<void>();
  server.once('error', ready.reject);
  server.listen(o.port, '127.0.0.1', () => ready.resolve());
  await ready.promise;

  return {
    url: `http://127.0.0.1:${o.port}/`,
    async close() {
      for (const sid of [...s.pickers.keys()]) await s.pickers.get(sid)?.session.close().catch(() => {});
      s.watcher.close();
      for (const { app } of s.env.apps.values()) app.stop();
      bus.close();
      server.closeAllConnections();
      const closed = Promise.withResolvers<void>();
      server.close(() => closed.resolve());
      await closed.promise;
    },
  };
}
