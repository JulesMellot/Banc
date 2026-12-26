import { describe, expect, it } from 'vitest';

import type { Ingest } from './agent';
import { cardAnswer, cardDays, cardDetail, cardName } from './cards';
import { t } from './i18n';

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
