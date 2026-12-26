// The cards of a camera: one plain answer each, may it be formatted or not.
import type { Ingest, IngestProgress, Message } from './agent';
import { cardNumber } from './folders';
import { reasonText } from './format';
import type { MessageKey } from './i18n';

export function cardName(card: Pick<Ingest, 'camera' | 'folder'>): Message {
  const number = cardNumber(card.folder);
  return number === null
    ? { key: 'ingest.name_only', values: { camera: card.camera } }
    : { key: 'ingest.name', values: { camera: card.camera, card: number } };
}

export interface Answer {
  text: Message;
  /** `ok` only for a card that two verified copies replace. */
  level: 'ok' | 'warn' | 'bad';
  /** Of the copy, while it goes on. */
  percent: number | null;
}

/**
 * Only the state `safe` allows to format: the agent gives it when this
 * workstation and the NAS have just proven that each has every file. All the
 * rest, even unknown, says not to.
 */
function wholeAnswer(card: Ingest, progress: IngestProgress | null): Answer {
  switch (card.state) {
    case 'safe':
      return { text: { key: 'ingest.answer.safe' }, level: 'ok', percent: null };
    case 'copying': {
      if (progress?.step === 'publish') {
        return { text: { key: 'ingest.answer.sending' }, level: 'warn', percent: null };
      }
      const counted = card.files > 0 ? Math.floor((100 * card.copied) / card.files) : 0;
      const percent = Math.min(progress?.progress.percent ?? counted, 100);
      return {
        text: { key: 'ingest.answer.copying', values: { percent } },
        level: 'warn',
        percent,
      };
    }
    case 'interrupted':
    case 'stopped':
    case 'changed':
      return { text: { key: `ingest.answer.${card.state}` }, level: 'bad', percent: null };
    // Nothing is wrong, and the card may still be the second copy.
    case 'freed':
      return { text: { key: 'ingest.answer.freed' }, level: 'warn', percent: null };
    default:
      return { text: { key: 'ingest.answer.waiting' }, level: 'warn', percent: null };
  }
}

/** Loose rushes: nothing is said of formatting, neither yes nor no. */
function looseAnswer(card: Ingest, progress: IngestProgress | null): Answer {
  const said = wholeAnswer(card, progress);
  const text = said.text.key.replace('ingest.answer.', 'ingest.loose.');
  return { ...said, text: { ...said.text, key: text as MessageKey } };
}

export function cardAnswer(card: Ingest, progress: IngestProgress | null): Answer {
  return card.loose ? looseAnswer(card, progress) : wholeAnswer(card, progress);
}

/** Why, in one more line. */
export function cardDetail(card: Ingest): Message | null {
  if (card.loose && (card.state === 'interrupted' || card.state === 'stopped')) {
    return {
      key: 'ingest.loose.again',
      values: { copied: card.copied, files: card.files },
    };
  }
  switch (card.state) {
    case 'safe':
      return { key: 'ingest.state.safe' };
    case 'copying':
      return null;
    default:
      return {
        key: `ingest.state.${card.state}`,
        values: {
          copied: card.copied,
          files: card.files,
          at_depot: card.at_depot,
          n: card.changed_total,
          reason: card.stopped ? reasonText(card.stopped.code) : '',
        },
      };
  }
}

/** The cards by shoot day, the day of the latest copy first. */
export function cardDays(cards: Ingest[]): { day: number; cards: Ingest[] }[] {
  const days = new Map<number, Ingest[]>();
  for (const card of [...cards].sort((a, b) => b.started_at - a.started_at)) {
    days.set(card.day, [...(days.get(card.day) ?? []), card]);
  }
  return [...days].map(([day, cards]) => ({ day, cards }));
}
