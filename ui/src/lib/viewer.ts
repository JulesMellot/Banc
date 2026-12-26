// What the page of a link asks the server. The cookie is for one view: the
// browser sends it, this code never sees it.
import type { Comment, NewComment } from './comments';
import type { Meeting } from './direct';
import type { Shown } from './player';
import type { Side } from './session';

export type Code =
  | 'review_gone'
  | 'password_required'
  | 'review_bad_password'
  | 'review_closed'
  | 'review_comments_full'
  | 'review_not_direct'
  | 'wait'
  | 'network';

export class Refused extends Error {
  constructor(readonly code: Code) {
    super(code);
  }
}

type Fetch = (input: string, init?: RequestInit) => Promise<Response>;
type Memory = Pick<Storage, 'getItem' | 'setItem' | 'removeItem'>;

const ROOT = '/api/v1/review';

function codeOf(status: number, error: unknown): Code {
  if (status === 429) return 'wait';
  switch (error) {
    case 'review_gone':
    case 'password_required':
    case 'review_bad_password':
    case 'review_closed':
    case 'review_comments_full':
    case 'review_not_direct':
      return error;
    default:
      return 'network';
  }
}

export function viewer(fetcher: Fetch, memory: Memory | null) {
  async function ask<T>(path: string, body?: unknown): Promise<T> {
    const init: RequestInit = { credentials: 'same-origin', cache: 'no-store' };
    if (body !== undefined) {
      init.method = 'POST';
      init.headers = { 'Content-Type': 'application/json' };
      init.body = JSON.stringify(body);
    }
    let response: Response;
    try {
      response = await fetcher(`${ROOT}/${path}`, init);
    } catch {
      throw new Refused('network');
    }
    const data: unknown = await response.json().catch(() => null);
    if (!response.ok) {
      throw new Refused(codeOf(response.status, (data as { error?: unknown } | null)?.error));
    }
    return data as T;
  }

  /** Enough to tell two links apart, and not enough to open one. */
  const name = (token: string) => `banc-review-${token.slice(0, 8)}`;

  /** A browser may refuse to keep anything: the password is asked again. */
  function remembered(token: string): string | null {
    try {
      return memory?.getItem(name(token)) ?? null;
    } catch {
      return null;
    }
  }
  function remember(token: string, view: string) {
    try {
      memory?.setItem(name(token), view);
    } catch {
      // Private browsing.
    }
  }

  return {
    look: (view: string) => ask<Shown>(view),
    comments: async (view: string) =>
      (await ask<{ comments: Comment[] }>(`${view}/comments`)).comments,
    say: async (view: string, comment: NewComment) =>
      (await ask<{ id: number }>(`${view}/comments`, comment)).id,
    done: (view: string, id: number, done: boolean) =>
      ask<null>(`${view}/comments/${id}/done`, { done }),
    remove: (view: string, id: number) => ask<null>(`${view}/comments/${id}/remove`, {}),
    /** `null`: no direct way to this video, and another try will not help. */
    async meet(view: string, version: number, browser: Side): Promise<Meeting | null> {
      try {
        return await ask<Meeting>(`${view}/direct`, { version, browser });
      } catch (e) {
        if (e instanceof Refused && e.code !== 'network' && e.code !== 'wait') return null;
        throw e;
      }
    },
    /** The view of a link: the one of the last visit if it still opens. */
    async open(token: string, password?: string): Promise<{ view: string; shown: Shown }> {
      const before = password === undefined ? remembered(token) : null;
      if (before !== null) {
        try {
          return { view: before, shown: await ask<Shown>(before) };
        } catch (e) {
          if (!(e instanceof Refused) || e.code !== 'review_closed') throw e;
        }
      }
      const { view } = await ask<{ view: string }>('open', { token, password });
      remember(token, view);
      return { view, shown: await ask<Shown>(view) };
    },
  };
}

/** `plain`: straight from the server, past the service worker. */
export const videoOf = (view: string, number: number, plain = false) =>
  `${ROOT}/${view}/video/${number}${plain ? '?plain' : ''}`;
