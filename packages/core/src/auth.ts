// Auth Profiles: sign in once in a visible browser; the signed-in state is reused by later recordings.
import { chromium } from 'playwright';
import { authProfilePath } from './user.ts';

/**
 * Opens `url` in a visible browser for the author to sign in, then saves cookies and storage
 * to the user directory when `done` resolves (or the window is closed). Returns the profile file.
 */
export async function loginProfile(name: string, url: string, done: Promise<void>): Promise<string> {
  const file = authProfilePath(name);
  const browser = await chromium.launch({ headless: false });
  try {
    const context = await browser.newContext({ viewport: null });
    const page = await context.newPage();
    await page.goto(url);
    const closed = Promise.withResolvers<void>();
    page.on('close', () => closed.resolve());
    await Promise.race([done, closed.promise]);
    await context.storageState({ path: file });
    return file;
  } finally {
    await browser.close();
  }
}
