<!-- Helps whoever received an invitation to install Banc and join. -->
<script lang="ts">
  import { t } from '../lib/i18n';
  import {
    bancLink,
    installersFor,
    keyOf,
    nameOf,
    pageLink,
    pageState,
    systemOf,
    type Browser,
    type Installer,
    type Invitation,
    type System,
  } from '../lib/invite';

  const SYSTEMS: System[] = ['mac', 'windows', 'linux'];
  const STEPS = { mac: ['1', '2', '3'], windows: ['1', '2', '3'], linux: ['1', '2'] } as const;

  let href = $state(window.location.href);
  const shown = $derived(pageState(href));

  let browser = $state<Browser>({
    userAgent: navigator.userAgent,
    touchPoints: navigator.maxTouchPoints,
  });
  let chosen = $state<System | null>(null);
  const found = $derived(systemOf(browser));
  const system = $derived(chosen ?? found);

  /** The download was started, and whether the invitation was copied with it. */
  let started = $state<{ copied: boolean } | null>(null);
  let opened = $state(false);
  let copied = $state('');

  interface Hints {
    getHighEntropyValues?: (names: string[]) => Promise<{ architecture?: string }>;
  }
  // Only Chromium can tell the processor of a Mac.
  const hints = (navigator as { userAgentData?: Hints }).userAgentData;
  hints?.getHighEntropyValues?.(['architecture']).then(
    ({ architecture }) => (browser = { ...browser, architecture }),
    () => undefined,
  );

  async function copy(text: string): Promise<boolean> {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch {
      // Refused, or not possible here: the page goes on without.
      return false;
    }
  }

  async function download(invitation: Invitation) {
    started = { copied: false };
    // In the click itself, which is what a browser allows.
    started = { copied: await copy(pageLink(href, invitation)) };
  }

  function open(invitation: Invitation) {
    opened = true;
    window.location.href = bancLink(invitation);
  }

  async function copyField(field: string, text: string) {
    copied = (await copy(text)) ? field : '';
  }
</script>

<svelte:window onhashchange={() => ((href = window.location.href), (opened = false))} />

