// The clips of a project, read once for whoever looks for one. What a person
// says of a clip is kept here until the next read.
import type { Commands } from '../lib/agent';
import { noted, type Clip } from '../lib/find';
import { errorMessage } from '../lib/format';
import type { Said } from './noting.svelte';

export class Clips {
  private readonly banc: Commands;
  private readonly project: string;
  /** `null`: not read yet. */
  list = $state.raw<Clip[] | null>(null);
  looking = $state(false);
  error = $state('');

  constructor(banc: Commands, project: string) {
    this.banc = banc;
    this.project = project;
  }

  look = async (): Promise<void> => {
    if (this.looking) return;
    this.looking = true;
    try {
      this.list = await this.banc.clips(this.project);
      this.error = '';
    } catch (e) {
      this.error = errorMessage(e);
    }
    this.looking = false;
  };

  note = (path: string, said: Said): void => {
    this.list = (this.list ?? []).map((one) => (one.path === path ? noted(one, said) : one));
  };
}
