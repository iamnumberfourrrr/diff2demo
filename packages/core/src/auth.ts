// Auth Profiles: sign in once in a visible browser; the signed-in state is reused by later recordings.
import { chromium } from 'playwright';
import { authProfilePath } from './user.ts';

/** A visible browser showing the sign-in page. */
export interface LoginWindow {
  /** Resolves when the author closes the page. */
  closed: Promise<void>;
  /** Saves cookies and storage as the Auth Profile, closes the browser, returns the file. Repeat calls share one save. */
  save(): Promise<string>;
}

/**
 * Opens `url` in a visible browser for the author to sign in. Resolves only once the page has loaded,
 * so a caller can say "a window is open" truthfully; an unreachable URL rejects and leaves no browser behind.
 */
export async function openLogin(name: string, url: string): Promise<LoginWindow> {
  const file = authProfilePath(name);
  const browser = await chromium.launch({ headless: false });
  try {
    const context = await browser.newContext({ viewport: null });
    const page = await context.newPage();
    const closed = Promise.withResolvers<void>();
    page.on('close', () => closed.resolve());
    await page.goto(url).catch((e: Error) => {
      throw new Error(`Could not open ${url}: ${e.message.split('\n')[0]?.replace(/^page\.goto: /, '')}`);
    });
    await page.bringToFront();
    let saving: Promise<string> | undefined;
    return {
      closed: closed.promise,
      save: () => (saving ??= context.storageState({ path: file }).then(() => file).finally(() => browser.close())),
    };
  } catch (e) {
    await browser.close();
    throw e;
  }
}
