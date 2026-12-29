import { describe, expect, it } from 'vitest';

import type { Ingest } from './agent';
import {
  cardAnswer,
  cardDays,
  cardDetail,
  cardName,
  cardSteps,
  heldBack,
  mayMove,
  questionText,
} from './cards';
import { useLanguage } from './i18n/current.svelte';
import { messages, t } from './i18n';

const card = (more: Partial<Ingest> = {}): Ingest => ({
  state: 'waiting',
  started_at: 100,
  source: '/media/A001',
  day: 3,
  camera: 'A',
  folder: 'Rushes/D03/CamA/Carte02',
  files: 10,
  bytes: 5,
  copied: 10,
  published: 10,
  at_depot: 9,
  confirmed_at: null,
  stopped: null,
  changed: [],
  changed_total: 0,
  left_out: [],
  left_out_total: 0,
  ...more,
});
const said = (state: Ingest['state'] | 'new_state') => {
  const { text, level } = cardAnswer(card({ state: state as Ingest['state'] }), null);
  return { text: t(text.key, text.values), level };
};

describe('may the card be formatted', () => {
  it('only gives permission in English for a safe card', () => {
    useLanguage('en');
    try {
      expect(said('safe')).toEqual({ text: 'You can format it', level: 'ok' });
      for (const [key, value] of Object.entries(messages('en'))) {
        if (key.startsWith('ingest.answer.') && key !== 'ingest.answer.safe')
          expect(value, key).toMatch(/^Do not format it/);
      }
      for (const state of [
        'copying',
        'interrupted',
        'stopped',
        'changed',
        'waiting',
        'freed',
        'new_state',
      ] as const)
        expect(said(state).text).toMatch(/^Do not format it/);
    } finally {
      useLanguage('fr');
    }
  });
  it('only once the agent has proven two copies', () => {
    expect(said('safe')).toEqual({ text: 'Vous pouvez la formater', level: 'ok' });
    const others = [
      'copying',
      'interrupted',
      'stopped',
      'changed',
      'waiting',
      'freed',
      'new_state',
    ] as const;
    for (const state of others) {
      const answer = said(state);
      expect(answer.text).toMatch(/^Ne formatez pas/);
      expect(answer.level).not.toBe('ok');
    }
    // Every file counted at the NAS is not the proof itself.
    expect(cardAnswer(card({ at_depot: 10 }), null).level).toBe('warn');
  });

  it('says nothing of formatting for rushes that are no whole card', () => {
    const states = [
      'copying',
      'interrupted',
      'stopped',
      'changed',
      'waiting',
      'safe',
      'freed',
    ] as const;
    for (const state of states) {
      const loose = card({ state, loose: true });
      const { text } = cardAnswer(loose, null);
      const detail = cardDetail(loose);
      const all = [text, ...(detail ? [detail] : [])].map((one) => t(one.key, one.values));
      expect(all.join(' ')).not.toMatch(/formate|carte/i);
    }
    expect(cardAnswer(card({ loose: true, state: 'safe' }), null).level).toBe('ok');
    const sending = { project: 'Film', step: 'publish' as const };
    const progress = { ...sending, progress: { done: 1, total: 2, path: 'x' } };
    const text = cardAnswer(card({ loose: true, state: 'copying' }), progress).text;
    expect(t(text.key, text.values)).toBe('Envoi en cours');
  });

  it('follows the copy, from its program or from its journal', () => {
    const copying = card({ state: 'copying', copied: 6 });
    expect(cardAnswer(copying, null).percent).toBe(60);
    const progress = { done: 1, total: 10, path: 'x' };
    const copy = { project: 'Film', step: 'copy' as const, progress: { ...progress, percent: 62 } };
    expect(cardAnswer(copying, copy).percent).toBe(62);
    const send = cardAnswer(copying, { project: 'Film', step: 'publish', progress });
    expect(t(send.text.key, send.text.values)).toMatch(/^Ne formatez pas/);
    expect(cardAnswer(card({ state: 'copying', files: 0, copied: 0 }), null).percent).toBe(0);
  });

  it('says why', () => {
    const stopped = cardDetail(
      card({
        state: 'stopped',
        copied: 1,
        stopped: { code: 'ingest_source', path: '', message: '' },
      }),
    );
    expect(t(stopped!.key, stopped!.values)).toMatch(
      /1 fichier copié sur 10\. Banc n'a pas pu lire/,
    );
    expect(cardDetail(card({ state: 'copying' }))).toBeNull();
  });
});

