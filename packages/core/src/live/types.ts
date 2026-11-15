// The Live Page's wire types (ADR 0009). Types only: the Studio UI imports them, so no runtime imports here.
import type { Action, Box, Fingerprint } from '../plan/types.ts';

/** Input the author gives the Live Page, in viewport CSS px. `key` is a DOM KeyboardEvent.key ("a", "Enter", "Shift"). */
export type LiveInput =
  | { type: 'move'; x: number; y: number }
  | { type: 'down' | 'up'; x: number; y: number; button: 'left' | 'middle' | 'right'; clickCount: number }
  | { type: 'wheel'; x: number; y: number; dx: number; dy: number }
  | { type: 'key'; phase: 'down' | 'up'; key: string }
  /** Pasted text or a finished IME composition, inserted at the caret. */
  | { type: 'text'; text: string };

/** What a Pick turns into: the Action written into the Step. */
export type PickVerb = 'click' | 'fill' | 'select' | 'hover' | 'highlight' | 'drag';

export interface LiveOption { value: string; label: string }

/** An element on the Live Page, resolved to selectors that match it alone. */
export interface LiveTarget {
  /** In viewport CSS px. */
  box: Box;
  /** Best selector (unique when picked); `frame >>> inner` for elements in iframes. */
  selector: string;
  /** Other unique selectors, best first. */
  alternatives: string[];
  fingerprint: Fingerprint;
  /** Plain words for the author, e.g. `button "Save"`, `text field "Search"`, `link "Pricing"`. */
  label: string;
  /** text: input/textarea/contenteditable (Type into); select: a native <select> (Choose option); other: anything else. */
  kind: 'text' | 'select' | 'other';
  /** kind 'select': its options. */
  options?: LiveOption[];
}

/** What the Live Page did with a request, beyond the page itself changing. */
export interface LiveResult {
  /** URL after the request. */
  url: string;
  /** Teach: Actions to append to the Step being taught, in order (may be empty). */
  taught: Action[];
  /** A native <select> was pressed: its popup cannot be streamed, so the Studio shows these options; answer with choose(). */
  choose?: { box: Box; options: LiveOption[] };
}

export type LiveState = 'opening' | 'live' | 'frozen' | 'replaying' | 'closed' | 'error';
