import { useSyncExternalStore } from 'react';
import { api } from '../api/client.ts';

/** Demos open as tabs in this browser, in tab order. Kept in localStorage so the tabs survive a reload. */
const KEY = 'diff2demo.openDemos';
const listeners = new Set<() => void>();

function read(): string[] {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(KEY) ?? '[]');
    return Array.isArray(saved) ? saved.filter((id): id is string => typeof id === 'string') : [];
  } catch {
    return [];
  }
}

let tabs = read();

function write(next: string[]): void {
  tabs = next;
  localStorage.setItem(KEY, JSON.stringify(next));
  for (const notify of listeners) notify();
}

function subscribe(notify: () => void): () => void {
  listeners.add(notify);
  return () => {
    listeners.delete(notify);
  };
}

/** The open Demo tabs, in tab order. */
export function useOpenDemos(): string[] {
  return useSyncExternalStore(subscribe, () => tabs);
}

/** Open a Demo as a tab. A no-op when its tab is already open. */
export function openDemo(did: string): void {
  if (!tabs.includes(did)) write([...tabs, did]);
}

/** Close a Demo's tab, and with it the Demo's Live Page. */
export function closeDemo(did: string): void {
  if (tabs.includes(did)) write(tabs.filter((id) => id !== did));
  void api.closeLive(did).catch(() => {});
}
