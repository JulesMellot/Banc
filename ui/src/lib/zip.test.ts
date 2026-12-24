import { describe, expect, it } from 'vitest';

import { zipNames } from './zip';

/** An archive of empty files, stored without compression. */
function archive(names: string[], comment = ''): Uint8Array<ArrayBuffer> {
  const bytes: number[] = [];
  const u16 = (...values: number[]) => values.forEach((v) => bytes.push(v & 255, v >> 8));
  const u32 = (v: number) => u16(v & 0xffff, v >>> 16);
  const encoded = names.map((name) => [...new TextEncoder().encode(name)]);
  const offsets = encoded.map((name) => {
    const at = bytes.length;
    u32(0x04034b50);
    u16(20, 0, 0, 0, 0);
    u32(0);
    u32(0);
    u32(0);
    u16(name.length, 0);
    bytes.push(...name);
    return at;
  });
  const start = bytes.length;
  encoded.forEach((name, index) => {
    u32(0x02014b50);
    u16(20, 20, 0, 0, 0, 0);
    u32(0);
    u32(0);
    u32(0);
    u16(name.length, 0, 0, 0, 0);
    u32(0);
    u32(offsets[index]!);
    bytes.push(...name);
  });
  const size = bytes.length - start;
  u32(0x06054b50);
  u16(0, 0, names.length, names.length);
  u32(size);
  u32(start);
  u16(comment.length);
  bytes.push(...new TextEncoder().encode(comment));
  return Uint8Array.from(bytes);
}

const NAMES = ['Glow.ofx.bundle/Contents/Win64/Glow.ofx', 'Été/lisez-moi.txt'];

describe('the names inside an archive', () => {
  it('are read, with or without a comment at the end', async () => {
    expect(await zipNames(new Blob([archive(NAMES)]))).toEqual(NAMES);
    expect(await zipNames(new Blob([archive(NAMES, 'made by hand')]))).toEqual(NAMES);
    expect(await zipNames(new Blob([archive([])]))).toEqual([]);
  });

  it('are read in an archive of more than 4 GB', async () => {
    const whole = archive(NAMES);
    const view = new DataView(whole.buffer);
    const end = whole.length - 22;
    const [size, start] = [view.getUint32(end + 12, true), view.getUint32(end + 16, true)];
    const big = new DataView(new ArrayBuffer(56 + 20));
    big.setUint32(0, 0x06064b50, true);
    big.setBigUint64(40, BigInt(size), true);
    big.setBigUint64(48, BigInt(start), true);
    big.setUint32(56, 0x07064b50, true);
    big.setBigUint64(64, BigInt(end), true);
    view.setUint32(end + 12, 0xffffffff, true);
    view.setUint32(end + 16, 0xffffffff, true);
    const file = new Blob([whole.slice(0, end), big.buffer, whole.slice(end)]);
    expect(await zipNames(file)).toEqual(NAMES);
  });

  it('are not made up for another file, nor for one cut short', async () => {
    expect(await zipNames(new Blob(['not an archive']))).toBeNull();
    expect(await zipNames(new Blob([]))).toBeNull();
    const whole = archive(NAMES);
    expect(await zipNames(new Blob([whole.slice(0, -30)]))).toBeNull();
    expect(await zipNames(new Blob([whole.slice(60)]))).toBeNull();
    // Every offset is wrong: refused, not misread.
    expect(await zipNames(new Blob([new Uint8Array(500), whole]))).toBeNull();
  });
});
