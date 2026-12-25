import { describe, expect, it } from 'vitest';

import { CommandError, type AgentStatus, type ConnectionState } from './agent';
import { isLink, isSpent, joinTeam, showsJoin } from './join';

const status = (connection: ConnectionState | null) =>
  ({ enrollment: connection === null ? null : { connection } }) as AgentStatus;
const wish = { link: 'banc://join?test', name: 'Station 3' };

/** A workstation: what the service answers, one value per question. */
function workstation(answers: (AgentStatus | null)[], installed: boolean) {
  const did: string[] = [];
  const last = answers.at(-1) ?? null;
  return {
    did,
    say: (step: string) => did.push(step),
    sleep: () => Promise.resolve(),
    banc: {
      status: () => {
        const next = answers.length > 0 ? answers.shift()! : last;
        return next
          ? Promise.resolve(next)
          : Promise.reject(new CommandError('agent_unreachable', ''));
      },
      agentInstalled: () => Promise.resolve(installed),
      installAgent: () => {
        did.push('install');
        return Promise.resolve();
      },
      enrollWithLink: (link: string, name: string) => {
        did.push(`enroll ${link} ${name}`);
        return Promise.resolve(status('connecting'));
      },
    },
  };
}
const join = (here: ReturnType<typeof workstation>) =>
  joinTeam(here.banc, wish, here.say, here.sleep);
const ENROLL = `enroll ${wish.link} ${wish.name}`;

describe('joining in one go', () => {
  it('installs the service, waits for it, then joins', async () => {
    const here = workstation([null, null, null, status(null)], false);
    expect((await join(here)).joined).toBe(true);
    expect(here.did).toEqual(['installing', 'install', 'starting', 'joining', ENROLL]);
  });

  it('goes on after a failure without installing twice', async () => {
    const here = workstation([status(null)], true);
    await join(here);
    expect(here.did).toEqual(['joining', ENROLL]);
  });

  it('waits for a service that starts, and repairs one that never does', async () => {
    const starts = workstation([null, null, status(null)], true);
    await join(starts);
    expect(starts.did).toEqual(['starting', 'joining', ENROLL]);

    const stopped = workstation([null], true);
    await expect(join(stopped)).rejects.toMatchObject({ code: 'agent_unreachable' });
    expect(stopped.did).toEqual(['starting', 'installing', 'install', 'starting']);
  });

  it('stops at the password that was not given', async () => {
    const here = workstation([null], false);
    here.banc.installAgent = () => Promise.reject(new CommandError('declined', ''));
    await expect(join(here)).rejects.toMatchObject({ code: 'declined' });
    expect(here.did).toEqual(['installing']);
  });

  it('leaves a machine in its team, and lets a revoked one in again', async () => {
    const member = workstation([status('connected')], true);
    expect(await join(member)).toEqual({ status: status('connected'), joined: false });
    expect(member.did).toEqual([]);
    const revoked = workstation([status('revoked')], true);
    expect((await join(revoked)).joined).toBe(true);
  });
});

describe('the invitation', () => {
  it('is kept unless it can never serve', () => {
    for (const code of ['invite_used', 'invite_expired', 'invalid_invite']) {
      expect(isSpent(code)).toBe(true);
    }
    for (const code of ['declined', 'install_failed', 'agent_unreachable', 'server_unreachable']) {
      expect(isSpent(code)).toBe(false);
    }
  });

  it('needs a key only beside an address', () => {
    expect(isLink('https://example.github.io/Banc/#u=x')).toBe(true);
    expect(isLink(' banc://join?u=x')).toBe(true);
    expect(isLink('https://banc.example.com')).toBe(false);
    expect(isLink('')).toBe(false);
  });
});

describe('the screen', () => {
  it.each([
    ['nothing installed', { busy: false, status: null, silent: 'missing' }, true],
    ['nothing known yet', { busy: false, status: null, silent: null }, false],
    ['no team', { busy: false, status: status(null), silent: null }, true],
    ['taken out of the team', { busy: false, status: status('revoked'), silent: null }, true],
    ['a short silence', { busy: false, status: status(null), silent: 'waiting' }, true],
    ['a long silence', { busy: false, status: status(null), silent: 'stopped' }, false],
    ['in a team', { busy: false, status: status('connected'), silent: null }, false],
    ['while it works', { busy: true, status: status('connected'), silent: 'waiting' }, true],
  ] as const)('%s', (_, now, shown) => {
    expect(showsJoin(now)).toBe(shown);
  });
});
