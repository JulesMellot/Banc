import { describe, expect, it } from 'vitest';

import { t } from './i18n';
import { revokeQuestion } from './revoke';

describe('the question before a machine is revoked', () => {
  it('says what is lost with a depot, and only then', () => {
    const asked = (role: 'workstation' | 'depot' | 'render') =>
      t(revokeQuestion({ role }), { name: 'nas' });
    expect(asked('depot')).toContain('repart de zéro');
    expect(asked('depot')).not.toContain('{name}');
    expect(asked('workstation')).toBe(asked('render'));
    expect(asked('workstation')).not.toContain('repart de zéro');
  });
});
