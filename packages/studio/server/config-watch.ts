// Notices diff2demo.config.json edits made outside the Studio (an editor, git checkout) so open Demos never show
// or use a stale config. Watches each registered repo's folder: editors replace the file rather than write it in place.
import { watch, type FSWatcher } from 'node:fs';
import { CONFIG_FILE } from '@diff2demo/core';

const SETTLE_MS = 200;

export class ConfigWatcher {
  private readonly watchers = new Map<string, FSWatcher>();
  private readonly timers = new Map<string, NodeJS.Timeout>();
  private readonly onChange: (repo: string) => void;

  constructor(onChange: (repo: string) => void) {
    this.onChange = onChange;
  }

  watch(repo: string): void {
    if (this.watchers.has(repo)) return;
    try {
      const w = watch(repo, (_event, name) => {
        if (name !== CONFIG_FILE) return;
        clearTimeout(this.timers.get(repo));
        this.timers.set(repo, setTimeout(() => { this.timers.delete(repo); this.onChange(repo); }, SETTLE_MS));
      });
      w.on('error', () => this.unwatch(repo));
      this.watchers.set(repo, w);
    } catch {
      // A folder that can't be watched still works; it just isn't live-updated.
    }
  }

  unwatch(repo: string): void {
    this.watchers.get(repo)?.close();
    this.watchers.delete(repo);
    clearTimeout(this.timers.get(repo));
    this.timers.delete(repo);
  }

  close(): void {
    for (const repo of [...this.watchers.keys()]) this.unwatch(repo);
  }
}
