import { test } from 'node:test';
import assert from 'node:assert/strict';
import { openSession } from '../src/engine/browser.ts';
import { startTargetApp } from '../src/server.ts';

test("a launched browser looks like the author's: no headless or automation marks, their locale and timezone", async () => {
  const s = await openSession({ source: 'launch' }, { viewport: { width: 400, height: 300 } });
  try {
    const seen = await s.page.evaluate(() => ({
      ua: navigator.userAgent, webdriver: navigator.webdriver, lang: navigator.language, tz: Intl.DateTimeFormat().resolvedOptions().timeZone,
    }));
    const host = Intl.DateTimeFormat().resolvedOptions();
    assert.doesNotMatch(seen.ua, /Headless/);
    assert.equal(seen.webdriver, false);
    assert.deepEqual([seen.lang, seen.tz], [host.locale, host.timeZone]);
  } finally {
    await s.close();
  }
});

test('with no start command, a website that does not answer quickly is opened anyway; a local one is an error', async () => {
  const logs: string[] = [];
  const app = await startTargetApp('https://unreachable.invalid', undefined, '.', (l) => logs.push(l));
  assert.equal(app.started, false);
  assert.match(logs.join('\n'), /opening it in the browser anyway/);
  await assert.rejects(startTargetApp('http://127.0.0.1:9', undefined, '.', () => {}), /Nothing answers at http:\/\/127\.0\.0\.1:9/);
});
