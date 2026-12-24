import { describe, expect, it } from 'vitest';

import fr from './fr.json';
import { PLACEHOLDER } from './index';

// The guides quote the interface: bold is kept for its exact texts. A quote
// may be cut with an ellipsis, and carry a value in place of a placeholder.

const ROOT = '../../../../';
const guides = import.meta.glob<string>('../../../../docs/guides/*.md', {
  query: '?raw',
  import: 'default',
  eager: true,
});
const linked = import.meta.glob<string>('../../../../packaging/*/README.md', {
  query: '?raw',
  import: 'default',
  eager: true,
});
const pictures = Object.keys(import.meta.glob('../../../../docs/guides/images/*'));

const texts: string[] = Object.values(fr);
const escape = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
const patterns = texts.map(
  (text) =>
    new RegExp(`^${text.replace(PLACEHOLDER, '\u0000').split('\u0000').map(escape).join('.+')}$`),
);

function isOnScreen(quote: string): boolean {
  if (texts.includes(quote)) return true;
  if (quote.endsWith('…')) {
    const start = quote.slice(0, -1);
    return start.length >= 8 && texts.some((text) => text.startsWith(start));
  }
  // Without a word of its own, a text such as "{a} {b}" matches anything.
  return texts.some(
    (text, i) => /\p{L}{4}/u.test(text.replace(PLACEHOLDER, '')) && patterns[i]?.test(quote),
  );
}

/** The anchor GitHub gives to a title. */
const anchor = (title: string) =>
  title
    .toLowerCase()
    .replace(/[^\p{L}\p{N}\s_-]/gu, '')
    .replace(/\s/g, '-');
const anchors = (page: string) => [...page.matchAll(/^#+ (.+)$/gm)].map((m) => anchor(m[1] ?? ''));

/** From `docs/guides/` to the key of the glob above. */
function resolve(target: string): string {
  const path = ['docs', 'guides'];
  for (const part of target.split('/')) {
    if (part === '..') path.pop();
    else path.push(part);
  }
  return ROOT + path.join('/');
}

describe.each(Object.entries(guides))('%s', (path, page) => {
  it('quotes texts of the interface', () => {
    const quotes = [...page.matchAll(/\*\*(.+?)\*\*/g)].map((m) => m[1] ?? '');
    expect(quotes.length).toBeGreaterThan(20);
    expect(quotes.filter((quote) => !isOnScreen(quote))).toEqual([]);
  });

  it('has no broken link and no missing picture', () => {
    const pages: Record<string, string> = { ...guides, ...linked };
    const links = [...page.matchAll(/\]\(([^)]+)\)/g)].map((m) => m[1] ?? '');
    const broken = links.filter((link) => {
      if (link.startsWith('https://')) return false;
      const [file = '', title] = link.split('#');
      const target = file === '' ? path : resolve(file);
      if (pictures.includes(target)) return false;
      const text = pages[target];
      return text === undefined || (title !== undefined && !anchors(text).includes(title));
    });
    expect(broken).toEqual([]);
  });

  it('shows its pictures', () => {
    const shown = [
      ...Object.values(guides)
        .join('\n')
        .matchAll(/\]\((images\/[^)]+)\)/g),
    ];
    expect(shown.map((m) => resolve(m[1] ?? '')).sort()).toEqual([...pictures].sort());
  });
});
