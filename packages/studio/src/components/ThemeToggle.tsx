import { Monitor, Moon, Sun } from 'lucide-react';
import { useTheme, type Theme } from '../lib/theme.ts';

const NEXT: Record<Theme, Theme> = { system: 'light', light: 'dark', dark: 'system' };
const LABEL: Record<Theme, string> = { system: 'System', light: 'Light', dark: 'Dark' };
const ICON = { system: Monitor, light: Sun, dark: Moon } as const;

/** One button cycling System → Light → Dark; the icon shows the current choice. */
export function ThemeToggle() {
  const [theme, setTheme] = useTheme();
  const Icon = ICON[theme];
  const label = `Theme: ${LABEL[theme]}. Switch to ${LABEL[NEXT[theme]]}`;
  return (
    <button type="button" className="btn small theme-btn" onClick={() => setTheme(NEXT[theme])} aria-label={label} title={label}>
      <Icon size={16} strokeWidth={1.75} aria-hidden="true" />
    </button>
  );
}
