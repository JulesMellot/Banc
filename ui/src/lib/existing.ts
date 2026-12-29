// "Ajouter un projet existant": what `banc-session existing` answers, and
// what the window says about it. Decisions only, no component.
import type { Message, OpenProgress } from './agent';
import { openProgress } from './agent';
import { hasMessage, type MessageKey } from './i18n';
import { fileSize } from './manifest';

export type Place = 'rushes' | 'video' | 'audio' | 'graphics' | 'proxy';
type Replace = 'on' | 'off' | 'stopped';

export interface Source {
  folder: string;
  files: number;
  bytes: number;
  rushes: boolean;
}

export interface Named {
  name: string;
  path: string;
  reason: string;
}

export type MissingFile = { name: string; path: string; clips: number } & (
  | { lead: 'none' }
  | { lead: 'found'; at: string; bytes: number }
  | { lead: 'doubt'; files: { at: string; bytes: number }[] }
  | { lead: 'other'; at: string }
);

/** What the copy will do (`banc_session::existing::Shown`). */
export interface ExistingPlan {
  project: string;
  files: number;
  count: number;
  bytes: number;
  available: number;
  fits: boolean;
  /** `folder`: absent for the proxies, which go beside their originals. */
  places: { kind: Place; files: number; folder?: string }[];
  cards: Source[];
  videos: Source[];
  missing: MissingFile[];
  search_cut: boolean;
  left: Named[];
  by_hand: Named[];
  made: string[];
  proxies_left: number;
  replace: Replace;
  duplicate: string | null;
}

export interface ExistingReport {
  files: number;
  clips: number;
  waiting: number;
  replace: Replace;
  missing: Named[];
  left: Named[];
  again: Named[];
  by_hand: Named[];
  made: string[];
  proxies_left: number;
  version: boolean;
  duplicate: string | null;
}

export type ExistingStage = 'importing' | 'choosing' | 'copying' | 'partial' | 'finished';

export type ExistingAnswer =
  | { state: 'plan'; plan: ExistingPlan }
  | { state: 'finished'; report: ExistingReport }
  | { state: 'known'; stage: ExistingStage | null; file: string; report: ExistingReport | null }
  | { state: 'blocked'; reason: string; detail: string[] };

export type ExistingProgress =
  | OpenProgress
  | { state: 'comparing' | 'replacing'; done: number; total: number }
  | { state: 'copying'; done: number; total: number; path: string }
  | { state: 'saving' };

/** What a person agrees to. */
export interface ExistingChoice {
  rushes: string[];
  found: Record<string, string>;
}

export type ExistingStep =
  | { step: 'start'; file: string }
  | { step: 'look'; search: string | null }
  | { step: 'bring'; choice: ExistingChoice }
  | { step: 'continue' | 'status' | 'done' };

/** "Montage 3" from `/Volumes/A/Montage 3.drp`, or from `D:\Montage 3.drp`. */
export function nameFrom(file: string): string {
  const name = file.split(/[\\/]/).at(-1) ?? '';
  return name.replace(/\.drp$/i, '').trim();
}

export function progressText(progress: ExistingProgress | null): Message {
  switch (progress?.state) {
    case undefined:
      return { key: 'existing.progress.reading' };
    case 'comparing':
    case 'replacing': {
      const { state, done, total } = progress;
      return { key: `existing.progress.${state}`, values: { done, total } };
    }
    case 'copying':
      return {
        key: 'existing.progress.copying',
        values: { done: fileSize(progress.done), total: fileSize(progress.total) },
      };
    case 'saving':
      return { key: 'existing.progress.saving' };
    default:
      return openProgress(progress);
  }
}

/** For the bar. `null`: nothing says how long it takes. */
export function percent(progress: ExistingProgress | null): number | null {
  if (progress === null || !('total' in progress) || progress.total === 0) {
    return null;
  }
  return Math.min(100, (100 * progress.done) / progress.total);
}

/**
 * `rushes`: the folders of videos that are checked. `picked`: by missing
 * file, the one that a person recognized. What was found for sure is taken
 * without a question, and a doubt never is.
 */
export function choiceOf(
  plan: ExistingPlan,
  rushes: Record<string, boolean>,
  picked: Record<string, string>,
): ExistingChoice {
  const found: Record<string, string> = {};
  for (const file of plan.missing) {
    if (file.lead === 'found') {
      found[file.path] = file.at;
    } else if (file.lead === 'doubt') {
      const at = picked[file.path];
      if (file.files.some((one) => one.at === at)) {
        found[file.path] = at!;
      }
    }
  }
  const folders = plan.videos.filter((one) => rushes[one.folder] ?? one.rushes);
  return { rushes: folders.map((one) => one.folder), found };
}

/** What waits for a person first, what is found last. */
export function toDecide(missing: MissingFile[]): MissingFile[] {
  const order = ['doubt', 'other', 'none', 'found'];
  return [...missing].sort((a, b) => order.indexOf(a.lead) - order.indexOf(b.lead));
}

/** A line and the names it is about. */
export interface Lines {
  key: MessageKey;
  names: string[];
}

function byReason(prefix: string, all: Named[], text: (one: Named) => string): Lines[] {
  const groups = new Map<MessageKey, string[]>();
  for (const one of all) {
    // A newer helper may give a reason that this window does not know.
    const key = `${prefix}.${one.reason}`;
    const known = hasMessage(key) ? key : 'existing.left.not_a_file';
    groups.set(known, [...(groups.get(known) ?? []), text(one)]);
  }
  return [...groups].map(([key, names]) => ({ key, names }));
}

/** Files that are not in the project, by reason. */
export const leftLines = (files: Named[]): Lines[] =>
  byReason('existing.left', files, (one) => one.path);

/** What only a person can do in Resolve, once the files are copied. */
export function handLines(from: Pick<ExistingPlan, 'by_hand' | 'made'>): Lines[] {
  const lines = byReason('existing.by_hand', from.by_hand, (one) => one.name);
  if (from.made.length > 0) {
    lines.push({ key: 'existing.made', names: from.made });
  }
  return lines;
}

/** Nothing waits for a person any more. */
export function isWhole(report: ExistingReport): boolean {
  return (
    report.version &&
    report.waiting === 0 &&
    report.missing.length === 0 &&
    report.again.length === 0
  );
}

/** What is said of a project whose files are not all in Banc. */
export function stageNote(answer: ExistingAnswer | null): Message | null {
  if (answer?.state !== 'known') {
    return null;
  }
  switch (answer.stage) {
    case 'importing':
    case 'choosing':
      return { key: 'existing.note.choosing' };
    case 'copying':
      return { key: 'existing.note.copying' };
    case 'partial':
      return { key: 'existing.note.partial' };
    default:
      return null;
  }
}
