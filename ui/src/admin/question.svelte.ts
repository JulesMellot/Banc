import type { MessageKey } from '../lib/i18n';

export interface Question {
  title: string;
  /** Paragraphs. */
  text: string[];
  yes: MessageKey;
  /** It deletes something, or cuts someone off. */
  danger: boolean;
}

/** One question at a time, over the page (`Ask.svelte`). */
export class Asking {
  question = $state<Question | null>(null);
  #answer: (yes: boolean) => void = () => undefined;

  ask(title: string, text: string, yes: MessageKey, danger = false): Promise<boolean> {
    this.#answer(false);
    this.question = { title, text: text.split('\n\n'), yes, danger };
    return new Promise((answer) => {
      this.#answer = answer;
    });
  }

  answer(yes: boolean) {
    this.question = null;
    this.#answer(yes);
    this.#answer = () => undefined;
  }
}
