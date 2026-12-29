import { expect, it } from 'vitest';

import { nextTab } from './tabs';

it('goes around with the arrows', () => {
  expect(nextTab('ArrowRight', 3, 4)).toBe(0);
  expect(nextTab('ArrowLeft', 0, 4)).toBe(3);
  expect(nextTab('Home', 2, 4)).toBe(0);
  expect(nextTab('End', 0, 4)).toBe(3);
  expect(nextTab('a', 1, 4)).toBeNull();
});
