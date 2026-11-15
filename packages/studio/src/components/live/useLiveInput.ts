import { useCallback, useEffect, useRef } from 'react';
import type { LiveInput, LiveResult } from '../../../shared/api.ts';
import { api } from '../../api/client.ts';

/**
 * Sends the author's input to the Live Page in order: events gathered during one animation frame go in one request,
 * and the next request waits for the previous answer. Pointer moves in a batch collapse to the latest one.
 */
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
    const batch = queue.current.splice(0).filter((e, i, all) => e.type !== 'move' || all[i + 1]?.type !== 'move');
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
