import { expect, it } from 'vitest';

import { drawingAt, nearest, threadsOf, type Comment } from './comments';
import type { Drawing } from './drawing';

const drawing: Drawing = { strokes: [{ tool: 'pen', color: 'red', points: [[1, 1]] }] };
const other: Drawing = { strokes: [{ tool: 'pen', color: 'white', points: [[2, 2]] }] };
const comment = (id: number, more: Partial<Comment> = {}): Comment => ({
  id,
  version: 1,
  parent: null,
  team: false,
  name: 'Lou',
  text: 'a',
  frame: 0,
  drawing: null,
  at: 0,
  done: false,
  removable: false,
  ...more,
});

it('puts the comments of a version in the order of the video', () => {
  const all = [
    comment(1, { frame: 50 }),
    comment(2, { frame: 10 }),
    comment(3, { parent: 1, frame: 50 }),
    comment(4, { version: 2 }),
    comment(5, { frame: 10 }),
    comment(6, { parent: 1, frame: 50 }),
  ];
  const threads = threadsOf(all, 1);
  expect(threads.map((one) => one.id)).toEqual([2, 5, 1]);
  expect(threads[2]?.answers.map((one) => one.id)).toEqual([3, 6]);
  expect(threadsOf(all, 2).map((one) => one.id)).toEqual([4]);
  expect(threadsOf(all, 3)).toEqual([]);
});

it('shows a drawing on its own picture alone', () => {
  const threads = threadsOf(
    [comment(1, { frame: 100, drawing }), comment(2, { frame: 100, drawing: other }), comment(3)],
    1,
  );
  const at = (frame: number, open: number | null = null, playing = false) =>
    drawingAt(threads, open, frame, [25, 1], playing);
  expect(at(100)).toBe(drawing);
  expect(at(100, 2)).toBe(other);
  expect(at(100, 3)).toBe(drawing);
  expect(at(99)).toBeNull();
  expect(at(101)).toBeNull();
  expect(at(101, 1)).toBeNull();
  expect(at(0)).toBeNull();
  // Long enough to be seen.
  expect(at(112, 1, true)).toBe(drawing);
  expect(at(114, 1, true)).toBeNull();
  expect(at(99, 1, true)).toBeNull();
});

it('finds the comment of a mark', () => {
  const threads = threadsOf([comment(1, { frame: 10 }), comment(2, { frame: 90 })], 1);
  expect(nearest(threads, 40)?.id).toBe(1);
  expect(nearest(threads, 60)?.id).toBe(2);
  expect(nearest([], 60)).toBeNull();
});
