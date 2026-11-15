// The Target App as the planner sees it when there is no code change to read: one page's accessibility tree.
import { openSession, type BrowserConfig, type SessionOptions } from './browser.ts';
import { observe } from './locate.ts';

/**
 * Opens `url` in a browser set up like filming's (same source, viewport and Auth Profile) and returns its address and
 * accessibility snapshot: roles, names, texts and link URLs, which is what selectors and `goto` paths are written from.
 */
export async function snapshotPage(browser: BrowserConfig, session: SessionOptions, url: string): Promise<string> {
  const s = await openSession(browser, session);
  try {
    await s.page.goto(url, { waitUntil: 'load', timeout: 30_000 });
    // Apps that render after load (SPAs) need a moment; a page that keeps polling is snapshotted as it is.
    await s.page.waitForLoadState('networkidle', { timeout: 5000 }).catch(() => {});
    return `Address: ${s.page.url()}\n${await observe(s.page)}`;
  } finally {
    await s.close();
  }
}
