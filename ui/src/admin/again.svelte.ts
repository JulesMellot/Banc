import { untrack } from 'svelte';

/** Reads again with the clock of the team, at most once in `every` seconds. */
export function again(clock: () => number, read: () => unknown, every = 1): void {
  let readAt = untrack(clock);
  $effect(() => {
    const now = clock();
    if (now - readAt >= every) {
      readAt = now;
      untrack(read);
    }
  });
}
