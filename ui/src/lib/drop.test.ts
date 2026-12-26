import { describe, expect, it } from 'vitest';

import type { Brought, DropGroup, DropPlan } from './agent';
import { canStart, doubts, dropEnd, groupName, isBlocked, isChoice, leftOut, wish } from './drop';
import { t } from './i18n';

const group = (more: Partial<DropGroup> = {}): DropGroup => ({
  kind: 'card',
  name: 'A001',
  source: '/media/A001',
  files: 3,
  bytes: 9,
  names: [],
  guess: null,
  day_from: 'name',
  camera_known: true,
  may_go: ['rushes', 'nowhere'],
  choice: { goes: 'rushes', day: 2, camera: 'A' },
  destination: { folder: 'Rushes/D02/CamA/Carte01', again: false },
  folders: [],
  folders_total: 0,
  already: 0,
  renamed: 0,
  problems: [],
  problems_total: 0,
  error: null,
  ...more,
});
const plan = (more: Partial<DropPlan> = {}): DropPlan => ({
  mark: 'm',
  groups: [group()],
  left_out: [],
  left_out_total: 0,
  files: 3,
  bytes: 9,
  needed: 9,
  available: 100,
  fits: true,
  ...more,
});
const brought = (more: Partial<Brought> = {}): Brought => ({
  cards: [],
  assets: { copied: 1, already: 0, renamed: [], failed: [] },
  failed_total: 0,
  renamed_total: 0,
  publish_error: null,
  complete: true,
  ...more,
});
const keys = (one: DropGroup) => doubts(one).map((doubt) => doubt.key);
const ends = (one: Brought) => dropEnd(one).map(({ text }) => t(text.key, text.values));

describe('the plan of dropped files', () => {
  it('names a card by its folder, and other files by their kind', () => {
    expect(groupName(group())).toBe('Carte «\u00a0A001\u00a0»');
    expect(groupName(group({ kind: 'sound', name: 'Sons du jour' }))).toBe('Sons');
    expect(groupName(group({ kind: 'rushes', name: null }))).toBe('Rushes');
  });

  it('says what it guesses, and asks what it does not know', () => {
    expect(keys(group())).toEqual([]);
    expect(keys(group({ kind: 'rushes', guess: 'format' }))).toEqual(['drop.guess.format']);
    const media = { goes: 'media', day: 1, camera: 'A' } as const;
    expect(keys(group({ kind: 'video', choice: media, camera_known: false }))).toEqual([
      'drop.ask.video',
    ]);
    expect(keys(group({ kind: 'other', choice: { ...media, goes: 'nowhere' } }))).toEqual([
      'drop.ask.other',
    ]);
  });

  it('says that the names of the folders gave the kind of sound', () => {
    const audio = { goes: 'audio', day: 1, camera: 'A' } as const;
    const sounds = group({ kind: 'sound', choice: audio, by_name: true });
    expect(keys(sounds)).toEqual(['drop.guess.sounds']);
    expect(keys({ ...sounds, choice: { ...audio, goes: 'nowhere' } })).toEqual([]);
  });

  it('asks to check a day or a camera that no name gives', () => {
    expect(keys(group({ day_from: 'dates' }))).toEqual(['drop.doubt.day']);
    expect(keys(group({ camera_known: false }))).toEqual(['drop.doubt.camera']);
    expect(keys(group({ day_from: 'nothing', camera_known: false }))).toEqual(['drop.doubt.both']);
    const again = { folder: 'Rushes/D02/CamA/Carte01', again: true };
    expect(keys(group({ day_from: 'nothing', destination: again }))).toEqual([]);
  });

  it('starts only with room, files, and a day and a camera that can be folders', () => {
    const good = [group().choice];
    expect(canStart(plan(), good)).toBe(true);
    expect(canStart(plan({ fits: false }), good)).toBe(false);
    expect(canStart(plan({ files: 0 }), good)).toBe(false);
    for (const wrong of [{ camera: '' }, { camera: 'A/B' }, { camera: 'é' }, { day: 0 }]) {
      expect(isChoice({ ...group().choice, ...wrong })).toBe(false);
    }
    // An emptied number field.
    expect(isChoice({ ...group().choice, day: null as unknown as number })).toBe(false);
    expect(isChoice({ goes: 'audio', day: 0, camera: '' })).toBe(true);
  });

  it('shows a problem only for what would be copied', () => {
    const wrong = group({ problems_total: 1 });
    expect(isBlocked(wrong)).toBe(true);
    expect(isBlocked({ ...wrong, choice: { ...wrong.choice, goes: 'nowhere' } })).toBe(false);
    expect(isBlocked(group())).toBe(false);
  });

  it('names what stays out, by reason, even a new one', () => {
    const left_out = [
      { path: 'a', reason: 'hidden' },
      { path: 'b', reason: 'link' },
      { path: 'c', reason: 'hidden' },
      { path: 'd', reason: 'from_later' },
    ];
    expect(leftOut(plan({ left_out }))).toEqual([
      { key: 'drop.left.hidden', names: ['a', 'c'] },
      { key: 'drop.left.link', names: ['b'] },
      { key: 'drop.left.unreadable', names: ['d'] },
    ]);
  });

  it('sends back the plan that was shown', () => {
    expect(wish(['/a'])).toEqual({ sources: ['/a'], choices: [], mark: null });
    expect(wish(['/a'], plan(), [group().choice])).toEqual({
      sources: ['/a'],
      choices: [group().choice],
      mark: 'm',
    });
  });
});

describe('the end of a copy', () => {
  it('says that all is there only when it is', () => {
    expect(ends(brought())).toEqual([t('drop.done')]);
    expect(ends(brought({ publish_error: 'offline' }))).toEqual([t('drop.done_here')]);
    expect(ends(brought({ complete: false }))).toEqual([t('drop.partly')]);
  });

  it('names the card that was not copied, and why', () => {
    const cards: Brought['cards'] = [
      { group: 0, name: 'A001', ended: 'copied', code: null },
      { group: 1, name: 'B001', ended: 'refused', code: null },
      { group: 2, name: null, ended: 'stopped', code: 'ingest_source' },
    ];
    const [first, second, third] = ends(brought({ cards }));
    expect(first).toBe(t('drop.partly'));
    expect(second).toBe("«\u00a0B001\u00a0» n'a pas été copié.");
    expect(third).toContain(t('error.ingest_source'));
  });

  it('never speaks of formatting by itself', () => {
    expect(ends(brought()).join(' ')).not.toMatch(/formate/);
  });
});
