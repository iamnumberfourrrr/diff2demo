import { ArrowDown, ArrowUp, Crosshair, Plus, Trash2 } from 'lucide-react';
import type { Action, ClickModifier, Fingerprint, WaitCondition } from '../../shared/api.ts';
import { ACTION_KINDS, ACTION_LABEL, CLICK_MODIFIERS, CLICK_MODIFIER_LABEL, WAIT_CONDITION_LABEL, changeKind, defaultAction, moveIn, removeAt, replaceAt, selectorOf } from '../lib/plan.ts';
import { NumberField, TextField } from './Fields.tsx';
import { FailX } from './Marks.tsx';

export interface ActionListProps {
  actions: Action[];
  /** Editing is frozen while a job holds the Demo. */
  locked: boolean;
  /** Set when the picker cannot run; the reason is shown as the button's title. */
  pickBlocked?: string;
  selected?: number;
  failed?: number;
  onSelect: (action: number) => void;
  onChange: (next: Action[]) => void;
  onPick: (action: number, field: 'selector' | 'to') => void;
}

export function ActionList({ actions, locked, pickBlocked, selected, failed, onSelect, onChange, onPick }: ActionListProps) {
  return (
    <div className="actions">
      <ol className="action-list" aria-label="Actions">
        {actions.map((a, j) => (
          <li
            key={j}
            className={['action', selected === j && 'selected'].filter(Boolean).join(' ')}
            onFocus={() => onSelect(j)}
          >
            <header className="action-head">
              <span className="action-num">{j + 1}</span>
              <select
                className="select"
                aria-label={`Kind of Action ${j + 1}`}
                value={a.action}
                disabled={locked}
                onChange={(e) => {
                  const kind = ACTION_KINDS.find((k) => k === e.target.value);
                  if (kind) onChange(replaceAt(actions, j, changeKind(a, kind)));
                }}
              >
                {ACTION_KINDS.map((k) => (
                  <option key={k} value={k}>
                    {ACTION_LABEL[k]}
                  </option>
                ))}
              </select>
              {failed === j && (
                <span className="action-failed">
                  <FailX /> Failed here
                </span>
              )}
              <span className="action-tools">
                <button
                  type="button"
                  className="icon-btn"
                  aria-label={`Move Action ${j + 1} up`}
                  disabled={locked || j === 0}
                  onClick={() => onChange(moveIn(actions, j, -1))}
                >
                  <ArrowUp size={16} strokeWidth={1.75} aria-hidden="true" />
                </button>
                <button
                  type="button"
                  className="icon-btn"
                  aria-label={`Move Action ${j + 1} down`}
                  disabled={locked || j === actions.length - 1}
                  onClick={() => onChange(moveIn(actions, j, 1))}
                >
                  <ArrowDown size={16} strokeWidth={1.75} aria-hidden="true" />
                </button>
                <button
                  type="button"
                  className="icon-btn"
                  aria-label={`Remove Action ${j + 1}`}
                  disabled={locked}
                  onClick={() => onChange(removeAt(actions, j))}
                >
                  <Trash2 size={16} strokeWidth={1.75} aria-hidden="true" />
                </button>
              </span>
            </header>
            <ActionFields
              action={a}
              locked={locked}
              pickBlocked={pickBlocked}
              onChange={(next) => onChange(replaceAt(actions, j, next))}
              onPick={(field) => onPick(j, field)}
            />
          </li>
        ))}
      </ol>
      <button
        type="button"
        className="btn small"
        disabled={locked}
        onClick={() => onChange([...actions, defaultAction('click')])}
      >
        <Plus size={16} strokeWidth={1.75} aria-hidden="true" /> Add Action
      </button>
    </div>
  );
}

