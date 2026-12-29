// The names inside an archive, read from its last bytes only: an archive of
// several gigabytes costs a few kilobytes. Nothing is unpacked.

const END = 0x06054b50;
const END_64 = 0x06064b50;
const LOCATOR_64 = 0x07064b50;
const ENTRY = 0x02014b50;
/** The end of an archive: 22 bytes, then a comment of 64 KB at most. */
const TAIL = 22 + 0xffff;
/** A list of names bigger than that is not worth reading. */
const MOST = 16 * 1024 * 1024;

async function read(file: Blob, from: number, to: number): Promise<DataView> {
  return new DataView(await file.slice(from, to).arrayBuffer());
}

/** `null`: not a zip archive, or one that cannot be read. */
export async function zipNames(file: Blob): Promise<string[] | null> {
  try {
    return await list(file);
  } catch {
    // Cut short: an offset leads outside of the file.
    return null;
  }
}

async function list(file: Blob): Promise<string[] | null> {
  const start = Math.max(0, file.size - TAIL);
  const tail = await read(file, start, file.size);
  let at = tail.byteLength - 22;
  while (at >= 0 && tail.getUint32(at, true) !== END) {
    at -= 1;
  }
  if (at < 0) {
    return null;
  }
  let size = tail.getUint32(at + 12, true);
  let offset = tail.getUint32(at + 16, true);
  const locator = at - 20;
  if (locator >= 0 && tail.getUint32(locator, true) === LOCATOR_64) {
    const where = Number(tail.getBigUint64(locator + 8, true));
    const end = await read(file, where, where + 56);
    if (end.getUint32(0, true) !== END_64) {
      return null;
    }
    size = Number(end.getBigUint64(40, true));
    offset = Number(end.getBigUint64(48, true));
  }
  if (size > MOST || offset + size > file.size) {
    return null;
  }
  const entries = await read(file, offset, offset + size);
  const text = new TextDecoder();
  const names: string[] = [];
  for (let next = 0; next < size;) {
    if (entries.getUint32(next, true) !== ENTRY) {
      return null;
    }
    const [name, extra, comment] = [28, 30, 32].map((field) =>
      entries.getUint16(next + field, true),
    ) as [number, number, number];
    names.push(text.decode(new Uint8Array(entries.buffer, next + 46, name)));
    next += 46 + name + extra + comment;
  }
  return names;
}
