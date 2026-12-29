// The camera cards of one project: what is copied, what waits for its turn,
// and what Banc has to ask. The page of a project and the one of a camera
// assistant show the same thing in two ways.
import { listen } from '@tauri-apps/api/event';

import { isMoving } from '../lib/agent';
import type {
  Card,
  CardQuestion,
  Commands,
  Ingest,
  IngestAnswer,
  IngestEvent,
  IngestProgress,
  Plugged,
} from '../lib/agent';
import { errorMessage } from '../lib/format';
import { recall, remember } from '../lib/remember';
import { copiedIn, newlySafe, toCopy, type Mark } from '../lib/shoot';

/** Only while a card waits for something. */
const LOOK_EVERY_MS = 10_000;
/** The copy has written its first lines by then. */
const STARTED_MS = 1500;

export interface Around {
  /** Someone may be looking: no notification is needed then. */
  shown: () => boolean;
  /** Runs this once the volume has its disk. */
  withDisk: (then: () => void) => void;
  /** Shows the plan of what is no card. */
  onSort: (source: string) => void;
  onPublished: () => void;
  /** A card that nobody could format may be formatted now. */
  onSafe?: (cards: Ingest[]) => void;
}

const nameOf = (source: string) => source.split(/[\\/]/).filter(Boolean).at(-1) ?? source;

export class CardDesk {
  private readonly banc: Commands;
  readonly project: string;
  private readonly around: Around;

  cards = $state<Ingest[]>([]);
  looked = $state(false);
  /** The last look gave nothing: what was shown is not shown any more, since
   * it may tell to format a card. */
  lost = $state(false);
  answer = $state<IngestAnswer | null>(null);
  progress = $state<IngestProgress | null>(null);
  error = $state('');
  copying = $state(false);
  sending = $state(false);
  /** What is plugged in is being read. */
  reading = $state(false);
  /** What Banc cannot know of the card that was chosen. */
  question = $state<CardQuestion | null>(null);
  notCard = $state(false);
  /** Cards that were all copied before. */
  known = $state<Plugged[]>([]);
  /** Each waits for the one before it. */
  queue = $state<Plugged[]>([]);
  /** The name of the card that is being copied. */
  current = $state('');
  /** A copy did not go well: a person looks before the next one. */
  halted = $state(false);
  later = $state(recall('rushes_later', false));
  /** The card that changes place. */
  moving = $state('');
  /** The first and the last figure of this copy. */
  /** The card being copied, before it has a report. */
  private source = '';
  private from = $state<Mark | null>(null);
  private last = $state<Mark | null>(null);
  private looking = false;

  readonly busy = $derived(this.copying || this.cards.some((card) => card.state === 'copying'));
  /** Seconds until the copy ends. */
  readonly left = $derived(copiedIn(this.from, this.last));

  constructor(banc: Commands, project: string, around: Around) {
    this.banc = banc;
    this.project = project;
    this.around = around;
  }

  /** Until the returned function is called. `always`: shown or not. */
  follow(always = false): () => void {
    let stop: (() => void) | undefined;
    let gone = false;
    void listen<IngestEvent>('banc-ingest', ({ payload }) => {
      if (payload.project !== this.project || payload.step === 'destination') {
        return;
      }
      this.progress = payload;
      if (payload.step === 'copy') {
        this.last = { at: Date.now(), percent: payload.progress.percent };
        this.from ??= this.last;
      }
    }).then((unlisten) => {
      stop = unlisten;
      if (gone) {
        unlisten();
      }
    });
    const timer = setInterval(() => {
      if ((always || this.around.shown()) && (this.copying || this.cards.some(isMoving))) {
        void this.look();
      }
    }, LOOK_EVERY_MS);
    return () => {
      gone = true;
      clearInterval(timer);
      stop?.();
    };
  }

  look = async (): Promise<void> => {
    if (this.looking) {
      return;
    }
    this.looking = true;
    try {
      const watched =
        this.around.shown() && document.visibilityState === 'visible' && document.hasFocus();
      const cards = await this.banc.checkCards(this.project, watched);
      const safe = newlySafe(this.cards, cards);
      this.cards = cards;
      this.lost = false;
      if (safe.length > 0) {
        this.around.onSafe?.(safe);
      }
    } catch {
      this.cards = [];
      this.lost = true;
    }
    this.looked = true;
    this.looking = false;
    // Another copy may have ended, that this window did not start.
    this.next();
  };

