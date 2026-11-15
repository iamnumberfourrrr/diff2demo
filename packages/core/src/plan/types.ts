// Plan v2: the editable script of a Demo. See GLOSSARY.md for Plan, Step, Action, Setup, Fingerprint.

/** Fractions of an element's box, [fx, fy], 0..1. [0.5, 0.5] is the centre. */
export type Point = [number, number];

/** Held while clicking: Cmd/Ctrl-click, Shift-click, Alt-click. */
export type ClickModifier = 'Alt' | 'Control' | 'ControlOrMeta' | 'Meta' | 'Shift';
export const CLICK_MODIFIERS: readonly ClickModifier[] = ['Alt', 'Control', 'ControlOrMeta', 'Meta', 'Shift'];

export interface Box { x: number; y: number; width: number; height: number }

/** Identifying traits of an element observed while recording. */
export interface Fingerprint {
  role?: string;
  name?: string;
  text?: string;
  testId?: string;
  tag: string;
  /** Position in the viewport, CSS px, when last seen. */
  box: Box;
}

/**
 * Selector syntax: CSS, `text=…`, `role=button[name="Save"]`, or any Playwright selector.
 * `frame-selector >>> inner-selector` enters an iframe; chains may repeat.
 */
interface Targeted {
  selector: string;
  fingerprint?: Fingerprint;
  /** Where on the element the cursor points; default centre. */
  at?: Point;
  /** Wait for this selector to be visible after the action. */
  waitFor?: string;
}

export type Action =
  | { action: 'goto'; path: string }
  | ({ action: 'click'; modifiers?: ClickModifier[]; double?: boolean } & Targeted)
  | ({ action: 'hover' | 'highlight' } & Targeted)
  | ({ action: 'fill'; value: string } & Targeted)
  | ({ action: 'select'; value: string } & Targeted)
  | ({ action: 'press'; key: string } & Partial<Targeted>)
  | ({ action: 'scroll'; by?: number } & Partial<Targeted>)
  | ({ action: 'drag'; to: string; toFingerprint?: Fingerprint; toAt?: Point } & Targeted)
  /**
   * Pause: a fixed number of seconds, or until the Step's Narration has finished.
   * `cut`: the paused time is left out of the video (the Target App keeps working; the viewer sees a jump).
   */
  | { action: 'wait'; seconds?: number; until?: 'narration'; cut?: boolean }
  /** Wait until the page reaches a state; `cut` leaves the waiting out of the video. */
  | { action: 'waitUntil'; until: WaitCondition; value?: string; timeout?: number; cut?: boolean };

/**
 * visible / hidden: `value` is a selector; text: `value` appears on the page; url: the URL contains `value`;
 * network-idle: no requests in flight (no `value`).
 */
export type WaitCondition = 'visible' | 'hidden' | 'text' | 'url' | 'network-idle';

export const WAIT_CONDITIONS: readonly WaitCondition[] = ['visible', 'hidden', 'text', 'url', 'network-idle'];

export type ActionName = Action['action'];

export const ACTION_NAMES: readonly ActionName[] = [
  'goto', 'click', 'hover', 'highlight', 'fill', 'select', 'press', 'scroll', 'drag', 'wait', 'waitUntil',
];

export interface Step {
  narration: string;
  actions: Action[];
}

export interface Plan {
  version: 2;
  title: string;
  /** Path (relative to the base URL) or absolute URL where filming starts. */
  startPath: string;
  /** Run before filming; never narrated or shown. */
  setup?: Action[];
  steps: Step[];
}
