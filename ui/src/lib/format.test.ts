import { describe, expect, it } from 'vitest';

import { ApiError } from './api';
import { duration, errorMessage, inSentence, systemText } from './format';

describe('duration', () => {
  it('goes from seconds to hours', () => {
    expect([45, 90, 3599, 3900].map(duration)).toEqual(['45 s', '2 min', '1 h 0 min', '1 h 5 min']);
  });
});

describe('errorMessage', () => {
  it('translates a known server code', () => {
    const error = new ApiError(401, 'bad_credentials', 'wrong name or password');
    expect(errorMessage(error)).toBe('Nom ou mot de passe incorrect.');
  });

  it('falls back for an unknown code or a foreign error', () => {
    expect(errorMessage(new ApiError(500, 'brand_new', 'x'))).toBe('Une erreur est survenue.');
    expect(errorMessage(new Error('boom'))).toBe('Une erreur est survenue.');
  });
});

describe('inSentence', () => {
  it('only touches the first letter', () => {
    expect(inSentence('En ligne')).toBe('en ligne');
    expect(inSentence('Éteint, vu par Banc')).toBe('éteint, vu par Banc');
    expect(inSentence('')).toBe('');
  });
});

describe('systemText', () => {
  it('names the system once', () => {
    expect(systemText('macOS', '15.2')).toBe('macOS 15.2');
    expect(systemText('Linux', 'Rocky 9.5')).toBe('Linux Rocky 9.5');
    expect(systemText('Linux', 'Debian GNU/Linux 13')).toBe('Debian GNU/Linux 13');
    expect(systemText('Windows', null)).toBe('Windows');
  });
});
