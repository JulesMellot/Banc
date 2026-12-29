import { describe, expect, it } from 'vitest';
import { t } from './i18n';
import { wayText, whyKey, type Way } from './link';

const way = (more: Partial<Way> = {}): Way => ({
  relayed: false,
  since_secs: 10,
  latency_ms: 14,
  ...more,
});

describe('how a link travels', () => {
  it('says the way, since when, and the latency of now', () => {
    expect(wayText(way())).toBe("Directe depuis moins d'une minute, 14 ms");
    expect(wayText(way({ relayed: true, since_secs: 200, latency_ms: 56 }))).toBe(
      'Par le relais depuis 3 min, 56 ms',
    );
    expect(wayText(way({ since_secs: 7300, latency_ms: null }))).toBe('Directe depuis 2 h');
    expect(wayText(way({ since_secs: 90_000 }))).toBe('Directe depuis 1 jour, 14 ms');
    expect(wayText(way({ since_secs: 200_000 }))).toBe('Directe depuis 2 jours, 14 ms');
  });

  it('names the side that is in the way, from the window and from the web admin', () => {
    const blocked = way({ relayed: true, why: 'blocked_here' });
    expect(whyKey(blocked, 'machine')).toBe('link.why.blocked_machine');
    expect(whyKey(blocked, 'server')).toBe('link.why.blocked_server');
    const other = way({ relayed: true, why: 'changing_there' });
    expect(whyKey(other, 'machine')).toBe('link.why.changing_server');
    expect(whyKey(other, 'server')).toBe('link.why.changing_machine');
  });

  it('has nothing to explain about a direct link, and a word for the unknown', () => {
    expect(whyKey(way({ why: 'searching' }), 'machine')).toBeNull();
    const newer = way({ relayed: true, why: 'tomorrow' as never });
    expect(t(whyKey(newer, 'machine') ?? 'link.moment')).toContain('relais');
  });
});