function ActionFields({
  action: a,
  locked,
  pickBlocked,
  onChange,
  onPick,
}: {
  action: Action;
  locked: boolean;
  pickBlocked?: string;
  onChange: (next: Action) => void;
  onPick: (field: 'selector' | 'to') => void;
}) {
  const pick = (field: 'selector' | 'to') => (
    <button
      type="button"
      className="btn small"
      disabled={locked || pickBlocked !== undefined}
      title={pickBlocked}
      onClick={() => onPick(field)}
    >
      <Crosshair size={16} strokeWidth={1.75} aria-hidden="true" /> Pick on page
    </button>
  );
  const selector = (
    <div className="selector-row">
      <TextField
        label="Selector"
        mono
        value={selectorOf(a) ?? ''}
        disabled={locked}
        onChange={(v) => {
          if ('selector' in a) onChange({ ...a, selector: v });
        }}
      />
      {pick('selector')}
      <FingerprintLine action={a} />
    </div>
  );

  switch (a.action) {
    case 'goto':
      return (
        <TextField
          label="Path"
          mono
          value={a.path}
          disabled={locked}
          onChange={(path) => onChange({ ...a, path })}
        />
      );
    case 'click':
      return (
        <>
          {selector}
          <ModifierField
            modifiers={'modifiers' in a ? (a.modifiers ?? []) : []}
            locked={locked}
            onChange={(modifiers) => onChange({ ...a, modifiers: modifiers.length ? modifiers : undefined })}
          />
        </>
      );
    case 'hover':
    case 'highlight':
      return selector;
    case 'fill':
    case 'select':
      return (
        <>
          {selector}
          <TextField
            label={a.action === 'fill' ? 'Value' : 'Option'}
            value={a.value}
            disabled={locked}
            onChange={(value) => onChange({ ...a, value })}
          />
        </>
      );
    case 'press':
      return (
        <TextField
          label="Key"
          mono
          value={a.key}
          disabled={locked}
          placeholder="Enter"
          onChange={(key) => onChange({ ...a, key })}
        />
      );
    case 'scroll':
      return (
        <div className="selector-row">
          <TextField
            label="Selector (optional)"
            mono
            value={a.selector ?? ''}
            disabled={locked}
            onChange={(v) => onChange({ ...a, selector: v === '' ? undefined : v })}
          />
          {pick('selector')}
          <NumberField
            label="By (px)"
            value={a.by}
            disabled={locked}
            step={50}
            onChange={(by) => onChange({ ...a, by })}
          />
        </div>
      );
    case 'drag':
      return (
        <>
          {selector}
          <div className="selector-row">
            <TextField
              label="Drop target"
              mono
              value={a.to}
              disabled={locked}
              onChange={(to) => onChange({ ...a, to })}
            />
            {pick('to')}
          </div>
        </>
      );
    case 'wait': {
      const narration = a.until === 'narration';
      return (
        <>
          <div className="selector-row">
            <label className="field">
              <span>Pause</span>
              <select
                className="select"
                value={narration ? 'narration' : 'seconds'}
                disabled={locked}
                onChange={(e) =>
                  onChange(
                    e.target.value === 'narration'
                      ? { action: 'wait', until: 'narration' }
                      : { action: 'wait', seconds: 1 },
                  )
                }
              >
                <option value="seconds">For a number of seconds</option>
                <option value="narration">Until the Narration ends</option>
              </select>
            </label>
            {!narration && (
              <NumberField
                label="Seconds"
                value={a.seconds}
                min={0}
                step={0.5}
                disabled={locked}
                onChange={(seconds) => onChange({ action: 'wait', seconds, ...(a.cut && { cut: true }) })}
              />
            )}
          </div>
          {!narration && <CutField cut={a.cut} locked={locked} onChange={(cut) => onChange({ ...a, cut })} />}
        </>
      );
    }
    case 'waitUntil': {
      const needsValue = a.until !== 'network-idle';
      const valueLabel = a.until === 'text' ? 'Text' : a.until === 'url' ? 'URL part' : 'Selector';
      return (
        <>
          <div className="selector-row">
            <label className="field">
              <span>Until</span>
              <select
                className="select"
                value={a.until}
                disabled={locked}
                onChange={(e) => {
                  const until = e.target.value as WaitCondition;
                  const { value: _, ...rest } = a;
                  onChange(until === 'network-idle' ? { ...rest, until } : { ...a, until, value: a.value ?? '' });
                }}
              >
                {(Object.keys(WAIT_CONDITION_LABEL) as WaitCondition[]).map((c) => (
                  <option key={c} value={c}>{WAIT_CONDITION_LABEL[c]}</option>
                ))}
              </select>
            </label>
            <NumberField
              label="Give up after (s)"
              value={a.timeout}
              min={1}
              step={5}
              disabled={locked}
              onChange={(timeout) => onChange({ ...a, timeout })}
            />
          </div>
          {needsValue && (
            <TextField
              label={valueLabel}
              mono={a.until !== 'text'}
              value={a.value ?? ''}
              placeholder={a.until === 'text' ? 'Report ready' : a.until === 'url' ? '/reports/' : '[data-testid=results]'}
              disabled={locked}
              onChange={(value) => onChange({ ...a, value })}
            />
          )}
          <CutField cut={a.cut} locked={locked} onChange={(cut) => onChange({ ...a, cut })} />
        </>
      );
    }
  }
}

/** Whether a wait is left out of the video: the Target App keeps working, the viewer sees it jump ahead. */
function CutField({ cut, locked, onChange }: { cut: boolean | undefined; locked: boolean; onChange: (cut: boolean | undefined) => void }) {
  return (
    <label className="check">
      <input type="checkbox" checked={cut === true} disabled={locked} onChange={(e) => onChange(e.target.checked || undefined)} />
      Cut the wait from the video
    </label>
  );
}

/** Held while clicking (Cmd/Ctrl-click, Shift-click): none set is a plain click. */
function ModifierField({ modifiers, locked, onChange }: { modifiers: ClickModifier[]; locked: boolean; onChange: (modifiers: ClickModifier[]) => void }) {
  return (
    <div className="field pair" role="group" aria-label="Modifier keys held while clicking">
      <span>Modifiers</span>
      <div>
        {CLICK_MODIFIERS.map((m) => (
          <label key={m} className="check">
            <input
              type="checkbox"
              checked={modifiers.includes(m)}
              disabled={locked}
              onChange={(e) => onChange(e.target.checked ? [...modifiers, m] : modifiers.filter((x) => x !== m))}
            />
            <span>{CLICK_MODIFIER_LABEL[m]}</span>
          </label>
        ))}
      </div>
    </div>
  );
}

/** The element's Fingerprint, shown so the user can tell which element the selector means. */
function FingerprintLine({ action }: { action: Action }) {
  if (!('selector' in action)) return null;
  const fp: Fingerprint | undefined = action.fingerprint;
  if (!fp) return <p className="fingerprint muted">No Fingerprint yet. Pick the element on the page.</p>;
  const name = fp.name ?? fp.text;
  const label = [fp.role, name !== undefined && `"${name}"`, fp.testId !== undefined && `testid ${fp.testId}`, `<${fp.tag}>`]
    .filter(Boolean)
    .join(' ');
  return <p className="fingerprint">Fingerprint: {label}</p>;
}
