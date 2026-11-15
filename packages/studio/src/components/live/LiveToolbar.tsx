import { useEffect, useState } from 'react';
import { ArrowLeft, ArrowRight, Crosshair, GraduationCap, ListPlus, RotateCw, Undo2 } from 'lucide-react';
import { Toggle } from '@ui-sdk/react/toggle';
import { Toolbar, ToolbarButton, ToolbarInput, ToolbarSeparator } from '@ui-sdk/react/toolbar';
import type { LivePageView } from '../../../shared/api.ts';

const ICON = { size: 16, strokeWidth: 1.75, 'aria-hidden': true } as const;

/** Address bar, Pick, Teach, Next Step and Replay for the Live Page. */
export function LiveToolbar({
  live,
  stepLabel,
  picking,
  teaching,
  blocked,
  onNavigate,
  onPick,
  onTeach,
  onNextStep,
  onReplay,
}: {
  live: LivePageView;
  /** "Step 3" or "Setup": where Pick and Teach write. */
  stepLabel: string;
  picking: boolean;
  teaching: boolean;
  /** Why Pick, Teach, Next Step and Replay cannot be used right now. */
  blocked?: string;
  onNavigate: (to: string) => void;
  onPick: (on: boolean) => void;
  onTeach: (on: boolean) => void;
  onNextStep: () => void;
  onReplay: () => void;
}) {
  const [address, setAddress] = useState(live.url);
  const [editing, setEditing] = useState(false);
  useEffect(() => {
    if (!editing) setAddress(live.url);
  }, [live.url, editing]);
  const browsing = live.state === 'live';
  const writing = browsing && blocked === undefined;

  return (
    <Toolbar className="live-toolbar" aria-label="Live Page">
      <ToolbarButton className="icon-btn" aria-label="Back" disabled={!browsing} onClick={() => onNavigate('back')}>
        <ArrowLeft {...ICON} />
      </ToolbarButton>
      <ToolbarButton className="icon-btn" aria-label="Forward" disabled={!browsing} onClick={() => onNavigate('forward')}>
        <ArrowRight {...ICON} />
      </ToolbarButton>
      <ToolbarButton className="icon-btn" aria-label="Reload" disabled={!browsing} onClick={() => onNavigate('reload')}>
        <RotateCw {...ICON} />
      </ToolbarButton>
      <form
        className="live-address"
        onSubmit={(e) => {
          e.preventDefault();
          setEditing(false);
          if (address.trim()) onNavigate(address.trim());
        }}
      >
        <ToolbarInput
          className="input mono"
          aria-label="Address of the Live Page"
          value={address}
          disabled={!browsing}
          spellCheck={false}
          onFocus={() => setEditing(true)}
          onBlur={() => setEditing(false)}
          onChange={(e) => setAddress(e.target.value)}
        />
      </form>
      <ToolbarSeparator className="live-sep" />
      <Toggle
        className="btn small live-toggle"
        pressed={picking}
        disabled={!writing}
        title={blocked ?? `Click an element on the page to add an Action to ${stepLabel}`}
        onPressedChange={onPick}
      >
        <Crosshair {...ICON} /> <span className="live-btn-text">Pick</span>
      </Toggle>
      <Toggle
        className="btn small live-toggle teach"
        pressed={teaching}
        disabled={!writing && !teaching}
        title={blocked ?? `What you do on the page is written into ${stepLabel}`}
        onPressedChange={onTeach}
      >
        <GraduationCap {...ICON} /> <span className="live-btn-text">{teaching ? `Teaching ${stepLabel}` : 'Teach'}</span>
      </Toggle>
      {teaching && (
        <ToolbarButton className="btn small" disabled={!writing} onClick={onNextStep}>
          <ListPlus {...ICON} /> <span className="live-btn-text">Next Step</span>
        </ToolbarButton>
      )}
      <ToolbarButton
        className="btn small"
        disabled={!writing}
        title={blocked ?? `Replays the start path, the Setup and every Action before ${stepLabel}`}
        onClick={onReplay}
      >
        <Undo2 {...ICON} /> <span className="live-btn-text">Replay to {stepLabel}</span>
      </ToolbarButton>
    </Toolbar>
  );
}
