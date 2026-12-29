import { describe, expect, it } from 'vitest';

import { hasRoom, isDrawn, moved, pathOf, pointAt, type Point, type Stroke } from './drawing';

const stroke = (more: Partial<Stroke> = {}): Stroke => ({
  tool: 'pen',
  color: 'red',
  points: [[0, 0]],
  ...more,
});

describe('a drawing', () => {
  it('has places relative to the picture, and never outside of it', () => {
    expect(pointAt(0.5, 0.25)).toEqual([5000, 2500]);
    expect(pointAt(-1, 2)).toEqual([0, 10000]);
    expect(pointAt(0.33333, 1)).toEqual([3333, 10000]);
  });

  it('follows the pen, without the points that add nothing', () => {
    let one = stroke();
    for (const to of [
      [10, 0],
      [100, 0],
      [110, 5],
      [200, 0],
    ] as Point[])
      one = moved(one, to, []);
    expect(one.points).toEqual([
      [0, 0],
      [100, 0],
      [200, 0],
    ]);
  });

  it('gives an arrow and a rectangle two points', () => {
    for (const tool of ['arrow', 'rect'] as const) {
      let one = stroke({ tool });
      expect(isDrawn(one)).toBe(false);
      one = moved(moved(one, [500, 500], []), [900, 100], []);
      expect(one.points).toEqual([
        [0, 0],
        [900, 100],
      ]);
      expect(isDrawn(one)).toBe(true);
      expect(isDrawn(moved(one, [10, 0], []))).toBe(false);
    }
  });

  it('stays within what the server takes', () => {
    const long = stroke({ points: Array.from({ length: 1999 }, (_, i): Point => [i, 0]) });
    expect(hasRoom([long])).toBe(false);
    expect(hasRoom(Array.from({ length: 39 }, () => stroke()))).toBe(true);
    expect(hasRoom(Array.from({ length: 40 }, () => stroke()))).toBe(false);
    const next = moved(stroke(), [5000, 5000], [long]);
    expect(next.points).toHaveLength(1);
  });

  it('becomes a path of numbers', () => {
    expect(pathOf(stroke({ points: [[5000, 5000]] }), 200, 100)).toBe('M100.0 50.0L100.0 50.0');
    const points: Point[] = [
      [0, 0],
      [10000, 10000],
    ];
    expect(pathOf(stroke({ points }), 200, 100)).toBe('M0.0 0.0L200.0 100.0');
    expect(pathOf(stroke({ tool: 'rect', points }), 200, 100)).toBe(
      'M0.0 0.0L200.0 0.0 200.0 100.0 0.0 100.0Z',
    );
    expect(pathOf(stroke({ tool: 'arrow', points }), 200, 100)).toMatch(
      /^M0\.0 0\.0L200\.0 100\.0M[\d. ]+L200\.0 100\.0 [\d. ]+$/,
    );
    expect(pathOf(stroke({ points: [] }), 200, 100)).toBe('');
  });
});
