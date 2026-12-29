// The parts of dev/direct-video.sh that are not the product: two services that
// tell addresses, the admin, and someone who watches the video.
import dgram from 'node:dgram';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import net from 'node:net';

const SERVER = '5.6.7.10';
const NAMES = { 'one.example': [5, 6, 7, 53], 'two.example': [5, 6, 7, 54] };
const dir = process.env.BANC_STATE;
const [role, name] = process.argv.slice(2);

// ------------------------------------------------ an address, and a name

function services() {
  const stun = dgram.createSocket('udp4');
  stun.on('message', (question, { address, port }) => {
    if (question.length < 20 || question.readUInt16BE(0) !== 1) return;
    const answer = Buffer.alloc(32);
    answer.writeUInt16BE(0x101, 0);
    answer.writeUInt16BE(12, 2);
    question.copy(answer, 4, 4, 20);
    answer.writeUInt16BE(0x20, 20);
    answer.writeUInt16BE(8, 22);
    answer[25] = 1;
    answer.writeUInt16BE(port ^ 0x2112, 26);
    const cookie = [0x21, 0x12, 0xa4, 0x42];
    address.split('.').forEach((part, at) => (answer[28 + at] = Number(part) ^ cookie[at]));
    stun.send(answer, port, address);
  });
  stun.bind(3478);
  const dns = dgram.createSocket('udp4');
  dns.on('message', (question, { address, port }) => {
    const labels = [];
    let at = 12;
    while (question[at]) {
      labels.push(question.toString('latin1', at + 1, at + 1 + question[at]));
      at += question[at] + 1;
    }
    const ip = NAMES[labels.join('.').toLowerCase()];
    const found = ip && question.readUInt16BE(at + 1) === 1;
    const answer = Buffer.from(question.subarray(0, at + 5));
    answer.writeUInt16BE(ip ? 0x8580 : 0x8583, 2);
    answer.writeUInt16BE(found ? 1 : 0, 6);
    answer.writeUInt32BE(0, 8);
    const record = found ? [0xc0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, ...ip] : [];
    dns.send(Buffer.concat([answer, Buffer.from(record)]), port, address);
  });
  dns.bind(53);
}

/** http://localhost:8080 leads to the server, and counts what comes back. */
let received = 0;
function forward() {
  const listener = net.createServer((near) => {
    const far = net.connect(8080, SERVER);
    far.on('data', (data) => (received += data.length));
    near.pipe(far).pipe(near);
    near.on('error', () => far.destroy());
    far.on('error', () => near.destroy());
    near.on('close', () => far.destroy());
    far.on('close', () => near.destroy());
  });
  return new Promise((ready) => listener.listen(8080, '127.0.0.1', ready));
}

// -------------------------------------------------------------- the admin

const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
async function api(method, path, body) {
  const cookie = role === 'prepare' ? (api.cookie ?? '') : fs.readFileSync(`${dir}/cookie`, 'utf8');
  const response = await fetch(`http://localhost:8080/api/v1/${path}`, {
    method,
    headers: { 'content-type': 'application/json', cookie },
    body: body && JSON.stringify(body),
  });
  const set = response.headers.get('set-cookie');
  if (set) api.cookie = set.split(';')[0];
  const text = await response.text();
  if (!response.ok) throw new Error(`${method} ${path}: ${response.status} ${text}`);
  return text === '' ? null : JSON.parse(text);
}

