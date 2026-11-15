// How a browser is obtained. Everything after this (Actions, overlay, capture) is the same engine.
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { chromium } from 'playwright';
import type { Browser, CDPSession, Page } from 'playwright';
import { authProfilePath } from '../user.ts';

export type BrowserSourceId = 'launch' | 'attach' | 'remote';

export interface BrowserConfig {
  /** launch: a clean browser; attach: a tab in your running Chrome (CDP endpoint); remote: a browser service. */
  source: BrowserSourceId;
  /**
   * attach: "auto" (default) = your everyday Chrome, once remote debugging is on at chrome://inspect/#remote-debugging;
   * or a CDP http/ws endpoint, e.g. http://127.0.0.1:9222. remote: Playwright ws endpoint, or a CDP http endpoint.
   */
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
  if (cfg.source === 'attach') return attach(cfg.endpoint || 'auto', opts.viewport);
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
    // Without this flag the page sees navigator.webdriver = true, which bot checks on live sites refuse.
    browser = await chromium.launch({ headless: !cfg.headed, args: ['--disable-blink-features=AutomationControlled'] });
  }
  const dpr = opts.deviceScaleFactor ?? 2;
  // Playwright defaults to light, en-US and UTC; match the author's OS so filmed pages look like their own browser.
  const { locale, timeZone } = Intl.DateTimeFormat().resolvedOptions();
  const context = await browser.newContext({
    viewport: opts.viewport, deviceScaleFactor: dpr, storageState, colorScheme: systemColorScheme(),
    locale, timezoneId: timeZone, userAgent: await plainUserAgent(browser),
  });
  const page = await context.newPage();
  return {
    page, viewport: opts.viewport, dpr,
    close: async () => { await context.close().catch(() => {}); await browser.close().catch(() => {}); },
  };
}
/** The author's OS theme: macOS (and GNOME where available), else light. */
function systemColorScheme(): 'dark' | 'light' {
  try {
    if (process.platform === 'darwin') {
      return execFileSync('defaults', ['read', '-g', 'AppleInterfaceStyle'], { encoding: 'utf8' }).trim() === 'Dark' ? 'dark' : 'light';
    }
    const g = execFileSync('gsettings', ['get', 'org.gnome.desktop.interface', 'color-scheme'], { encoding: 'utf8' });
    if (/prefer-dark/.test(g)) return 'dark';
  } catch {
    // defaults/gsettings missing or key unset (light): keep the old behavior.
  }
  return 'light';
}

/**
 * The browser's user agent without "HeadlessChrome", which live sites use to refuse automated visitors.
 * Undefined (the browser's own) when the browser does not report one.
 */
async function plainUserAgent(browser: Browser): Promise<string | undefined> {
  const cdp = await browser.newBrowserCDPSession().catch(() => null);
  if (!cdp) return undefined;
  try {
    const { userAgent } = await cdp.send('Browser.getVersion');
    return userAgent.replace('HeadlessChrome/', 'Chrome/');
  } catch {
    return undefined;
  } finally {
    await cdp.detach().catch(() => {});
  }
}

function required(cfg: BrowserConfig): string {
  if (!cfg.endpoint) throw new Error(`Browser source "${cfg.source}" needs an endpoint (--endpoint, or browser.endpoint in the config)`);
  return cfg.endpoint;
}

const CHROME = process.platform === 'darwin' ? '"/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"' : 'google-chrome';
const OWN_CHROME_HELP = 'In your Chrome (144 or later) open chrome://inspect/#remote-debugging and turn remote debugging on, then click Allow when Chrome asks.';
/** Chrome ≥ 136 ignores --remote-debugging-port on the default profile, so a port-based attach needs its own --user-data-dir. */
const ATTACH_HELP = `Use endpoint "auto" for your everyday Chrome (${OWN_CHROME_HELP}), or start a separate debugging Chrome and use http://127.0.0.1:9222:\n  ${CHROME} --remote-debugging-port=9222 --user-data-dir="$HOME/.config/diff2demo/chrome"`;

/** Profile folders of the everyday Chrome, where Chrome ≥ 144 writes DevToolsActivePort once remote debugging is on. */
function chromeProfileDirs(): string[] {
  const home = os.homedir();
  return process.platform === 'darwin'
    ? ['Google/Chrome', 'Google/Chrome Beta', 'Google/Chrome Canary', 'Chromium'].map((d) => path.join(home, 'Library/Application Support', d))
    : ['google-chrome', 'google-chrome-beta', 'chromium'].map((d) => path.join(home, '.config', d));
}

/** The browser WebSocket of the everyday Chrome: DevToolsActivePort holds its port and path (the id changes per launch). */
function ownChromeEndpoint(): string {
  for (const dir of chromeProfileDirs()) {
    const file = path.join(dir, 'DevToolsActivePort');
    if (!existsSync(file)) continue;
    const [port, wsPath] = readFileSync(file, 'utf8').split('\n').map((l) => l.trim());
    if (port && wsPath) return `ws://127.0.0.1:${port}${wsPath}`;
  }
  throw new Error(`Your Chrome isn't open for debugging. ${OWN_CHROME_HELP}`);
}

/** A new tab in the author's running browser, in its default (signed-in) context. */
async function attach(endpoint: string, wanted: Viewport): Promise<Session> {
  const own = endpoint === 'auto';
  if (own) endpoint = ownChromeEndpoint();
  if (/^https?:/.test(endpoint)) {
    const info: unknown = await fetch(new URL('/json/version', endpoint), { signal: AbortSignal.timeout(3000) }).then((r) => r.json()).catch(() => null);
    if (!info || typeof info !== 'object') throw new Error(`No Chrome DevTools endpoint answers at ${endpoint}. ${ATTACH_HELP}`);
    // The omp browser-relay speaks only a raw-CDP subset: Playwright can neither open nor see its tabs.
    if ('ompRelayVersion' in info) throw new Error(`${endpoint} is an omp browser-relay, which can't host diff2demo's tab. ${ATTACH_HELP}`);
  }
  let browser: Browser;
  try {
    // Your own Chrome asks you to Allow the connection: leave time to click.
    browser = await chromium.connectOverCDP(endpoint, { timeout: own ? 90_000 : 30_000 });
  } catch (e) {
    const why = (e as Error).message.split('\n')[0];
    throw new Error(own ? `Couldn't connect to your Chrome (${why}). ${OWN_CHROME_HELP}` : `Couldn't connect to ${endpoint} (${why}). ${ATTACH_HELP}`);
  }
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