{#snippet field(name: 'server' | 'key', value: string)}
  <div class="field">
    <strong>{t(`invites.${name}`)}</strong>
    <code translate="no">{value}</code>
    <button onclick={() => copyField(name, value)}>
      {t(copied === name ? 'common.copied' : 'common.copy')}
    </button>
  </div>
{/snippet}

{#snippet byHand(invitation: Invitation)}
  <div class="opened" aria-live="polite">
    <p>{t('page.opened')}</p>
    <p>{t('page.by_hand')}</p>
    {@render field('server', invitation.server)}
    {@render field('key', keyOf(invitation))}
  </div>
{/snippet}

{#snippet systems(label: string, list: System[])}
  <p class="systems">
    <span class="muted">{label}</span>
    {#each list as one (one)}
      <button class="link" onclick={() => ((chosen = one), (started = null))}>
        {t(`page.system.${one}`)}
      </button>
    {/each}
  </p>
{/snippet}

{#snippet installer(one: Installer, invitation: Invitation, main: boolean)}
  <div class="installer">
    <!-- eslint-disable-next-line svelte/no-navigation-without-resolve -->
    <a
      class="button"
      class:primary={main && started === null}
      href={__DOWNLOADS__[one]}
      rel="noreferrer"
      onclick={() => download(invitation)}
    >
      {t(`page.download.${one}`)}
    </a>
    <span class="muted">{t(`page.for.${one}`)}</span>
  </div>
{/snippet}

<header>{t('app.name')}</header>
<main>
  {#if shown.state === 'none' || shown.state === 'broken'}
    <h1>{t(`page.${shown.state}_title`)}</h1>
    <p>{t(`page.${shown.state}`)}</p>
  {:else if system === 'phone'}
    <h1>{t('page.phone_title')}</h1>
    <p>{t('page.phone')}</p>
    <button class="primary" onclick={() => copyField('link', pageLink(href, shown.invitation))}>
      {t(copied === 'link' ? 'common.copied' : 'page.copy_link')}
    </button>
  {:else}
    {@const { invitation } = shown}
    <h1>{t('page.title')}</h1>
    <p>{t('page.intro', { server: nameOf(invitation) })}</p>
    <div class="already">
      <strong>{t('page.already')}</strong>
      <button onclick={() => open(invitation)}>{t('page.open')}</button>
    </div>
    {#if opened}{@render byHand(invitation)}{/if}

    {#if system === null}
      {@render systems(t('page.which_system'), SYSTEMS)}
    {:else}
      {@const [first, ...others] = installersFor(system, browser)}
      <ol class="steps">
        <li>
          <h2>{t('page.step_download')}</h2>
          {@render installer(first, invitation, true)}
          {#each others as one (one)}{@render installer(one, invitation, false)}{/each}
          {#if system === 'mac'}<p class="muted">{t('page.which_mac')}</p>{/if}
          <p class="ok" aria-live="polite">
            {#if started}{t(started.copied ? 'page.started_copied' : 'page.started')}{/if}
          </p>
        </li>
        <li>
          <h2>{t('page.step_install')}</h2>
          <ul>
            {#each STEPS[system] as step (step)}
              <li>{t(`page.steps.${system}.${step}` as Parameters<typeof t>[0])}</li>
            {/each}
          </ul>
          {#if system !== 'linux'}<p class="warn">{t('page.only_this')}</p>{/if}
        </li>
        <li>
          <h2>{t('page.step_join')}</h2>
          <p>{t(started?.copied ? 'page.join_copied' : 'page.join')}</p>
          <button class:primary={started !== null} onclick={() => open(invitation)}>
            {t('page.installed')}
          </button>
        </li>
      </ol>
      {@render systems(
        t('page.other_system'),
        SYSTEMS.filter((one) => one !== system),
      )}
    {/if}
  {/if}
</main>

<style>
  header,
  main {
    max-width: 640px;
    margin: 0 auto;
    padding-inline: 20px;
  }
  header {
    padding-top: 28px;
    font-size: 16px;
    font-weight: 700;
    font-stretch: 118%;
  }
  main {
    display: grid;
    gap: 14px;
    justify-items: start;
    padding-block: 32px 56px;
    font-size: 15px;
  }
  main > :global(*) {
    max-width: 100%;
  }
  .already {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 10px 16px;
    width: 100%;
    padding: 12px 16px;
    background: var(--side);
    border-radius: var(--radius);
  }
  .opened {
    display: grid;
    gap: 12px;
    width: 100%;
  }
  .field {
    display: grid;
    gap: 8px;
    justify-items: start;
  }
  code {
    width: 100%;
    padding: 9px 11px;
    background: var(--side);
    border: 1px solid var(--line);
    border-radius: var(--radius);
    user-select: all;
  }
  .steps {
    display: grid;
    gap: 26px;
    width: 100%;
    margin: 14px 0 0;
    padding: 0;
    list-style: none;
    counter-reset: step;
  }
  .steps > li {
    display: grid;
    gap: 10px;
    justify-items: start;
    padding-top: 18px;
    border-top: 1px solid var(--line);
    counter-increment: step;
  }
  h2::before {
    content: counter(step) '. ';
  }
  ul {
    display: grid;
    gap: 6px;
    margin: 0;
    padding-left: 20px;
  }
  .installer,
  .systems {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 14px;
  }
  .ok:empty {
    display: none;
  }
  /* A download is a link: it works even if the rest of the page does not. */
  a.button {
    display: inline-flex;
    align-items: center;
    min-height: 34px;
    padding: 6px 12px;
    font-weight: 600;
    color: var(--fg);
    text-decoration: none;
    background: var(--raised);
    border-radius: var(--radius);
  }
  a.button:hover {
    background: var(--line);
  }
  a.primary {
    min-height: 40px;
    padding: 9px 16px;
    font-weight: 650;
    color: var(--on-accent);
    background: var(--accent);
  }
  a.primary:hover {
    background: var(--accent-over);
  }
</style>
