import { describe, expect, it } from 'vitest';

import { hold } from './holding';

function container(controller: object | null, refuses = false) {
  const said: unknown[] = [];
  const heard = new Set<() => void>();
  const it = {
    controller,
    said,
    registered: 0,
    unregistered: 0,
    register: async () => {
      if (refuses) throw new Error('private browsing');
      it.registered += 1;
    },
    getRegistration: async () => ({ unregister: async () => (it.unregistered += 1) }),
    ready: Promise.resolve({ active: { postMessage: (data: unknown) => said.push(data) } }),
    addEventListener: (_: string, one: () => void) => heard.add(one),
    removeEventListener: (_: string, one: () => void) => heard.delete(one),
    change: () => heard.forEach((one) => one()),
  };
  return it;
}
const as = (it: object) => it as unknown as ServiceWorkerContainer;

describe('the service worker of the page', () => {
  it('is not waited for when it is there', async () => {
    const there = container({});
    expect(await hold(as(there), true, 60_000)).toBe(true);
    expect(there.registered).toBe(1);
  });

  it('is waited for a moment on a first visit', async () => {
    const first = container(null);
    const held = hold(as(first), true, 60_000);
    setTimeout(first.change, 5);
    expect(await held).toBe(true);
    expect(first.said).toEqual(['claim']);
    expect(await hold(as(container(null)), true, 5)).toBe(false);
  });

  it('is done without, and leaves when nobody wants it', async () => {
    expect(await hold(undefined, true)).toBe(false);
    expect(await hold(as(container(null, true)), true)).toBe(false);
    const old = container({});
    expect(await hold(as(old), false)).toBe(false);
    expect([old.registered, old.unregistered]).toEqual([0, 1]);
  });
});
