// The cards of a camera: one plain answer each, may it be formatted or not.
import type { CardQuestion, Ingest, IngestProgress, Message } from './agent';
import { cardNumber } from './folders';
import { reasonText } from './format';
import type { MessageKey } from './i18n';
import { fileSize } from './manifest';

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
    default: {
      const key = (card.held ?? 0) > 0 ? 'ingest.answer.held' : 'ingest.answer.waiting';
      return { text: { key }, level: 'warn', percent: null };
    }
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

/** How far the proxies of the camera and the rushes are, while it matters. */
export function cardSteps(card: Ingest): Message[] {
  const proxies = card.proxies;
  if (!proxies || proxies.files === 0 || !['copying', 'waiting'].includes(card.state)) {
    return [];
  }
  const step = (what: 'proxies' | 'rushes', done: number, files: number): Message => ({
    key: done >= files ? `ingest.${what}.done` : `ingest.${what}`,
    values: { done, files },
  });
  const rushes = card.files - proxies.files;
  return [
    step('proxies', proxies.at_depot, proxies.files),
    ...(rushes > 0 ? [step('rushes', card.at_depot - proxies.at_depot, rushes)] : []),
  ];
}

/** The rushes that wait for a person, over all the cards. */
export function heldBack(cards: Ingest[]): Message | null {
  const n = cards.reduce((sum, card) => sum + (card.held ?? 0), 0);
  const bytes = cards.reduce((sum, card) => sum + (card.held_bytes ?? 0), 0);
  return n > 0 ? { key: 'ingest.held', values: { n, size: fileSize(bytes) } } : null;
}

/** A card may change place while the team has nothing of it. */
export function mayMove(card: Ingest): boolean {
  return card.published === 0 && ['waiting', 'interrupted', 'stopped'].includes(card.state);
}

/** What Banc asks before it copies: one sentence, whatever is unknown. */
export function questionText(question: CardQuestion): Message {
  if (!question.is_card) {
    return {
      key: 'ingest.ask.whole',
      values: { files: question.files, size: fileSize(question.bytes) },
    };
  }
  if (question.camera_known) return { key: 'ingest.ask.day' };
  return { key: question.day_known ? 'ingest.ask.camera' : 'ingest.ask.both' };
}
