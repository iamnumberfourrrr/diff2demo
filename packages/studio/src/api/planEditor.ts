import { useCallback, useEffect, useRef, useState } from 'react';
import type { DemoDetail, Plan } from '../../shared/api.ts';
import { api, ApiFailure, failureOf, type Failure } from './client.ts';
import { putDemo } from './store.ts';

export type SaveStatus = 'clean' | 'dirty' | 'saving' | 'invalid' | 'error';

export interface PlanEditor {
  plan: Plan;
  status: SaveStatus;
  failure: Failure | null;
  edit: (change: (plan: Plan) => Plan) => void;
}

const DEBOUNCE_MS = 500;

/** Local Plan draft that autosaves to the server. Adopts server state only when clean. */
export function usePlanEditor(demo: DemoDetail): PlanEditor {
  const did = demo.id;
  const [plan, setPlan] = useState<Plan>(demo.plan);
  const [status, setStatus] = useState<SaveStatus>('clean');
  const [failure, setFailure] = useState<Failure | null>(null);
  const draft = useRef<Plan>(demo.plan);
  const edits = useRef(0);
  const saved = useRef(0);
  const running = useRef(false);
  const timer = useRef<number | undefined>(undefined);

  const save = useCallback(async (): Promise<void> => {
    if (running.current) return; // the running loop picks up later edits
    running.current = true;
    try {
      while (edits.current !== saved.current) {
        const target = edits.current;
        const body = draft.current;
        setStatus('saving');
        try {
          const detail = await api.savePlan(did, body);
          saved.current = target;
          setFailure(null);
          putDemo(detail);
        } catch (e) {
          setFailure(failureOf(e));
          setStatus(e instanceof ApiFailure && e.status === 400 ? 'invalid' : 'error');
          return;
        }
      }
      setStatus('clean');
    } finally {
      running.current = false;
    }
  }, [did]);

  const schedule = useCallback(() => {
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => {
      timer.current = undefined;
      void save();
    }, DEBOUNCE_MS);
  }, [save]);

  // Server state replaces the draft only when nothing local is pending.
  useEffect(() => {
    if (status !== 'clean') return;
    draft.current = demo.plan;
    setPlan(demo.plan);
  }, [demo.plan, status]);

  // Leaving the screen saves what is pending instead of dropping it.
  useEffect(
    () => () => {
      if (timer.current === undefined) return;
      window.clearTimeout(timer.current);
      timer.current = undefined;
      void save();
    },
    [save],
  );

  const edit = useCallback(
    (change: (p: Plan) => Plan) => {
      draft.current = change(draft.current);
      edits.current += 1;
      setPlan(draft.current);
      setStatus((s) => (s === 'saving' ? s : 'dirty'));
      schedule();
    },
    [schedule],
  );

  return { plan, status, failure, edit };
}
