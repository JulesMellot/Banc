import { describe, expect, it } from 'vitest';

import source from './language.ts?raw';
import en from './i18n/en.json';
import fr from './i18n/fr.json';
import { homeText } from './i18n/home';
import { PLACEHOLDER } from './i18n/index';
import { languageOf } from './language';

describe('the language of the home page', () => {
  it.each([
    [null, ['fr-FR', 'en'], 'fr'],
    [null, ['en-GB', 'fr'], 'en'],
    // The first one that the page has.
    [null, ['de-DE', 'fr-CH', 'en'], 'fr'],
    [null, ['de'], 'en'],
    [null, [], 'en'],
    // The choice wins, unless it is not one.
    ['en', ['fr'], 'en'],
    ['fr', ['en'], 'fr'],
    ['xx', ['fr'], 'fr'],
  ])('kept %s, browser %j: %s', (kept, preferred, language) => {
    expect(languageOf(kept, preferred)).toBe(language);
  });

  it('is the only thing kept', () => {
    expect(source.match(/setItem\([^)]*\)/g)).toEqual(['setItem(KEY, language)']);
  });
});

describe('the texts of the home page', () => {
  const french: Record<string, string> = Object.fromEntries(
    Object.entries(fr).filter(([key]) => key.startsWith('site.')),
  );
  const english: Record<string, string> = en;

  it('are the same in both languages', () => {
    expect(Object.keys(english)).toEqual(Object.keys(french));
    const values = (text: string) => [...text.matchAll(PLACEHOLDER)].map((found) => found[1]);
    for (const [key, text] of Object.entries(french)) {
      expect(english[key]!.trim(), key).not.toBe('');
      expect(values(english[key]!), key).toEqual(values(text));
    }
  });

  it('are written as each language does', () => {
    expect(homeText('fr')('site.clock', { h: 9, m: '05' })).toBe('9 h 05');
    expect(homeText('en')('site.clock', { h: 9, m: '05' })).toBe('9:05');
    expect(homeText('fr')('site.day_note')).toContain('plein\u00a0:');
  });

  // The drawing of the window says what the window says.
  it('are those of the window', () => {
    expect([
      fr['site.window.open'],
      fr['site.window.track.proxy'],
      fr['site.window.track.original'],
      fr['site.window.track.sound'],
      fr['site.window.line.syncing'],
      fr['site.window.line.waiting'],
      fr['site.window.line.safe'],
      fr['site.window.line.rendered'],
    ]).toEqual([
      fr['open.action'],
      fr['media.track.proxy'],
      fr['media.track.original'],
      fr['media.track.sound'],
      fr['projects.syncing'],
      fr['ingest.answer.waiting'],
      fr['ingest.answer.safe'],
      fr['notice.render_done'],
    ]);
  });
});
