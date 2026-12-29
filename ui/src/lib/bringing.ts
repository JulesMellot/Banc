// The files of a project that Banc puts in Resolve by itself: what is worth a
// line, and when a person has something to do about it.
import { rushesBlock, type Message, type RushesState } from './agent';
import { hasMessage, type MessageKey } from './i18n';

export interface Bringing {
  line: Message | null;
  level: 'muted' | 'warn';
  /** The text of the button, only when a click changes something. */
  again: MessageKey | null;
}

/** These end without anyone. */
const QUIET = [
  'interrupted',
  'library_not_selected',
  'other_project',
  'resolve_busy',
  'resolve_dialog',
  'resolve_needed',
  'resolve_rendering',
];

export function bringing(known: RushesState | null, resolveOpen: boolean): Bringing | null {
  if (known === null || known.importing || known.linking || known.running) {
    return null;
  }
  if (known.paused) {
    return { line: { key: 'rushes.paused' }, level: 'warn', again: 'rushes.go_on' };
  }
  const refused = (known.import?.refused.count ?? 0) > 0;
  const again = refused ? 'rushes.again' : null;
  const end = known.import?.end;
  if (end?.how !== 'waiting' || !resolveOpen) {
    return { line: null, level: 'muted', again };
  }
  const values = { detail: end.detail.join(', ') };
  const own = `rushes.waiting.${end.reason}`;
  if (hasMessage(own)) {
    return { line: { key: own, values }, level: 'muted', again };
  }
  if (QUIET.includes(end.reason)) {
    return { line: { key: 'rushes.waiting' }, level: 'muted', again };
  }
  return { line: rushesBlock(end.reason, end.detail), level: 'warn', again: 'rushes.again' };
}
