//! HTML of the demo Target App. Every page exercises something the Live Page must handle; see README.md.

use serde_json::Value;

pub struct Task {
    pub id: u32,
    pub title: String,
    pub status: String,
    pub done: bool,
    /// Seeded tasks were built as `{id, done, ...seed}`, so JSON lists `done` second; added tasks list it last.
    pub seeded: bool,
}

impl Task {
    /// `JSON.stringify(task)` with the same key order as the Node original.
    pub fn to_json(&self) -> String {
        let (title, status) = (Value::String(self.title.clone()), Value::String(self.status.clone()));
        if self.seeded {
            format!(r#"{{"id":{},"done":{},"title":{title},"status":{status}}}"#, self.id, self.done)
        } else {
            format!(r#"{{"id":{},"title":{title},"status":{status},"done":{}}}"#, self.id, self.done)
        }
    }
}

/// The profile object: ordered keys, arbitrary JSON values (`Object.assign(profile, body)`).
pub type Profile = Vec<(String, Value)>;

/// `JSON.stringify(profile)`: keys in insertion order.
pub fn profile_json(p: &Profile) -> String {
    let fields: Vec<String> = p.iter().map(|(k, v)| format!("{}:{v}", Value::String(k.clone()))).collect();
    format!("{{{}}}", fields.join(","))
}

pub fn profile_get<'a>(p: &'a Profile, key: &str) -> Option<&'a Value> {
    p.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// JavaScript's `String(value)`.
pub fn js_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        other => other.to_string(),
    }
}

fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Number(n)) => n.as_f64().map(|f| f != 0.0 && !f.is_nan()).unwrap_or(true),
        Some(_) => true,
    }
}

pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

