import { useEffect, useState } from 'react';
import { MoreHorizontal, PanelRightClose, Plus, Sparkles, Trash2 } from 'lucide-react';
import { Accordion, AccordionHeader, AccordionItem, AccordionPanel, AccordionTrigger } from '@ui-sdk/react/accordion';
import { Menu, MenuContent, MenuItem, MenuTrigger } from '@ui-sdk/react/menu';
import { Tabs, TabsList, TabsPanel, TabsTab } from '@ui-sdk/react/tabs';
import type { DemoDetail, Plan } from '../../shared/api.ts';
import { api, errorText } from '../api/client.ts';
import { addStep, setNarration } from '../lib/plan.ts';
import { frameState } from '../lib/run.ts';
import { StatusWord } from './FrameGrid.tsx';
import { OutputsTab } from './OutputsTab.tsx';
import { RepairCard } from './RepairCard.tsx';
import { StartPoint } from './StartPoint.tsx';
import { StepDetail } from './StepDetail.tsx';

/** How long a Step panel takes to open or close (motion.css `.step-panel`). */
const PANEL_MS = 300;

/** The right-hand pane: Start Point, Setup and every Step as an accordion (Plan tab), or the outputs. */
export function StepPane({
  demo,
  plan,
  edit,
  current,
  action,
  failedAction,
  locked,
  unsaved,
  recording,
  projectProfile,
  deciding,
  onSelect,
  onSelectAction,
  onPick,
  onDecide,
  onDelete,
  onCollapse,
  onError,
}: {
  /** The Demo with the draft Plan. */
  demo: DemoDetail;
  plan: Plan;
  edit: (change: (p: Plan) => Plan) => void;
  current: number;
  action?: number;
  failedAction?: number;
  locked: boolean;
  unsaved: boolean;
  recording: boolean;
  projectProfile?: string;
  deciding: boolean;
  onSelect: (step: number) => void;
  onSelectAction: (action: number | undefined) => void;
  onPick: (step: number, action: number, field: 'selector' | 'to') => void;
  onDecide: (accept: boolean) => void;
  onDelete: () => void;
  onCollapse: () => void;
  onError: (message: string) => void;
}) {
  const [tab, setTab] = useState('plan');
  const [expanded, setExpanded] = useState(true);
  // The Step whose panel is closing keeps its detail rendered while the panel animates shut; derived during render
  // so the closing panel never commits empty (it would collapse from nothing).
  const [shown, setShown] = useState(current);
  const [leaving, setLeaving] = useState<number | null>(null);
  if (shown !== current) {
    setShown(current);
    setLeaving(shown);
  }
  useEffect(() => {
    if (leaving === null) return;
    const t = setTimeout(() => setLeaving(null), PANEL_MS + 100);
    return () => clearTimeout(t);
  }, [leaving]);
  const [drafting, setDrafting] = useState(false);
  const steps = plan.steps;
  const hasSetup = (plan.setup ?? []).length > 0;
  const empty = steps.flatMap((s, i) => (s.narration.trim() ? [] : [i]));

  async function draftAll(): Promise<void> {
    setDrafting(true);
    try {
      const { narrations } = await api.draftNarration(demo.id, plan);
      for (const n of narrations) edit((p) => setNarration(p, n.step, n.text));
    } catch (e) {
      onError(errorText(e));
    } finally {
      setDrafting(false);
    }
  }

  const detail = (step: number) => (
    <StepDetail
      demo={demo}
      plan={plan}
      step={step}
      action={action}
      failedAction={failedAction}
      locked={locked}
      unsaved={unsaved}
      edit={edit}
      onSelectAction={onSelectAction}
      onPick={(a, field) => onPick(step, a, field)}
      onStepsChanged={onSelect}
    />
  );

  return (
    <aside className="step-pane" aria-label="Steps">
      <Tabs value={tab} onValueChange={(v) => { if (typeof v === 'string') setTab(v); }} className="pane-tabs">
        <div className="side-head">
          <TabsList className="tabs" aria-label="Demo sections">
            <TabsTab value="plan" className="tab">Plan</TabsTab>
            <TabsTab value="outputs" className="tab">Outputs</TabsTab>
          </TabsList>
          <span className="side-head-tools">
            <Menu onAction={(v) => { if (v === 'delete') onDelete(); }}>
              <MenuTrigger className="icon-btn" aria-label="More Demo actions">
                <MoreHorizontal size={16} strokeWidth={1.75} aria-hidden="true" />
              </MenuTrigger>
              <MenuContent className="menu" side="bottom" align="end" sideOffset={4}>
                <MenuItem value="delete" className="menu-item" disabled={recording || locked}>
                  <Trash2 size={16} strokeWidth={1.75} aria-hidden="true" /> Delete Demo
                </MenuItem>
              </MenuContent>
            </Menu>
            <button type="button" className="icon-btn" aria-label="Collapse the Step pane" onClick={onCollapse}>
              <PanelRightClose size={16} strokeWidth={1.75} aria-hidden="true" />
            </button>
          </span>
        </div>

        <TabsPanel value="plan" className="side-body">
          {demo.state === 'needs-repair-decision' && demo.run?.proposal && <RepairCard demo={demo} busy={deciding} onDecide={onDecide} />}
          <StartPoint demo={demo} plan={plan} projectProfile={projectProfile} locked={locked} edit={edit} />

          <div className={demo.startPointSet ? 'steps' : 'steps muted-until-start'}>
            {steps.length === 0 && !hasSetup && (
              <p className="empty-steps">No Steps yet. Turn on <strong>Teach</strong> and do it once on the Live Page, or <strong>Pick</strong> an element.</p>
            )}
            <Accordion
              className="step-accordion"
              value={expanded ? [String(current)] : []}
              onValueChange={(v) => {
                // One Step open at a time. While one is open, the newly clicked item is the one that isn't it (none:
                // its own header was clicked, so collapse). While all are collapsed, the clicked item is the only one,
                // and may be the current Step itself.
                const list = Array.isArray(v) ? v : [];
                const open = list.find((x) => !(expanded && x === String(current)));
                if (open !== undefined) {
                  onSelect(Number(open));
                  setExpanded(true);
                } else setExpanded(false);
              }}
            >
              {hasSetup && (
                <AccordionItem value="-1" className="step-item" data-step="-1">
                  <AccordionHeader className="step-header">
                    <AccordionTrigger className="step-trigger">
                      <span className="step-num">Setup</span>
                      <span className="sr-only">: </span>
                      <span className="step-line muted">Runs before filming, never shown</span>
                    </AccordionTrigger>
                  </AccordionHeader>
                  <AccordionPanel className="step-panel">{(current === -1 || leaving === -1) && detail(-1)}</AccordionPanel>
                </AccordionItem>
              )}
              {steps.map((s, i) => (
                <AccordionItem key={i} value={String(i)} className="step-item" data-step={i}>
                  <AccordionHeader className="step-header">
                    <AccordionTrigger className="step-trigger">
                      <span className="step-num"><span className="sr-only">Step </span>{String(i + 1).padStart(2, '0')}</span>
                      <span className="sr-only">: </span>
                      <span className={s.narration.trim() ? 'step-line' : 'step-line needs'}>{s.narration.trim() || 'Needs Narration'}</span>
                      <span className="sr-only">, </span>
                      <StatusWord state={frameState(demo, i, recording)} />
                    </AccordionTrigger>
                  </AccordionHeader>
                  <AccordionPanel className="step-panel">{(current === i || leaving === i) && detail(i)}</AccordionPanel>
                </AccordionItem>
              ))}
            </Accordion>
            <div className="pane-foot">
              <button type="button" className="btn small" disabled={locked} onClick={() => { edit(addStep); onSelect(steps.length); setExpanded(true); }}>
                <Plus size={16} strokeWidth={1.75} aria-hidden="true" /> Add Step
              </button>
              {empty.length > 0 && (
                <button type="button" className="btn small" disabled={locked || drafting || !demo.settings.planner}
                  title={demo.settings.planner ? undefined : 'No planner is set up: add a key or install claude'} onClick={() => void draftAll()}>
                  <Sparkles size={16} strokeWidth={1.75} aria-hidden="true" />
                  {drafting ? 'Drafting…' : `Draft ${empty.length === 1 ? 'the empty Narration' : `${empty.length} empty Narrations`}`}
                </button>
              )}
            </div>
          </div>
        </TabsPanel>
        <TabsPanel value="outputs" className="side-body">
          <OutputsTab demo={demo} locked={locked || unsaved} onError={onError} />
        </TabsPanel>
      </Tabs>
    </aside>
  );
}
