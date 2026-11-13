// How a browser is obtained. Everything after this (Actions, overlay, capture) is the same engine.
import { existsSync } from 'node:fs';
import { setTimeout as sleep } from 'node:timers/promises';
import { chromium } from 'playwright';
import type { Browser, CDPSession, Page } from 'playwright';
import { authProfilePath } from '../user.ts';

export type BrowserSourceId = 'launch' | 'attach' | 'remote';

export interface BrowserConfig {
  /** launch: a clean browser; attach: a tab in your running Chrome (CDP endpoint); remote: a browser service. */
  source: BrowserSourceId;
  /** attach: CDP http/ws endpoint, e.g. http://127.0.0.1:9222. remote: Playwright ws endpoint, or a CDP http endpoint. */
  endpoint?: string;
  /** launch: show the browser window. */
  headed?: boolean;
}

export interface Viewport { width: number; height: number }

export interface Session {
  page: Page;
  viewport: Viewport;
  /** Device pixels per CSS pixel of captured frames. */
  dpr: number;
  close(): Promise<void>;
}

export interface SessionOptions {
  viewport: Viewport;
  /** launch/remote only; attach uses the browser's own signed-in state. */
  authProfile?: string;
  /** launch/remote only. */
  deviceScaleFactor?: number;
}

export async function openSession(cfg: BrowserConfig, opts: SessionOptions): Promise<Session> {
  if (cfg.source === 'attach') return attach(required(cfg), opts.viewport);
  let storageState: string | undefined;
  if (opts.authProfile) {
    storageState = authProfilePath(opts.authProfile);
    if (!existsSync(storageState)) throw new Error(`No Auth Profile "${opts.authProfile}". Create it: diff2demo auth login ${opts.authProfile}`);
  }
  let browser: Browser;
  if (cfg.source === 'remote') {
    const ep = required(cfg);
    browser = /^https?:/.test(ep) ? await chromium.connectOverCDP(ep) : await chromium.connect(ep);
  } else {
    browser = await chromium.launch({ headless: !cfg.headed });
  }
  const dpr = opts.deviceScaleFactor ?? 2;
  const context = await browser.newContext({ viewport: opts.viewport, deviceScaleFactor: dpr, storageState });
  const page = await context.newPage();
  return {
    page, viewport: opts.viewport, dpr,
    close: async () => { await context.close().catch(() => {}); await browser.close().catch(() => {}); },
  };
}

function required(cfg: BrowserConfig): string {
  if (!cfg.endpoint) throw new Error(`Browser source "${cfg.source}" needs an endpoint (--endpoint, or browser.endpoint in the config)`);
  return cfg.endpoint;
}

const CHROME = process.platform === 'darwin' ? '"/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"' : 'google-chrome';
/** Chrome ≥ 136 ignores remote debugging on the default profile, so attach needs its own --user-data-dir. */
const ATTACH_HELP = `Start Chrome with remote debugging on its own profile (sign in there once; it is remembered), then use http://127.0.0.1:9222:\n  ${CHROME} --remote-debugging-port=9222 --user-data-dir="$HOME/.config/diff2demo/chrome"`;

/** A new tab in the author's running browser, in its default (signed-in) context. */
async function attach(endpoint: string, wanted: Viewport): Promise<Session> {
  if (/^https?:/.test(endpoint)) {
    const info: unknown = await fetch(new URL('/json/version', endpoint), { signal: AbortSignal.timeout(3000) }).then((r) => r.json()).catch(() => null);
    if (!info || typeof info !== 'object') throw new Error(`No Chrome DevTools endpoint answers at ${endpoint}. ${ATTACH_HELP}`);
    // The omp browser-relay speaks only a raw-CDP subset: Playwright can neither open nor see its tabs.
    if ('ompRelayVersion' in info) throw new Error(`${endpoint} is an omp browser-relay, which can't host diff2demo's tab. ${ATTACH_HELP}`);
  }
  const browser = await chromium.connectOverCDP(endpoint);
  const context = browser.contexts()[0];
  if (!context) { await browser.close(); throw new Error(`No browser context at ${endpoint}. ${ATTACH_HELP}`); }
  let page: Page;
  try {
    page = await context.newPage();
  } catch (e) {
    await browser.close().catch(() => {});
    throw new Error(`${endpoint} accepted the connection but could not open a tab (${(e as Error).message.split('\n')[0]}). ${ATTACH_HELP}`);
  }
  const cdp = await context.newCDPSession(page);
  // The tab's real surface bounds the viewport: a larger emulated viewport would be cropped.
  const surface = await probeSurface(cdp);
  await cdp.detach().catch(() => {});
  const viewport = fitViewport(wanted, surface);
  await page.setViewportSize(viewport);
  return {
    page, viewport, dpr: surface.dpr,
    // Disconnect only: never close the author's browser or their other tabs.
    close: async () => { await page.close().catch(() => {}); await browser.close().catch(() => {}); },
  };
}

/** One throwaway screencast frame reports the tab's surface size (CSS px) before any emulation. */
async function probeSurface(cdp: CDPSession): Promise<Viewport & { dpr: number }> {
  const { result } = await cdp.send('Runtime.evaluate', { expression: 'devicePixelRatio', returnByValue: true });
  const first = Promise.withResolvers<{ deviceWidth: number; deviceHeight: number }>();
  cdp.once('Page.screencastFrame', (f) => {
    cdp.send('Page.screencastFrameAck', { sessionId: f.sessionId }).catch(() => {});
    first.resolve(f.metadata);
  });
  await cdp.send('Page.startScreencast', { format: 'jpeg', quality: 10 });
  const m = await Promise.race([first.promise, sleep(3000, null)]);
  await cdp.send('Page.stopScreencast').catch(() => {});
  if (!m) throw new Error('The attached tab produced no screencast frame (is its window minimized?)');
  return { width: Math.floor(m.deviceWidth), height: Math.floor(m.deviceHeight), dpr: Number(result.value) || 1 };
}

/** The wanted viewport shrunk to fit the surface: same aspect ratio, width a multiple of 32, even height. */
function fitViewport(wanted: Viewport, surface: Viewport): Viewport {
  const k = Math.min(1, surface.width / wanted.width, surface.height / wanted.height);
  if (k === 1) return wanted;
  const w = Math.floor(wanted.width * k / 32) * 32;
  const h = Math.round(w * wanted.height / wanted.width);
  return { width: w, height: h - (h % 2) };
}
