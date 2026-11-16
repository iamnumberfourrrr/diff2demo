import { useCallback, useEffect, useRef } from 'react';
import type { LiveInput, LiveResult } from '../../../shared/api.ts';
import { api } from '../../api/client.ts';

/**
 * Sends the author's input to the Live Page in order: events gathered during one animation frame go in one request,
 * and the next request waits for the previous answer. Pointer moves in a batch collapse to the latest one, and
 * consecutive wheel turns add up into one, so a fast scroll is one smooth step rather than a backlog of small ones.
 */
export function coalesce(events: LiveInput[]): LiveInput[] {
  const out: LiveInput[] = [];
  for (const e of events) {
    const prev = out[out.length - 1];
    if (e.type === 'move' && prev?.type === 'move') out[out.length - 1] = e;
    else if (e.type === 'wheel' && prev?.type === 'wheel') out[out.length - 1] = { ...e, dx: prev.dx + e.dx, dy: prev.dy + e.dy };
    else out.push(e);
  }
  return out;
}

export function useLiveInput(did: string, onResult: (r: LiveResult) => void, onError: (e: unknown) => void) {
  const queue = useRef<LiveInput[]>([]);
  const busy = useRef(false);
  const frame = useRef<number | undefined>(undefined);
  const handlers = useRef({ onResult, onError });
  handlers.current = { onResult, onError };

  const flush = useCallback(async (): Promise<void> => {
    frame.current = undefined;
    if (busy.current || !queue.current.length) return;
    busy.current = true;
    const batch = coalesce(queue.current.splice(0));
    try {
      handlers.current.onResult(await api.liveInput(did, batch));
    } catch (e) {
      handlers.current.onError(e);
    } finally {
      busy.current = false;
      if (queue.current.length) void flush();
    }
  }, [did]);

  useEffect(() => () => {
    if (frame.current !== undefined) cancelAnimationFrame(frame.current);
    queue.current = [];
  }, []);

  return useCallback((e: LiveInput): void => {
    queue.current.push(e);
    frame.current ??= requestAnimationFrame(() => void flush());
  }, [flush]);
}
