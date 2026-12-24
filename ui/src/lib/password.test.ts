import { describe, expect, it } from 'vitest';

import { refusal } from './password';

describe('a new password', () => {
  const current = 'correct horse battery';
  const next = 'a better horse';

  it('is accepted when typed twice', () => {
    expect(refusal(current, next, next)).toBeNull();
    expect(refusal(current, 'é'.repeat(12), 'é'.repeat(12))).toBeNull();
  });

  it('says what is wrong', () => {
    expect(refusal(current, 'elevenchars', 'elevenchars')).toBe('error.weak_password');
    // 12 UTF-16 units, but 6 characters.
    expect(refusal(current, '🎬'.repeat(6), '🎬'.repeat(6))).toBe('error.weak_password');
    expect(refusal(current, next, `${next} `)).toBe('password.different');
    expect(refusal(current, current, current)).toBe('error.same_password');
  });
});
