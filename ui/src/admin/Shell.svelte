<!-- The menu, and the page of the address. -->
<script lang="ts">
  import Language from '../lib/Language.svelte';
  import { onMount, untrack } from 'svelte';

  import type { Admin } from '../lib/api';
  import { t } from '../lib/i18n';
  import { hrefOf, routeOf, SECTIONS, sectionOf, type Section } from '../lib/routes';
  import { changes } from '../lib/software';
  import Archives from './Archives.svelte';
  import Ask from './Ask.svelte';
  import Backups from './Backups.svelte';
  import ArchiveOffload from './ArchiveOffload.svelte';
  import CopyLimit from './CopyLimit.svelte';
  import Exposed from './Exposed.svelte';
  import Home from './Home.svelte';
  import Invite from './Invite.svelte';
  import Journal from './Journal.svelte';
  import MachinePage from './MachinePage.svelte';
  import Nas from './Nas.svelte';
  import Notifications from './Notifications.svelte';
  import PackagePage from './PackagePage.svelte';
  import Past from './Past.svelte';
  import People from './People.svelte';
  import ProjectPage from './ProjectPage.svelte';
  import Projects from './Projects.svelte';
  import ResolvePage from './ResolvePage.svelte';
  import Security from './Security.svelte';
  import Settings from './Settings.svelte';
  import Software from './Software.svelte';
  import StoredFiles from './StoredFiles.svelte';
  import Switchover from './Switchover.svelte';
  import { Team } from './team.svelte';
  import Templates from './Templates.svelte';
  import { Uploads } from './uploads.svelte';

  let {
    admin,
    onLogout,
    onSessionExpired,
  }: { admin: Admin; onLogout: () => void; onSessionExpired: () => void } = $props();

  const team = new Team(() => onSessionExpired());
  const uploads = new Uploads(team);

  let hash = $state(window.location.hash);
  const route = $derived(routeOf(hash));
  const section = $derived(sectionOf(route));
  const waiting = $derived(team.manifest ? changes(team.manifest).length : 0);
  const toSee = $derived(team.verdict.why.length + team.verdict.others.length);

  let main = $state<HTMLElement>();

  /** The pages follow what happens by themselves, but not under a person who
   * fills in a form, answers a question or sends a file. */
  const LOOK_EVERY_MS = 60_000;
  const isTyping = () =>
    team.unsaved ||
    team.asking.question !== null ||
    uploads.sending !== null ||
    uploads.waits ||
    document.activeElement?.matches('input, select, textarea') === true;

  function detail(of: Section): string {
    if (of === 'software' && waiting > 0) {
      return t('nav.to_publish', { n: waiting });
    }
    return of === 'home' && toSee > 0 ? t('nav.to_see', { n: toSee }) : '';
  }

  function arrive(next: string) {
    hash = next;
    team.error = '';
    team.look(routeOf(next));
    window.scrollTo(0, 0);
    main?.focus({ preventScroll: true });
  }

  /** An address was asked for: nothing typed is lost without a question. */
  async function follow() {
    const next = window.location.hash;
    if (next === hash) {
      return;
    }
    if (team.unsaved) {
      window.history.replaceState(null, '', hash || '#/');
      const leave = await team.asking.ask(
        t('common.leave'),
        t('common.leave_help'),
        'common.leave_yes',
      );
      if (!leave) {
        return;
      }
      team.unsaved = false;
      window.location.hash = next;
      return;
    }
    arrive(next);
  }

  onMount(() => {
    const look = () => team.look(route);
    document.addEventListener('visibilitychange', look);
    void team.refresh(untrack(() => route));
    const timer = setInterval(() => {
      if (!isTyping()) {
        look();
      }
    }, LOOK_EVERY_MS);
    return () => {
      clearInterval(timer);
      document.removeEventListener('visibilitychange', look);
    };
  });
</script>

<svelte:window
  onhashchange={follow}
  onbeforeunload={(event) => {
    if (team.unsaved || uploads.sending) {
      event.preventDefault();
    }
  }}
/>

