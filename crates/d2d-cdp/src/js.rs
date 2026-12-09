//! JavaScript that runs inside pages: the selector engine, element actions, fingerprints, the accessibility
//! walk used by `observe`, and the on-screen overlay.
//!
//! Selectors are resolved in the page rather than over CDP round trips per element: one `Runtime.evaluate`
//! returns every match with its geometry, and the matched elements stay on `window.__d2d_hits` so later calls
//! refer to them by index. The engine is prepended to every expression and guarded, so a realm that already has
//! it skips the work.

use serde_json::{Value, json};

/// The engine, installed once per realm. Prepended to every expression that uses it.
const ENGINE: &str = r##"(() => {
  if (window.__d2d_query) return;
  const NO_ROLE = new Set(['generic', 'none', 'presentation', 'text', 'group', 'list', 'listitem', 'paragraph', 'img']);
  const SKIP = new Set(['SCRIPT', 'STYLE', 'NOSCRIPT', 'TEMPLATE', 'HEAD', 'META', 'LINK', 'TITLE']);
  // Roles whose accessible name is their text content, and whose children are part of that name.
  const CONTENT = new Set(['button', 'link', 'heading', 'menuitem', 'menuitemcheckbox', 'menuitemradio', 'option', 'tab',
    'tooltip', 'treeitem', 'cell', 'columnheader', 'rowheader', 'gridcell', 'checkbox', 'radio', 'switch', 'row']);
  const TAG_ROLE = { ARTICLE: 'article', ASIDE: 'complementary', BUTTON: 'button', DIALOG: 'dialog', FOOTER: 'contentinfo',
    FORM: 'form', H1: 'heading', H2: 'heading', H3: 'heading', H4: 'heading', H5: 'heading', H6: 'heading', HEADER: 'banner',
    HR: 'separator', IMG: 'img', LI: 'listitem', MAIN: 'main', NAV: 'navigation', OL: 'list', UL: 'list', OPTION: 'option',
    P: 'paragraph', PROGRESS: 'progressbar', METER: 'meter', TABLE: 'table', TR: 'row', TD: 'cell', TH: 'columnheader',
    TEXTAREA: 'textbox', OUTPUT: 'status', DETAILS: 'group', FIELDSET: 'group', FIGURE: 'figure' };
  const INPUT_ROLE = new Map([['button', 'button'], ['submit', 'button'], ['reset', 'button'], ['image', 'button'],
    ['checkbox', 'checkbox'], ['radio', 'radio'], ['range', 'slider'], ['number', 'spinbutton'], ['search', 'searchbox']]);
  // Input types that cannot take typed text; `fill` refuses them, as Playwright does.
  const NOT_FILLABLE = new Set(['checkbox', 'radio', 'file', 'range', 'color', 'button', 'submit', 'reset', 'image', 'hidden']);
  const norm = (s) => (s || '').replace(/\s+/g, ' ').trim();
  const lc = (s) => norm(s).toLowerCase();
  // Name lookup takes the role as an argument: a SECTION's role depends on its name, so calling back into roleOf here would recurse.
  const nameOf = (el, role) => {
    const ids = el.getAttribute('aria-labelledby');
    if (ids) {
      const n = norm(ids.split(/\s+/).map((id) => document.getElementById(id)?.textContent || '').join(' '));
      if (n) return n;
    }
    const al = norm(el.getAttribute('aria-label'));
    if (al) return al;
    if (el.labels && el.labels.length) {
      const n = norm([...el.labels].map((l) => l.textContent).join(' '));
      if (n) return n;
    }
    if (el.tagName === 'IMG') return norm(el.getAttribute('alt'));
    if (el.tagName === 'INPUT' && ['button', 'submit', 'reset'].includes(el.type)) return norm(el.value);
    if (CONTENT.has(role)) {
      const t = norm(el.textContent);
      if (t) return t;
    }
    return norm(el.getAttribute('title')) || norm(el.getAttribute('placeholder'));
  };
  const roleOf = (el) => {
    const explicit = (el.getAttribute('role') || '').trim().split(/\s+/)[0];
    if (explicit) return explicit;
    const t = el.tagName;
    if ((t === 'A' || t === 'AREA') && el.hasAttribute('href')) return 'link';
    if (t === 'INPUT') return INPUT_ROLE.get((el.getAttribute('type') || 'text').toLowerCase()) || 'textbox';
    if (t === 'SELECT') return el.multiple || el.size > 1 ? 'listbox' : 'combobox';
    if (t === 'IMG') return el.getAttribute('alt') === '' ? 'presentation' : 'img';
    if (t === 'SECTION') return nameOf(el, 'region') ? 'region' : null;
    return TAG_ROLE[t] || null;
  };
  // Playwright prints a text field's value, and a combobox's selected option, after its name: `textbox "Search": eggs`.
  // Returns null for elements that carry no value (so their children are walked as usual). Password values stay out.
  const FIELDS = new Set(['INPUT', 'TEXTAREA', 'SELECT']);
  const fieldValue = (el, role) => {
    if (!FIELDS.has(el.tagName)) return null;
    if (el.tagName === 'SELECT') return role === 'combobox' ? norm(el.selectedOptions[0]?.textContent) : null;
    if (role !== 'textbox' || (el.tagName === 'INPUT' && el.type === 'password')) return null;
    return norm(el.value);
  };
  const visible = (el) => {
    const r = el.getBoundingClientRect();
    return r.width > 0 && r.height > 0 && getComputedStyle(el).visibility !== 'hidden';
  };
  const geometry = (el) => {
    const r = el.getBoundingClientRect();
    return { x: r.left, y: r.top, w: r.width, h: r.height, v: visible(el), cl: el.clientLeft, ct: el.clientTop };
  };
  // `"..."` is JSON-quoted (the Rust side quotes with serde_json); `'...'` is the other Playwright form.
  const unquote = (q) => {
    if (q[0] === '"') { try { return JSON.parse(q); } catch (e) { return q.slice(1, -1); } }
    if (q[0] === "'" && q.length >= 2 && q.at(-1) === "'") return q.slice(1, -1);
    return q;
  };
  const step = (roots, part) => {
    const out = new Set();
    let m;
    if (part.startsWith('text=')) {
      const q = part.slice(5);
      const quoted = q[0] === '"' || q[0] === "'";
      const want = quoted ? norm(unquote(q)) : lc(q);
      const hit = (el) => (quoted ? norm(el.textContent) === want : lc(el.textContent).includes(want));
      for (const root of roots) {
        for (const el of root.querySelectorAll('*')) {
          if (SKIP.has(el.tagName) || !hit(el)) continue;
          // Only the deepest matching element counts, so a button wrapping a span is found once, as the button.
          if ([...el.children].some((c) => !SKIP.has(c.tagName) && hit(c))) continue;
          out.add(el);
        }
      }
    } else if (part.startsWith('role=')) {
      m = /^role=([\w-]+)(?:\[name=("(?:[^"\\]|\\.)*")(?:\s*([is]))?\])?$/.exec(part);
      if (!m) throw new Error(`bad role selector ${part}`);
      const role = m[1];
      const want = m[2] ? norm(JSON.parse(m[2])) : null;
      const strict = m[3] === 's';
      for (const root of roots) {
        for (const el of root.querySelectorAll('*')) {
          if (SKIP.has(el.tagName) || roleOf(el) !== role) continue;
          if (want !== null) {
            const n = nameOf(el, role);
            if (strict ? n !== want : !lc(n).includes(lc(want))) continue;
          }
          out.add(el);
        }
      }
    } else if ((m = /^nth=(-?\d+)$/.exec(part))) {
      // `nth` picks from the whole list the previous step produced, not from each root.
      const el = roots.at(Number(m[1]));
      return el ? [el] : [];
    } else if (part.startsWith('internal:text=')) {
      // `getByText`: case-insensitive substring of the normalised text, deepest element only. The value is JSON.
      const want = lc(JSON.parse(part.slice(14)));
      const hit = (el) => lc(el.textContent).includes(want);
      for (const root of roots) {
        for (const el of root.querySelectorAll('*')) {
          if (SKIP.has(el.tagName) || !hit(el)) continue;
          if ([...el.children].some((c) => !SKIP.has(c.tagName) && hit(c))) continue;
          out.add(el);
        }
      }
    } else if (part.startsWith('xpath=') || part.startsWith('//') || part.startsWith('..')) {
      const expr = part.startsWith('xpath=') ? part.slice(6) : part;
      for (const root of roots) {
        const it = document.evaluate(expr, root, null, XPathResult.ORDERED_NODE_SNAPSHOT_TYPE, null);
        for (let k = 0; k < it.snapshotLength; k++) if (it.snapshotItem(k).nodeType === 1) out.add(it.snapshotItem(k));
      }
    } else if ((m = /^(.*?):has-text\(("(?:[^"\\]|\\.)*"|'[^']*')\)$/s.exec(part))) {
      // Playwright's `button:has-text("Save")`: the CSS before it, filtered by contained text (case-insensitive).
      const want = lc(unquote(m[2]));
      for (const root of roots) {
        for (const el of root.querySelectorAll(m[1] || '*')) if (lc(el.textContent).includes(want)) out.add(el);
      }
    } else {
      const css = part.startsWith('css=') ? part.slice(4) : part;
      for (const root of roots) for (const el of root.querySelectorAll(css)) out.add(el);
    }
    return [...out];
  };
  window.__d2d_query = (parts) => {
    let roots = [document];
    for (const p of parts) roots = step(roots, p);
    window.__d2d_hits = roots;
    return roots.map(geometry);
  };
  // An element reference: a hit index (>= 0), or a pin made by `__d2d_at` (-1, -2, ...), which later queries leave alone.
  const pins = (window.__d2d_pins = window.__d2d_pins || []);
  const ref = (r) => (r >= 0 ? window.__d2d_hits?.[r] : pins[-r - 1]);
  window.__d2d_ref = ref;
  window.__d2d_same = (a, b) => ref(a) === ref(b);
  // The element painted at a point, looking past `skip` and its contents; pinned so it can be asked about later.
  window.__d2d_at = (x, y, skip) => {
    const s = skip == null ? null : ref(skip);
    const el = document.elementsFromPoint(x, y).find((e) => !s || !s.contains(e)) || null;
    if (!el) return null;
    pins.push(el);
    return { pin: -pins.length, tag: el.tagName, geom: geometry(el) };
  };
  window.__d2d_act = (op, i, arg) => {
    const el = ref(i);
    if (!el) throw new Error('element is no longer on the page');
    if (op === 'geom') {
      return geometry(el);
    } else if (op === 'scroll') {
      const r = el.getBoundingClientRect();
      if (r.top < 0 || r.left < 0 || r.bottom > innerHeight || r.right > innerWidth) {
        el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
      }
    } else if (op === 'band') {
      el.scrollIntoView({ block: el.getBoundingClientRect().height > innerHeight * 0.6 ? 'start' : 'center', behavior: 'instant' });
    } else if (op === 'focus') {
      if (el.disabled) throw new Error('element is not enabled');
      el.focus({ preventScroll: true });
    } else if (op === 'fill') {
      if (el.disabled) throw new Error('element is not enabled');
      if (el.readOnly) throw new Error('element is readonly');
      el.focus({ preventScroll: true });
      if (el.isContentEditable) {
        el.textContent = arg;
      } else if (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA') {
        const type = el.tagName === 'INPUT' ? el.type : 'textarea';
        if (NOT_FILLABLE.has(type)) throw new Error(`Input of type "${type}" cannot be filled`);
        const proto = el.tagName === 'INPUT' ? HTMLInputElement.prototype : HTMLTextAreaElement.prototype;
        Object.getOwnPropertyDescriptor(proto, 'value').set.call(el, arg);
      } else {
        throw new Error('Element is not an <input>, <textarea> or [contenteditable] element');
      }
      el.dispatchEvent(new Event('input', { bubbles: true }));
    } else if (op === 'select') {
      if (el.tagName !== 'SELECT') throw new Error('Element is not a <select> element');
      const opt = [...el.options].find((o) => o.value === arg || norm(o.label) === arg || norm(o.textContent) === arg);
      if (!opt) throw new Error('did not find some options');
      for (const o of el.options) o.selected = o === opt;
      el.dispatchEvent(new Event('input', { bubbles: true }));
      el.dispatchEvent(new Event('change', { bubbles: true }));
    }
    return geometry(el);
  };
  window.__d2d_fp = (i) => {
    const el = window.__d2d_hits?.[i];
    if (!el) throw new Error('element is no longer on the page');
    const r = roleOf(el);
    const role = r && !NO_ROLE.has(r) ? r : null;
    const testId = ['data-testid', 'data-test-id', 'data-test', 'data-qa'].map((a) => el.getAttribute(a)).find(Boolean) || null;
    return {
      tag: el.tagName.toLowerCase(),
      role,
      name: role ? nameOf(el, role) || null : null,
      testId,
      text: norm(el.innerText).slice(0, 80) || null,
    };
  };
  // Accessibility outline of the page, one `- role "name"` line per element, text nodes as `- text:` lines.
  window.__d2d_aria = () => {
    const out = [];
    const walk = (node, depth) => {
      for (const child of node.childNodes) {
        if (child.nodeType === 3) {
          const t = norm(child.textContent);
          if (t) out.push('  '.repeat(depth) + '- text: ' + t);
          continue;
        }
        if (child.nodeType !== 1 || SKIP.has(child.tagName)) continue;
        const cs = getComputedStyle(child);
        if (cs.display === 'none' || cs.visibility === 'hidden') continue;
        const role = roleOf(child);
        if (!role || NO_ROLE.has(role)) { walk(child, depth); continue; }
        const name = nameOf(child, role);
        const value = fieldValue(child, role);
        out.push('  '.repeat(depth) + '- ' + role + (name ? ' "' + name.replace(/"/g, '\\"') + '"' : '') + (value ? ': ' + value : ''));
        if (role === 'link' && child.getAttribute('href')) out.push('  '.repeat(depth + 1) + '- /url: ' + child.getAttribute('href'));
        // A field's children (a textarea's default text, a combobox's options) are its value, not outline nodes.
        if (!CONTENT.has(role) && value === null) walk(child, depth + 1);
      }
    };
    if (document.body) walk(document.body, 0);
    return out.join('\n');
  };
})();"##;

/// The on-screen overlay (cursor, click ripple, caption, highlight ring). Installed on every new document,
/// as `overlay.ts` does with `addInitScript`. The cursor is driven by the engine, not `mousemove`, so it also
/// moves over iframes.
pub const OVERLAY: &str = r##"(() => {
  const install = () => {
    if (document.getElementById('__d2d_cursor')) return;
    const css = document.createElement('style');
    css.textContent = `
      #__d2d_cursor{position:fixed;z-index:2147483647;left:0;top:0;width:22px;height:22px;pointer-events:none;
        transform:translate(-3px,-2px);transition:transform .05s linear}
      #__d2d_cursor svg{filter:drop-shadow(0 1px 2px rgba(0,0,0,.45))}
      .__d2d_ripple{position:fixed;z-index:2147483646;width:36px;height:36px;margin:-18px 0 0 -18px;border-radius:50%;
        border:3px solid #ff5a36;pointer-events:none;animation:__d2d_r .5s ease-out forwards}
      @keyframes __d2d_r{from{transform:scale(.3);opacity:1}to{transform:scale(1.6);opacity:0}}
      #__d2d_caption{position:fixed;z-index:2147483645;left:50%;bottom:28px;transform:translateX(-50%);max-width:80%;
        padding:12px 20px;border-radius:12px;background:rgba(15,17,22,.86);color:#fff;pointer-events:none;
        font:500 20px/1.35 -apple-system,BlinkMacSystemFont,"Segoe UI",sans-serif;text-align:center;
        opacity:0;transition:opacity .25s}
      #__d2d_ring{position:fixed;z-index:2147483644;pointer-events:none;border:3px solid #ff5a36;border-radius:10px;
        box-shadow:0 0 0 9999px rgba(0,0,0,.18);transition:all .35s ease;opacity:0}`;
    document.documentElement.appendChild(css);
    const cur = document.createElement('div');
    cur.id = '__d2d_cursor';
    cur.innerHTML = '<svg width="22" height="22" viewBox="0 0 22 22"><path d="M2 1l17 9.5-7.5 1.6L8 19z" fill="#111" stroke="#fff" stroke-width="1.5"/></svg>';
    const cap = document.createElement('div'); cap.id = '__d2d_caption';
    const ring = document.createElement('div'); ring.id = '__d2d_ring';
    document.documentElement.append(ring, cap, cur);
    const pos = window.__d2d_pos ?? { x: -50, y: -50 };
    cur.style.transform = `translate(${pos.x - 3}px,${pos.y - 2}px)`;
  };
  const el = (id) => { install(); return document.getElementById(id); };
  window.__d2d = {
    caption(text) { const c = el('__d2d_caption'); c.textContent = text || ''; c.style.opacity = text ? '1' : '0'; },
    ring(rect) {
      const r = el('__d2d_ring');
      if (!rect) { r.style.opacity = '0'; return; }
      Object.assign(r.style, { left: rect.x - 6 + 'px', top: rect.y - 6 + 'px', width: rect.width + 12 + 'px', height: rect.height + 12 + 'px', opacity: '1' });
    },
    cursor(x, y) {
      window.__d2d_pos = { x, y };
      el('__d2d_cursor').style.transform = `translate(${x - 3}px,${y - 2}px)`;
    },
    ripple(x, y) {
      install();
      const r = document.createElement('div'); r.className = '__d2d_ripple';
      r.style.left = x + 'px'; r.style.top = y + 'px';
      document.documentElement.appendChild(r); setTimeout(() => r.remove(), 600);
    },
  };
  if (document.readyState === 'loading') addEventListener('DOMContentLoaded', install); else install();
})();"##;

/// The selector engine's source, for code that installs it in a page itself (the Teach watcher of a browser window
/// the author drives). Evaluating it twice is harmless: it returns at once when the realm already has it.
pub fn engine_source() -> &'static str {
    ENGINE
}

