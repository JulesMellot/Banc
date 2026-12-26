/** Checks the parts of a file against its BLAKE3 hash, as they arrive.
 *
 * A depot sends groups of 16 KiB in the order of the tree of BLAKE3, with the
 * pairs of hashes that tie them to the hash of the whole file: the protocol of
 * `banc_blobs::transfer`. The hash comes from the server. A byte that this
 * lets through is a byte of the file, whoever sent it. */

export const GROUP = 16 * 1024;
const CHUNK = 1024;
const BLOCK = 64;
const CHUNK_START = 1;
const CHUNK_END = 2;
const PARENT = 4;
const ROOT = 8;

// prettier-ignore
const IV = new Uint32Array([
  0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
]);
/** The order of the 16 words in each of the 7 rounds. */
const ORDER = (() => {
  const next = [2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8];
  const all = new Uint8Array(7 * 16);
  for (let at = 0; at < 16; at++) all[at] = at;
  for (let at = 16; at < all.length; at++) all[at] = all[at - 16 + next[at % 16]! - (at % 16)]!;
  return all;
})();

/** One block of 16 words at `at` of `m`, into the chaining value `cv`. In
 * local variables: this is where the time goes. */
function compress(
  cv: Uint32Array,
  m: Uint32Array,
  at: number,
  counter: number,
  length: number,
  flags: number,
) {
  let [a0, a1, a2, a3, b0, b1, b2, b3] = [
    cv[0]! | 0,
    cv[1]! | 0,
    cv[2]! | 0,
    cv[3]! | 0,
    cv[4]! | 0,
    cv[5]! | 0,
    cv[6]! | 0,
    cv[7]! | 0,
  ];
  let c0 = IV[0]! | 0;
  let c1 = IV[1]! | 0;
  let c2 = IV[2]! | 0;
  let c3 = IV[3]! | 0;
  let d0 = counter | 0;
  let d1 = (counter / 0x100000000) | 0;
  let d2 = length;
  let d3 = flags;
  for (let s = 0; s < 112; s += 16) {
    // The columns.
    a0 = (a0 + b0 + m[at + ORDER[s]!]!) | 0;
    d0 ^= a0;
    d0 = (d0 >>> 16) | (d0 << 16);
    c0 = (c0 + d0) | 0;
    b0 ^= c0;
    b0 = (b0 >>> 12) | (b0 << 20);
    a0 = (a0 + b0 + m[at + ORDER[s + 1]!]!) | 0;
    d0 ^= a0;
    d0 = (d0 >>> 8) | (d0 << 24);
    c0 = (c0 + d0) | 0;
    b0 ^= c0;
    b0 = (b0 >>> 7) | (b0 << 25);

    a1 = (a1 + b1 + m[at + ORDER[s + 2]!]!) | 0;
    d1 ^= a1;
    d1 = (d1 >>> 16) | (d1 << 16);
    c1 = (c1 + d1) | 0;
    b1 ^= c1;
    b1 = (b1 >>> 12) | (b1 << 20);
    a1 = (a1 + b1 + m[at + ORDER[s + 3]!]!) | 0;
    d1 ^= a1;
    d1 = (d1 >>> 8) | (d1 << 24);
    c1 = (c1 + d1) | 0;
    b1 ^= c1;
    b1 = (b1 >>> 7) | (b1 << 25);

    a2 = (a2 + b2 + m[at + ORDER[s + 4]!]!) | 0;
    d2 ^= a2;
    d2 = (d2 >>> 16) | (d2 << 16);
    c2 = (c2 + d2) | 0;
    b2 ^= c2;
    b2 = (b2 >>> 12) | (b2 << 20);
    a2 = (a2 + b2 + m[at + ORDER[s + 5]!]!) | 0;
    d2 ^= a2;
    d2 = (d2 >>> 8) | (d2 << 24);
    c2 = (c2 + d2) | 0;
    b2 ^= c2;
    b2 = (b2 >>> 7) | (b2 << 25);

    a3 = (a3 + b3 + m[at + ORDER[s + 6]!]!) | 0;
    d3 ^= a3;
    d3 = (d3 >>> 16) | (d3 << 16);
    c3 = (c3 + d3) | 0;
    b3 ^= c3;
    b3 = (b3 >>> 12) | (b3 << 20);
    a3 = (a3 + b3 + m[at + ORDER[s + 7]!]!) | 0;
    d3 ^= a3;
    d3 = (d3 >>> 8) | (d3 << 24);
    c3 = (c3 + d3) | 0;
    b3 ^= c3;
    b3 = (b3 >>> 7) | (b3 << 25);

    // The diagonals.
    a0 = (a0 + b1 + m[at + ORDER[s + 8]!]!) | 0;
    d3 ^= a0;
    d3 = (d3 >>> 16) | (d3 << 16);
    c2 = (c2 + d3) | 0;
    b1 ^= c2;
    b1 = (b1 >>> 12) | (b1 << 20);
    a0 = (a0 + b1 + m[at + ORDER[s + 9]!]!) | 0;
    d3 ^= a0;
    d3 = (d3 >>> 8) | (d3 << 24);
    c2 = (c2 + d3) | 0;
    b1 ^= c2;
    b1 = (b1 >>> 7) | (b1 << 25);

    a1 = (a1 + b2 + m[at + ORDER[s + 10]!]!) | 0;
    d0 ^= a1;
    d0 = (d0 >>> 16) | (d0 << 16);
    c3 = (c3 + d0) | 0;
    b2 ^= c3;
    b2 = (b2 >>> 12) | (b2 << 20);
    a1 = (a1 + b2 + m[at + ORDER[s + 11]!]!) | 0;
    d0 ^= a1;
    d0 = (d0 >>> 8) | (d0 << 24);
    c3 = (c3 + d0) | 0;
    b2 ^= c3;
    b2 = (b2 >>> 7) | (b2 << 25);

    a2 = (a2 + b3 + m[at + ORDER[s + 12]!]!) | 0;
    d1 ^= a2;
    d1 = (d1 >>> 16) | (d1 << 16);
    c0 = (c0 + d1) | 0;
    b3 ^= c0;
    b3 = (b3 >>> 12) | (b3 << 20);
    a2 = (a2 + b3 + m[at + ORDER[s + 13]!]!) | 0;
    d1 ^= a2;
    d1 = (d1 >>> 8) | (d1 << 24);
    c0 = (c0 + d1) | 0;
    b3 ^= c0;
    b3 = (b3 >>> 7) | (b3 << 25);

    a3 = (a3 + b0 + m[at + ORDER[s + 14]!]!) | 0;
    d2 ^= a3;
    d2 = (d2 >>> 16) | (d2 << 16);
    c1 = (c1 + d2) | 0;
    b0 ^= c1;
    b0 = (b0 >>> 12) | (b0 << 20);
    a3 = (a3 + b0 + m[at + ORDER[s + 15]!]!) | 0;
    d2 ^= a3;
    d2 = (d2 >>> 8) | (d2 << 24);
    c1 = (c1 + d2) | 0;
    b0 ^= c1;
    b0 = (b0 >>> 7) | (b0 << 25);
  }
  cv[0] = a0 ^ c0;
  cv[1] = a1 ^ c1;
  cv[2] = a2 ^ c2;
  cv[3] = a3 ^ c3;
  cv[4] = b0 ^ d0;
  cv[5] = b1 ^ d1;
  cv[6] = b2 ^ d2;
  cv[7] = b3 ^ d3;
}

