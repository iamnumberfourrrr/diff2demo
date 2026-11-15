import { after, before, test } from 'node:test';
import assert from 'node:assert/strict';
import { createServer, type Server } from 'node:http';
import type { AddressInfo } from 'node:net';
import { openLivePage, type LivePage } from '../src/live/page.ts';
import { actionsBefore } from '../src/plan/before.ts';
import { appendTaught } from '../src/plan/taught.ts';
import type { Action, Plan } from '../src/plan/types.ts';
import type { LiveInput, LiveTarget } from '../src/live/types.ts';

const PAGE = `<!doctype html><meta charset="utf-8"><style>body{margin:0;font:16px sans-serif}
#run{position:absolute;left:20px;top:20px;width:160px;height:40px}
#q{position:absolute;left:20px;top:100px;width:200px;height:30px}
#status{position:absolute;left:20px;top:160px;width:160px;height:30px}
#out{position:absolute;left:300px;top:20px}
#dbl{position:absolute;left:500px;top:60px;width:120px;height:40px}
#card{position:absolute;left:500px;top:200px;width:100px;height:40px;background:#ddd;user-select:none}
#zone{position:absolute;left:650px;top:200px;width:120px;height:120px;background:#eef}
#para{position:absolute;left:500px;top:400px;width:200px;margin:0}
#tall{height:2000px}</style>
<button id="run">Run report</button>
<input id="q" aria-label="Search tasks">
<select id="status" aria-label="Status"><option value="all">All</option><option value="open">Open</option></select>
<div id="out"></div>
<iframe id="frame" srcdoc="<button id=in>Inside</button>" style="position:absolute;left:20px;top:240px;width:300px;height:120px;border:0"></iframe>
<input type="checkbox" aria-label="Done: Milk" style="position:absolute;left:400px;top:120px;width:20px;height:20px;margin:0">
<button id="dbl">Twice</button>
<div id="card">Card</div><div id="zone">Doing</div>
<p id="para">Select this sentence</p><div id="tall"></div>
<script>document.getElementById('run').onclick = async () => {
  await fetch('/slow');
  const b = document.createElement('button'); b.id = 'dl'; b.textContent = 'Download';
  b.style.cssText = 'width:120px;height:40px'; document.getElementById('out').append(b);
};
document.getElementById('dbl').ondblclick = (e) => { e.target.textContent = 'Doubled'; };
// A card that follows the pointer while dragged, as on a board: at the release it is under the pointer.
const card = document.getElementById('card'); let dragging = false;
card.onpointerdown = () => { dragging = true; };
document.onpointermove = (e) => { if (dragging) { card.style.left = e.clientX - 50 + 'px'; card.style.top = e.clientY - 20 + 'px'; } };
document.onpointerup = () => { dragging = false; };</script>`;

let server: Server;
let live: LivePage;

before(async () => {
  server = createServer((req, res) => {
    if (req.url === '/slow') return void setTimeout(() => res.end('ok'), 2000); // the Target App's slow report, not test pacing
    res.writeHead(200, { 'content-type': 'text/html' });
    res.end(req.url === '/next' ? '<h1>Next</h1>' : PAGE);
  });
  const listening = Promise.withResolvers<void>();
  server.listen(0, '127.0.0.1', listening.resolve);
  await listening.promise;
  live = await openLivePage({
    browser: { source: 'launch' },
    session: { viewport: { width: 800, height: 500 }, deviceScaleFactor: 1 },
    baseUrl: `http://127.0.0.1:${(server.address() as AddressInfo).port}`,
    startPath: '/',
  });
});

after(async () => {
  await live?.close();
  server?.close();
});

const click = (x: number, y: number): LiveInput[] => [
  { type: 'down', x, y, button: 'left', clickCount: 1 },
  { type: 'up', x, y, button: 'left', clickCount: 1 },
];
const keys = (...names: string[]): LiveInput[] => names.flatMap((key) => [
  { type: 'key', phase: 'down', key } as const, { type: 'key', phase: 'up', key } as const,
]);
const withoutFingerprints = (as: Action[]) => as.map((a) => JSON.parse(JSON.stringify(a, (k, v) => (k === 'fingerprint' || k === 'toFingerprint' ? undefined : v))) as Action);

test('frames stream as JPEG', async () => {
  const first = Promise.withResolvers<Buffer>();
  const off = live.onFrame(first.resolve);
  const jpeg = await first.promise;
  off();
  assert.deepEqual([jpeg[0], jpeg[1]], [0xff, 0xd8]);
});

test('hover and pick describe the element in plain words', async () => {
  const hover = await live.hover(100, 40);
  assert.equal(hover?.label, 'button "Run report"');
  assert.equal(hover?.selector, '');
  const field: LiveTarget = await live.pick(100, 115);
  assert.equal(field.kind, 'text');
  assert.equal(field.selector, '#q');
  assert.equal(field.label, 'text field "Search tasks"');
});

