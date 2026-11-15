import { Crosshair } from 'lucide-react';
import type { Action, ClickModifier, Fingerprint, WaitCondition } from '../../shared/api.ts';
import { CLICK_MODIFIERS, CLICK_MODIFIER_LABEL, WAIT_CONDITION_LABEL, selectorOf } from '../lib/plan.ts';
import { NumberField, TextField } from './Fields.tsx';

/** The technical fields of one Action (selectors, values, waits), shown under Advanced in the Step pane. */
export function ActionFields({
  action: a,
  locked,
  onChange,
  onPick,
}: {
  action: Action;
  locked: boolean;
  onChange: (next: Action) => void;
  onPick: (field: 'selector' | 'to') => void;
}) {
  const pick = (field: 'selector' | 'to') => (
    <button type="button" className="btn small" disabled={locked} onClick={() => onPick(field)}>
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
      return <TextField label="Path" mono value={a.path} disabled={locked} onChange={(path) => onChange({ ...a, path })} />;
    case 'click':
      return (
        <>
          {selector}
          <ModifierField
            modifiers={a.modifiers ?? []}
            locked={locked}
            onChange={(modifiers) => onChange({ ...a, modifiers: modifiers.length ? modifiers : undefined })}
          />
          <label className="check">
            <input type="checkbox" checked={a.double === true} disabled={locked} onChange={(e) => onChange({ ...a, double: e.target.checked || undefined })} />
            Double-click
          </label>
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
          <TextField label={a.action === 'fill' ? 'Value' : 'Option'} value={a.value} disabled={locked} onChange={(value) => onChange({ ...a, value })} />
        </>
      );
    case 'press':
      return (
        <TextField label="Key" mono value={a.key} disabled={locked} placeholder="Enter" onChange={(key) => onChange({ ...a, key })} />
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
          <NumberField label="By (px)" value={a.by} disabled={locked} step={50} onChange={(by) => onChange({ ...a, by })} />
        </div>
      );
    case 'drag':
      return (
        <>
          {selector}
          <div className="selector-row">
            <TextField label="Drop target" mono value={a.to} disabled={locked} onChange={(to) => onChange({ ...a, to })} />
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
                  onChange(e.target.value === 'narration' ? { action: 'wait', until: 'narration' } : { action: 'wait', seconds: 1 })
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
            <NumberField label="Give up after (s)" value={a.timeout} min={1} step={5} disabled={locked} onChange={(timeout) => onChange({ ...a, timeout })} />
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

/** The element's Fingerprint, shown so the author can tell which element the selector means. */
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
