import type { Team } from './team.svelte';

/**
 * What a page edits before it is saved. Changes of the draft made elsewhere
 * come in as long as nothing was typed here, never over someone's work.
 */
export class Editing<T> {
  value = $state() as T;
  touched = $state(false);
  saving = $state(false);
  saved = $state(false);
  readonly #team: Team;

  constructor(team: Team, read: () => T) {
    this.#team = team;
    this.value = read();
    $effect(() => {
      const next = read();
      if (!this.touched) {
        this.value = next;
      }
    });
    $effect(() => () => {
      team.unsaved = false;
    });
  }

  touch = () => {
    this.touched = true;
    this.saved = false;
    this.#team.unsaved = true;
  };

  async save(action: () => Promise<boolean>): Promise<boolean> {
    this.saving = true;
    const done = await action();
    this.saving = false;
    if (done) {
      this.touched = false;
      this.saved = true;
      this.#team.unsaved = false;
    }
    return done;
  }
}