test('Teach turns clicks, typing, Enter, a dropdown choice and navigation into Actions', async () => {
  assert.deepEqual((await live.setTeach(true)).taught, []);
  const taught: Action[] = [];
  taught.push(...(await live.input(click(100, 40))).taught);
  // The report takes 2 s: the Download button appears late, so its click waits until it is visible.
  while ((await live.hover(360, 40))?.label !== 'button "Download"');
  taught.push(...(await live.input(click(360, 40))).taught);
  taught.push(...(await live.input([...click(100, 115), ...keys('m', 'i', 'l', 'k')])).taught);
  taught.push(...(await live.input(keys('Enter'))).taught);
  const pressed = await live.input(click(100, 175));
  assert.deepEqual(pressed.choose?.options, [{ value: 'all', label: 'All' }, { value: 'open', label: 'Open' }]);
  taught.push(...pressed.taught, ...(await live.choose('open')).taught);
  taught.push(...(await live.navigate('/next')).taught);
  assert.deepEqual(withoutFingerprints(taught), [
    { action: 'click', selector: '#run' },
    { action: 'waitUntil', until: 'visible', value: '#dl' },
    { action: 'click', selector: '#dl' },
    { action: 'fill', selector: '#q', value: 'milk' },
    { action: 'press', key: 'Enter', selector: '#q' },
    { action: 'select', selector: '#status', value: 'open' },
    { action: 'goto', path: '/next' },
  ]);
  assert.ok(taught.every((a) => a.action === 'waitUntil' || a.action === 'goto' || ('fingerprint' in a && a.fingerprint)));
  await live.setTeach(false);
});

test('typing into a field reached by keyboard is taught like a clicked one', async () => {
  await live.navigate('/');
  await live.setTeach(true);
  // Tab from the page: the Run report button, then the search field.
  const taught = [...(await live.input([...keys('Tab', 'Tab'), ...keys('e', 'g', 'g', 's')])).taught, ...(await live.setTeach(false)).taught];
  assert.deepEqual(withoutFingerprints(taught), [
    { action: 'press', key: 'Tab' },
    { action: 'press', key: 'Tab' },
    { action: 'fill', selector: '#q', value: 'eggs' },
  ]);
});

test('a Pick inside an iframe names the frame; an empty spot of the frame is its root', async () => {
  assert.equal((await live.pick(40, 252)).selector, '#frame >>> #in');
  assert.equal((await live.pick(250, 330)).selector, '#frame >>> html');
});

test('a name with ": " still gives the Fingerprint its role and name, and the selector uses them', async () => {
  const box = await live.pick(410, 130);
  assert.equal(box.selector, 'role=checkbox[name="Done: Milk"]');
  assert.deepEqual([box.fingerprint.role, box.fingerprint.name], ['checkbox', 'Done: Milk']);
});

test('Teach turns a double-click, a drag and wheel turns into Actions; selecting text is not a drag', async () => {
  await live.navigate('/');
  await live.setTeach(true);
  const press = (type: 'down' | 'up', x: number, y: number, clickCount = 1): LiveInput => ({ type, x, y, button: 'left', clickCount });
  const taught: Action[] = [];
  taught.push(...(await live.input([...click(560, 80), press('down', 560, 80, 2), press('up', 560, 80, 2)])).taught);
  assert.equal((await live.hover(560, 80))?.label, 'button "Doubled"');
  taught.push(...(await live.input([press('down', 550, 220), { type: 'move', x: 620, y: 240 }, { type: 'move', x: 710, y: 260 }, press('up', 710, 260)])).taught);
  taught.push(...(await live.input([press('down', 502, 410), { type: 'move', x: 600, y: 410 }, { type: 'move', x: 780, y: 410 }, press('up', 780, 410)])).taught);
  assert.match(await live.copyText(), /^Select this/);
  taught.push(...(await live.input([{ type: 'wheel', x: 300, y: 450, dx: 0, dy: 120 }, { type: 'wheel', x: 300, y: 450, dx: 0, dy: 80 }])).taught);
  await live.setTeach(false);
  assert.deepEqual(withoutFingerprints(appendTaught([], taught)), [
    { action: 'click', selector: '#dbl', double: true },
    { action: 'drag', selector: '#card', to: '#zone' },
    { action: 'scroll', by: 200 },
  ]);
});

test('a double-click Action fires dblclick when replayed', async () => {
  const plan: Plan = { version: 2, title: 'x', startPath: '/', steps: [{ narration: '', actions: [{ action: 'click', selector: '#dbl', double: true }] }] };
  await live.replay(plan, 0, 1);
  assert.equal((await live.hover(560, 80))?.label, 'button "Doubled"');
});

test('Replay brings the page back to just before an Action, and names the Action that fails', async () => {
  const plan: Plan = {
    version: 2, title: 'x', startPath: '/',
    steps: [{ narration: '', actions: [{ action: 'fill', selector: '#q', value: 'eggs' }, { action: 'goto', path: '/next' }] }],
  };
  await live.replay(plan, 0, 1);
  assert.equal(new URL(live.url()).pathname, '/');
  assert.match(await live.snapshot(), /textbox "Search tasks": eggs/);
  const broken: Plan = { ...plan, steps: [{ narration: '', actions: [{ action: 'click', selector: '#nope' }, { action: 'goto', path: '/next' }] }] };
  await assert.rejects(live.replay(broken, 0, 1), /Replay stopped at Step 1, Action 1/);
  assert.equal(live.state, 'live');
});

test('actionsBefore covers Setup, earlier Steps, and a Step\'s end', () => {
  const plan: Plan = {
    version: 2, title: 'x', startPath: '/', setup: [{ action: 'goto', path: '/s' }],
    steps: [{ narration: 'a', actions: [{ action: 'click', selector: '#a' }] }, { narration: 'b', actions: [{ action: 'click', selector: '#b' }] }],
  };
  assert.deepEqual(actionsBefore(plan, -1, 0), []);
  assert.deepEqual(actionsBefore(plan, 0, 0), [{ action: 'goto', path: '/s' }]);
  assert.equal(actionsBefore(plan, 1, 1).length, 3);
});
