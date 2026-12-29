// What a person dropped on a project: how Banc sorted it, and how it ended.
import type { Brought, DropChoice, DropGroup, DropPlan, DropWish, Message } from './agent';
import { reasonText } from './format';
import { hasMessage, t, type MessageKey } from './i18n';

/** `Carte « CamA »`, `Sons`. */
export function groupName(group: Pick<DropGroup, 'kind' | 'name'>): string {
  const kind = t(`drop.kind.${group.kind}`);
  const isNamed = group.name !== null && (group.kind === 'card' || group.kind === 'rushes');
  return isNamed ? t('drop.named', { kind, name: group.name ?? '' }) : kind;
}

/** What Banc is not sure of. A guess is never shown as if it were known. */
export function doubts(group: DropGroup): Message[] {
  const found: Message[] = [];
  if (group.guess !== null) {
    found.push({ key: `drop.guess.${group.guess}` });
  } else if (group.kind === 'video' || group.kind === 'other') {
    found.push({ key: `drop.ask.${group.kind}` });
  }
  if (group.by_name && group.choice.goes === 'audio') {
    found.push({ key: 'drop.guess.sounds' });
  }
  if (group.choice.goes === 'rushes' && !group.destination?.again) {
    const day = group.day_from === 'dates' || group.day_from === 'nothing';
    const camera = !group.camera_known;
    if (day || camera) {
      found.push({ key: `drop.doubt.${day && camera ? 'both' : day ? 'day' : 'camera'}` });
    }
  }
  return found;
}

export function isBlocked(group: DropGroup): boolean {
  return group.choice.goes !== 'nowhere' && (group.error !== null || group.problems_total > 0);
}

/** Whether a day and a camera can be a folder: the agent has the last word. */
export function isChoice(choice: DropChoice): boolean {
  const day = Number.isInteger(choice.day) && choice.day >= 1 && choice.day <= 999;
  return choice.goes !== 'rushes' || (day && /^[A-Za-z0-9]{1,8}$/.test(choice.camera));
}

/** Whether the plan on the screen can be copied as it is. */
export function canStart(plan: DropPlan, choices: DropChoice[]): boolean {
  return plan.fits && plan.files > 0 && choices.every(isChoice);
}

export function wish(
  sources: string[],
  plan: DropPlan | null = null,
  choices: DropChoice[] = [],
): DropWish {
  return { sources, choices, mark: plan?.mark ?? null };
}

/** What stays out, by reason. */
export function leftOut(plan: DropPlan): { key: MessageKey; names: string[] }[] {
  const reasons = new Map<MessageKey, string[]>();
  for (const { path, reason } of plan.left_out) {
    const wanted = `drop.left.${reason}`;
    const key = hasMessage(wanted) ? wanted : 'drop.left.unreadable';
    reasons.set(key, [...(reasons.get(key) ?? []), path]);
  }
  return [...reasons].map(([key, names]) => ({ key, names }));
}

/** The first line of the end, then one for each card that has a problem. */
export function dropEnd(brought: Brought): { text: Message; level: 'ok' | 'bad' }[] {
  const troubled = brought.cards.filter((card) => card.ended !== 'copied');
  const isWhole = brought.complete && troubled.length === 0;
  const done = brought.publish_error === null ? 'drop.done' : 'drop.done_here';
  const first = { key: isWhole ? done : 'drop.partly' } as Message;
  return [
    { text: first, level: isWhole ? 'ok' : 'bad' },
    ...troubled.map((card) => ({
      text: {
        key: `drop.${card.ended}` as MessageKey,
        values: {
          name: card.name === null ? t('drop.kind.rushes') : `«\u00a0${card.name}\u00a0»`,
          reason: card.code === null ? '' : reasonText(card.code),
        },
      },
      level: 'bad' as const,
    })),
  ];
}
