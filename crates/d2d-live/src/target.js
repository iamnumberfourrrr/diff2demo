// In-page helpers for the Live Page target (port of packages/core/src/live/target.ts). Each is a method of this
// object literal, evaluated by target.rs as `(TARGET_JS).name(args)` through `Realm::eval`, so each must stay
// self-contained. Element arguments come from `window.__d2d_live_pick`, which `pick` sets in the page.
({
  // Test ids, the id selector and a structural CSS path for an element.
  describe: function (e) {
    const testIds = ['data-testid', 'data-test', 'data-qa'].flatMap((n) => {
      const v = e.getAttribute(n);
      return v ? ['[' + n + '=' + JSON.stringify(v) + ']'] : [];
    });
    const parts = [];
    let cur = e;
    while (cur && cur.tagName !== 'HTML') {
      const node = cur;
      if (node.id) {
        parts.unshift('#' + CSS.escape(node.id));
        break;
      }
      const sameTag = node.parentElement
        ? [...node.parentElement.children].filter((c) => c.tagName === node.tagName)
        : [node];
      parts.unshift(node.tagName.toLowerCase() + (sameTag.length > 1 ? ':nth-of-type(' + (sameTag.indexOf(node) + 1) + ')' : ''));
      cur = node.parentElement;
    }
    // The document root (an empty spot of a frame) has no path below <html>: name it.
    return { testIds: testIds, idSel: e.id ? '#' + CSS.escape(e.id) : undefined, css: parts.join(' > ') || e.tagName.toLowerCase() };
  },

  // Tag, kind (text/select/other), select options, implicit or explicit role, and accessible-name guess.
  traits: function (e) {
    const tag = e.tagName.toLowerCase();
    const type = (e.getAttribute('type') || '').toLowerCase();
    const textTypes = ['', 'text', 'search', 'email', 'url', 'tel', 'password', 'number'];
    const html = e;
    let kind = 'other';
    if (tag === 'textarea' || html.isContentEditable || (tag === 'input' && textTypes.includes(type))) kind = 'text';
    if (tag === 'select') kind = 'select';
    const options = tag === 'select'
      ? [...e.options].map((o) => ({ value: o.value, label: (o.label || o.text).trim() }))
      : undefined;
    const explicit = e.getAttribute('role');
    const implicit = {
      button: 'button', a: e.hasAttribute('href') ? 'link' : '', select: 'combobox', textarea: 'textbox', img: 'img',
      h1: 'heading', h2: 'heading', h3: 'heading', h4: 'heading', h5: 'heading', h6: 'heading', li: 'listitem', summary: 'button',
    };
    const inputRole = { checkbox: 'checkbox', radio: 'radio', submit: 'button', button: 'button', range: 'slider', search: 'searchbox' };
    const role = explicit != null ? explicit
      : (tag === 'input' ? (inputRole[type] != null ? inputRole[type] : (kind === 'text' ? 'textbox' : ''))
        : (implicit[tag] != null ? implicit[tag] : ''));
    const byId = (ids) => (ids || '').split(/\s+/).map((id) => {
      const el = document.getElementById(id);
      return el && el.textContent != null ? el.textContent : '';
    }).join(' ');
    const labelFor = e.id ? (document.querySelector('label[for="' + CSS.escape(e.id) + '"]') || {}).textContent : undefined;
    const wrapping = (e.closest('label') || {}).textContent;
    const name = [
      e.getAttribute('aria-label'), byId(e.getAttribute('aria-labelledby')), labelFor, kind !== 'other' ? wrapping : undefined,
      e.getAttribute('placeholder'), e.getAttribute('title'), e.getAttribute('alt'), kind === 'other' ? html.innerText : undefined,
    ].map((s) => (s == null ? '' : s).replace(/\s+/g, ' ').trim()).find(Boolean) || '';
    return { tag: tag, kind: kind, options: options, role: role, name: name.slice(0, 60) };
  },

  // Records the topmost element at (x, y) in window.__d2d_live_pick and returns its box, or null. An element being
  // dragged (window.__d2d_drag, set only in this document) is skipped so a drop lands on what is under it.
  pick: function (x, y) {
    const ignore = window.__d2d_drag;
    const el = document.elementsFromPoint(x, y).find((e) => !(ignore && ignore.contains(e))) || null;
    window.__d2d_live_pick = el;
    if (!el) return null;
    const r = el.getBoundingClientRect();
    return { tag: el.tagName.toLowerCase(), x: r.x, y: r.y, w: r.width, h: r.height, cl: el.clientLeft, ct: el.clientTop };
  },

  // The point in the top viewport where the focused element is (see focusedTarget), or null when nothing is focused.
  // Walks same-origin iframes; a cross-origin one is the focus itself.
  focusPoint: function () {
    let doc = document;
    let x = 0;
    let y = 0;
    let el = doc.activeElement;
    while (el && el.tagName === 'IFRAME' && el.contentDocument) {
      const f = el.getBoundingClientRect();
      x += f.x + el.clientLeft;
      y += f.y + el.clientTop;
      doc = el.contentDocument;
      el = doc.activeElement;
    }
    if (!el || el === doc.body || el === doc.documentElement) return null;
    const r = el.getBoundingClientRect();
    return { x: x + r.x + Math.min(6, r.width / 2), y: y + r.y + Math.min(6, r.height / 2) };
  },

  // The text the author selected: a focused field's selection, else the document selection, the first non-empty in
  // document order. Same-origin frames only: a cross-origin frame cannot be read from the top page.
  copyText: function () {
    let found = '';
    const visit = (win) => {
      let doc;
      try {
        doc = win.document;
      } catch (e) {
        return;
      }
      const a = doc.activeElement;
      let s;
      if (a && (a.tagName === 'INPUT' || a.tagName === 'TEXTAREA') && a.selectionStart != null && a.selectionEnd != null) {
        s = a.value.slice(a.selectionStart, a.selectionEnd);
      } else {
        s = win.getSelection() ? win.getSelection().toString() : '';
      }
      if (!found && s) found = s;
      for (const f of doc.querySelectorAll('iframe')) {
        try {
          if (f.contentWindow) visit(f.contentWindow);
        } catch (e) {
          // A cross-origin frame has no readable document.
        }
      }
    };
    visit(window);
    return found;
  },

  // Whether the top document has a non-blank selection (a drag over text selects rather than moves).
  hasSelection: function () {
    return (window.getSelection() ? window.getSelection().toString() : '').trim() !== '';
  },
})
