import { expect, it } from 'vitest';

const files = Object.keys(import.meta.glob(['../**/*.svelte', '../**/*.ts']));

// `./station.svelte` finds `Station.svelte` on macOS and Windows, even when
// `station.svelte.ts` was meant. Linux, where the tests run, sees two names.
it('has no two modules whose names differ only by case', () => {
  const seen = new Map<string, string>();
  const twins: string[][] = [];
  for (const file of files) {
    const name = file.replace(/\.ts$/, '').toLowerCase();
    const other = seen.get(name);
    if (other) {
      twins.push([other, file]);
    }
    seen.set(name, file);
  }
  expect(files.length).toBeGreaterThan(50);
  expect(twins).toEqual([]);
});