describe('the cards', () => {
  it('have the name of their folder', () => {
    expect(cardName(card()).values).toEqual({ camera: 'A', card: '02' });
    expect(cardName(card({ folder: '01_RUSHES/D03/CAM_A/CARD_04' })).values).toEqual({
      camera: 'A',
      card: '04',
    });
    expect(cardName(card({ folder: 'Rushes/D03/CamA' })).key).toBe('ingest.name_only');
  });

  it('are gathered by day, the latest first', () => {
    const days = cardDays([
      card({ day: 2, started_at: 5 }),
      card({ day: 3, started_at: 7 }),
      card({ day: 2, started_at: 9 }),
    ]);
    expect(days.map(({ day, cards }) => [day, cards.map((one) => one.started_at)])).toEqual([
      [2, [9, 5]],
      [3, [7]],
    ]);
  });
});

describe('a card on a shoot', () => {
  const steps = (more: Partial<Ingest>) =>
    cardSteps(card(more)).map((step) => t(step.key, step.values).replace(/\s/g, ' '));

  it('tells the proxies apart from the rushes', () => {
    const proxies = { files: 4, published: 4, at_depot: 4 };
    expect(steps({ at_depot: 6, proxies })).toEqual([
      'Proxys au NAS',
      'Rushes : 2 fichiers sur 6 au NAS',
    ]);
    expect(steps({ at_depot: 1, proxies: { ...proxies, at_depot: 1 } })[0]).toBe(
      'Proxys : 1 sur 4 au NAS',
    );
    expect(steps({ state: 'safe', proxies })).toEqual([]);
    expect(steps({})).toEqual([]);
    expect(steps({ files: 4, proxies })).toEqual(['Proxys au NAS']);
  });

  it('counts the rushes held back over all the cards, and never allows to format', () => {
    const waits = card({ held: 3, held_bytes: 2_000_000_000 });
    const text = heldBack([waits, card(), card({ held: 1, held_bytes: 0 })])!;
    expect(t(text.key, text.values)).toMatch(
      /^Pas\senvoyés\s:\s4\sfichiers\sde\srushes\sattendent/,
    );
    expect(heldBack([card()])).toBeNull();
    const answer = cardAnswer(waits, null);
    expect(t(answer.text.key)).toMatch(/^Ne formatez pas/);
    expect(answer.level).toBe('warn');
    const loose = cardAnswer({ ...waits, loose: true }, null);
    expect(t(loose.text.key)).not.toMatch(/format/);
  });

  it('changes place only while the team has nothing', () => {
    expect(mayMove(card({ published: 0 }))).toBe(true);
    expect(mayMove(card({ published: 1 }))).toBe(false);
    expect(mayMove(card({ published: 0, state: 'copying' }))).toBe(false);
    expect(mayMove(card({ published: 0, state: 'freed' }))).toBe(false);
  });

  it('asks only what is not known', () => {
    const asked = {
      source: '/card',
      files: 2,
      bytes: 5,
      is_card: true,
      day: 1,
      day_known: true,
      camera: 'A',
      camera_known: false,
    };
    expect(questionText(asked).key).toBe('ingest.ask.camera');
    expect(questionText({ ...asked, day_known: false }).key).toBe('ingest.ask.both');
    expect(questionText({ ...asked, camera_known: true, day_known: false }).key).toBe(
      'ingest.ask.day',
    );
    expect(questionText({ ...asked, is_card: false }).key).toBe('ingest.ask.whole');
  });
});
