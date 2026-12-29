// The invitation and the way into the team, for the two screens that lead
// there: the first launch (`Welcome`) and the plain one (`Join`).
import { CommandError, type Commands, type LinkSummary } from '../lib/agent';
import { errorMessage } from '../lib/format';
import { isLink, isSpent, joinTeam, type Joined, type JoinStep } from '../lib/join';

export interface JoiningProps {
  readonly banc: Commands;
  readonly link: string | null;
  busy: boolean;
  readonly onLink: (link: string | null) => void;
  readonly onJoined: (end: Joined) => void;
  readonly onRefresh: () => void;
}

export class Joining {
  private readonly props: JoiningProps;

  name = $state('');
  /** Typed by hand: a link, or an address and its key. */
  first = $state('');
  key = $state('');
  summary = $state<LinkSummary | null>(null);
  step = $state<JoinStep | null>(null);
  byHand = $state(false);
  /** Nothing useful was copied. */
  none = $state(false);
  error = $state('');

  constructor(props: JoiningProps) {
    this.props = props;
    void props.banc.hostname().then(
      (name) => (this.name ||= name),
      () => undefined,
    );
    $effect(() => {
      const { link } = this.props;
      this.summary = null;
      if (link) {
        this.error = '';
        this.props.banc.readLink(link).then((value) => (this.summary = value), this.refused);
      }
    });
  }

  /** An invitation that can never serve gives way to another one. */
  private readonly refused = (e: unknown) => {
    this.error = errorMessage(e);
    if (e instanceof CommandError && isSpent(e.code)) {
      this.props.onLink(null);
    }
  };

  private async act(action: () => Promise<void>) {
    this.props.busy = true;
    this.error = '';
    this.none = false;
    try {
      await action();
    } catch (e) {
      this.refused(e);
      // The service may be there now, whatever stopped after it.
      this.props.onRefresh();
    }
    this.props.busy = false;
    this.step = null;
  }

  // The clipboard is read here and nowhere else.
  readonly useCopied = () =>
    this.act(async () => {
      const found = await this.props.banc.copiedInvitation();
      if (found) {
        this.props.onLink(found);
      } else {
        this.none = true;
        this.byHand = true;
      }
    });

  readonly usePasted = (event: SubmitEvent) => {
    event.preventDefault();
    void this.act(async () => {
      try {
        const key = isLink(this.first) ? '' : this.key;
        this.props.onLink(await this.props.banc.keepInvitation(this.first, key));
      } catch (e) {
        // What was typed stays there, to be corrected.
        this.error = errorMessage(e);
      }
    });
  };

  readonly join = (event: SubmitEvent) => {
    event.preventDefault();
    const { banc, link, onJoined } = this.props;
    const wish = { link: link!, name: this.name };
    void this.act(async () => onJoined(await joinTeam(banc, wish, (now) => (this.step = now))));
  };

  readonly repair = () =>
    this.act(async () => {
      await this.props.banc.installAgent();
      this.props.onRefresh();
    });
}