/// Expression that resolves `parts` (the `>>`-separated steps of one frame's selector) and returns the geometry
/// of every match. The matches stay on `window.__d2d_hits` for later index-based calls.
pub fn query_expr(parts: &[String]) -> String {
    format!("{ENGINE};window.__d2d_query({})", json!(parts))
}

/// Expression that runs an element operation (`scroll`, `band`, `focus`, `fill`, `select`) on hit `index`
/// and returns the element's geometry afterwards.
pub fn act_expr(op: &str, index: usize, arg: Option<&str>) -> String {
    format!("{ENGINE};window.__d2d_act({}, {index}, {})", json!(op), json!(arg))
}

/// Expression that returns the fingerprint traits of hit `index`.
pub fn fingerprint_expr(index: usize) -> String {
    format!("{ENGINE};window.__d2d_fp({index})")
}

/// Expression that returns the accessibility outline of the current document.
pub fn aria_expr() -> String {
    format!("{ENGINE};window.__d2d_aria()")
}

/// Reads a `query_expr` result (an array of geometry objects) into typed values, or nothing on any malformed field.
pub fn parse_hits(v: &Value) -> Vec<Geometry> {
    v.as_array()
        .map(|a| a.iter().filter_map(Geometry::from_json).collect())
        .unwrap_or_default()
}

/// Where an element is, in its own realm's CSS px, and whether it can be seen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// Non-empty box and not `visibility: hidden`.
    pub visible: bool,
    /// Border widths: content starts this far inside the element's box (matters for iframes).
    pub client_left: f64,
    pub client_top: f64,
}

impl Geometry {
    pub(crate) fn from_json(v: &Value) -> Option<Geometry> {
        Some(Geometry {
            x: v.get("x")?.as_f64()?,
            y: v.get("y")?.as_f64()?,
            w: v.get("w")?.as_f64()?,
            h: v.get("h")?.as_f64()?,
            visible: v.get("v")?.as_bool()?,
            client_left: v.get("cl").and_then(Value::as_f64).unwrap_or(0.0),
            client_top: v.get("ct").and_then(Value::as_f64).unwrap_or(0.0),
        })
    }
}
