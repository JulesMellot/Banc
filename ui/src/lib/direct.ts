/** The direct way to a video: a data channel with the depot that holds it.
 *
 * The page asks for groups of 16 KiB by their place, and believes nothing of
 * what comes: see `bao.ts`. The video plays through the server until this is
 * ready, and again when it stops. */

import { Corrupt, Decoder, GROUP, hashOf } from './bao';
import type { Way } from './route';
import { answerFor, sideOf, type Side } from './session';

/** As the server answers: where the depot is, and what the file must be. */
export interface Meeting {
  depot: Side;
  hash: string;
  size: number;
}

/** Groups in one question: 512 KiB. */
const PART = 32;
/** Questions under way for one reader: 2 MiB at most wait in memory. */
const AHEAD = 4;
/** The browser asks for its public address. Without an answer by then, it
 * goes on with what it has. */
const GATHER = 1500;
const MEET = 15_000;
/** Nothing arrives although something was asked: the server takes over. */
const SILENCE = 4000;
/** The answer of the transfer protocol, before the groups. */
const LARGEST_ANSWER = 1024;

interface Reading {
  push(bytes: Uint8Array): void;
  end(): void;
  fail(why: Error): void;
}

/** A part, on its way. */
class Part implements Reading {
  #groups: Uint8Array[] = [];
  #head: Uint8Array | null = new Uint8Array(0);
  #wake: (() => void) | null = null;
  #ended = false;
  #failed: Error | null = null;

  constructor(readonly decoder: Decoder) {}

  push(bytes: Uint8Array) {
    try {
      this.#open(bytes);
    } catch (error) {
      this.#failed = error as Error;
    }
    this.#wake?.();
  }

