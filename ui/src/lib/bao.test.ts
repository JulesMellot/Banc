import { describe, expect, it } from 'vitest';

import streams from '../../../crates/banc-blobs/tests/stream.json';
import { Corrupt, Decoder, GROUP, groupValue, hashOf } from './bao';

const content = (size: number) => Uint8Array.from({ length: size }, (_, at) => at % 251);
const bytesOf = (hex: string) => Uint8Array.from(hex.match(/../g) ?? [], (b) => parseInt(b, 16));
const hexOf = (value: Uint32Array) =>
  [...new Uint8Array(value.buffer)].map((b) => b.toString(16).padStart(2, '0')).join('');

/** After the answer of the transfer protocol: a length, then JSON. */
function groupsOf(hex: string): Uint8Array {
  const all = bytesOf(hex);
  const length = new DataView(all.buffer).getUint32(0);
  expect(new TextDecoder().decode(all.subarray(4, 4 + length))).toContain('found');
  return all.subarray(4 + length);
}

describe('the parts of a file', () => {
  it('are hashed as BLAKE3 does', () => {
    // The test vectors of BLAKE3, for files of one group.
    for (const [size, hash] of [
      [0, 'af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262'],
      [1, '2d3adedff11b61f14c886e35afa036736dcd87a74d27b5c1510225d0f592e213'],
      [1024, '42214739f095a406f3fc83deb889744ac00df831c10daa55189b5d121c855af7'],
      [1025, 'd00278ae47eb27b34faecf67b4fe263f82d5412916c1ffd97c8cb7fb814b8444'],
      [16384, 'f875d6646de28985646f34ee13be9a576fd515f76b5b0a26bb324735041ddde4'],
    ] as const) {
      expect(hexOf(groupValue(content(size), 0, true))).toBe(hash);
    }
  });

  it('are read as a depot sends them, however they arrive', () => {
    for (const { size, hash, first, stream } of streams) {
      const sent = groupsOf(stream);
      for (const step of [1, 63, sent.length]) {
        const decoder = new Decoder(hashOf(hash), size, first, first + 1);
        const groups = [];
        for (let at = 0; at < sent.length; at += step) {
          expect(decoder.finished).toBe(false);
          decoder.push(sent.slice(at, at + step));
          const group = decoder.next();
          if (group) groups.push(group);
        }
        expect(decoder.finished).toBe(true);
        expect(groups).toEqual([content(size).slice(first * GROUP)]);
      }
    }
  });

  it('are refused as soon as one bit differs', () => {
    const { size, hash, first, stream } = streams[3]!;
    const sent = groupsOf(stream);
    for (let at = 0; at < sent.length; at += 1) {
      const wrong = sent.slice();
      wrong[at]! ^= 1;
      const decoder = new Decoder(hashOf(hash), size, first, first + 1);
      decoder.push(wrong);
      expect(() => decoder.next(), `byte ${at}`).toThrow(Corrupt);
    }
    // The right bytes of another place, or of another file.
    const elsewhere = new Decoder(hashOf(hash), size, first - 1, first);
    elsewhere.push(sent);
    expect(() => elsewhere.next()).toThrow(Corrupt);
    const other = new Decoder(hashOf(streams[4]!.hash), size, first, first + 1);
    other.push(sent);
    expect(() => other.next()).toThrow(Corrupt);
  });
});
