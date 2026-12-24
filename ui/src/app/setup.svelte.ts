// What Banc has to settle in Resolve on this workstation: its preferences and
// the shared library. Followed for every screen, since a person may be needed.
import {
  libraryMayChange,
  libraryOffered,
  needsPerson,
  nextLibraryStep,
  SILENCE_MS,
  type Commands,
  type LibraryState,
  type LibraryStep,
  type ResolveSettings,
  type TunnelState,
} from '../lib/agent';
import { errorMessage } from '../lib/format';

/** Each look starts a small program: only while something waits, and seen. */
const AGAIN_MS = 10_000;

export class Settings {
  private readonly banc: Commands;
  value = $state<ResolveSettings | null>(null);
  error = $state('');

  constructor(banc: Commands) {
    this.banc = banc;
  }

  check = async (): Promise<void> => {
    // Without an answer there is nothing useful to say: the logs have it.
    this.value = await this.banc.resolveSettings().catch(() => null);
  };

  confirm = async (): Promise<void> => {
    this.error = '';
    try {
      this.value = await this.banc.confirmResolveSettings();
    } catch (e) {
      this.error = errorMessage(e);
    }
  };

  /** The person comes back from Resolve: the message may be out of date. */
  onFocus = (): void => {
    if (needsPerson(this.value)) {
      void this.check();
    }
  };
}

export class Library {
  private readonly banc: Commands;
  /** Resolve's preferences have something to set, or wait. */
  private readonly onPrepared: () => void;

  value = $state<LibraryState | null>(null);
  error = $state('');
  busy = $state(false);
  /** Resolve has been silent for too long to be only starting. */
  silent = $state(false);
  tunnel = $state<TunnelState>('off');

  private silentSince = 0;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private running = false;
  private stopped = false;

  constructor(banc: Commands, onPrepared: () => void) {
    this.banc = banc;
    this.onPrepared = onPrepared;
  }

  /** The way to the library changed: only this starts a new look. */
  follow(tunnel: TunnelState): void {
    this.tunnel = tunnel;
    if (!libraryOffered(tunnel)) {
      this.forget();
      clearTimeout(this.timer);
    } else if (this.value?.state !== 'joined') {
      void this.take(nextLibraryStep(this.value));
    }
  }

  act = async (step: LibraryStep): Promise<void> => {
    this.busy = true;
    // The look in progress, if any, ends first.
    while (this.running) {
      await new Promise((done) => setTimeout(done, 100));
    }
    await this.take(step);
    this.busy = false;
  };

  stop(): void {
    this.stopped = true;
    clearTimeout(this.timer);
  }

  private forget() {
    this.value = null;
    this.error = '';
  }

  private async take(step: LibraryStep) {
    if (this.running) {
      return;
    }
    this.running = true;
    clearTimeout(this.timer);
    try {
      const before = this.value?.state;
      const next = await this.banc.library(step);
      if (next.prepared || (next.state === 'settings_pending' && before !== next.state)) {
        this.onPrepared();
      }
      const silent = next.state === 'unverified' && next.reason === 'scripting_disabled';
      this.silentSince = silent ? this.silentSince || Date.now() : 0;
      this.silent = silent && Date.now() - this.silentSince >= SILENCE_MS;
      this.value = next;
      this.error = '';
    } catch (e) {
      this.error = errorMessage(e);
    }
    this.running = false;
    // The tunnel may have changed meanwhile, without starting a look.
    if (!libraryOffered(this.tunnel)) {
      this.forget();
    }
    if (!this.stopped && libraryMayChange(this.value, this.tunnel)) {
      this.timer = setTimeout(this.again, AGAIN_MS);
    }
  }

  private again = () => {
    if (document.visibilityState === 'visible') {
      void this.take(nextLibraryStep(this.value));
    } else {
      this.timer = setTimeout(this.again, AGAIN_MS);
    }
  };
}
