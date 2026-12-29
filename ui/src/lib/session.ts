/** The few lines of a session description that matter for a connection with
 * one data channel. The rest never leaves the browser, and what the server
 * answers is only these values, never a text to trust. */

/** As in `banc_proto::viewer::Side`. */
export interface Side {
  ufrag: string;
  password: string;
  fingerprint: string;
  addresses: string[];
}

const MOST = 8;
const TOKEN = /^[A-Za-z0-9+/]{4,256}$/;
const FINGERPRINT = /^[0-9a-f]{64}$/;
const ADDRESS = /^(\d{1,3}(?:\.\d{1,3}){3}):(\d{1,5})$/;

/** What this browser says of itself. `null`: nothing that leads to it. */
export function sideOf(sdp: string): Side | null {
  const lines = sdp.split(/\r?\n/);
  const find = (name: string) =>
    lines.find((line) => line.startsWith(`a=${name}:`))?.slice(name.length + 3);
  const fingerprint = /^sha-256 ([0-9a-f:]+)$/i.exec(find('fingerprint') ?? '')?.[1];
  const addresses = new Set<string>();
  for (const line of lines) {
    // a=candidate:<foundation> <component> <protocol> <priority> <address> <port> typ …
    const parts = line.split(' ');
    if (!parts[0]?.startsWith('a=candidate:') || parts[2]?.toLowerCase() !== 'udp') continue;
    const address = `${parts[4]}:${parts[5]}`;
    // Neither a name of the local network (`.local`), nor IPv6.
    if (ADDRESS.test(address)) addresses.add(address);
  }
  const [ufrag, password] = [find('ice-ufrag'), find('ice-pwd')];
  if (!ufrag || !password || !fingerprint || addresses.size === 0) return null;
  return {
    ufrag,
    password,
    fingerprint: fingerprint.replaceAll(':', '').toLowerCase(),
    addresses: [...addresses].slice(0, MOST),
  };
}

/** The answer of a depot, as a browser reads it. Throws on anything else than
 * the values expected: they end up in a text of several lines. */
export function answerFor(side: Side): string {
  if (
    !TOKEN.test(side.ufrag) ||
    !TOKEN.test(side.password) ||
    !FINGERPRINT.test(side.fingerprint) ||
    !side.addresses.every((address) => ADDRESS.test(address))
  ) {
    throw new Error('not a session');
  }
  const candidates = side.addresses.slice(0, MOST).map((address, at) => {
    const [, ip, port] = ADDRESS.exec(address)!;
    return `a=candidate:${at + 1} 1 udp ${2130706431 - at} ${ip} ${port} typ host`;
  });
  return [
    'v=0',
    'o=- 1 1 IN IP4 0.0.0.0',
    's=-',
    't=0 0',
    'a=group:BUNDLE 0',
    'm=application 9 UDP/DTLS/SCTP webrtc-datachannel',
    'c=IN IP4 0.0.0.0',
    'a=mid:0',
    `a=ice-ufrag:${side.ufrag}`,
    `a=ice-pwd:${side.password}`,
    `a=fingerprint:sha-256 ${side.fingerprint.toUpperCase().match(/../g)!.join(':')}`,
    'a=setup:active',
    'a=sctp-port:5000',
    'a=max-message-size:1024',
    ...candidates,
    'a=end-of-candidates',
    '',
  ].join('\r\n');
}
