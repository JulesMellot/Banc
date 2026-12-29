import { describe, expect, it } from 'vitest';

import { answerFor, sideOf } from './session';

const FINGERPRINT = '0a'.repeat(32);
const offer = (...candidates: string[]) =>
  [
    'v=0',
    'm=application 9 UDP/DTLS/SCTP webrtc-datachannel',
    'a=ice-ufrag:ab+/',
    'a=ice-pwd:' + 'p'.repeat(22),
    'a=fingerprint:sha-256 ' + FINGERPRINT.toUpperCase().match(/../g)!.join(':'),
    ...candidates.map((one) => `a=candidate:${one}`),
    '',
  ].join('\r\n');

describe('a session', () => {
  it('only says what a depot needs', () => {
    const side = sideOf(
      offer(
        '1 1 udp 2113937151 0b5a-41.local 50000 typ host generation 0',
        '2 1 udp 1677729535 5.6.7.8 41000 typ srflx raddr 0.0.0.0 rport 0',
        '3 1 tcp 1518280447 5.6.7.8 9 typ host tcptype active',
        '4 1 udp 1677729535 2606:4700::1 41000 typ srflx',
        '5 1 UDP 1677729535 5.6.7.8 41000 typ srflx',
      ),
    );
    expect(side).toEqual({
      ufrag: 'ab+/',
      password: 'p'.repeat(22),
      fingerprint: FINGERPRINT,
      addresses: ['5.6.7.8:41000'],
    });
    expect(sideOf(offer('1 1 udp 1 a.local 50000 typ host'))).toBeNull();
    expect(sideOf('')).toBeNull();
  });

  it('is written from values that were checked', () => {
    const side = {
      ufrag: 'abcd',
      password: 'p'.repeat(22),
      fingerprint: FINGERPRINT,
      addresses: ['5.6.7.8:41000', '192.168.1.20:41000'],
    };
    const text = answerFor(side);
    expect(sideOf(text)).toEqual(side);
    expect(text).toContain('a=setup:active');
    for (const wrong of [
      { ufrag: 'abcd\r\na=x:1' },
      { password: 'p\n' },
      { fingerprint: 'zz' },
      { addresses: ['5.6.7.8:41000 typ host\r\na=x'] },
      { addresses: ['evil.example:80'] },
    ]) {
      expect(() => answerFor({ ...side, ...wrong })).toThrow();
    }
  });
});
