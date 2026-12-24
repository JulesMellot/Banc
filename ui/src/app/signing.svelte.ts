// The manifest that waits for the admin's signature. What is signed is the
// copy this window holds and shows, never something read again behind it.
import type { Commands } from '../lib/agent';
import type { Manifest } from '../lib/api';
import { errorMessage } from '../lib/format';

export class Signing {
  private readonly banc: Commands;
  manifest = $state<Manifest | null>(null);
  /** The version just published. */
  published = $state<number | null>(null);
  error = $state('');
  busy = $state(false);
  looked = $state(false);
  /** Said "later": not proposed again until someone asks. */
  private postponed = false;
  private looking = false;
  /** Someone waits for the answer, even of a look already started. */
  private asked = false;

  constructor(banc: Commands) {
    this.banc = banc;
  }

  /** Background looks stay silent: a server out of reach is shown elsewhere. */
  look = async (server: string, asked: boolean): Promise<void> => {
    this.asked ||= asked;
    if (this.looking || this.busy || (this.manifest && !asked)) {
      return;
    }
    if (asked) {
      this.postponed = false;
      this.published = null;
      this.manifest = null;
      this.looked = false;
    }
    this.looking = true;
    try {
      const proposal = await this.banc.manifestPrepare(server);
      this.manifest = proposal.changed && !this.postponed ? proposal.manifest : null;
      this.error = '';
    } catch (e) {
      if (this.asked) {
        this.error = errorMessage(e);
      }
    }
    this.asked = false;
    this.looked = true;
    this.looking = false;
  };

  sign = async (): Promise<void> => {
    this.busy = true;
    this.error = '';
    try {
      this.published = await this.banc.manifestPublish();
    } catch (e) {
      this.error = errorMessage(e);
    }
    // After a refusal, the next look brings the current draft back to read.
    this.manifest = null;
    this.busy = false;
  };

  later = async (): Promise<void> => {
    this.postponed = true;
    this.manifest = null;
    await this.banc.manifestCancel().catch(() => undefined);
  };
}
