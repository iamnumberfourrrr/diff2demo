import { useState } from 'react';

/** `system` follows the OS; `light` and `dark` pin the Studio regardless of it. */
export type Theme = 'system' | 'light' | 'dark';

/** Also read by the inline script in index.html, which applies the choice before first paint. */
const KEY = 'd2d.theme';

function saved(): Theme {
  const value = localStorage.getItem(KEY);
  return value === 'light' || value === 'dark' ? value : 'system';
}

/** The theme choice, kept in localStorage and mirrored to `<html data-theme>` (base.css switches `color-scheme`). */
export function useTheme(): [Theme, (next: Theme) => void] {
  const [theme, setTheme] = useState(saved);
  function set(next: Theme) {
    setTheme(next);
    if (next === 'system') {
      localStorage.removeItem(KEY);
      delete document.documentElement.dataset.theme;
    } else {
      localStorage.setItem(KEY, next);
      document.documentElement.dataset.theme = next;
    }
  }
  return [theme, set];
}
