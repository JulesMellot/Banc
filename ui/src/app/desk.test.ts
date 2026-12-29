import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { Commands, Ingest, IngestAnswer, Plugged } from '../lib/agent';
import { CardDesk } from './desk.svelte';

vi.mock('@tauri-apps/api/event', () => ({ listen: () => Promise.resolve(() => undefined) }));

/** Until all that was started has ended. */
const settle = () => vi.advanceTimersByTimeAsync(0);
const plugged = (source: string, copied = false): Plugged => ({
  source: `/media/${source}`,
  name: source,
  copied,
});

function table(cards: Plugged[]) {
  /** The copies asked for, each ended by the test. */
  const copies: { source: string; end: (answer: IngestAnswer) => void }[] = [];
  const run = (source: string) =>
    new Promise<IngestAnswer>((end) => void copies.push({ source, end }));
  const chooseSource = vi.fn(() => Promise.resolve<string | null>(null));
  const checkCards = vi.fn(() => Promise.resolve<Ingest[]>([]));
  const onSafe = vi.fn();
  const onPublished = vi.fn();
  const banc = {
    pluggedCards: () => Promise.resolve(cards),
    shootCard: (_: string, source: string) => run(source),
    copyCard: (_: string, card: { source: string }) => run(card.source),
    chooseSource,
    checkCards,
  } as unknown as Commands;
  const desk = new CardDesk(banc, 'Film', {
    shown: () => true,
    withDisk: (then) => then(),
    onSort: () => undefined,
    onPublished,
    onSafe,
  });
  return { desk, copies, chooseSource, checkCards, onSafe, onPublished };
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal('document', { visibilityState: 'visible', hasFocus: () => true });
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe('the cards that are plugged in', () => {
  it('are copied one after the other', async () => {
    const { desk, copies, onPublished } = table([plugged('A'), plugged('B')]);
    void desk.start();
    await settle();
    expect(copies.map((one) => one.source)).toEqual(['/media/A']);
    expect([desk.current, desk.queue.map((one) => one.name)]).toEqual(['A', ['B']]);
    copies[0]!.end({ stopped: false, folder: 'x' });
    await settle();
    expect(copies.map((one) => one.source)).toEqual(['/media/A', '/media/B']);
    expect(onPublished).toHaveBeenCalledTimes(1);
    copies[1]!.end({ stopped: false, folder: 'y' });
    await settle();
    expect([desk.copying, desk.queue.length]).toEqual([false, 0]);
  });

  it('are never asked for twice', async () => {
    const { desk, copies, chooseSource } = table([plugged('A'), plugged('B')]);
    void desk.start();
    await settle();
    // Again before the first one has a report, then the same ones by hand.
    void desk.start();
    await settle();
    for (const source of ['/media/A', '/media/B']) {
      chooseSource.mockResolvedValueOnce(source);
      await desk.choose();
    }
    expect([copies.length, desk.queue.map((one) => one.name)]).toEqual([1, ['B']]);
  });

  it('wait for the answer to a question', async () => {
    const { desk, copies } = table([plugged('A'), plugged('B')]);
    void desk.start();
    await settle();
    copies[0]!.end({ question: { source: '/media/A' } } as IngestAnswer);
    await settle();
    expect([copies.length, desk.question?.source]).toEqual([1, '/media/A']);
    desk.copyAs({ source: '/media/A', day: 1, camera: 'A' }, false);
    await settle();
    copies[1]!.end({ stopped: false });
    await settle();
    expect(copies.map((one) => one.source)).toEqual(['/media/A', '/media/A', '/media/B']);
  });

  it('wait for a person after a copy that stopped', async () => {
    const { desk, copies } = table([plugged('A'), plugged('B')]);
    void desk.start();
    await settle();
    copies[0]!.end({ stopped: true });
    await settle();
    expect([copies.length, desk.halted]).toEqual([1, true]);
    desk.goOn();
    await settle();
    expect(copies).toHaveLength(2);
  });

  it('are not copied twice, and a folder is asked for when there is none', async () => {
    const known = table([plugged('A', true)]);
    await known.desk.start();
    expect([known.desk.known.length, known.copies.length]).toEqual([1, 0]);
    expect(known.chooseSource).not.toHaveBeenCalled();
    const none = table([]);
    await none.desk.start();
    expect(none.chooseSource).toHaveBeenCalledTimes(1);
  });
});

describe('the cards that were copied', () => {
  const card = (state: Ingest['state']) =>
    ({ state, folder: 'x', source: '/media/A', files: 1 }) as Ingest;

  it('are told safe once', async () => {
    const { desk, checkCards, onSafe } = table([]);
    for (const state of ['waiting', 'safe', 'safe'] as const) {
      checkCards.mockResolvedValueOnce([card(state)]);
      await desk.look();
    }
    expect(onSafe).toHaveBeenCalledTimes(1);
  });

  it('are not shown any more when nobody can tell', async () => {
    const { desk, checkCards } = table([]);
    checkCards.mockResolvedValueOnce([card('safe')]);
    await desk.look();
    expect(desk.cards).toHaveLength(1);
    checkCards.mockRejectedValueOnce(new Error('silent'));
    await desk.look();
    expect([desk.cards.length, desk.lost]).toEqual([0, true]);
  });
});
