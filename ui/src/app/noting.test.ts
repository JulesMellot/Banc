import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { Noting, type Said } from './noting.svelte';

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

function clip(send: (said: Said) => Promise<{ sent: boolean }> = async () => ({ sent: true })) {
  const asked = vi.fn(send);
  const onSaved = vi.fn();
  return { noting: new Noting({ good: false, note: '' }, asked, onSaved), asked, onSaved };
}

describe('what a person says of a clip', () => {
  it('is saved once they stop writing, or at once for the mark', async () => {
    const { noting, asked, onSaved } = clip();
    for (const note of ['l', 'la', 'la bonne ']) noting.write(note);
    expect(asked).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1000);
    expect(asked.mock.calls).toEqual([[{ good: false, note: 'la bonne' }]]);
    noting.mark();
    await vi.advanceTimersByTimeAsync(0);
    expect(onSaved).toHaveBeenLastCalledWith({ good: true, note: 'la bonne' });
    await noting.save();
    expect(asked).toHaveBeenCalledTimes(2);
  });

  it('is sent again when it changed meanwhile, one at a time', async () => {
    let end: (answer: { sent: boolean }) => void = () => undefined;
    const { noting, asked } = clip(() => new Promise((done) => (end = done)));
    noting.mark();
    noting.write('la bonne');
    void noting.save();
    expect(asked).toHaveBeenCalledTimes(1);
    end({ sent: true });
    await vi.advanceTimersByTimeAsync(0);
    expect(asked).toHaveBeenLastCalledWith({ good: true, note: 'la bonne' });
    end({ sent: false });
    await vi.advanceTimersByTimeAsync(0);
    expect([asked.mock.calls.length, noting.waits]).toEqual([2, true]);
  });

  it('stays on the screen when it could not be written', async () => {
    const send = vi
      .fn<(said: Said) => Promise<{ sent: boolean }>>()
      .mockRejectedValueOnce({ code: 'project_disk', message: '' })
      .mockResolvedValue({ sent: true });
    const { noting } = clip(send);
    noting.write('la bonne');
    await noting.save();
    expect([noting.note, noting.error !== '']).toEqual(['la bonne', true]);
    await noting.save();
    expect([send.mock.calls.length, noting.error]).toEqual([2, '']);
  });
});
