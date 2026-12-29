// What a person says of one clip, saved while they write: no button to press.
import { errorMessage } from '../lib/format';

/** After the last letter. */
const PAUSE_MS = 800;

export interface Said {
  good: boolean;
  note: string;
}

export class Noting {
  good = $state(false);
  note = $state('');
  /** On this workstation only, until the network is back. */
  waits = $state(false);
  error = $state('');

  private readonly send: (said: Said) => Promise<{ sent: boolean }>;
  private readonly onSaved: (said: Said) => void;
  private saved: Said;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private saving: Promise<void> | null = null;

  constructor(
    said: Said,
    send: (said: Said) => Promise<{ sent: boolean }>,
    onSaved: (said: Said) => void,
  ) {
    this.saved = said;
    this.good = said.good;
    this.note = said.note;
    this.send = send;
    this.onSaved = onSaved;
  }

  mark = (): void => {
    this.good = !this.good;
    void this.save();
  };

  write = (note: string): void => {
    this.note = note;
    clearTimeout(this.timer);
    this.timer = setTimeout(() => void this.save(), PAUSE_MS);
  };

  /** Also when the clip is closed. One at a time: the last words win. */
  save = async (): Promise<void> => {
    clearTimeout(this.timer);
    if (this.saving !== null) {
      return this.saving;
    }
    this.saving = this.run();
    await this.saving;
    this.saving = null;
  };

  private async run(): Promise<void> {
    while (this.good !== this.saved.good || this.note.trim() !== this.saved.note) {
      const said = { good: this.good, note: this.note.trim() };
      try {
        this.waits = !(await this.send(said)).sent;
        this.error = '';
      } catch (e) {
        // What was typed stays on the screen. The next letter tries again.
        this.error = errorMessage(e);
        return;
      }
      this.saved = said;
      this.onSaved(said);
    }
  }
}
