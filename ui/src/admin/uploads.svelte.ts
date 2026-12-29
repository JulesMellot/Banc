import { api, type ManifestDraft, type StoredFile } from '../lib/api';
import type { Message } from '../lib/agent';
import {
  buildsFor,
  firstAnswers,
  guess,
  isComplete,
  packageOf,
  putInto,
  type Answers,
  type Guess,
} from '../lib/guess';
import { installerPlace, planned, resolveWith, usedBy, withPackage } from '../lib/software';
import { readResolveName, resolveBuild } from '../lib/manifest';
import { zipNames } from '../lib/zip';
import type { Team } from './team.svelte';

/** A file that a person still has to answer for. The draft does not hold it. */
export interface Candidate {
  stored: StoredFile;
  found: Guess;
  answers: Answers;
  /** The software it is a new version of. */
  into: string | null;
}

/** The files on their way, and what is not known about them yet. They live
 * beside the pages: one can look elsewhere while a big file is sent. */
export class Uploads {
  sending = $state<{ name: string; percent: number } | null>(null);
  candidates = $state<Candidate[]>([]);
  /** An installer of Resolve while the team asks for no version. */
  resolve = $state<{ stored: StoredFile; version: string } | null>(null);
  /** What became of the last files. */
  news = $state<Message[]>([]);

  readonly #team: Team;

  constructor(team: Team) {
    this.#team = team;
  }

  /** Nothing can be published before the answers. */
  get waits(): boolean {
    return this.sending !== null || this.candidates.length > 0 || this.resolve !== null;
  }

  async #upload(file: File): Promise<StoredFile | null> {
    let stored: StoredFile | null = null;
    this.sending = { name: file.name, percent: 0 };
    await this.#team.attempt(async () => {
      stored = await api.uploadPackageFile(file, (received) => {
        this.sending = { name: file.name, percent: Math.floor((received * 100) / file.size) };
      });
      this.#team.files = await api.packageFiles();
    });
    this.sending = null;
    return stored;
  }

  /** For a page that knows what the file is for. */
  async one(file: File): Promise<StoredFile | null> {
    return this.sending ? null : this.#upload(file);
  }

  async send(files: File[]): Promise<void> {
    if (this.sending) {
      return;
    }
    this.news = [];
    for (const file of files) {
      const stored = await this.#upload(file);
      if (!stored) {
        // The error is on the page: the next files would most likely fail too.
        return;
      }
      await this.#receive(stored, /\.zip$/i.test(file.name) ? await zipNames(file) : null);
    }
  }

  /** A file that the server holds already. */
  async use(stored: StoredFile): Promise<void> {
    this.news = [];
    await this.#receive(stored, null);
  }

  async #receive(stored: StoredFile, inside: string[] | null): Promise<void> {
    const view = this.#team.manifest;
    if (!view) {
      return;
    }
    if (usedBy(stored, view)) {
      this.news.push({ key: 'candidate.known', values: { name: stored.name } });
      return;
    }
    const resolve = readResolveName(stored.name);
    if (resolve) {
      await this.#receiveResolve(stored, resolve);
      return;
    }
    if (this.candidates.some((one) => one.stored.blake3 === stored.blake3)) {
      return;
    }
    const found = guess(stored.name, inside);
    const taken = view.draft.packages.map((item) => item.id);
    const answers = firstAnswers(found);
    const candidate = { stored, found, answers, into: taken.includes(found.id) ? found.id : null };
    if (!isComplete(found, taken) || !(await this.#add(candidate))) {
      this.candidates.push(candidate);
    }
  }

  async #receiveResolve(
    stored: StoredFile,
    { os, version }: NonNullable<ReturnType<typeof readResolveName>>,
  ): Promise<void> {
    const place = installerPlace(this.#team.manifest!.draft, version);
    if (place === 'nobody_asks') {
      this.resolve = { stored, version };
      return;
    }
    if (place === 'later') {
      this.news.push({ key: 'candidate.resolve_later', values: { version } });
      return;
    }
    const build = resolveBuild(os, stored);
    const done = await this.#team.saveDraft((draft) =>
      place === 'now'
        ? { ...draft, resolve: resolveWith(draft.resolve, version, build) }
        : planned(draft, build),
    );
    if (done) {
      this.news.push({ key: 'candidate.resolve_added', values: { version, os } });
    }
  }

  /** The person said whether the team must have this version. */
  async answerResolve(yes: boolean): Promise<void> {
    const waiting = this.resolve;
    if (!waiting) {
      return;
    }
    if (yes) {
      const { os } = readResolveName(waiting.stored.name)!;
      const build = resolveBuild(os, waiting.stored);
      const done = await this.#team.saveDraft((draft) => ({
        ...draft,
        resolve: resolveWith(draft.resolve, waiting.version, build),
      }));
      if (!done) {
        return;
      }
    }
    this.resolve = null;
  }

  /** `false`: an answer is missing, or the server refused. */
  async #add({ stored, found, answers, into }: Candidate): Promise<boolean> {
    const builds = buildsFor(stored, found, answers);
    const version = answers.version.trim();
    if (!builds || version === '') {
      return false;
    }
    let id = '';
    const change = (draft: ManifestDraft): ManifestDraft => {
      const before = draft.packages.find((item) => item.id === into);
      const taken = draft.packages.map((item) => item.id);
      const item = before ? putInto(before, builds, version) : packageOf(answers, builds, taken);
      id = item.id;
      return withPackage(draft, item);
    };
    const done = await this.#team.saveDraft(change);
    if (done) {
      this.news.push({ key: 'candidate.added', values: { name: id, version } });
    }
    return done;
  }

  async answer(candidate: Candidate): Promise<void> {
    if (await this.#add($state.snapshot(candidate))) {
      this.drop(candidate);
    }
  }

  /** The file stays on the server, in the files that were sent. */
  drop(candidate: Candidate): void {
    this.candidates = this.candidates.filter(
      (one) => one.stored.blake3 !== candidate.stored.blake3,
    );
  }
}