/** Aligned, and followed by zeros. Every browser is little-endian. */
const held = new Uint8Array(GROUP + BLOCK);
const words = new Uint32Array(held.buffer);
/** One value per level of the 16 chunks of a group. */
const pair = new Uint32Array(16);

function chunk(start: number, length: number, counter: number, root: number): Uint32Array {
  const cv = IV.slice();
  for (let at = 0; at === 0 || at < length; at += BLOCK) {
    const size = Math.min(BLOCK, length - at);
    const ends = at + BLOCK >= length ? CHUNK_END | root : 0;
    compress(cv, words, (start + at) >> 2, counter, size, (at === 0 ? CHUNK_START : 0) | ends);
  }
  return cv;
}

function join(left: Uint32Array, right: Uint32Array, root: number): Uint32Array {
  pair.set(left);
  pair.set(right, 8);
  const cv = IV.slice();
  compress(cv, pair, 0, 0, BLOCK, PARENT | root);
  return cv;
}

function subtree(start: number, length: number, counter: number, root: number): Uint32Array {
  if (length <= CHUNK) return chunk(start, length, counter, root);
  const left = half(Math.ceil(length / CHUNK)) * CHUNK;
  return join(
    subtree(start, left, counter, 0),
    subtree(start + left, length - left, counter + left / CHUNK, 0),
    root,
  );
}

