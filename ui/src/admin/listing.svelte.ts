import { tick } from 'svelte';

import { api, ApiError, type DepotPage } from '../lib/api';
import { filesQuery, joined } from '../lib/depot';
import { errorMessage } from '../lib/format';
import type { NasRoute } from '../lib/routes';

interface Kept {
  href: string;
  page: DepotPage;
  /** The line that was opened from there. */
  opened: string | null;
}

/** The last lists, the latest first: "back" finds the place that a person left. */
let kept: Kept[] = [];
const KEPT = 8;

/** A folder of a NAS, or a list of files, read page by page. */
export class Listing {
  page = $state.raw<DepotPage | null>(null);
  working = $state<'list' | 'more' | null>(null);
  error = $state('');

  readonly #depot: number;
  readonly #route: NasRoute;
  readonly #href: string;
  readonly #expired: () => void;

  constructor(depot: number, route: NasRoute, href: string, expired: () => void) {
    this.#depot = depot;
    this.#route = route;
    this.#href = href;
    this.#expired = expired;
  }

  async #read(what: 'list' | 'more', after: string | null): Promise<void> {
    if (this.working !== null) {
      return;
    }
    this.working = what;
    try {
      const next = await api.depotFiles(this.#depot, filesQuery(this.#route, after));
      this.page = after !== null && this.page ? joined(this.page, next) : next;
      this.error = '';
    } catch (e) {
      if (e instanceof ApiError && e.status === 401) {
        this.#expired();
      }
      this.error = errorMessage(e);
    }
    this.working = null;
  }

  /** `lines`: where to look for the line that was opened. */
  async open(lines: () => HTMLElement | undefined): Promise<void> {
    const before = kept.find((one) => one.href === this.#href);
    if (!before) {
      return this.#read('list', null);
    }
    this.page = before.page;
    await tick();
    const { opened } = before;
    before.opened = null;
    if (opened !== null) {
      const links = lines()?.querySelectorAll<HTMLElement>('a[data-line]') ?? [];
      const line = [...links].find((link) => link.dataset.line === opened);
      line?.focus({ preventScroll: true });
      line?.scrollIntoView({ block: 'center' });
    }
    this.follow();
  }

  more = (): void => {
    if (this.page?.next && this.error === '') {
      void this.#read('more', this.page.next);
    }
  };

  retry = (): void => void this.#read('list', null);

  /** Again without a person, unless they read further than the first page. */
  follow(): void {
    if (this.page?.totals && this.page.entries.length <= 200) {
      void this.#read('list', null);
    }
  }

  /** A line is opened. A folder one goes into starts from its top. */
  leave(opened: string, to: string): void {
    kept = kept.filter(({ href }) => href !== to && href !== this.#href).slice(0, KEPT - 1);
    if (this.page) {
      kept.unshift({ href: this.#href, page: this.page, opened });
    }
  }
}