  clear = (): void => {
    this.question = null;
    this.notCard = false;
    this.known = [];
    this.moving = '';
    this.answer = null;
    this.error = '';
  };

  setLater = (later: boolean): void => {
    this.later = later;
    remember('rushes_later', later);
  };

  /** The one button: every card that is plugged in and was never copied. */
  start = async (): Promise<void> => {
    if (this.reading) {
      return;
    }
    this.clear();
    this.reading = true;
    // An older agent does not know: the person shows the card.
    const plugged = await this.banc.pluggedCards(this.project).catch(() => []);
    this.reading = false;
    const copied = this.cards.filter((card) => card.state === 'copying');
    const asked = [...this.queue, ...copied].map((card) => card.source);
    if (this.copying) asked.push(this.source);
    const found = toCopy(plugged, asked);
    if (found.what === 'copy') {
      this.around.withDisk(() => {
        this.queue = [...this.queue, ...found.cards];
        this.goOn();
      });
    } else if (found.what === 'known') {
      this.known = found.cards;
    } else {
      await this.choose();
    }
  };

  choose = async (): Promise<void> => {
    this.clear();
    try {
      const source = await this.banc.chooseSource();
      if (source !== null) {
        this.around.withDisk(() => this.add(source));
      }
    } catch (e) {
      this.error = errorMessage(e);
    }
  };

  copyAs = (card: Card, later: boolean): void =>
    this.around.withDisk(
      () => void this.copy(() => this.banc.copyCard(this.project, card, later), card.source),
    );

  /** Nothing is copied from the card in question. The others go on. */
  giveUp = (): void => {
    this.clear();
    this.goOn();
  };

  goOn = (): void => {
    this.halted = false;
    this.next();
  };

  private add(source: string) {
    // Already asked for: the card is not copied a second time for nothing.
    const isAsked =
      (this.copying && this.source === source) || this.queue.some((one) => one.source === source);
    if (!isAsked) this.queue = [...this.queue, { source, name: nameOf(source), copied: false }];
    this.goOn();
  }

  private next() {
    const [card, ...others] = this.queue;
    if (card === undefined || this.halted || this.busy || this.question !== null) {
      return;
    }
    this.queue = others;
    const { source } = card;
    void this.copy(() => this.banc.shootCard(this.project, source, this.later), source);
  }

  private async copy(run: () => Promise<IngestAnswer>, source: string): Promise<void> {
    this.clear();
    this.copying = true;
    this.current = nameOf(source);
    this.source = source;
    this.progress = null;
    this.from = null;
    this.last = null;
    const started = setTimeout(() => void this.look(), STARTED_MS);
    let copied = false;
    try {
      const said = await run();
      if (said.question) {
        this.question = said.question;
      } else if (said.choose) {
        this.notCard = true;
        this.around.onSort(source);
      } else {
        this.answer = said;
        copied = true;
        this.halted = said.stopped === true || (said.refused ?? []).length > 0;
      }
    } catch (e) {
      this.error = errorMessage(e);
      this.halted = true;
    }
    clearTimeout(started);
    this.copying = false;
    this.progress = null;
    // It starts the next card, if one waits.
    await this.look();
    if (copied) {
      this.around.onPublished();
    }
  }

  /** The rushes held back leave, or a card changes place. */
  private async act(run: () => Promise<IngestAnswer>): Promise<void> {
    this.clear();
    this.sending = true;
    try {
      const said = await run();
      this.answer = { publish_error: said.publish_error ?? null };
    } catch (e) {
      this.error = errorMessage(e);
    }
    this.sending = false;
    await this.look();
    this.around.onPublished();
  }

  sendRushes = (): Promise<void> => this.act(() => this.banc.sendRushes(this.project));

  move = (card: Ingest, day: number, camera: string): Promise<void> =>
    this.act(() => this.banc.moveCard(this.project, card.folder, day, camera));
}
