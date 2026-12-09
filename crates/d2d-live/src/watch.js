// Teach in a browser window the author drives (watch.rs). Runs in every document of the watched tab, after the
// selector engine (d2d-cdp js.rs), and reports what the author does through the `__d2d_teach` binding as JSON:
//   {t:'click'|'dblclick', target, mods}   {t:'fill', target, value, secret}   {t:'select', target, value}
//   {t:'press', key, target?}              {t:'scroll', by}                     {t:'drag', from, to}
//   {t:'stray'} a click on nothing clickable    {t:'mark'} New Step    {t:'done'} Done
// A target is {selector, alternatives, fingerprint, label parts, kind}: the selector is the first candidate that
// matches that element alone, checked here, at the moment of the event, because the page may be gone a moment later.
(() => {
  if (window.__d2d_watching) return;
  window.__d2d_watching = true;
  const top = window.top === window;
  const send = (o) => {
    try {
      window.__d2d_teach(JSON.stringify(o));
    } catch (e) {
      // The binding is gone when the watching has ended.
    }
  };
  const norm = (s) => (s || '').replace(/\s+/g, ' ').trim();
  const BAR = '__d2d_teach_bar';
  const inBar = (e) => e.composedPath().some((n) => n && n.id === BAR);

  // ---- describing an element ----
  const CLICKABLE = 'button,a[href],input,select,textarea,summary,option,[role=button],[role=link],[role=tab],' +
    '[role=menuitem],[role=menuitemcheckbox],[role=menuitemradio],[role=checkbox],[role=radio],[role=switch],' +
    '[role=option],[role=treeitem],[role=gridcell],[onclick],[tabindex]:not([tabindex="-1"]),[contenteditable=""],' +
    '[contenteditable=true],[draggable=true],label';
  const TEXT_TYPES = ['', 'text', 'search', 'email', 'url', 'tel', 'password', 'number', 'date', 'time', 'datetime-local', 'month', 'week', 'color', 'range'];
  const isTextField = (e) => {
    if (!e || e.nodeType !== 1) return false;
    const tag = e.tagName;
    if (tag === 'TEXTAREA' || e.isContentEditable) return true;
    return tag === 'INPUT' && TEXT_TYPES.includes((e.getAttribute('type') || '').toLowerCase());
  };
  const cssPath = (e) => {
    const parts = [];
    let cur = e;
    while (cur && cur.nodeType === 1 && cur.tagName !== 'HTML') {
      if (cur.id) {
        parts.unshift('#' + CSS.escape(cur.id));
        break;
      }
      const parent = cur.parentElement;
      const same = parent ? [...parent.children].filter((c) => c.tagName === cur.tagName) : [cur];
      parts.unshift(cur.tagName.toLowerCase() + (same.length > 1 ? ':nth-of-type(' + (same.indexOf(cur) + 1) + ')' : ''));
      cur = parent;
    }
    return parts.join(' > ') || e.tagName.toLowerCase();
  };
  const only = (sel, e) => {
    try {
      window.__d2d_query([sel]);
      const hits = window.__d2d_hits || [];
      return hits.length === 1 && hits[0] === e;
    } catch (err) {
      return false;
    }
  };
  // The selectors that find exactly `e` in its own document, best first (the order of target.rs `pick_candidates`).
  const selectorsOf = (e, fp) => {
    const cands = [];
    for (const n of ['data-testid', 'data-test', 'data-qa']) {
      const v = e.getAttribute(n);
      if (v) cands.push('[' + n + '=' + JSON.stringify(v) + ']');
    }
    if (e.id) cands.push('#' + CSS.escape(e.id));
    if (fp.role && fp.name) cands.push('role=' + fp.role + '[name=' + JSON.stringify(fp.name) + ']');
    if (fp.text && fp.text.length <= 80 && !/["\\]/.test(fp.text)) cands.push('text="' + fp.text + '"');
    cands.push(cssPath(e));
    return [...new Set(cands)].filter((c) => only(c, e));
  };
  // The `frame >>> ` chain that reaches this document from the top page, or null when a frame has no unique selector.
  const framePrefix = () => {
    let prefix = '';
    let win = window;
    try {
      while (win !== win.top) {
        const el = win.frameElement;
        if (!el) return null;
        const doc = el.ownerDocument;
        const cands = [];
        if (el.id) cands.push('#' + CSS.escape(el.id));
        const name = el.getAttribute('name');
        if (name) cands.push('iframe[name=' + JSON.stringify(name) + ']');
        const sel = cands.find((c) => doc.querySelectorAll(c).length === 1);
        if (!sel) return null;
        prefix = sel + ' >>> ' + prefix;
        win = win.parent;
      }
    } catch (err) {
      return null;
    }
    return prefix;
  };
  const topRect = (e) => {
    const r = e.getBoundingClientRect();
    let x = r.x;
    let y = r.y;
    try {
      for (let win = window; win !== win.top; win = win.parent) {
        const f = win.frameElement.getBoundingClientRect();
        x += f.x + win.frameElement.clientLeft;
        y += f.y + win.frameElement.clientTop;
      }
    } catch (err) {
      // A cross-origin parent: the box stays relative to this frame.
    }
    return { x: Math.round(x), y: Math.round(y), width: Math.round(r.width), height: Math.round(r.height) };
  };
  const describe = (e) => {
    if (!e || e.nodeType !== 1) return null;
    window.__d2d_hits = [e];
    let fp;
    try {
      fp = window.__d2d_fp(0);
    } catch (err) {
      return null;
    }
    const prefix = framePrefix();
    if (prefix === null) return null;
    const sels = selectorsOf(e, fp);
    if (!sels.length) return null;
    const tag = e.tagName.toLowerCase();
    return {
      selector: prefix + sels[0],
      alternatives: sels.slice(1).map((s) => prefix + s),
      fingerprint: { tag: fp.tag, role: fp.role, name: fp.name, testId: fp.testId, text: fp.text, rect: topRect(e) },
      kind: tag === 'select' ? 'select' : isTextField(e) ? 'text' : 'other',
    };
  };
  // What a click was meant for: the control around the element under the pointer.
  const clickable = (e) => {
    const hit = e.closest ? e.closest(CLICKABLE) : null;
    if (hit) return hit;
    for (let cur = e; cur && cur.nodeType === 1; cur = cur.parentElement) {
      if (getComputedStyle(cur).cursor === 'pointer') return cur;
    }
    return null;
  };
  // A click on nothing clickable that covers most of the window is a click on the page background.
  const isBackground = (e) => {
    if (e === document.body || e === document.documentElement) return true;
    const r = e.getBoundingClientRect();
    return r.width * r.height > innerWidth * innerHeight * 0.4;
  };

  // ---- typing: one fill per field, with its final value ----
  const seen = new WeakMap();
  const valueOf = (e) => (e.isContentEditable ? e.innerText : e.value);
  const typedAt = new WeakMap();
  addEventListener('input', (e) => {
    if (e.isTrusted && isTextField(e.target) && !typedAt.has(e.target)) typedAt.set(e.target, performance.now());
  }, true);
  const noteField = (e) => {
    if (isTextField(e) && !seen.has(e)) seen.set(e, valueOf(e));
  };
  const flushField = (e) => {
    if (!isTextField(e)) return;
    const value = valueOf(e);
    if (!seen.has(e)) {
      // A field never focused through us (it had the focus when the page loaded) started empty.
      seen.set(e, e.defaultValue != null && !e.isContentEditable ? e.defaultValue : '');
    }
    if (seen.get(e) === value) return;
    seen.set(e, value);
    const target = describe(e);
    // `ago`: how long since the typing began. A fill is told when the field is left, but it happened when it was typed.
    const began = typedAt.get(e);
    typedAt.delete(e);
    if (target) send({ t: 'fill', target, value, ago: began == null ? 0 : Math.max(0, Math.round(performance.now() - began)), secret: e.tagName === 'INPUT' && e.type === 'password' });
  };

  let down = null;
  let quietUntil = 0;
  let lastEnter = -1000;
  const modsOf = (e) => [e.ctrlKey && 'Control', e.altKey && 'Alt', e.shiftKey && 'Shift', e.metaKey && 'Meta'].filter(Boolean);

  addEventListener('focusin', (e) => noteField(e.target), true);
  addEventListener('focusout', (e) => flushField(e.target), true);
  addEventListener('change', (e) => {
    if (!e.isTrusted || inBar(e)) return;
    const el = e.target;
    if (el.tagName === 'SELECT') {
      const target = describe(el);
      if (target) send({ t: 'select', target, value: el.value });
    } else {
      flushField(el);
    }
  }, true);
  addEventListener('pagehide', () => flushField(document.activeElement), true);

  addEventListener('pointerdown', (e) => {
    if (!e.isTrusted || inBar(e) || e.button !== 0) return;
    down = { x: e.clientX, y: e.clientY, el: e.target };
  }, true);
  addEventListener('pointerup', (e) => {
    if (!e.isTrusted || !down || e.button !== 0) return;
    const from = down;
    down = null;
    if (Math.hypot(e.clientX - from.x, e.clientY - from.y) <= 5) return;
    if (isTextField(from.el) || norm(String(getSelection() || ''))) return; // selecting text, not moving a card
    const src = clickable(from.el) || from.el;
    const under = document.elementsFromPoint(e.clientX, e.clientY).find((x) => !src.contains(x) && !(x.id === BAR));
    if (!under || under === document.documentElement || under === document.body) return;
    const a = describe(src);
    const b = describe(under);
    if (a && b && a.selector !== b.selector) {
      quietUntil = performance.now() + 80; // the click that follows lands on their common ancestor
      send({ t: 'drag', from: a, to: b });
    }
  }, true);
  // HTML drag and drop sends no pointerup: the drop names both ends.
  let dragged = null;
  addEventListener('dragstart', (e) => {
    if (e.isTrusted) dragged = e.target;
  }, true);
  addEventListener('drop', (e) => {
    if (!e.isTrusted || !dragged || !dragged.nodeType) return;
    const a = describe(dragged.nodeType === 1 ? dragged : dragged.parentElement);
    const b = describe(e.target);
    dragged = null;
    if (a && b && a.selector !== b.selector) send({ t: 'drag', from: a, to: b });
  }, true);

  addEventListener('click', (e) => {
    if (!e.isTrusted || inBar(e) || performance.now() < quietUntil) return;
    // The click Enter makes on a button is the press that was just taught.
    if (e.detail === 0 && performance.now() - lastEnter < 150) return;
    let el = clickable(e.target);
    if (!el) {
      if (isBackground(e.target)) {
        send({ t: 'stray' });
        return;
      }
      el = e.target;
    }
    // A label hands its click to its control, which reports its own; a label of a text field only focuses it.
    if (el.tagName === 'LABEL') {
      if (el.control) return;
      el = e.target;
    }
    if (el.tagName === 'OPTION' || el.tagName === 'SELECT') return; // the choice arrives as a change
    if (isTextField(el)) {
      noteField(el);
      return;
    }
    flushField(document.activeElement);
    const target = describe(el);
    if (!target) return;
    send({ t: e.detail >= 2 ? 'dblclick' : 'click', target, mods: modsOf(e) });
  }, true);

  const PRESSED = ['Enter', 'Escape', 'Tab'];
  const MODIFIERS = ['Shift', 'Control', 'Alt', 'Meta', 'AltGraph', 'CapsLock'];
  // Copy, paste, cut and select-all: the field's final value is taught, and a replayed paste has another clipboard.
  const CLIPBOARD = ['c', 'v', 'x', 'a'];
  addEventListener('keydown', (e) => {
    if (!e.isTrusted || inBar(e) || e.isComposing || MODIFIERS.includes(e.key)) return;
    const chord = e.ctrlKey || e.altKey || e.metaKey;
    if (!PRESSED.includes(e.key) && !chord) return;
    if (chord && CLIPBOARD.includes(e.key.toLowerCase())) return;
    const field = document.activeElement;
    // Enter in a multi-line field types a new line; it is part of the field's value.
    if (e.key === 'Enter' && !chord && field && (field.tagName === 'TEXTAREA' || field.isContentEditable) && !e.shiftKey) return;
    if (e.key === 'Enter') lastEnter = performance.now();
    flushField(field);
    const inField = field && field !== document.body && field !== document.documentElement ? describe(field) : null;
    send({ t: 'press', key: [...modsOf(e), e.key].join('+'), target: inField });
  }, true);

  if (top) {
    // One scroll per rest: where the page came to rest, not every wheel turn on the way.
    let from = scrollY;
    let timer = 0;
    addEventListener('scroll', (e) => {
      if (e.target !== document) return;
      clearTimeout(timer);
      timer = setTimeout(() => {
        const by = Math.round(scrollY - from);
        from = scrollY;
        if (Math.abs(by) >= 150) send({ t: 'scroll', by });
      }, 500);
    }, true);

    // The bar: what is being watched, and the two things the author can say without leaving the page.
    const bar = () => {
      if (document.getElementById(BAR) || !document.documentElement) return;
      const host = document.createElement('div');
      host.id = BAR;
      const root = host.attachShadow({ mode: 'closed' });
      const sheet = new CSSStyleSheet();
      sheet.replaceSync(
        ':host{all:initial;position:fixed;z-index:2147483647;right:16px;bottom:16px;font:500 13px/1.2 system-ui,sans-serif}' +
        '.b{display:flex;align-items:center;gap:10px;padding:8px 10px 8px 14px;border-radius:999px;background:#15171c;color:#fff;box-shadow:0 6px 24px rgba(0,0,0,.28)}' +
        '.d{width:9px;height:9px;border-radius:50%;background:#ff5a36;animation:p 1.4s ease-in-out infinite}' +
        '@keyframes p{50%{opacity:.35}}' +
        'button{all:unset;cursor:pointer;padding:6px 12px;border-radius:999px;background:#2b2f38;color:#fff;font:inherit}' +
        'button:hover{background:#3a3f4b}button.go{background:#5cb82e;color:#0c1405}button:focus-visible{outline:2px solid #fff}' +
        '.n{opacity:.75;font-variant-numeric:tabular-nums}'
      );
      root.adoptedStyleSheets = [sheet];
      const box = document.createElement('div');
      box.className = 'b';
      const dot = document.createElement('span');
      dot.className = 'd';
      const label = document.createElement('span');
      label.textContent = 'diff2demo is watching';
      const count = document.createElement('span');
      count.className = 'n';
      const step = document.createElement('button');
      step.textContent = 'New Step';
      step.title = 'What you do next starts a new Step of the Demo';
      step.addEventListener('click', () => {
        // What was typed so far belongs to the Step that is ending.
        flushField(document.activeElement);
        send({ t: 'mark' });
      });
      const done = document.createElement('button');
      done.className = 'go';
      done.textContent = 'Done';
      done.title = 'Stop watching and write the Plan';
      done.addEventListener('click', () => {
        flushField(document.activeElement);
        send({ t: 'done' });
        label.textContent = 'Writing the Plan …';
        step.remove();
        done.remove();
      });
      box.append(dot, label, count, step, done);
      root.append(box);
      document.documentElement.append(host);
      window.__d2d_teach_state = (s) => {
        count.textContent = 'Step ' + s.step + ' · ' + s.actions + (s.actions === 1 ? ' Action' : ' Actions');
      };
      if (window.__d2d_teach_last) window.__d2d_teach_state(window.__d2d_teach_last);
    };
    if (document.readyState === 'loading') addEventListener('DOMContentLoaded', bar);
    else bar();
  }
})();
