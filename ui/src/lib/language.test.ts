import { describe, expect, it } from 'vitest';

import source from './language.ts?raw';
import { LANGUAGES, languageOf } from './language';
import fr from './i18n/fr.json';
import { homeText } from './i18n/home';
import { PLACEHOLDER, messages, format, unbroken } from './i18n/index';

describe('language selection', () => {
  it.each([
    [null, ['fr-FR', 'en'], 'fr'],
    [null, ['en-GB', 'fr'], 'en'],
    // The first one that the page has.
    [null, ['de-DE', 'fr-CH', 'en'], 'fr'],
    [null, ['de'], 'en'],
    [null, [], 'en'],
    [null, ['fr-CA'], 'fr'],
    ['en-GB', ['fr'], 'en'],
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

describe('all catalogues', () => {
  it.each(LANGUAGES)('checks every key and placeholder in %s', (language) => {
    const texts: Record<string, string> = messages(language);
    expect(Object.keys(texts).sort()).toEqual(Object.keys(fr).sort());
    const values = (text: string) =>
      [...text.matchAll(PLACEHOLDER)]
        .map(([, name, one]) => name + (one === undefined ? '' : '|'))
        .sort();
    for (const [key, text] of Object.entries(fr)) {
      const translated = texts[key]!;
      expect(translated.trim(), key).not.toBe('');
      expect(values(translated), key).toEqual(values(text));
      expect(translated.replace(PLACEHOLDER, ''), key).not.toMatch(/[{}]/);
    }
  });
  it('counts zero and spaces punctuation by language', () => {
    expect([0, 1, 2].map((n) => format('{n|file|files}', { n }, 'en'))).toEqual([
      'files',
      'file',
      'files',
    ]);
    expect(unbroken('a : b', 'en')).toBe('a : b');
  });

  it('are written as each language does', () => {
    expect(homeText('fr')('site.clock', { h: 9, m: '05' })).toBe('9 h 05');
    expect(homeText('en')('site.clock', { h: 9, m: '05' })).toBe('9:05');
    expect(homeText('fr')('site.day_note')).toContain('plein\u00a0:');
  });

  // The drawing of the window says what the window says.
  it.each(LANGUAGES)('match the window in %s', (language) => {
    const fr = messages(language);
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