<div class="shell">
  <nav aria-label={t('nav.label')}>
    <div class="menu">
      <div class="brand">{t('app.name')}</div>
      <ul class="plain">
        {#each SECTIONS as entry (entry)}
          <li>
            <a
              href={hrefOf({ page: entry })}
              aria-current={section === entry
                ? route.page === entry
                  ? 'page'
                  : 'true'
                : undefined}
            >
              {t(`nav.${entry}`)}
              {#if team.loaded && detail(entry)}<small>{detail(entry)}</small>{/if}
            </a>
          </li>
        {/each}
      </ul>
      <div class="account">
        <Language />
        <span class="who" title={admin.name}>{admin.name}</span>
        <button class="link" onclick={onLogout}>{t('admin.logout')}</button>
        {#if team.about}
          <a class="version" href={hrefOf({ page: 'settings' })}>
            {t('nav.version', { version: team.about.version })}
          </a>
        {/if}
      </div>
    </div>
  </nav>

  <main bind:this={main} tabindex="-1">
    <div class="page">
      {#if team.error}
        <p role="alert" class="error">
          {team.error}
          {#if !team.loaded}
            <button class="link" onclick={() => team.refresh(route)}>{t('common.retry')}</button>
          {/if}
        </p>
      {/if}
      {#if !team.loaded}
        {#if !team.error}<p class="muted" aria-live="polite">{t('common.loading')}</p>{/if}
      {:else if route.page === 'home'}
        <Home {team} />
      {:else if route.page === 'files'}
        <Exposed {team} />
      {:else if route.page === 'projects'}
        <Projects {team} />
      {:else if route.page === 'archives'}
        <Archives {team} />
      {:else if route.page === 'templates'}
        <Templates {team} />
      {:else if route.page === 'project'}
        {#key route.id}<ProjectPage {team} id={route.id} />{/key}
      {:else if route.page === 'nas'}
        <Nas {team} {route} />
      {:else if route.page === 'team'}
        <People {team} />
      {:else if route.page === 'invite' || route.page === 'invite_nas'}
        {#key route.page}<Invite {team} nas={route.page === 'invite_nas'} />{/key}
      {:else if route.page === 'past'}
        <Past {team} />
      {:else if route.page === 'machine'}
        {#key route.id}<MachinePage {team} id={route.id} />{/key}
      {:else if route.page === 'software'}
        <Software {team} {uploads} />
      {:else if route.page === 'package' || route.page === 'package_new'}
        {const id = $derived(route.page === 'package' ? route.id : null)}
        {#key id}<PackagePage {team} {uploads} {id} />{/key}
      {:else if route.page === 'resolve'}
        <ResolvePage {team} {uploads} />
      {:else if route.page === 'switchover'}
        <Switchover {team} {uploads} />
      {:else if route.page === 'stored'}
        <StoredFiles {team} {uploads} />
      {:else if route.page === 'copies'}
        <CopyLimit {team} />
      {:else if route.page === 'offload'}
        <ArchiveOffload {team} />
      {:else if route.page === 'settings'}
        <Settings {team} {admin} />
      {:else if route.page === 'backups'}
        <Backups {team} />
      {:else if route.page === 'notifications'}
        <Notifications {team} />
      {:else if route.page === 'security'}
        <Security {team} {admin} />
      {:else if route.page === 'journal'}
        <Journal {team} />
      {/if}
    </div>
  </main>
</div>
<Ask asking={team.asking} />

<style>
  .shell {
    display: grid;
    grid-template-columns: 200px minmax(0, 1fr);
    min-height: 100vh;
  }
  nav {
    background: var(--side);
  }
  .menu {
    position: sticky;
    top: 0;
    display: flex;
    flex-direction: column;
    height: 100vh;
    padding: 18px 10px 14px;
    overflow-y: auto;
  }
  .brand {
    padding: 0 10px 16px;
    font-size: 16px;
    font-weight: 700;
    font-stretch: 118%;
  }
  nav ul {
    display: grid;
    gap: 1px;
  }
  nav a {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    min-height: 34px;
    padding: 7px 10px;
    font-weight: 400;
    color: var(--muted);
    text-decoration: none;
    border-radius: var(--radius);
  }
  nav a:hover {
    color: var(--fg);
  }
  nav a[aria-current] {
    font-weight: 600;
    color: var(--fg);
    background: var(--raised);
  }
  nav a small {
    font-size: 12px;
    font-weight: 400;
    white-space: nowrap;
  }
  .account {
    display: grid;
    gap: 6px;
    justify-items: start;
    margin-top: auto;
    padding: 16px 10px 0;
  }
  .account .link {
    font-size: 13px;
    font-weight: 400;
    color: var(--muted);
    text-decoration-color: transparent;
  }
  .account .link:hover:not(:disabled) {
    color: var(--fg);
    text-decoration-color: currentColor;
  }
  .account .version {
    display: block;
    min-height: 0;
    padding: 0;
    font-size: 12px;
    white-space: nowrap;
  }
  .who {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  main {
    padding: 24px 32px 48px;
  }
  main:focus {
    outline: none;
  }
  .page {
    max-width: 960px;
  }
  .error {
    margin-bottom: 18px;
  }

  @media (max-width: 800px) {
    .shell {
      display: block;
    }
    .menu {
      position: static;
      display: grid;
      grid-template-columns: 1fr auto;
      height: auto;
      padding: 12px 8px 8px;
    }
    .brand {
      padding: 0 8px;
    }
    nav ul {
      display: flex;
      grid-column: 1 / -1;
      grid-row: 2;
      flex-wrap: wrap;
      margin-top: 8px;
    }
    nav a {
      padding: 7px 8px;
    }
    .account {
      display: flex;
      gap: 12px;
      align-items: center;
      margin: 0;
      padding: 0 8px;
    }
    .who {
      display: none;
    }
    main {
      padding: 20px 16px 40px;
    }
  }
  /* The six pages on one line of a phone: the pages say the numbers. */
  @media (max-width: 520px) {
    nav a {
      padding: 7px 5px;
    }
    .menu {
      padding-inline: 11px;
    }
    .brand,
    .account {
      padding-inline: 5px;
    }
    nav a small {
      display: none;
    }
  }
</style>