const CSS: &str = r####"
*{box-sizing:border-box}body{margin:0;font:15px/1.45 system-ui,sans-serif;color:#1d2128;background:#f4f6f9}
header{display:flex;align-items:center;gap:18px;padding:12px 28px;background:#1d2128;color:#fff}
header a{color:#cfd6e2;text-decoration:none}header a[aria-current=page]{color:#fff;font-weight:700}
header .who{margin-left:auto;display:flex;gap:10px;align-items:center}
main{max-width:980px;margin:24px auto;padding:0 28px}h1{margin:0 0 14px}
button,input,select{font:inherit;padding:6px 10px;border:1px solid #aab3c2;border-radius:6px;background:#fff}
button{cursor:pointer}button.primary{background:#1d4fa8;color:#fff;border-color:#1d4fa8}
.card{background:#fff;border:1px solid #d5dbe5;border-radius:10px;padding:16px;margin-bottom:14px}
.row{display:flex;gap:10px;align-items:center;flex-wrap:wrap}
.muted{color:#5d6675}.toast{position:fixed;right:24px;bottom:24px;background:#2f6e49;color:#fff;padding:10px 16px;border-radius:8px}
ul.tasks{list-style:none;padding:0;margin:0}ul.tasks li{display:flex;gap:10px;align-items:center;padding:8px 0;border-bottom:1px solid #e6e9ef}
ul.tasks li.done span{text-decoration:line-through;color:#8a93a3}ul.tasks li .badge{margin-left:auto}
.badge{font-size:12px;padding:2px 8px;border-radius:999px;background:#e1eaf8;color:#1d4fa8}
dialog{border:0;border-radius:12px;padding:20px;box-shadow:0 20px 50px rgba(0,0,0,.3)}dialog::backdrop{background:rgba(0,0,0,.35)}
.tip{position:relative;display:inline-block}.tip .bubble{display:none;position:absolute;left:24px;top:-6px;width:240px;background:#1d2128;color:#fff;padding:8px 10px;border-radius:6px;font-size:13px}
.tip:hover .bubble{display:block}
.board{display:grid;grid-template-columns:repeat(3,1fr);gap:14px}.col{background:#e9edf2;border-radius:10px;padding:10px;min-height:260px}
.col h2{font-size:15px;margin:4px 4px 10px}.col.over{outline:2px dashed #1d4fa8}
.ticket{background:#fff;border:1px solid #cfd6e2;border-radius:8px;padding:10px;margin-bottom:8px;cursor:grab;user-select:none;touch-action:none}
.ticket.dragging{opacity:.5}
.tabs{display:flex;gap:4px;border-bottom:1px solid #d5dbe5;margin-bottom:14px}.tabs button{border:0;border-bottom:2px solid transparent;border-radius:0;background:none}
.tabs button[aria-selected=true]{border-bottom-color:#1d4fa8;font-weight:700}
[contenteditable]{border:1px solid #aab3c2;border-radius:6px;padding:8px;min-height:60px;background:#fff}
.switch{display:inline-flex;align-items:center;gap:8px}
#palette{position:fixed;inset:0;display:none;place-items:start center;padding-top:120px;background:rgba(0,0,0,.3)}
#palette.open{display:grid}#palette .box{width:460px;background:#fff;border-radius:12px;padding:12px}
#palette input{width:100%}#palette li{padding:6px 8px;border-radius:6px}#palette li.on{background:#e1eaf8}
footer{max-width:980px;margin:30px auto;padding:0 28px;font-size:13px}"####;

// Cmd/Ctrl+K anywhere: a command palette (keyboard shortcut, Escape, Enter).
const PALETTE: &str = r####"<div id="palette" role="dialog" aria-label="Go to"><div class="box">
<input id="palette-q" placeholder="Go to… (Tasks, Board, Settings)" aria-label="Go to page"><ul id="palette-list"></ul></div></div>
<script>(() => {
  const pages = [['Dashboard','/'],['Tasks','/tasks'],['Board','/board'],['Settings','/settings'],['Changelog','/changelog']];
  const pal = document.getElementById('palette'), q = document.getElementById('palette-q'), list = document.getElementById('palette-list');
  let hits = pages;
  const draw = () => { list.innerHTML = hits.map(([n], i) => '<li class="' + (i ? '' : 'on') + '">' + n + '</li>').join(''); };
  addEventListener('keydown', (e) => {
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') { e.preventDefault(); pal.classList.add('open'); q.value=''; hits = pages; draw(); q.focus(); }
    else if (e.key === 'Escape') pal.classList.remove('open');
  });
  q.addEventListener('input', () => {
    const s = q.value.toLowerCase(), name = ([n]) => n.toLowerCase();
    // "board" should mean Board, not Dashboard: names that start with the query come first.
    hits = pages.filter((p) => name(p).includes(s)).sort((a, b) => Number(!name(a).startsWith(s)) - Number(!name(b).startsWith(s)));
    draw();
  });
  q.addEventListener('keydown', (e) => { if (e.key === 'Enter' && hits[0]) location.href = hits[0][1]; });
})();</script>"####;

const NAV: [(&str, &str); 5] =
    [("/", "Dashboard"), ("/tasks", "Tasks"), ("/board", "Board"), ("/settings", "Settings"), ("/changelog", "Changelog")];

pub fn layout(title: &str, path: &str, user: &str, body: &str) -> String {
    let nav: String = NAV
        .iter()
        .map(|(href, name)| {
            let current = if *href == path { r#" aria-current="page""# } else { "" };
            format!(r#"<a href="{href}"{current}>{name}</a>"#)
        })
        .collect();
    let (title, user) = (esc(title), esc(user));
    format!(
        r#"<!doctype html><html lang="en"><meta charset="utf-8"><title>{title} · Acme Tasks</title><style>{CSS}</style>
<header><strong>Acme Tasks</strong><nav class="row">{nav}</nav>
<span class="who">Signed in as <b data-testid="user">{user}</b><form method="post" action="/logout"><button>Sign out</button></form></span></header>
<main>{body}</main>
<footer class="muted">Press Ctrl/Cmd+K to jump anywhere · <a href="/reset">Reset demo data</a></footer>{PALETTE}</html>"#
    )
}

pub fn login_page(next: &str, error: Option<&str>) -> String {
    let error = match error {
        Some(e) if !e.is_empty() => format!(r##"<p role="alert" style="color:#a8231a">{}</p>"##, esc(e)),
        _ => String::new(),
    };
    let next = esc(next);
    format!(
        r#"<!doctype html><html lang="en"><meta charset="utf-8"><title>Sign in · Acme Tasks</title><style>{CSS}</style>
<main style="max-width:380px;margin-top:90px"><div class="card"><h1>Sign in</h1>
{error}
<form method="post" action="/login" class="row" style="flex-direction:column;align-items:stretch">
<input type="hidden" name="next" value="{next}">
<label>Email <input name="email" type="email" required placeholder="you@acme.test" style="width:100%"></label>
<label>Password <input name="password" type="password" required placeholder="any password" style="width:100%"></label>
<button class="primary" type="submit">Sign in</button></form></div></main></html>"#
    )
}

pub fn dashboard(user: &str, tasks: &[Task]) -> String {
    let open = tasks.iter().filter(|t| !t.done).count();
    let name = esc(user.split('@').next().unwrap_or(""));
    layout(
        "Dashboard",
        "/",
        user,
        &format!(
            r#"<h1>Welcome back, {name}</h1>
<div class="card row"><span><b data-testid="open-count">{open}</b> open tasks</span>
<span class="tip" tabindex="0" aria-label="What counts as open">ⓘ<span class="bubble" role="tooltip">Open tasks are every task not marked done, on any status.</span></span>
<a href="/tasks">Go to Tasks</a><a href="/help" target="_blank" rel="noopener">Open Help in a new tab</a></div>
<div class="card"><h2 style="margin-top:0">Usage this week</h2>
<iframe id="usage" title="Usage widget" src="/widget" style="width:100%;height:170px;border:1px solid #d5dbe5;border-radius:8px"></iframe></div>"#
        ),
    )
}

pub fn widget() -> String {
    r####"<!doctype html><meta charset="utf-8"><style>body{margin:0;padding:14px;font:14px system-ui}button{font:inherit;padding:5px 10px}</style>
<div><b id="hours">42</b> hours tracked</div><p><button id="refresh">Refresh</button> <span id="state"></span></p>
<script>document.getElementById('refresh').onclick = async () => {
  document.getElementById('state').textContent = 'Refreshing…';
  await new Promise((r) => setTimeout(r, 1200));
  document.getElementById('hours').textContent = String(40 + Math.floor(Math.random() * 10));
  document.getElementById('state').textContent = 'Updated just now';
};</script>"####
        .to_string()
}

const TASKS_HEAD: &str = r####"<h1>Tasks</h1>
<div class="card row"><label>Search <input id="q" type="search" placeholder="Search tasks"></label>
<label>Status <select id="status"><option value="all">All</option><option value="todo">To do</option><option value="doing">Doing</option><option value="done">Done</option></select></label>
<button id="run" data-testid="run-report">Run report</button><span id="report" class="muted"></span></div>
<form class="card row" id="add" method="post" action="/tasks"><input name="title" aria-label="New task" placeholder="New task" required>
<button class="primary" type="submit">Add task</button></form>
<div class="card"><ul class="tasks" id="list">"####;

const TASKS_TAIL: &str = r####"</ul><p id="empty" class="muted" hidden>No tasks match.</p></div>
<dialog id="confirm"><p>Delete <b id="confirm-name"></b>?</p><div class="row"><button id="confirm-yes" class="primary">Delete</button><button id="confirm-no">Cancel</button></div></dialog>
<script>(() => {
  const q = document.getElementById('q'), status = document.getElementById('status');
  const filter = () => {
    let shown = 0;
    for (const li of document.querySelectorAll('#list li')) {
      const ok = li.textContent.toLowerCase().includes(q.value.toLowerCase()) && (status.value === 'all' || li.querySelector('.badge').textContent === status.value);
      li.hidden = !ok; if (ok) shown++;
    }
    document.getElementById('empty').hidden = shown > 0;
  };
  q.addEventListener('input', filter); status.addEventListener('change', filter);
  document.getElementById('run').onclick = async () => {
    const out = document.getElementById('report'); out.textContent = 'Building the report…';
    const r = await (await fetch('/api/report')).json();
    out.innerHTML = 'Report ready: ' + r.open + ' open of ' + r.total + ' <a id="download" href="/api/report.csv" download>Download CSV</a>';
  };
  const dlg = document.getElementById('confirm'); let pending = null;
  document.getElementById('list').addEventListener('click', async (e) => {
    const li = e.target.closest('li'); if (!li) return;
    if (e.target.matches('input[type=checkbox]')) {
      await fetch('/api/tasks/' + li.dataset.id, { method: 'PATCH', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ done: e.target.checked }) });
      li.classList.toggle('done', e.target.checked);
    } else if (e.target.matches('.delete')) {
      pending = li; document.getElementById('confirm-name').textContent = li.querySelector('span').textContent; dlg.showModal();
    }
  });
  document.getElementById('confirm-no').onclick = () => dlg.close();
  document.getElementById('confirm-yes').onclick = async () => {
    await fetch('/api/tasks/' + pending.dataset.id, { method: 'DELETE' }); pending.remove(); dlg.close();
  };
})();</script>"####;

pub fn tasks_page(user: &str, tasks: &[Task]) -> String {
    let rows: String = tasks
        .iter()
        .map(|t| {
            let done_class = if t.done { "done" } else { "" };
            let checked = if t.done { "checked" } else { "" };
            let (title, status, id) = (esc(&t.title), esc(&t.status), t.id);
            format!(
                r#"<li class="{done_class}" data-id="{id}">
<input type="checkbox" aria-label="Done: {title}" {checked}><span>{title}</span>
<span class="badge">{status}</span><button class="delete" aria-label="Delete {title}">Delete</button></li>"#
            )
        })
        .collect();
    layout("Tasks", "/tasks", user, &format!("{TASKS_HEAD}{rows}{TASKS_TAIL}"))
}

const BOARD_SCRIPT: &str = r####"<script>(() => {
  // Pointer events, not HTML5 drag and drop: what a mouse press, move and release does.
  let card = null;
  const colAt = (x, y) => document.elementsFromPoint(x, y).find((el) => el.classList.contains('col'));
  document.addEventListener('pointerdown', (e) => {
    card = e.target.closest('.ticket'); if (!card) return;
    card.classList.add('dragging'); card.setPointerCapture(e.pointerId);
  });
  document.addEventListener('pointermove', (e) => {
    if (!card) return;
    for (const c of document.querySelectorAll('.col')) c.classList.toggle('over', c === colAt(e.clientX, e.clientY));
  });
  document.addEventListener('pointerup', async (e) => {
    if (!card) return;
    const target = colAt(e.clientX, e.clientY);
    for (const c of document.querySelectorAll('.col')) c.classList.remove('over');
    card.classList.remove('dragging');
    if (target && target !== card.parentElement) {
      target.append(card);
      await fetch('/api/tasks/' + card.dataset.id, { method: 'PATCH', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ status: target.dataset.status }) });
    }
    card = null;
  });
})();</script>"####;

pub fn board_page(user: &str, tasks: &[Task]) -> String {
    let col = |status: &str, name: &str| {
        let tickets: String = tasks
            .iter()
            .filter(|t| t.status == status)
            .map(|t| format!(r#"<div class="ticket" data-id="{}">{}</div>"#, t.id, esc(&t.title)))
            .collect();
        format!(
            r#"<section class="col" data-status="{status}" aria-label="{name}"><h2>{name}</h2>
{tickets}</section>"#
        )
    };
    let (todo, doing, done) = (col("todo", "To do"), col("doing", "Doing"), col("done", "Done"));
    layout(
        "Board",
        "/board",
        user,
        &format!(
            r#"<h1>Board</h1><p class="muted">Drag a card to another column.</p>
<div class="board">{todo}{doing}{done}</div>
{BOARD_SCRIPT}"#
        ),
    )
}

const SETTINGS_SCRIPT: &str = r####"<script>(() => {
  // Tabs switch panels without changing the URL: the case "off the Plan" cannot see.
  for (const tab of document.querySelectorAll('[role=tab]')) tab.onclick = () => {
    for (const t of document.querySelectorAll('[role=tab]')) t.setAttribute('aria-selected', String(t === tab));
    for (const p of document.querySelectorAll('[data-panel]')) p.hidden = p.dataset.panel !== tab.dataset.tab;
  };
  const toast = (text) => { const t = document.createElement('div'); t.className = 'toast'; t.textContent = text; document.body.append(t); setTimeout(() => t.remove(), 2500); };
  const save = async (body) => {
    await fetch('/api/profile', { method: 'PUT', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) });
    toast('Saved');
  };
  document.getElementById('save').onclick = () => save({ name: document.getElementById('name').value, bio: document.getElementById('bio').innerText });
  document.getElementById('save-notify').onclick = () => save({ digest: document.getElementById('digest').checked, day: document.getElementById('day').value });
})();</script>"####;

pub fn settings_page(user: &str, profile: &Profile) -> String {
    let field = |k: &str| profile_get(profile, k).map(js_string).unwrap_or_else(|| "undefined".into());
    let (name, bio) = (esc(&field("name")), esc(&field("bio")));
    let digest = if truthy(profile_get(profile, "digest")) { "checked" } else { "" };
    let day = profile_get(profile, "day");
    let options: String = ["Monday", "Wednesday", "Friday"]
        .iter()
        .map(|d| {
            let selected = if matches!(day, Some(Value::String(s)) if s == d) { " selected" } else { "" };
            format!("<option{selected}>{d}</option>")
        })
        .collect();
    layout(
        "Settings",
        "/settings",
        user,
        &format!(
            r#"<h1>Settings</h1>
<div class="tabs" role="tablist"><button role="tab" aria-selected="true" data-tab="profile">Profile</button><button role="tab" aria-selected="false" data-tab="notifications">Notifications</button></div>
<section class="card" data-panel="profile"><label>Display name <input id="name" value="{name}"></label>
<p>Bio</p><div id="bio" contenteditable="true" role="textbox" aria-label="Bio" aria-multiline="true">{bio}</div>
<p><button class="primary" id="save">Save profile</button></p></section>
<section class="card" data-panel="notifications" hidden>
<label class="switch"><input type="checkbox" id="digest" {digest}> Weekly digest email</label>
<p><label>Digest day <select id="day">{options}</select></label></p>
<p><button class="primary" id="save-notify">Save notifications</button></p></section>
{SETTINGS_SCRIPT}"#
        ),
    )
}

pub fn changelog_page(user: &str) -> String {
    let entries: String = (0..30)
        .map(|i| {
            let v = 30 - i;
            let what = if i % 3 == 0 { "a new board view" } else { "small fixes" };
            format!(
                r#"<div class="card" id="v{v}"><h2 style="margin:0 0 6px">Version 1.{v}</h2>
<p class="muted">Faster search, clearer reports and {what}.</p></div>"#
            )
        })
        .collect();
    layout("Changelog", "/changelog", user, &format!(r#"<h1>Changelog</h1>{entries}<p id="end">You reached the first release.</p>"#))
}

pub fn help_page() -> String {
    format!(
        r#"<!doctype html><meta charset="utf-8"><title>Help · Acme Tasks</title><style>{CSS}</style>
<main><h1>Help</h1><p>This page opens in a new tab from the Dashboard. On the Live Page it opens in the same page instead.</p><p><a href="/">Back to the Dashboard</a></p></main>"#
    )
}
