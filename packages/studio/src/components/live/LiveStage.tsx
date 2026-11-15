import { useEffect, useRef, useState, useSyncExternalStore } from 'react';
import { Clapperboard, X } from 'lucide-react';
import type { Action, DemoDetail, LiveResult, LiveTarget, PickVerb, Plan } from '../../../shared/api.ts';
import { ApiFailure, api, errorText } from '../../api/client.ts';
import { putLive, useLive } from '../../api/store.ts';
import { endOf, gotoPathFor, offPlan, prefixKey, startOf, type LiveSync, type PlanPoint } from '../../lib/liveSync.ts';
import { addStep, appendActions, describeAction, retargetAction } from '../../lib/plan.ts';
import { LiveSurface, boxPercent } from './LiveSurface.tsx';
import { LiveToolbar } from './LiveToolbar.tsx';
import { OffPlanBanner } from './OffPlanBanner.tsx';
import { ChooseMenu, PickMenu, RetargetPanel, TypeIntoForm } from './PickMenus.tsx';
import { useLiveInput } from './useLiveInput.ts';

export interface Retarget {
  step: number;
  action: number;
  field: 'selector' | 'to';
}

/** A write that waits for the author to settle the Live Page being off the Plan. */
interface Pending {
  reason: 'unknown' | 'elsewhere' | 'url';
  point: PlanPoint;
  doing: string;
  /** Runs the write; `gotoFirst` puts a "Go to" the Live Page's address before it. */
  run: (gotoFirst: boolean) => Promise<void>;
  /** After a Replay the page changed under a Pick: the author picks again instead of writing. */
  repick: boolean;
}

type Picked = { target: LiveTarget; phase: 'menu' | 'type' | 'drop' | 'retarget' };

const subscribeVisibility = (cb: () => void) => {
  document.addEventListener('visibilitychange', cb);
  return () => document.removeEventListener('visibilitychange', cb);
};

const NOTE_MS = 4000;

