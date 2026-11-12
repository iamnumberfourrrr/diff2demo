// Injected into every page: a visible cursor, click ripple, caption bar and highlight ring.
// The cursor is driven by the engine (not mousemove), so it also moves over iframes.

declare global {
  interface Window {
    __d2d?: {
      caption(text: string): void;
      ring(rect: { x: number; y: number; width: number; height: number } | null): void;
      cursor(x: number, y: number): void;
      ripple(x: number, y: number): void;
    };
    __d2d_pos?: { x: number; y: number };
  }
}

export const OVERLAY = () => {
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
  const el = (id: string) => { install(); return document.getElementById(id) as HTMLElement; };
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
};
