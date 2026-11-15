import { useState } from 'react';
import { Collapsible, CollapsiblePanel, CollapsibleTrigger } from '@ui-sdk/react/collapsible';
import {
  Menu, MenuContent, MenuGroup, MenuGroupLabel, MenuItem, MenuSub, MenuSubContent, MenuSubTrigger,
} from '@ui-sdk/react/menu';
import { ChevronRight } from 'lucide-react';
import type { LiveOption, LiveTarget, PickVerb } from '../../../shared/api.ts';

/** What the author can do with a picked element, in their words. Choose option only for dropdowns. */
const VERBS: { verb: PickVerb; label: string; kinds: LiveTarget['kind'][] }[] = [
  { verb: 'click', label: 'Click it', kinds: ['other', 'text', 'select'] },
  { verb: 'fill', label: 'Type into it…', kinds: ['text'] },
  { verb: 'highlight', label: 'Highlight it', kinds: ['other', 'text', 'select'] },
  { verb: 'hover', label: 'Point at it', kinds: ['other', 'text', 'select'] },
  { verb: 'drag', label: 'Drag it to…', kinds: ['other'] },
];

/** The verb menu shown at a picked element. Choosing a dropdown option answers with verb 'select' and its value. */
export function PickMenu({
  target,
  anchor,
  onVerb,
  onClose,
}: {
  target: LiveTarget;
  anchor: HTMLElement | null;
  onVerb: (verb: PickVerb, value?: string) => void;
  onClose: () => void;
}) {
  return (
    <Menu
      open={anchor !== null}
      onOpenChange={(open) => { if (!open) onClose(); }}
      onAction={(value) => {
        const [verb, option] = value.split('\u0000') as [PickVerb, string | undefined];
        onVerb(verb, option);
      }}
    >
      <MenuContent className="menu live-menu" anchor={anchor} side="bottom" align="start" sideOffset={6}>
        <MenuGroup>
          <MenuGroupLabel className="menu-label">{target.label}</MenuGroupLabel>
          {VERBS.filter((v) => v.kinds.includes(target.kind)).map((v) => (
            <MenuItem key={v.verb} className="menu-item" value={v.verb}>{v.label}</MenuItem>
          ))}
          {target.kind === 'select' && (
            <MenuSub>
              <MenuSubTrigger className="menu-item">
                Choose an option <ChevronRight size={14} strokeWidth={1.75} aria-hidden="true" />
              </MenuSubTrigger>
              <MenuSubContent className="menu live-menu">
                {(target.options ?? []).map((o) => (
                  <MenuItem key={o.value} className="menu-item" value={`select\u0000${o.value}`}>{o.label || o.value}</MenuItem>
                ))}
              </MenuSubContent>
            </MenuSub>
          )}
        </MenuGroup>
      </MenuContent>
    </Menu>
  );
}

/** The options of a native dropdown the author pressed on the Live Page, whose own popup cannot be streamed. */
export function ChooseMenu({
  options,
  anchor,
  onChoose,
  onClose,
}: {
  options: LiveOption[];
  anchor: HTMLElement | null;
  onChoose: (value: string) => void;
  onClose: () => void;
}) {
  return (
    <Menu open={anchor !== null} onOpenChange={(open) => { if (!open) onClose(); }} onAction={onChoose}>
      <MenuContent className="menu live-menu" anchor={anchor} side="bottom" align="start" sideOffset={4}>
        {options.map((o) => (
          <MenuItem key={o.value} className="menu-item" value={o.value}>{o.label || o.value}</MenuItem>
        ))}
      </MenuContent>
    </Menu>
  );
}

/** "Type into it…": the text the Action types into the picked field. */
export function TypeIntoForm({
  target,
  onSubmit,
  onCancel,
}: {
  target: LiveTarget;
  onSubmit: (value: string) => void;
  onCancel: () => void;
}) {
  const [value, setValue] = useState('');
  return (
    <form
      className="live-panel"
      onSubmit={(e) => {
        e.preventDefault();
        onSubmit(value);
      }}
      onKeyDown={(e) => {
        e.stopPropagation();
        if (e.key === 'Escape') onCancel();
      }}
      onPointerDown={(e) => e.stopPropagation()}
    >
      <label className="field">
        <span>Type into {target.label}</span>
        <input className="input" value={value} autoFocus onChange={(e) => setValue(e.target.value)} placeholder="What to type" />
      </label>
      <div className="live-panel-actions">
        <button type="submit" className="btn primary small">Add to the Step</button>
        <button type="button" className="btn small" onClick={onCancel}>Cancel</button>
      </div>
    </form>
  );
}

/** "Pick on page" for an existing Action: confirm the element, with its other selectors under Advanced. */
export function RetargetPanel({
  target,
  onApply,
  onCancel,
}: {
  target: LiveTarget;
  onApply: (selector: string) => void;
  onCancel: () => void;
}) {
  const options = [...new Set([target.selector, ...target.alternatives])];
  const [chosen, setChosen] = useState(target.selector);
  return (
    <div className="live-panel" onPointerDown={(e) => e.stopPropagation()} onKeyDown={(e) => e.stopPropagation()}>
      <p className="live-panel-title">Use {target.label}?</p>
      <Collapsible className="advanced">
        <CollapsibleTrigger className="link-btn">Advanced: how filming finds it</CollapsibleTrigger>
        <CollapsiblePanel className="advanced-body">
          <fieldset className="picker-options">
            <legend>Selector</legend>
            {options.map((s) => (
              <label key={s} className="picker-option">
                <input type="radio" name="retarget-selector" value={s} checked={chosen === s} onChange={() => setChosen(s)} />
                <code>{s}</code>
              </label>
            ))}
          </fieldset>
        </CollapsiblePanel>
      </Collapsible>
      <div className="live-panel-actions">
        <button type="button" className="btn primary small" onClick={() => onApply(chosen)}>Use this element</button>
        <button type="button" className="btn small" onClick={onCancel}>Cancel</button>
      </div>
    </div>
  );
}