/** The Live Page of a Demo with its toolbar: browse it, Pick elements into Actions, Teach Steps, Replay to a Step. */
export function LiveStage({
  demo,
  plan,
  edit,
  step,
  onSelectStep,
  locked,
  retarget,
  onRetargetDone,
  visible,
}: {
  demo: DemoDetail;
  plan: Plan;
  edit: (change: (p: Plan) => Plan) => void;
  step: number;
  onSelectStep: (s: number) => void;
  locked: boolean;
  retarget: Retarget | null;
  onRetargetDone: () => void;
  visible: boolean;
}) {
  const did = demo.id;
  const live = useLive(did);
  const tabVisible = useSyncExternalStore(subscribeVisibility, () => document.visibilityState === 'visible');
  const [epoch, setEpoch] = useState(0);
  const [sync, setSync] = useState<LiveSync | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [picking, setPicking] = useState(false);
  const [hover, setHover] = useState<LiveTarget | null>(null);
  const [picked, setPicked] = useState<Picked | null>(null);
  const [choose, setChoose] = useState<NonNullable<LiveResult['choose']> | null>(null);
  const [pending, setPending] = useState<Pending | null>(null);
  const [busy, setBusy] = useState(false);
  const [pickedEl, setPickedEl] = useState<HTMLElement | null>(null);
  const [chooseEl, setChooseEl] = useState<HTMLElement | null>(null);
  // Async answers (Teach, Pick) append to the newest draft and the Step selected when they land.
  const planRef = useRef(plan);
  planRef.current = plan;
  const stepRef = useRef(step);
  stepRef.current = step;
  const prevState = useRef(live?.state);

  const state = live?.state;
  useEffect(() => {
    if (!visible || (state !== undefined && state !== 'closed')) return;
    api.openLive(did).then(putLive, (e: unknown) => setError(errorText(e)));
  }, [visible, did, state]);

  // A Live Page that just opened is at the very start of the Plan; one found already open is of unknown state.
  useEffect(() => {
    const before = prevState.current;
    prevState.current = state;
    if (state !== 'live' || !live || before === 'live' || before === 'frozen' || before === 'replaying') return;
    setEpoch((e) => e + 1);
    if (before === 'opening') setSync({ key: prefixKey(planRef.current, startOf(planRef.current)), url: live.url });
  }, [state, live]);

  useEffect(() => {
    if (!note) return;
    const t = setTimeout(() => setNote(null), NOTE_MS);
    return () => clearTimeout(t);
  }, [note]);

  useEffect(() => {
    if (!retarget) return;
    setPicking(true);
    setPicked(null);
  }, [retarget]);

  const teaching = live?.teach ?? false;
  const stepLabel = step < 0 ? 'Setup' : `Step ${Math.min(step, Math.max(plan.steps.length - 1, 0)) + 1}`;
  const blocked = locked ? 'A job holds this Demo, or a Repair waits for your decision' : undefined;

  function fail(e: unknown): void {
    // A frozen or replaying Live Page refuses input; the overlay already says why.
    if (e instanceof ApiFailure && e.status === 409 && /busy/.test(e.message)) return;
    setError(errorText(e));
  }

  /** Writes Actions from the Live Page into the selected Step; the page now matches the Plan right after them. */
  function append(actions: Action[], url: string): void {
    if (!actions.length) return;
    const at = stepRef.current;
    const before = planRef.current;
    const next = appendActions(before, at, actions);
    planRef.current = next;
    edit((p) => appendActions(p, at, actions));
    if (at >= 0 && !before.steps.length) onSelectStep(0);
    setSync({ key: prefixKey(next, endOf(next, at)), url });
    setNote(`Added to ${at < 0 ? 'the Setup' : `Step ${Math.min(at, next.steps.length - 1) + 1}`}: ${actions.map(describeAction).join(', then ')}`);
  }

  function applyResult(r: LiveResult): void {
    if (r.choose) setChoose(r.choose);
    append(r.taught, r.url);
  }

  const send = useLiveInput(did, applyResult, fail);

  /** Runs `run` now, or first asks how to settle the Live Page being off the Plan at the end of the selected Step. */
  function guarded(doing: string, run: (gotoFirst: boolean) => Promise<void>, repick: boolean): void {
    if (!live) return;
    const point = endOf(planRef.current, stepRef.current);
    const reason = offPlan(sync, planRef.current, point, live.url);
    if (reason) setPending({ reason, point, doing, run, repick });
    else void attempt(() => run(false));
  }

  async function attempt(fn: () => Promise<void>): Promise<void> {
    setBusy(true);
    setError(null);
    try {
      await fn();
    } catch (e) {
      fail(e);
    } finally {
      setBusy(false);
    }
  }

  // The Live Page's address as a "Go to" writes it, relative to the origin the Plan last matched on.
  const gotoPath = live ? gotoPathFor(live.url, sync?.url ?? live.url) : '';
  const gotoAction = (): Action => ({ action: 'goto', path: gotoPath });

  async function replayTo(point: PlanPoint): Promise<void> {
    const draft = planRef.current;
    const view = await api.liveReplay(did, draft, point.step, point.action);
    putLive(view);
    setSync({ key: prefixKey(draft, point), url: view.url });
  }

  function commit(verb: PickVerb, value?: string, to?: { x: number; y: number }): void {
    const doing = 'Add this Action';
    setPicked(null);
    setHover(null);
    guarded(doing, async (gotoFirst) => {
      const goto = gotoFirst ? gotoAction() : null;
      const r = await api.liveAct(did, verb, { value, to });
      append(goto ? [goto, r.action] : [r.action], r.url);
    }, true);
  }

  function onVerb(verb: PickVerb, value?: string): void {
    if (!picked) return;
    if (verb === 'fill') return setPicked({ ...picked, phase: 'type' });
    if (verb === 'drag') return setPicked({ ...picked, phase: 'drop' });
    commit(verb, value);
  }

  async function pickAt(x: number, y: number): Promise<void> {
    if (picked?.phase === 'drop') return commit('drag', undefined, { x, y });
    try {
      const target = await api.livePick(did, x, y);
      setHover(null);
      setPicked({ target, phase: retarget ? 'retarget' : 'menu' });
    } catch (e) {
      fail(e);
    }
  }

  function stopPicking(): void {
    setPicking(false);
    setPicked(null);
    setHover(null);
    if (retarget) onRetargetDone();
  }

  function setTeach(on: boolean): void {
    if (!on) return void attempt(async () => applyResult(await api.liveTeach(did, false)));
    guarded('Teach', async (gotoFirst) => {
      if (gotoFirst && live) append([gotoAction()], live.url);
      applyResult(await api.liveTeach(did, true));
    }, false);
  }

  function settle(how: 'goto' | 'replay' | 'anyway'): void {
    const p = pending;
    if (!p) return;
    setPending(null);
    void attempt(async () => {
      if (how === 'replay') {
        await replayTo(p.point);
        // The page reloaded: a pick made before is gone, so the author picks again; Teach starts here.
        if (!p.repick) await p.run(false);
        return;
      }
      await p.run(how === 'goto');
    });
  }

  const retargetReason = retarget && live ? offPlan(sync, plan, { step: retarget.step, action: retarget.action }, live.url) : null;
  const teachingOff = teaching && live && !pending ? offPlan(sync, plan, endOf(plan, step), live.url) : null;
  const { viewport } = demo;
  const vp = live?.viewport ?? viewport;

  return (
    <section className="live-stage" aria-label="Live Page">
      {live && (
        <LiveToolbar
          live={live}
          stepLabel={stepLabel}
          picking={picking}
          teaching={teaching}
          blocked={blocked}
          onNavigate={(to) => void attempt(async () => applyResult(await api.liveNavigate(did, to)))}
          onPick={(on) => (on ? setPicking(true) : stopPicking())}
          onTeach={setTeach}
          onNextStep={() => {
            const index = planRef.current.steps.length;
            edit(addStep);
            onSelectStep(index);
          }}
          onReplay={() => void attempt(() => replayTo(step < 0 ? { step: -1, action: 0 } : { step: Math.min(step, Math.max(plan.steps.length - 1, 0)), action: 0 }))}
        />
      )}

      <div className="live-notes" aria-live="polite">
        {error && (
          <div className="banner" role="alert">
            <div>
              <strong>The Live Page could not do that.</strong>
              <p>{error}</p>
            </div>
            <button type="button" className="icon-btn" aria-label="Dismiss" onClick={() => setError(null)}>
              <X size={16} strokeWidth={1.75} aria-hidden="true" />
            </button>
          </div>
        )}
        {retarget && (
          <div className="banner run">
            <strong>Pick the {retarget.field === 'to' ? 'drop target' : 'element'} for {retarget.step < 0 ? 'Setup' : `Step ${retarget.step + 1}`}, Action {retarget.action + 1}.</strong>
            <button type="button" className="btn small" onClick={stopPicking}>Cancel</button>
          </div>
        )}
        {retargetReason && !pending && (
          <OffPlanBanner reason={retargetReason} doing="Pick" busy={busy} onReplay={() => void attempt(() => replayTo({ step: retarget!.step, action: retarget!.action }))} />
        )}
        {pending && (
          <OffPlanBanner
            reason={pending.reason}
            gotoPath={pending.reason === 'elsewhere' ? undefined : gotoPath}
            doing={pending.doing}
            busy={busy}
            onGoto={() => settle('goto')}
            onReplay={() => settle('replay')}
            onAnyway={() => settle('anyway')}
            onCancel={() => setPending(null)}
          />
        )}
        {teachingOff && (
          <OffPlanBanner reason={teachingOff} gotoPath={gotoPath} doing="Teach" busy={busy}
            onGoto={() => append([gotoAction()], live!.url)} onReplay={() => void attempt(() => replayTo(endOf(planRef.current, stepRef.current)))} />
        )}
        {picked?.phase === 'drop' && <div className="banner run"><strong>Click where to drop {picked.target.label}.</strong></div>}
        {note && <p className="live-note">{note}</p>}
      </div>

      <div className="live-stage-body">
        {(!live || live.state === 'opening') && <div className="live-status">Opening the Target App…</div>}
        {live?.state === 'error' && (
          <div className="live-status error">
            <strong>The Live Page did not open.</strong>
            <p>{live.error}</p>
            <button type="button" className="btn" onClick={() => api.openLive(did).then(putLive, (e: unknown) => setError(errorText(e)))}>Try again</button>
          </div>
        )}
        {live && live.state !== 'opening' && live.state !== 'error' && live.state !== 'closed' && (
          <LiveSurface
            live={live}
            streaming={visible && tabVisible}
            epoch={epoch}
            picking={picking && !busy}
            onInput={send}
            onHoverAt={(x, y) => void api.liveHover(did, x, y).then(setHover, () => setHover(null))}
            onPickAt={(x, y) => void pickAt(x, y)}
            onEscape={stopPicking}
            onCopy={() => void api.liveCopy(did)
              .then(({ text }) => (text ? navigator.clipboard.writeText(text) : undefined))
              .catch((e: unknown) => setError(errorText(e)))}
          >
            {picking && hover && !picked && (
              <span className="live-box hover" style={boxPercent(hover.box, vp)}>
                <span className="live-box-label">{hover.label}</span>
              </span>
            )}
            {picked && <span ref={setPickedEl} className="live-box picked" style={boxPercent(picked.target.box, vp)} />}
            {picked && (picked.phase === 'type' || picked.phase === 'retarget') && (
              <div className="live-panel-at" style={{ ...boxPercent(picked.target.box, vp), height: undefined, width: undefined, top: `${((picked.target.box.y + picked.target.box.height) / vp.height) * 100}%` }}>
                {picked.phase === 'type' ? (
                  <TypeIntoForm target={picked.target} onSubmit={(value) => commit('fill', value)} onCancel={() => setPicked(null)} />
                ) : (
                  <RetargetPanel
                    target={picked.target}
                    onCancel={() => setPicked(null)}
                    onApply={(selector) => {
                      if (retarget) edit((p) => retargetAction(p, retarget.step, retarget.action, retarget.field, selector, picked.target.fingerprint));
                      setNote(`Step ${retarget ? retarget.step + 1 : ''} now uses ${picked.target.label}`);
                      stopPicking();
                    }}
                  />
                )}
              </div>
            )}
            {choose && <span ref={setChooseEl} className="live-box choose" style={boxPercent(choose.box, vp)} />}
          </LiveSurface>
        )}
        {live?.state === 'frozen' && (
          <div className="live-veil">
            <Clapperboard size={20} strokeWidth={1.75} aria-hidden="true" />
            <p>Filming… the Live Page resumes when the Take is done.</p>
          </div>
        )}
        {live?.state === 'replaying' && <div className="live-veil"><p>Replaying the Plan…</p></div>}
      </div>

      {picked?.phase === 'menu' && (
        <PickMenu target={picked.target} anchor={pickedEl} onVerb={onVerb} onClose={() => setPicked((p) => (p?.phase === 'menu' ? null : p))} />
      )}
      {choose && (
        <ChooseMenu
          options={choose.options}
          anchor={chooseEl}
          onChoose={(value) => {
            setChoose(null);
            void attempt(async () => applyResult(await api.liveChoose(did, value)));
          }}
          onClose={() => setChoose(null)}
        />
      )}
    </section>
  );
}
