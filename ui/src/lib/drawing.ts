// What someone draws on the picture. The same limits as
// `banc_proto::review`, which the server checks.

export const TOOLS = ['pen', 'arrow', 'rect'] as const;
export const INKS = ['red', 'yellow', 'green', 'white'] as const;
export type Tool = (typeof TOOLS)[number];
export type Ink = (typeof INKS)[number];
/** Across, then down, from 0 to SIDE whatever the size on the screen. */
export type Point = [number, number];

export interface Stroke {
  tool: Tool;
  color: Ink;
  points: Point[];
}
export interface Drawing {
  strokes: Stroke[];
}

export const SIDE = 10_000;
/** On the same scale, relative to the width. */
export const THICKNESS = 40;
const MOST_STROKES = 40;
const MOST_POINTS = 2_000;
/** Closer to the last one, a point of the pen says nothing. */
const STEP = 25;

/** `x` and `y` from 0 to 1. A pointer that leaves the picture stays on its
    edge. */
export function pointAt(x: number, y: number): Point {
  const place = (part: number) => Math.round(Math.min(Math.max(part, 0), 1) * SIDE);
  return [place(x), place(y)];
}

const countOf = (strokes: Stroke[]) => strokes.reduce((all, one) => all + one.points.length, 0);

export const hasRoom = (strokes: Stroke[]): boolean =>
  strokes.length < MOST_STROKES && countOf(strokes) + 2 <= MOST_POINTS;

/** The stroke under the pointer, once it has moved there. `others`: the
    strokes that are done. */
export function moved(stroke: Stroke, to: Point, others: Stroke[]): Stroke {
  const [first, last] = [stroke.points[0], stroke.points.at(-1)];
  if (!first || !last) return { ...stroke, points: [to] };
  if (stroke.tool !== 'pen') return { ...stroke, points: [first, to] };
  const near = Math.hypot(to[0] - last[0], to[1] - last[1]) < STEP;
  const full = countOf(others) + stroke.points.length >= MOST_POINTS;
  return near || full ? stroke : { ...stroke, points: [...stroke.points, to] };
}

/** A click with the arrow or the rectangle draws nothing. */
export function isDrawn({ tool, points: [from, to] }: Stroke): boolean {
  if (tool === 'pen') return from !== undefined;
  return !!from && !!to && Math.hypot(to[0] - from[0], to[1] - from[1]) >= STEP * 2;
}

/** The `d` of an SVG path, in the pixels of the picture. Only numbers go in. */
export function pathOf({ tool, points }: Stroke, width: number, height: number): string {
  const at = ([x, y]: Point): [number, number] => [(x / SIDE) * width, (y / SIDE) * height];
  const text = ([x, y]: [number, number]) => `${x.toFixed(1)} ${y.toFixed(1)}`;
  const places = points.map(at);
  const [from, to] = places;
  if (!from) return '';
  if (tool === 'pen') {
    // One point alone is a dot: a line of no length, with round ends.
    return `M${text(from)}L${places
      .slice(places.length > 1 ? 1 : 0)
      .map(text)
      .join(' ')}`;
  }
  if (!to) return '';
  if (tool === 'rect') {
    return `M${text(from)}L${text([to[0], from[1]])} ${text(to)} ${text([from[0], to[1]])}Z`;
  }
  const angle = Math.atan2(to[1] - from[1], to[0] - from[0]);
  const length = Math.hypot(to[0] - from[0], to[1] - from[1]);
  const head = Math.min((width * THICKNESS * 6) / SIDE, length / 2);
  const side = (turn: number): [number, number] => [
    to[0] - head * Math.cos(angle + turn),
    to[1] - head * Math.sin(angle + turn),
  ];
  return `M${text(from)}L${text(to)}M${text(side(0.5))}L${text(to)} ${text(side(-0.5))}`;
}
