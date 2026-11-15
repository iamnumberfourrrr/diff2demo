// Acme Tasks: a demo Target App for exercising the Studio's Live Page. No dependencies: `node server.mjs`.
// Signed-in pages refuse to be framed (X-Frame-Options, frame-ancestors), so only the Live Page's streaming can show them.
import { createServer } from 'node:http';
import { boardPage, changelogPage, dashboard, helpPage, loginPage, settingsPage, tasksPage, widget } from './pages.mjs';

const PORT = Number(process.env.PORT ?? 4610);
const REPORT_MS = 2500;

const SEED = [
  { title: 'Write the launch post', status: 'doing' },
  { title: 'Review the pricing page', status: 'todo' },
  { title: 'Buy milk for the office', status: 'todo' },
  { title: 'Fix the export button', status: 'done', done: true },
  { title: 'Plan the team offsite', status: 'todo' },
];
let tasks;
let profile;
let nextId;
function reset() {
  nextId = 1;
  tasks = SEED.map((t) => ({ id: nextId++, done: false, ...t }));
  profile = { name: 'Ann Example', bio: 'Product manager at Acme.', digest: true, day: 'Monday' };
}
reset();

const sessions = new Map(); // session id → email

function cookie(req, name) {
  return new RegExp(`(?:^|; )${name}=([^;]+)`).exec(req.headers.cookie ?? '')?.[1];
}

async function body(req) {
  let text = '';
  for await (const chunk of req) text += chunk;
  if ((req.headers['content-type'] ?? '').includes('application/json')) return text ? JSON.parse(text) : {};
  return Object.fromEntries(new URLSearchParams(text));
}

function send(res, status, html, headers = {}) {
  res.writeHead(status, {
    'content-type': 'text/html; charset=utf-8',
    'x-frame-options': 'DENY',
    'content-security-policy': "frame-ancestors 'none'",
    ...headers,
  });
  res.end(html);
}

function json(res, value, status = 200) {
  res.writeHead(status, { 'content-type': 'application/json' });
  res.end(JSON.stringify(value));
}

createServer(async (req, res) => {
  const url = new URL(req.url, `http://127.0.0.1:${PORT}`);
  const path = url.pathname;
  try {
    if (path === '/login' && req.method === 'GET') return send(res, 200, loginPage(url.searchParams.get('next') ?? '/'));
    if (path === '/login' && req.method === 'POST') {
      const b = await body(req);
      if (!b.email || !b.password) return send(res, 400, loginPage(b.next ?? '/', 'Enter an email and a password.'));
      const sid = Math.random().toString(36).slice(2);
      sessions.set(sid, b.email);
      const next = typeof b.next === 'string' && b.next.startsWith('/') ? b.next : '/';
      return send(res, 303, '', { location: next, 'set-cookie': `acme_session=${sid}; Path=/; HttpOnly; SameSite=Lax` });
    }
    if (path === '/logout') {
      sessions.delete(cookie(req, 'acme_session'));
      return send(res, 303, '', { location: '/login', 'set-cookie': 'acme_session=; Path=/; Max-Age=0' });
    }

    const user = sessions.get(cookie(req, 'acme_session'));
    if (!user) {
      if (path.startsWith('/api/')) return json(res, { error: 'Sign in first' }, 401);
      return send(res, 303, '', { location: `/login?next=${encodeURIComponent(path + url.search)}` });
    }

    switch (`${req.method} ${path}`) {
      case 'GET /': return send(res, 200, dashboard(user, tasks));
      case 'GET /tasks': return send(res, 200, tasksPage(user, tasks));
      case 'POST /tasks': {
        const title = String((await body(req)).title ?? '').trim();
        if (title) tasks.push({ id: nextId++, title, status: 'todo', done: false });
        return send(res, 303, '', { location: '/tasks' });
      }
      case 'GET /board': return send(res, 200, boardPage(user, tasks));
      case 'GET /settings': return send(res, 200, settingsPage(user, profile));
      case 'GET /changelog': return send(res, 200, changelogPage(user));
      case 'GET /help': return send(res, 200, helpPage());
      // The dashboard frames its own widget: allowed from the same origin only.
      case 'GET /widget': return send(res, 200, widget(), { 'x-frame-options': 'SAMEORIGIN', 'content-security-policy': "frame-ancestors 'self'" });
      // A Setup Action can start every Demo from the same data: { "action": "goto", "path": "/reset" }.
      case 'GET /reset':
        reset();
        return send(res, 303, '', { location: '/' });
      case 'GET /api/report':
        await new Promise((r) => setTimeout(r, REPORT_MS));
        return json(res, { total: tasks.length, open: tasks.filter((t) => !t.done).length });
      case 'GET /api/report.csv':
        res.writeHead(200, { 'content-type': 'text/csv', 'content-disposition': 'attachment; filename="tasks.csv"' });
        return res.end(['title,status,done', ...tasks.map((t) => `"${t.title}",${t.status},${t.done}`)].join('\n'));
      case 'PUT /api/profile':
        await new Promise((r) => setTimeout(r, 800));
        Object.assign(profile, await body(req));
        return json(res, profile);
    }
    const m = /^\/api\/tasks\/(\d+)$/.exec(path);
    const task = m && tasks.find((t) => t.id === Number(m[1]));
    if (task && req.method === 'PATCH') {
      const b = await body(req);
      if (typeof b.done === 'boolean') task.done = b.done;
      if (['todo', 'doing', 'done'].includes(b.status)) task.status = b.status;
      return json(res, task);
    }
    if (task && req.method === 'DELETE') {
      tasks = tasks.filter((t) => t !== task);
      return json(res, {});
    }
    send(res, 404, '<h1>Not found</h1>');
  } catch (e) {
    json(res, { error: e.message }, 500);
  }
}).listen(PORT, '127.0.0.1', () => console.log(`Acme Tasks on http://127.0.0.1:${PORT}`));
