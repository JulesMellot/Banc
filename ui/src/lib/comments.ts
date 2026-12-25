// What is said of a video: which comments go together, where they stand on the
// bar, and which drawing is on the picture.
import type { Drawing } from './drawing';
import type { Rate } from './frames';

export interface Comment {
  id: number;
  version: number;
  /** The comment it answers. */
  parent: number | null;
  team: boolean;
  /** Empty for someone of the team, unless the team reads. */
  name: string;
  text: string;
  frame: number;
  drawing: Drawing | null;
  at: number;
  done: boolean;
  removable: boolean;
}

export interface NewComment {
  version: number;
  frame: number;
  text: string;
  name?: string;
  parent?: number;
  drawing?: Drawing;
}

export interface Thread extends Comment {
  answers: Comment[];
}

export const LONGEST_TEXT = 2000;
export const LONGEST_NAME = 60;

/** The comments of one version, in the order of the video. */
export function threadsOf(comments: Comment[], version: number): Thread[] {
  return comments
    .filter((one) => one.version === version && one.parent === null)
    .map((one) => ({ ...one, answers: comments.filter((other) => other.parent === one.id) }))
    .sort((a, b) => a.frame - b.frame || a.id - b.id);
}

/** A drawing is on the picture it was made on. While the video plays, it stays
    for half a second: one frame alone would not be seen. */
export function drawingAt(
  threads: Thread[],
  open: number | null,
  frame: number,
  rate: Rate,
  playing: boolean,
): Drawing | null {
  const stay = playing ? Math.round(rate[0] / rate[1] / 2) : 0;
  const here = threads.filter(
    (one) => one.drawing && frame >= one.frame && frame <= one.frame + stay,
  );
  const chosen = here.find((one) => one.id === open) ?? (playing ? here.at(-1) : here[0]);
  return chosen?.drawing ?? null;
}

/** A click on a mark of the bar opens the comment nearest to it. */
export function nearest(threads: Thread[], frame: number): Thread | null {
  const far = (one: Thread) => Math.abs(one.frame - frame);
  return threads.reduce<Thread | null>(
    (best, one) => (best === null || far(one) < far(best) ? one : best),
    null,
  );
}
