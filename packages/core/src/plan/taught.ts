// Appending taught Actions to a Step. Pure (no browser), so the Studio's editor uses it too.
import type { Action } from './types.ts';

/**
 * A taught Action that continues the previous one, merged into it: the second press of a double-click, or more wheel
 * turns of the same page scroll (Teach sends each as it happens). Null when `next` stands on its own.
 */
function continued(prev: Action | undefined, next: Action): Action | null {
  if (prev?.action === 'click' && next.action === 'click' && next.double && !prev.double && prev.selector === next.selector) {
    return { ...prev, double: true };
  }
  if (prev?.action === 'scroll' && next.action === 'scroll' && !prev.selector && !next.selector
    && prev.by !== undefined && next.by !== undefined && Math.sign(prev.by) === Math.sign(next.by)) {
    return { ...prev, by: prev.by + next.by };
  }
  return null;
}

/** `list` with taught Actions appended, each continuing one merged into the Action before it. */
export function appendTaught(list: Action[], taught: Action[]): Action[] {
  const out = [...list];
  for (const a of taught) {
    const m = continued(out.at(-1), a);
    if (m) out[out.length - 1] = m;
    else out.push(a);
  }
  return out;
}