  #open(bytes: Uint8Array) {
    if (this.#head) {
      const all = new Uint8Array(this.#head.length + bytes.length);
      all.set(this.#head);
      all.set(bytes, this.#head.length);
      this.#head = all;
      if (all.length < 4) return;
      const length = new DataView(all.buffer).getUint32(0);
      if (length > LARGEST_ANSWER) throw new Corrupt('not an answer');
      if (all.length < 4 + length) return;
      const answer = JSON.parse(new TextDecoder().decode(all.subarray(4, 4 + length))) as {
        type?: string;
      };
      if (answer.type !== 'found') throw new Error('the depot does not have it');
      this.#head = null;
      bytes = all.subarray(4 + length);
    }
    this.decoder.push(bytes);
    for (let group = this.decoder.next(); group; group = this.decoder.next()) {
      this.#groups.push(group);
    }
  }

  end() {
    this.#ended = true;
    if (!this.decoder.finished) this.#failed ??= new Error('cut short');
    this.#wake?.();
  }

  fail(why: Error) {
    this.#failed ??= why;
    this.#wake?.();
  }

  /** What arrived since. `null` at the end. */
  async next(): Promise<Uint8Array[] | null> {
    for (;;) {
      if (this.#groups.length > 0) return this.#groups.splice(0);
      if (this.#failed) throw this.#failed;
      if (this.#ended) return null;
      await new Promise<void>((resolve, reject) => {
        const late = setTimeout(() => reject(new Error('the depot is silent')), SILENCE);
        this.#wake = () => {
          clearTimeout(late);
          this.#wake = null;
          resolve();
        };
      });
    }
  }
}

export class Direct implements Way {
  readonly #connection: RTCPeerConnection;
  readonly #channel: RTCDataChannel;
  readonly #parts = new Map<number, Part>();
  #state: Way['state'] = 'trying';
  #final = false;
  #opened = 0;
  #lasted = 0;
  #hash: Uint32Array | null = null;
  #size = 0;
  #last = 0;

  /** Starts at once. `meet` gives this side to the server, which answers
   * `null` when there is no direct way and there will be none. */
  constructor(services: string[], meet: (browser: Side) => Promise<Meeting | null>) {
    this.#connection = new RTCPeerConnection({
      iceServers: [{ urls: services.map((service) => `stun:${service}`) }],
    });
    this.#channel = this.#connection.createDataChannel('banc', { negotiated: true, id: 0 });
    this.#channel.binaryType = 'arraybuffer';
    this.#channel.onopen = () => {
      if (this.#state === 'ended') return;
      this.#state = 'ready';
      this.#opened = performance.now();
    };
    this.#channel.onclose = () => this.close();
    this.#channel.onerror = () => this.close();
    this.#channel.onmessage = ({ data }) => this.#take(data as ArrayBuffer);
    this.#connection.onconnectionstatechange = () => {
      if (this.#connection.connectionState === 'failed') this.close();
    };
    setTimeout(() => {
      if (this.#state === 'trying') this.close();
    }, MEET);
    this.#meet(meet).catch(() => this.close());
  }

  get state(): Way['state'] {
    return this.#state;
  }

  get final(): boolean {
    return this.#final;
  }

  get lasted(): number {
    return this.#lasted;
  }

  async #meet(meet: (browser: Side) => Promise<Meeting | null>) {
    const connection = this.#connection;
    const gathered = new Promise<void>((resolve) => {
      setTimeout(resolve, GATHER);
      connection.onicegatheringstatechange = () => {
        if (connection.iceGatheringState === 'complete') resolve();
      };
      connection.onicecandidate = ({ candidate }) => {
        if (candidate?.type === 'srflx') resolve();
      };
    });
    await connection.setLocalDescription();
    await gathered;
    const browser = sideOf(connection.localDescription?.sdp ?? '');
    if (!browser) throw new Error('nothing leads to this browser');
    if (this.#state === 'ended') return;
    const meeting = await meet(browser);
    if (!meeting) {
      this.#final = true;
      throw new Error('no direct way');
    }
    if (this.state === 'ended') return;
    const { depot, hash, size } = meeting;
    this.#hash = hashOf(hash);
    this.#size = size;
    await connection.setRemoteDescription({ type: 'answer', sdp: answerFor(depot) });
  }

  close() {
    if (this.#state === 'ended') return;
    if (this.#state === 'ready') this.#lasted = performance.now() - this.#opened;
    this.#state = 'ended';
    this.#channel.close();
    this.#connection.close();
    for (const part of this.#parts.values()) part.fail(new Error('the direct way is gone'));
    this.#parts.clear();
  }

  #take(data: ArrayBuffer) {
    if (data.byteLength < 4) return;
    const id = new DataView(data).getUint32(0);
    const part = this.#parts.get(id);
    if (!part) return;
    if (data.byteLength > 4) {
      part.push(new Uint8Array(data, 4));
    } else {
      this.#parts.delete(id);
      part.end();
    }
  }

  #ask(first: number, end: number): [number, Part] {
    const id = (this.#last += 1);
    const part = new Part(new Decoder(this.#hash!, this.#size, first, end));
    this.#parts.set(id, part);
    this.#channel.send(JSON.stringify({ type: 'read', id, first, end }));
    return [id, part];
  }

  /** The bytes from `start` to before `end`, checked, in order. Throws when
   * this way stops: what was given is still right. */
  async *read(start: number, end: number): AsyncGenerator<Uint8Array> {
    const last = Math.ceil(end / GROUP);
    let asked = Math.floor(start / GROUP);
    let at = asked * GROUP;
    const parts: [number, Part][] = [];
    try {
      while (at < end) {
        if (this.#state !== 'ready') throw new Error('the direct way is gone');
        while (parts.length < AHEAD && asked < last) {
          const next = Math.min((Math.floor(asked / PART) + 1) * PART, last);
          parts.push(this.#ask(asked, next));
          asked = next;
        }
        const groups = await parts[0]![1].next();
        if (!groups) {
          parts.shift();
          continue;
        }
        const from = at;
        const length = groups.reduce((sum, group) => sum + group.length, 0);
        at += length;
        const bytes = new Uint8Array(length);
        let place = 0;
        for (const group of groups) {
          bytes.set(group, place);
          place += group.length;
        }
        const kept = bytes.subarray(Math.max(start - from, 0), Math.max(end - from, 0));
        if (kept.length > 0) yield kept;
      }
    } catch (error) {
      // A depot that sends something else is not asked again.
      this.#final ||= error instanceof Corrupt;
      this.close();
      throw error;
    } finally {
      for (const [id] of parts) {
        this.#parts.delete(id);
        if (this.#channel.readyState === 'open') {
          this.#channel.send(JSON.stringify({ type: 'stop', id }));
        }
      }
    }
  }
}