/** The largest power of two under `count`: the left side of a tree. */
function half(count: number): number {
  let left = 1;
  while (left * 2 < count) left *= 2;
  return left;
}

/** The value of one group, the `index`-th of its file. */
export function groupValue(bytes: Uint8Array, index: number, alone: boolean): Uint32Array {
  held.set(bytes);
  held.fill(0, bytes.length, bytes.length + BLOCK);
  return subtree(0, bytes.length, index * (GROUP / CHUNK), alone ? ROOT : 0);
}

function value(bytes: Uint8Array): Uint32Array {
  return new Uint32Array(bytes.slice().buffer);
}

function same(a: Uint32Array, b: Uint32Array): boolean {
  return a.every((word, at) => word === b[at]);
}

export function hashOf(hex: string): Uint32Array {
  const bytes = hex.match(/^[0-9a-f]{64}$/i) ? hex.match(/../g) : null;
  if (!bytes) throw new Error('not a hash');
  return value(Uint8Array.from(bytes, (byte) => parseInt(byte, 16)));
}

/** What arrived is not this file. */
export class Corrupt extends Error {}

interface Node {
  expected: Uint32Array;
  /** In groups. */
  start: number;
  count: number;
}

/** The groups from `first` to before `end`, checked one by one. */
export class Decoder {
  readonly #size: number;
  readonly #range: [number, number];
  readonly #nodes: Node[];
  #waiting: Uint8Array[] = [];
  #held = 0;

  constructor(hash: Uint32Array, size: number, first: number, end: number) {
    this.#size = size;
    this.#range = [first, end];
    this.#nodes = [{ expected: hash, start: 0, count: Math.ceil(size / GROUP) }];
  }

  push(bytes: Uint8Array) {
    if (bytes.length === 0) return;
    this.#waiting.push(bytes);
    this.#held += bytes.length;
  }

  /** The next group. `null`: more has to arrive, or it is the end. */
  next(): Uint8Array | null {
    const whole = Math.ceil(this.#size / GROUP);
    for (;;) {
      const node = this.#nodes.at(-1);
      if (!node) return null;
      const { expected, start, count } = node;
      if (start >= this.#range[1] || start + count <= this.#range[0]) {
        this.#nodes.pop();
        continue;
      }
      if (count === 1) {
        const bytes = this.#take(Math.min(GROUP, this.#size - start * GROUP));
        if (!bytes) return null;
        this.#check(groupValue(bytes, start, whole === 1), expected);
        this.#nodes.pop();
        return bytes;
      }
      const bytes = this.#take(BLOCK);
      if (!bytes) return null;
      const both = value(bytes);
      const [left, right] = [both.slice(0, 8), both.slice(8)];
      this.#check(join(left, right, count === whole ? ROOT : 0), expected);
      const split = half(count);
      this.#nodes.pop();
      this.#nodes.push({ expected: right, start: start + split, count: count - split });
      this.#nodes.push({ expected: left, start, count: split });
    }
  }

  /** Every group was given. */
  get finished(): boolean {
    return this.#nodes.every(
      ({ start, count }) => start >= this.#range[1] || start + count <= this.#range[0],
    );
  }

  #check(found: Uint32Array, expected: Uint32Array) {
    if (!same(found, expected)) throw new Corrupt('this is not the file');
  }

  #take(length: number): Uint8Array | null {
    if (this.#held < length) return null;
    const first = this.#waiting[0]!;
    this.#held -= length;
    if (first.length >= length) {
      if (first.length === length) this.#waiting.shift();
      else this.#waiting[0] = first.subarray(length);
      return first.subarray(0, length);
    }
    const all = new Uint8Array(length);
    for (let at = 0; at < length;) {
      const one = this.#waiting[0]!;
      const part = one.subarray(0, length - at);
      all.set(part, at);
      at += part.length;
      if (part.length === one.length) this.#waiting.shift();
      else this.#waiting[0] = one.subarray(part.length);
    }
    return all;
  }
}
