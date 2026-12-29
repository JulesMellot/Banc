// Joining a team in one go: what is missing on this workstation is installed
// on the way. Every step starts from what is there now, so that a new try goes
// on where the last one stopped.
import { CommandError, RESTART_MS, type AgentStatus, type Commands } from './agent';

export type JoinStep = 'installing' | 'starting' | 'joining';

type Banc = Pick<Commands, 'status' | 'agentInstalled' | 'installAgent' | 'enrollWithLink'>;

/** `false` for `joined`: it was already in a team, and stays in it. */
export type Joined = { status: AgentStatus; joined: boolean };

/** Whether this machine is in a team that has not taken it out. */
export function isMember(status: AgentStatus | null): boolean {
  const enrollment = status?.enrollment ?? null;
  return enrollment !== null && enrollment.connection !== 'revoked';
}

/** How often a service that starts is asked. */
const ASK_MS = 1000;
const pause = (ms: number) => new Promise<void>((done) => setTimeout(done, ms));

export async function joinTeam(
  banc: Banc,
  wish: { link: string; name: string },
  say: (step: JoinStep) => void,
  sleep: (ms: number) => Promise<void> = pause,
): Promise<Joined> {
  const answer = async (): Promise<AgentStatus | null> => {
    try {
      return await banc.status();
    } catch (error) {
      if (error instanceof CommandError && error.code === 'agent_unreachable') return null;
      throw error;
    }
  };
  const wait = async () => {
    say('starting');
    for (let waited = 0; waited < RESTART_MS; waited += ASK_MS) {
      const status = await answer();
      if (status) return status;
      await sleep(ASK_MS);
    }
    return answer();
  };

  let status = await answer();
  if (status === null && (await banc.agentInstalled())) {
    status = await wait();
  }
  if (status === null) {
    // Not there, or stopped for good: the same command puts it right.
    say('installing');
    await banc.installAgent();
    status = await wait();
  }
  if (status === null) {
    throw new CommandError('agent_unreachable', 'the service does not answer');
  }
  if (isMember(status)) {
    return { status, joined: false };
  }
  say('joining');
  return { status: await banc.enrollWithLink(wish.link, wish.name), joined: true };
}

/** Refusals that no other try with the same invitation can change. */
export function isSpent(code: string): boolean {
  return [
    'invite_used',
    'invite_unknown',
    'invite_revoked',
    'invite_expired',
    'invite_obsolete',
    'invalid_invite',
  ].includes(code);
}

/** Whether what is typed is a link, which needs no key beside it. */
export const isLink = (text: string) => /^\s*banc:|#./.test(text);

/** Whether the window shows the screen that joins a team. */
export function showsJoin(now: {
  busy: boolean;
  status: AgentStatus | null;
  silent: 'missing' | 'updating' | 'waiting' | 'stopped' | null;
}): boolean {
  if (now.busy || now.silent === 'missing') return true;
  // A short silence does not take away what a person is typing.
  const lasting = now.silent === 'stopped' || now.silent === 'updating';
  return now.status !== null && !isMember(now.status) && !lasting;
}