async function prepare() {
  const token = fs.readFileSync(`${dir}/server/setup-token`, 'utf8').trim();
  for (let left = 50; ; left -= 1) {
    try {
      await api('GET', 'info');
      break;
    } catch (error) {
      if (left === 0) throw error;
      await sleep(100);
    }
  }
  await api('POST', 'admin/setup', { token, name: 'dev', password: 'correct horse battery' });
  // The key of packaging/depot/smoke-test.sh, which exists for tests only.
  await api('PUT', 'admin/admin-key', {
    public_key: '9109db55f79797a396462fb895c2adcea7e8683c2f3056c07a5475155537b73e',
    signature:
      '8bfc37dbec608e6c112c5f3d9493a11a3a7b7e2f23e5aea248dab6f8b5a07aee30442b186fd91eb3d2f6248b76ac51110ec32bbe0f76d6455e588bb1bc672a03',
  });
  for (const [file, machine_role] of [
    ['depot', 'depot'],
    ['station', 'workstation'],
  ]) {
    const invite = { user_name: file, person_role: 'editor', machine_role };
    const { link } = await api('POST', 'admin/invites', invite);
    fs.writeFileSync(`${dir}/${file}.link`, link);
  }
  fs.writeFileSync(`${dir}/cookie`, api.cookie);
}

async function share() {
  const asked = { project: 1, path: 'Exports/film.mov', title: 'Film', days: 1 };
  for (let left = 200; ; left -= 1) {
    try {
      const { address } = await api('POST', 'admin/reviews', asked);
      fs.writeFileSync(`${dir}/address`, address);
      return;
    } catch (error) {
      // The depot is fetching it.
      if (left === 0) throw error;
      await sleep(100);
    }
  }
}

// ------------------------------------------------------ someone who watches

const say = (text) => console.log(`   ${text}`);
const MB = 1e6;
/** Datagrams that came to this home. */
function datagrams() {
  const lines = fs.readFileSync('/proc/net/snmp', 'utf8').split('\n');
  const values = lines.filter((line) => line.startsWith('Udp:'))[1];
  return Number(values.split(' ')[1]);
}

async function visit(browser, { plays = 3000 } = {}) {
  const page = await (await browser.newContext()).newPage();
  page.on('pageerror', (error) => say(`error in the page: ${error.message}`));
  page.on('response', async (response) => {
    if (!response.url().endsWith('/direct') || response.ok()) return;
    say(`no direct way: ${response.status()} ${await response.text().catch(() => '')}`);
  });
  const from = Date.now();
  await page.goto(fs.readFileSync(`${dir}/address`, 'utf8'));
  const video = page.locator('video');
  await video.waitFor({ state: 'attached', timeout: 15_000 });
  await page.waitForFunction(() => document.querySelector('video')?.readyState >= 2, null, {
    polling: 20,
    timeout: 20_000,
  });
  const first = Date.now() - from;
  await video.evaluate((it) => {
    it.muted = true;
    it.stalls = 0;
    it.addEventListener('waiting', () => (it.stalls += 1));
    return it.play();
  });
  await sleep(plays);
  return { page, video, first };
}

/** Whole seconds and one third: never on an image that decodes by itself. */
async function seeks(video) {
  const times = [];
  for (const to of [30.33, 5.33, 50.33, 12.33, 40.33]) {
    times.push(
      await video.evaluate(
        (it, to) =>
          new Promise((done) => {
            const from = performance.now();
            it.addEventListener('seeked', () => done(Math.round(performance.now() - from)), {
              once: true,
            });
            setTimeout(() => done(-1), 10_000);
            it.currentTime = to;
          }),
        to,
      ),
    );
    await sleep(400);
  }
  return times;
}

/** 40 MB of the video, as fast as they come, while nothing else plays. */
async function speed({ page, video }) {
  const address = await video.evaluate((it) => (it.pause(), it.currentSrc));
  await sleep(1000);
  const ms = await page.evaluate(async (address) => {
    const from = performance.now();
    const answer = await fetch(address, { headers: { range: 'bytes=60000000-99999999' } });
    if ((await answer.arrayBuffer()).byteLength !== 40e6) throw new Error('cut short');
    return performance.now() - from;
  }, address);
  return `${(40_000 / ms).toFixed(1)} MB/s`;
}

/** What the depot takes: memory, and processor since it started. */
function depot() {
  const pid = fs.readFileSync(`${dir}/depot.pid`, 'utf8').trim();
  const rss = /VmRSS:\s+(\d+)/.exec(fs.readFileSync(`/proc/${pid}/status`, 'utf8'))[1];
  const times = fs.readFileSync(`/proc/${pid}/stat`, 'utf8').split(') ')[1].split(' ');
  return { rss: Number(rss) / 1024, cpu: (Number(times[11]) + Number(times[12])) / 100 };
}

