import { describe, expect, it, vi } from 'vitest';

import { Frames } from './frames';

const settle = () => new Promise((done) => setTimeout(done));

function reader() {
  const ends: Record<string, { done: (image: string) => void; fail: () => void }> = {};
  const read = vi.fn(
    (address: string) =>
      new Promise<string>(
        (done, fail) => (ends[address] = { done, fail: () => fail(new Error()) }),
      ),
  );
  return { ends, read };
}

describe('the first images', () => {
  it('are read a few at a time, in the order asked', async () => {
    const { ends, read } = reader();
    const frames = new Frames(read, () => undefined);
    const tell = vi.fn();
    for (const one of ['a', 'b', 'c', 'd']) frames.ask(one, tell);
    expect(read.mock.calls.flat()).toEqual(['a', 'b', 'c']);
    ends.b!.done('B');
    await settle();
    expect(tell).toHaveBeenCalledExactlyOnceWith('B');
    expect(read).toHaveBeenLastCalledWith('d');
  });

  it('are not read for a clip that nobody looks at any more', async () => {
    const { ends, read } = reader();
    const frames = new Frames(read, () => undefined);
    const stops = ['a', 'b', 'c', 'd', 'e'].map((one) => frames.ask(one, () => undefined));
    stops[3]!();
    ends.a!.done('A');
    await settle();
    expect(read.mock.calls.flat()).toEqual(['a', 'b', 'c', 'e']);
  });

  it('are read once, also when it failed, until someone comes back', async () => {
    const { ends, read } = reader();
    const frames = new Frames(read, () => undefined);
    const tell = vi.fn();
    frames.ask('a', tell);
    frames.ask('a', (image) => tell(image));
    ends.a!.fail();
    await settle();
    expect(tell.mock.calls).toEqual([[null], [null]]);
    frames.ask('a', tell);
    expect(read).toHaveBeenCalledTimes(1);
    frames.again();
    frames.ask('a', tell);
    expect(read).toHaveBeenCalledTimes(2);
  });

  it('do not fill the memory', async () => {
    const drop = vi.fn();
    const frames = new Frames((address) => Promise.resolve(address), drop);
    for (let n = 0; n < 200; n += 1) frames.ask(String(n), () => undefined);
    await vi.waitFor(() => expect(drop).toHaveBeenCalledTimes(40));
    expect(drop).toHaveBeenCalledWith('0');
  });
});
