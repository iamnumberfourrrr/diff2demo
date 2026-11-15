import { useRef } from 'react';
import { ArrowDown, ArrowUp, Crosshair, Plus, Trash2 } from 'lucide-react';
import { Collapsible, CollapsiblePanel, CollapsibleTrigger } from '@ui-sdk/react/collapsible';
import { Menu, MenuContent, MenuItem, MenuTrigger } from '@ui-sdk/react/menu';
import { Select, SelectContent, SelectItem, SelectLabel, SelectTrigger, SelectValue } from '@ui-sdk/react/select';
import type { Action } from '../../shared/api.ts';
import { ACTION_KINDS, ACTION_LABEL, changeKind, defaultAction, describeAction, moveIn, removeAt, replaceAt, type ActionKind } from '../lib/plan.ts';
import { ActionFields } from './ActionFields.tsx';
import { FailX } from './Marks.tsx';

/** Actions that do not point at an element: added from here; element Actions come from Pick or Teach on the Live Page. */
const ADDABLE: ActionKind[] = ['wait', 'waitUntil', 'press', 'goto', 'scroll', 'click'];
const ADD_LABEL: Partial<Record<ActionKind, string>> = {
  wait: 'Wait', waitUntil: 'Wait until…', press: 'Press a key', goto: 'Go to an address', scroll: 'Scroll the page',
  click: 'An element Action, by selector',
};

export interface ActionListProps {
  actions: Action[];
  /** Editing is frozen while a job holds the Demo. */
  locked: boolean;
  selected?: number;
  failed?: number;
  onSelect: (action: number) => void;
  onChange: (next: Action[]) => void;
  /** "Pick on page": choose this Action's element (or drop target) on the Live Page. */
  onPick: (action: number, field: 'selector' | 'to') => void;
}

/** A Step's Actions as plain sentences; selectors and other details wait under Advanced. */
export function ActionList({ actions, locked, selected, failed, onSelect, onChange, onPick }: ActionListProps) {
  // Actions already there when the list appears (opening a Step, switching back to Plan) are not new; only ones
  // added while it is open play the write-in. Removing Actions lowers the mark so a re-added one still plays.
  const shown = useRef(actions.length);
  if (actions.length < shown.current) shown.current = actions.length;
  return (
    <div className="actions">
      <h4 className="actions-title">Actions</h4>
      {actions.length === 0 && (
        <p className="muted">No Actions yet. Turn on Teach and do it once on the Live Page, or Pick an element.</p>
      )}
      <ol className="action-list" aria-label="Actions">
        {actions.map((a, j) => (
          <li key={j} className={['action', selected === j && 'selected', j >= shown.current && 'added'].filter(Boolean).join(' ')} onFocus={() => onSelect(j)}>
            <header className="action-head">
              <span className="action-num">{j + 1}</span>
              <span className="action-words">{describeAction(a)}</span>
              {failed === j && (
                <span className="action-failed">
                  <FailX /> Failed here
                </span>
              )}
              <span className="action-tools">
                {'selector' in a && (
                  <button type="button" className="icon-btn" aria-label={`Pick the element of Action ${j + 1} on the Live Page`} title="Pick on page"
                    disabled={locked} onClick={() => onPick(j, 'selector')}>
                    <Crosshair size={16} strokeWidth={1.75} aria-hidden="true" />
                  </button>
                )}
                <button type="button" className="icon-btn" aria-label={`Move Action ${j + 1} up`} disabled={locked || j === 0}
                  onClick={() => onChange(moveIn(actions, j, -1))}>
                  <ArrowUp size={16} strokeWidth={1.75} aria-hidden="true" />
                </button>
                <button type="button" className="icon-btn" aria-label={`Move Action ${j + 1} down`} disabled={locked || j === actions.length - 1}
                  onClick={() => onChange(moveIn(actions, j, 1))}>
                  <ArrowDown size={16} strokeWidth={1.75} aria-hidden="true" />
                </button>
                <button type="button" className="icon-btn" aria-label={`Remove Action ${j + 1}`} disabled={locked}
                  onClick={() => onChange(removeAt(actions, j))}>
                  <Trash2 size={16} strokeWidth={1.75} aria-hidden="true" />
                </button>
              </span>
            </header>
            <Collapsible className="advanced">
              <CollapsibleTrigger className="link-btn">Advanced</CollapsibleTrigger>
              <CollapsiblePanel className="advanced-body">
                <Select
                  value={a.action}
                  disabled={locked}
                  onValueChange={(kind) => {
                    const k = ACTION_KINDS.find((x) => x === kind);
                    if (k) onChange(replaceAt(actions, j, changeKind(a, k)));
                  }}
                >
                  <div className="field">
                    <SelectLabel>Kind</SelectLabel>
                    <SelectTrigger className="select ui-select"><SelectValue /></SelectTrigger>
                  </div>
                  <SelectContent className="menu">
                    {ACTION_KINDS.map((k) => (
                      <SelectItem key={k} value={k} className="menu-item">{ACTION_LABEL[k]}</SelectItem>
                    ))}
                  </SelectContent>
                </Select>
                <ActionFields action={a} locked={locked} onChange={(next) => onChange(replaceAt(actions, j, next))} onPick={(field) => onPick(j, field)} />
              </CollapsiblePanel>
            </Collapsible>
          </li>
        ))}
      </ol>
      <Menu onAction={(kind) => {
        const k = ADDABLE.find((x) => x === kind);
        if (k) onChange([...actions, defaultAction(k)]);
      }}>
        <MenuTrigger className="btn small" disabled={locked}>
          <Plus size={16} strokeWidth={1.75} aria-hidden="true" /> Add Action
        </MenuTrigger>
        <MenuContent className="menu" side="bottom" align="start" sideOffset={4}>
          {ADDABLE.map((k) => (
            <MenuItem key={k} value={k} className="menu-item">{ADD_LABEL[k]}</MenuItem>
          ))}
        </MenuContent>
      </Menu>
    </div>
  );
}