async function watch() {
  const kind = process.env.BANC_CASE;
  await forward();
  const playwright = createRequire(`${process.env.PLAYWRIGHT}/`)('playwright');
  let browser = await playwright[name].launch();
  const wanted = kind === 'plain' || kind === 'lost' || kind === 'cut';
  let failed = false;
  const expect = (what, right) => {
    if (right) return;
    failed = true;
    say(`WRONG: ${what}`);
  };
  const listed = async () => (await api('GET', 'admin/reviews?project=1'))[0];

  const rest = depot();
  const { page, video, first } = await visit(browser);
  const direct = async () => (await listed()).watched_direct;
  const state = () =>
    video.evaluate((it) => ({
      at: it.currentTime,
      paused: it.paused,
      stalls: it.stalls,
      ahead: it.buffered.length ? it.buffered.end(it.buffered.length - 1) - it.currentTime : 0,
    }));

  if (kind === 'lost') {
    expect('direct before', await direct());
    fs.writeFileSync(`${dir}/plays`, '');
    // Somewhere that is not there yet, once nothing arrives any more.
    await sleep(500);
    const before = received;
    const [jump] = [await seeks(video)];
    const after = await state();
    say(`UDP cut while it plays: jumps ${jump.join(' ')} ms, ${mb(received - before)} by the server`);
    expect('goes on by the server', jump.every((time) => time >= 0) && received - before > MB);
    expect('plays', !after.paused);
  } else if (kind === 'cut') {
    expect('direct before', await direct());
    const { id } = await listed();
    await api('POST', `admin/reviews/${id}/cut`, {});
    const from = Date.now();
    let [last, seen] = [Date.now(), datagrams()];
    while (Date.now() - from < 5000) {
      await sleep(50);
      const now = datagrams();
      if (now - seen > 5) last = Date.now();
      seen = now;
    }
    say(`link cut: the depot sent for ${last - from} ms more`);
    expect('the depot stops', last - from < 1500);
  } else {
    const before = received;
    const jumps = await seeks(video);
    await sleep(1000);
    const [through, way] = [received - before, await direct()];
    say(`first picture ${first} ms, jumps ${jumps.join(' ')} ms, ${mb(through)} by the server`);
    say(`the admin reads: ${way ? 'direct' : 'by the server'}`);
    expect(`direct: ${wanted}`, way === wanted && through > MB !== wanted);
    expect('every jump lands', jumps.every((time) => time >= 0));
    expect('plays', !(await state()).paused);
    // Nothing of the video stays in the browser.
    const kept = await page.evaluate(async () => (await caches.keys()).length);
    expect('nothing is kept', kept === 0);

    if (kind === 'plain') {
      let fast = await speed({ page, video });
      const now = depot();
      say(`${fast}; the depot: ${rest.rss.toFixed(1)} MB before, ${now.rss.toFixed(1)} MB now,`);
      say(`and ${(now.cpu - rest.cpu).toFixed(1)} s of processor`);
      // As new as the first one, to compare how they start.
      await browser.close();
      browser = await playwright[name].launch();
      await api('POST', 'admin/reviews/direct', { allowed: false });
      const before = received;
      const other = await visit(browser);
      const jumps = await seeks(other.video);
      fast = await speed(other);
      say(`by the server: first picture ${other.first} ms, jumps ${jumps.join(' ')} ms, ${fast}`);
      expect('by the server once turned off', received - before > MB);
    }
  }
  await browser.close();
  process.exit(failed ? 1 : 0);
}
const mb = (bytes) => `${(bytes / MB).toFixed(1)} MB`;

const roles = {
  services,
  forward,
  prepare: async () => (await prepare(), process.exit(0)),
  share: async () => (await share(), process.exit(0)),
  watch,
};
await roles[role]();
