// The contrast of the tokens of styles.css, in both themes (WCAG 2, AA).
import { describe, expect, it } from 'vitest';

import css from '../styles.css?raw';

/** Linear sRGB of `oklch(l c h)`. */
function linear(l: number, c: number, h: number): number[] {
  const angle = (h * Math.PI) / 180;
  const [a, b] = [c * Math.cos(angle), c * Math.sin(angle)];
  const long = (l + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const medium = (l - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const short = (l - 0.0894841775 * a - 1.291485548 * b) ** 3;
  return [
    4.0767416621 * long - 3.3077115913 * medium + 0.2309699292 * short,
    -1.2684380046 * long + 2.6097574011 * medium - 0.3413193965 * short,
    -0.0041960863 * long - 0.7034186147 * medium + 1.707614701 * short,
  ].map((value) => Math.min(1, Math.max(0, value)));
}

function tokens(selector: string): Map<string, number> {
  const block = css.slice(css.indexOf(`${selector} {`));
  const colors = block
    .slice(0, block.indexOf('}'))
    .matchAll(/--([\w-]+): oklch\(([\d.]+) ([\d.]+) ([\d.]+)\)/g);
  return new Map(
    [...colors].map(([, name, l, c, h]) => {
      const [red, green, blue] = linear(Number(l), Number(c), Number(h));
      return [name!, 0.2126 * red! + 0.7152 * green! + 0.0722 * blue!];
    }),
  );
}

describe.each([
  ['light', ':root'],
  ['dark', "[data-theme='dark']"],
])('the %s theme', (_, selector) => {
  const theme = tokens(selector);
  const contrast = (one: string, two: string) => {
    const [low, high] = [theme.get(one)!, theme.get(two)!].sort((a, b) => a - b);
    return (high! + 0.05) / (low! + 0.05);
  };

  it('can be read on every surface', () => {
    for (const surface of ['bg', 'side', 'raised']) {
      for (const text of ['fg', 'muted', 'ok', 'warn', 'bad']) {
        expect(contrast(text, surface), `${text} on ${surface}`).toBeGreaterThanOrEqual(4.5);
      }
    }
    for (const accent of ['accent', 'accent-over']) {
      expect(contrast('on-accent', accent), accent).toBeGreaterThanOrEqual(4.5);
    }
    expect(contrast('on-clip', 'clip-a')).toBeGreaterThanOrEqual(4.5);
    // The number on the drawing of a card that may be formatted.
    expect(contrast('bg', 'ok')).toBeGreaterThanOrEqual(4.5);
  });

  it('shows its fields, its blocks and its focus', () => {
    expect(contrast('edge', 'bg')).toBeGreaterThanOrEqual(3);
    for (const shape of ['clip-a', 'clip-b', 'accent']) {
      expect(contrast(shape, 'bg'), shape).toBeGreaterThanOrEqual(3);
    }
  });
});
