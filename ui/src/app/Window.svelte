<!-- The Banc window: which screen is shown, and what every screen follows. -->
<script lang="ts">
  import { listen } from '@tauri-apps/api/event';
  import { onMount, untrack } from 'svelte';

  import './app.css';

  import {
    commands,
    CommandError,
    isCamera,
    silence,
    type AgentStatus,
    type OpenProgress,
    type Silence,
    type FolderProgress,
    mayRetire,
    personOf,
  } from '../lib/agent';
  import type { Project } from '../lib/api';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';
  import { isPlace, notices, type Notice, type Place } from '../lib/notices';
  import type { ExistingProgress } from '../lib/existing';
  import { isMember, showsJoin, type Joined } from '../lib/join';
  import { chosenProject } from '../lib/project';
  import { recall, remember } from '../lib/remember';
  import { showsWelcome } from '../lib/stage';
  import { isSettled, todo, type Setup } from '../lib/todo';
  import AdminKey from './AdminKey.svelte';
  import Archives from './Archives.svelte';
  import Erase from './Erase.svelte';
  import { Existing } from './existing.svelte';
  import ExistingProject from './ExistingProject.svelte';
  import Join from './Join.svelte';
  import Nav, { type Screen } from './Nav.svelte';
  import NewProject from './NewProject.svelte';
  import Notices from './Notices.svelte';
  import ProjectView, { type Tab } from './ProjectView.svelte';
  import { Projects } from './projects.svelte';
  import RenderQueue from './RenderQueue.svelte';
  import Report from './Report.svelte';
  import Replay from './Replay.svelte';
  import { Renders } from './renders.svelte';
  import { Shoot } from './shoot.svelte';
  import Shots from './Shots.svelte';
  import Sign from './Sign.svelte';
  import { Signing } from './signing.svelte';
  import Silent from './Silent.svelte';
  import Station from './Station.svelte';
  import { Library, Settings } from './setup.svelte';
  import Today from './Today.svelte';
  import Welcome from './Welcome.svelte';

  const STATUS_EVERY_MS = 5000;
  /** Workstations say what they have open every minute. */
  const PRESENCE_EVERY_MS = 30_000;
  /** How often an open window looks for a draft saved in the web admin. */
  const DRAFT_EVERY_MS = 15_000;
  /** The session helper looks at Resolve every minute. */
  const IMPORTS_EVERY_MS = 60_000;

  const banc = commands();
  const projects = new Projects(banc);
  const existing = new Existing(banc, projects);
  const renders = new Renders(banc);
  const signing = new Signing(banc);
  const settings = new Settings(banc);
  const library = new Library(banc, () => void settings.check());

  let status = $state<AgentStatus | null>(null);
  // Set while the service does not answer.
  let silent = $state<Silence | null>(null);
  let silentSince = 0;
  let link = $state<string | null>(null);
  let joining = $state(false);
  /** Just joined: what is left to do comes first, until all is done. */
  let fresh = $state(recall('fresh', false));
  /** This window has been in a team: its first launch is behind it. */
  let welcomed = $state(recall('welcomed', recall<number | null>('project', null) !== null));
  /** The name under which this workstation has just joined, until the person
      enters the window. */
  let arrived = $state<string | null>(null);
  /** The opening is only played once. */
  let opened = $state(false);
  /** An admin looks at the first launch again. The window goes on under it. */
  let replaying = $state(false);
  /** The invitation of the last try. */
  let tried: string | null = null;
  /** An invitation was clicked on a machine that is in a team. */
  let unused = $state(false);
  let error = $state('');
  let appVersion = $state('');
  let holdsAdminKey = $state(false);
  let busyDeed = $state(false);

  let screen = $state<Screen | null>(null);
  /** The projects already shown keep what the person was doing in them. */
  let visited = $state<number[]>([]);
  let tab = $state<{ project: number; tab: Tab } | null>(null);
  /** What was chosen as a card and is more than that, for its project. */
  let given = $state.raw<{ project: number; paths: string[] } | null>(null);
  let seen = $state(recall<Record<number, number>>('conflicts', {}));

  const enrollment = $derived(status?.enrollment ?? null);
  const works = $derived(enrollment !== null && enrollment.machine_role !== 'depot');
  const camera = $derived(isCamera(enrollment));
  const edits = $derived(works && !camera);
  const member = $derived(isMember(status));
  const joins = $derived(showsJoin({ busy: joining, status, silent }));
  const welcomes = $derived(
    showsWelcome({
      join: joins,
      revoked: enrollment?.connection === 'revoked',
      seen: welcomed,
      arriving: arrived !== null,
    }),
  );
  const connected = $derived(enrollment?.connection === 'connected');
  const signs = $derived(member && holdsAdminKey);
  const resolveOpen = $derived((status?.tunnel ?? 'off') === 'open');
  const server = $derived(enrollment?.server ?? '');

  const first = $derived<Screen>(
    camera
      ? { name: 'today' }
      : works && !fresh
        ? firstProject(projects.active)
        : { name: 'station' },
  );
  const now = $derived<Screen>(screen ?? first);
  const place = $derived<Place | null>(
    now.name === 'project'
      ? { project: now.id }
      : now.name === 'station' || now.name === 'renders' || now.name === 'sign'
        ? now.name
        : null,
  );
  const all = $derived(
    status === null
      ? []
      : notices({
          status,
          appVersion,
          settings: settings.value,
          library: library.value,
          silent: library.silent,
          toSign: signs && signing.manifest !== null,
          mayRender: renders.allowed,
          projects: projects.list ?? [],
          states: projects.states,
          seen,
          imports: projects.imports,
          space: projects.space,
          // It concerns whoever is in the library.
          older: resolveOpen ? projects.older : [],
        }),
  );
  const elsewhere = $derived(all.filter((notice) => !isPlace(notice.place, place)));
  const toSee = $derived(
    all.filter((notice) => notice.place === 'station' && notice.level !== 'info').length,
  );

  const shoot = new Shoot(banc, projects, {
    shown: () => now.name === 'today' && !replaying,
    onSort: sortElsewhere,
  });
  const online = $derived(connected && silent === null);
  let freeing = $state(false);
  /** The card whose clips are shown alone. */
  let shotCard = $state<string | null>(null);
  let sun = $state(recall('sun', false));

  const setup = $derived<Setup | null>(
    status && {
      status,
      disks: projects.disks,
      settings: settings.value,
      library: library.value,
      silent: library.silent,
      fresh,
    },
  );
  const settled = $derived(setup !== null && isSettled(setup));

  function firstProject(active: Project[]): Screen {
    const project = chosenProject(active, recall<number | null>('project', null));
    return project ? { name: 'project', id: project.id } : { name: 'new' };
  }

  function go(next: Screen) {
    // All was said, on the screen that is left.
    if (now.name === 'station' && setup && todo(setup).length === 0) {
      setFresh(false);
    }
    unused = false;
    shotCard = null;
    screen = next;
    if (next.name === 'project') {
      remember('project', next.id);
    }
    if (next.name === 'existing') {
      existing.show(next.project);
    }
    if (next.name === 'sign') {
      void signing.look(server, true);
    }
    // The key may have just been created or restored.
    void lookForAdminKey();
  }

  /** The page of its project shows where each file would go. */
  function sortElsewhere(project: Pick<Project, 'id'>, source: string) {
    given = { project: project.id, paths: [source] };
    go({ name: 'project', id: project.id });
  }

  function turnSun() {
    sun = !sun;
    remember('sun', sun);
  }

  /** The files of a project, where its space is freed. */
  function goToFiles(project: Project) {
    tab = { project: project.id, tab: 'files' };
    go({ name: 'project', id: project.id });
  }

  function seeConflicts(project: Project) {
    const last = projects.states[project.name]?.conflicts.at(-1);
    if (last) {
      seen = { ...seen, [project.id]: last.at };
      remember('conflicts', seen);
    }
  }

  async function act(notice: Notice) {
    const { place } = notice;
    if (notice.action?.deed === 'go' && place !== null) {
      go(typeof place === 'object' ? { name: 'project', id: place.project } : { name: place });
      return;
    }
    busyDeed = true;
    try {
      if (notice.action?.deed === 'install_update') {
        status = await banc.installUpdate();
      } else if (notice.action?.deed === 'install_resolve') {
        status = await banc.installResolve();
      } else {
        await banc.reopen();
      }
      error = '';
    } catch (e) {
      error = errorMessage(e);
    }
    busyDeed = false;
  }

  async function refresh() {
    try {
      status = await banc.status();
      silent = null;
      error = '';
    } catch (e) {
      if (e instanceof CommandError && e.code === 'agent_unreachable') {
        if (silent === null) {
          silentSince = Date.now();
        }
        const installed = await banc.agentInstalled().catch(() => true);
        silent = silence(installed, status?.update?.phase, Date.now() - silentSince);
      } else {
        error = errorMessage(e);
      }
    }
  }

  async function lookForAdminKey() {
    holdsAdminKey = (await banc.adminKeyStatus().catch(() => null)) !== null;
  }

  /** The web admin asked for it, maybe before this window was open. */
  async function lookForErase() {
    if (await banc.pendingErase().catch(() => false)) {
      replaying = false;
      await lookForAdminKey();
      screen = { name: 'erase', wake: Date.now() };
    }
  }

  /** A click on "Enregistrer et publier" in the web admin. */
  async function lookForPublish() {
    if (await banc.pendingPublish().catch(() => false)) {
      replaying = false;
      go({ name: 'sign' });
    }
  }

  function setFresh(next: boolean) {
    if (next !== fresh) {
      fresh = next;
      remember('fresh', next);
    }
  }

  /** Another invitation, or none any more. */
  function onLink(next: string | null) {
    link = next;
    if (next === null) {
      void banc.forgetInvitation(false).catch(() => undefined);
    }
  }

  function onJoined({ status: next, joined }: Joined) {
    status = next;
    silent = null;
    link = null;
    screen = null;
    unused = !joined;
    if (joined) {
      if (welcomes) {
        arrived = next.enrollment?.name ?? '';
      }
      setFresh(true);
    }
    void banc.forgetInvitation(joined).catch(() => undefined);
  }

  onMount(() => {
    const stops: (() => void)[] = [];
    const on = async <T,>(name: string, does: (payload: T) => void) =>
      stops.push(await listen<T>(name, (event) => does(event.payload)));
    void (async () => {
      link = await banc.pendingLink().catch(() => null);
      appVersion = await banc.appVersion().catch(() => '');
      await on<string>('banc-link', (url) => {
        link = url;
        screen = null;
        replaying = false;
      });
      await on('banc-publish', () => void lookForPublish());
      await on('banc-erase', () => void lookForErase());
      await on<OpenProgress>('banc-open', (step) => (projects.opening = step));
      await on<ExistingProgress>('banc-existing', (step) => (existing.progress = step));
      await on<FolderProgress>('banc-sync', (step) => (projects.progress = step));
      await lookForErase();
      await lookForAdminKey();
      await refresh();
      // Once the server to ask is known.
      await lookForPublish();
    })();
    // The state shown follows the agent while the window is open.
    const timer = setInterval(refresh, STATUS_EVERY_MS);
    return () => {
      clearInterval(timer);
      stops.forEach((stop) => stop());
      library.stop();
    };
  });

  // It changes nothing on a machine that is already in a team, except when it
  // is the one that served and the answer was lost on its way.
  $effect(() => {
    if (joining) {
      tried = link;
    } else if (status && member && link !== null) {
      onJoined({ status, joined: tried === link });
    }
  });

  $effect(() => {
    // Not while it joins: the scenes would stop in the middle.
    if (member && !joining && arrived === null && !welcomed) {
      welcomed = true;
      remember('welcomed', true);
    }
  });

  $effect(() => {
    projects.volume = status?.volume?.state ?? 'unknown';
  });

  // What only a connected workstation can ask.
  $effect(() => {
    if (!connected || !works) {
      return;
    }
    const renderToo = edits;
    untrack(() => {
      void projects.load();
      if (renderToo) void renders.start();
    });
    const timer = setInterval(projects.look, STATUS_EVERY_MS);
    // While Resolve is closed, only when the person comes back to the window.
    const people = setInterval(
      () => resolveOpen && void projects.lookForPeople(),
      PRESENCE_EVERY_MS,
    );
    const back = () => {
      void projects.lookForPeople();
      if (renderToo) void renders.look();
    };
    window.addEventListener('focus', back);
    return () => {
      clearInterval(timer);
      clearInterval(people);
      window.removeEventListener('focus', back);
    };
  });

  // The disk of the projects, without waiting for the first one.
  const noVolume = $derived(connected && works && status?.volume?.state === 'absent');
  $effect(() => {
    if (fresh && noVolume) {
      untrack(() => void projects.settleDisk());
    }
  });

  // Resolve's settings, once its volume may have been created.
  $effect(() => {
    void projects.synced;
    if (member && edits) {
      untrack(() => void settings.check());
    }
  });
  const tunnel = $derived(member && edits ? (status?.tunnel ?? 'off') : 'off');
  $effect(() => {
    void tunnel;
    untrack(() => library.follow(tunnel));
  });

  // The cards of the shoot are followed whatever screen is shown: what waits
  // for its turn goes on, and the sound is for someone who looks elsewhere.
  const day = $derived(camera ? shoot.project : null);
  const dayId = $derived(day?.id ?? null);
  const desk = $derived(day && shoot.deskOf(day));
  $effect(() => {
    void dayId;
    const one = untrack(() => desk);
    if (one) {
      untrack(() => void one.look());
      return one.follow(true);
    }
  });
  // Something may have been copied on the page of the project.
  $effect(() => {
    if (now.name === 'today' || now.name === 'shots' || now.name === 'report') {
      untrack(() => desk?.looked && void desk.look());
    }
  });
  $effect(() => {
    document.documentElement.dataset.theme = camera && sun ? 'light' : 'dark';
  });

  $effect(() => {
    if (!signs) {
      return;
    }
    const look = () => signing.look(server, false);
    untrack(() => void look());
    const timer = setInterval(() => void look(), DRAFT_EVERY_MS);
    return () => clearInterval(timer);
  });

  // The files imported in the project that is open here in Resolve. Nothing
  // changes while Resolve is closed.
  const inResolve = $derived(
    projects.active.find((project) =>
      projects.present.some(
        (one) => one.project === project.id && one.machine_id === enrollment?.machine_id,
      ),
    )?.id ?? null,
  );
  $effect(() => {
    if (!resolveOpen || inResolve === null) {
      return;
    }
    const look = () => {
      const project = projects.active.find((one) => one.id === inResolve);
      if (project) {
        void projects.lookAtImports(project);
      }
    };
    untrack(look);
    const timer = setInterval(look, IMPORTS_EVERY_MS);
    return () => clearInterval(timer);
  });

  $effect(() => {
    if (now.name === 'project' && !untrack(() => visited).includes(now.id)) {
      visited = [...untrack(() => visited), now.id];
    }
  });

  /** The end of the page, and whether it is still below the window. */
  let end = $state<HTMLElement>();
  let goesOn = $state(false);
  $effect(() => {
    if (end) {
      const watch = new IntersectionObserver(([seen]) => (goesOn = !seen!.isIntersecting));
      watch.observe(end);
      return () => watch.disconnect();
    }
  });
</script>

<svelte:window onfocus={settings.onFocus} />

{#snippet alone()}
  <button class="link" onclick={() => (screen = now.name === 'key' ? null : { name: 'key' })}>
    {now.name === 'key' ? t('window.back') : t('adminkey.title')}
  </button>
{/snippet}

{#if screen?.name === 'key' && (!member || silent)}
  <main class="alone">
    <AdminKey {banc} {server} />
    <footer>{@render alone()}</footer>
  </main>
{:else if joins && !welcomes}
  <main class="alone">
    <Join
      {banc}
      {status}
      missing={silent === 'missing'}
      {link}
      {appVersion}
      bind:busy={joining}
      {onLink}
      onChanged={(next) => (status = next)}
      {onJoined}
      onRefresh={refresh}
    />
    <footer>{@render alone()}</footer>
  </main>
{:else if silent && silent !== 'missing' && !welcomes}
  <main class="alone">
    <Silent {banc} state={silent} onRestarted={refresh} />
    <footer>{@render alone()}</footer>
  </main>
{:else if status === null && !welcomes}
  <main class="alone">
    {#if error}<p role="alert">{error}</p>{:else}<p class="muted">{t('common.loading')}</p>{/if}
  </main>
{:else if enrollment}
  <div class="window" inert={welcomes}>
    <Nav
      {projects}
      {renders}
      {toSee}
      me={enrollment.machine_id}
      {works}
      {camera}
      {sun}
      shown={now}
      onGo={go}
      onSun={turnSun}
    />
    <div class="side">
      <Notices notices={elsewhere} busy={busyDeed} onAct={act} />
      <main>
        <div class="page">
          {#if error}<p role="alert">{error}</p>{/if}
          {#if unused}<p class="warn" role="status">{t('join.unused')}</p>{/if}
          {#if works && projects.error}
            <p role="alert">
              {projects.error}
              <button class="link" onclick={projects.load}>{t('common.retry')}</button>
            </p>
          {/if}
          {#if works}
            {#each visited as id (id)}
              {const project = $derived(projects.list?.find((one) => one.id === id))}
              {#if project}
                <div hidden={now.name !== 'project' || now.id !== id}>
                  <ProjectView
                    {banc}
                    {projects}
                    {project}
                    me={enrollment.machine_id}
                    mayRetire={mayRetire(personOf(enrollment))}
                    {resolveOpen}
                    resolveHere={edits && (status?.inventory.resolve ?? null) !== null}
                    shown={now.name === 'project' && now.id === id && !replaying}
                    asked={tab?.project === id ? tab.tab : null}
                    given={given?.project === id ? given : null}
                    seen={seen[id] ?? 0}
                    onSeen={() => seeConflicts(project)}
                    onRenders={() => go({ name: 'renders' })}
                    onExisting={() => go({ name: 'existing', project: project.name })}
                  />
                </div>
              {/if}
            {/each}
          {/if}
          {#if (now.name === 'today' || now.name === 'shots' || now.name === 'report') && camera}
            {#if day && desk}
              {#key day.id}
                {#if now.name === 'shots'}
                  <Shots
                    {banc}
                    {projects}
                    project={day}
                    {desk}
                    clips={shoot.clipsOf(day)}
                    bind:card={shotCard}
                  />
                {:else if now.name === 'report'}
                  <Report
                    {banc}
                    project={day}
                    {desk}
                    clips={shoot.clipsOf(day)}
                    machine={enrollment.name}
                  />
                {:else}
                  <Today
                    {banc}
                    {projects}
                    project={day}
                    {desk}
                    {online}
                    rate={status?.to_depot ?? null}
                    fresh={shoot.fresh}
                    bind:freeing
                    onChoose={shoot.choose}
                    onSort={(source) => sortElsewhere(day, source)}
                    onShots={(card) => {
                      go({ name: 'shots' });
                      shotCard = card.folder;
                    }}
                  />
                {/if}
              {/key}
            {:else if projects.list !== null}
              <h1>{t('today.title')}</h1>
              <p class="none">{t('today.no_project')}</p>
              <button class="primary" onclick={() => go({ name: 'new' })}>
                {t('window.new')}
              </button>
            {:else}
              <p class="muted">{t('common.loading')}</p>
            {/if}
          {:else if now.name === 'new'}
            <NewProject
              {banc}
              {projects}
              {connected}
              onCreated={(id) => {
                // The one of the shoot, for who has cards to copy.
                if (camera) shoot.choose(id);
                go(camera ? { name: 'today' } : { name: 'project', id });
              }}
            />
          {:else if now.name === 'existing'}
            <ExistingProject
              {banc}
              {projects}
              {existing}
              onSee={(id) => go({ name: 'project', id })}
            />
          {:else if now.name === 'archives'}
            <Archives
              {projects}
              onOpen={(id) => go({ name: 'project', id })}
              onErase={signs ? () => go({ name: 'erase', wake: Date.now() }) : null}
            />
          {:else if now.name === 'renders'}
            <RenderQueue
              {banc}
              {renders}
              projects={projects.list ?? []}
              me={enrollment.machine_id}
              admin={personOf(enrollment) === 'admin'}
              renderMachine={enrollment.machine_role === 'render'}
            />
          {:else if now.name === 'sign'}
            <Sign
              {signing}
              onRead={() => signing.look(server, true)}
              onDone={() => go({ name: 'station' })}
            />
          {:else if now.name === 'erase'}
            {#if signs}
              <Erase {banc} {server} wake={now.wake} onClose={() => go({ name: 'station' })} />
            {:else}
              <AdminKey {banc} {server} />
            {/if}
          {:else if now.name === 'key'}
            <AdminKey {banc} {server} />
          {/if}
          {#if now.name === 'station' && setup}
            <Station
              {banc}
              {setup}
              {settled}
              {appVersion}
              {projects}
              {settings}
              {library}
              {works}
              {camera}
              {signs}
              onChanged={(next) => (status = next)}
              onFree={goToFiles}
              onFreeCards={() => {
                go({ name: 'today' });
                freeing = true;
              }}
              onGo={go}
              onReplay={() => (replaying = true)}
            />
          {/if}
        </div>
        <div bind:this={end}></div>
      </main>
      {#if goesOn}<div class="goes-on"></div>{/if}
    </div>
  </div>
{/if}

{#if welcomes && screen?.name !== 'key'}
  <Welcome
    {banc}
    missing={silent === 'missing'}
    {link}
    {arrived}
    {opened}
    trial={works}
    bind:busy={joining}
    {onLink}
    {onJoined}
    onRefresh={refresh}
    onOpened={() => (opened = true)}
    onAdminKey={() => (screen = { name: 'key' })}
    onEnter={() => (arrived = null)}
  />
{/if}

{#if replaying}<Replay onLeave={() => (replaying = false)} />{/if}

<style>
  .none {
    max-width: 46ch;
    margin: 14px 0 20px;
    color: var(--muted);
  }
  .window {
    display: grid;
    grid-template-columns: minmax(150px, 186px) minmax(0, 1fr);
    height: 100%;
  }
  .side {
    position: relative;
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }
  main {
    flex: 1;
    min-height: 0;
    padding: 24px 26px 32px;
    overflow-y: auto;
  }
  /* The page goes on below: where scroll bars hide, nothing else says it. */
  .goes-on {
    position: absolute;
    right: 16px;
    bottom: 0;
    left: 0;
    height: 36px;
    pointer-events: none;
    background: linear-gradient(transparent, var(--bg));
  }
  .page {
    max-width: 1080px;
  }
  .alone {
    height: 100%;
    /* A column of 508 px, and the scroll bar at the side of the window. */
    padding: clamp(24px, 9vh, 88px) max(26px, calc(50% - 254px)) 32px;
  }
  footer {
    margin-top: 40px;
  }
  /* On paper there is only the page, as long as it is. */
  @media print {
    .window {
      display: block;
      height: auto;
    }
    .window > :global(nav),
    .side > :global(:not(main)) {
      display: none;
    }
    .side {
      display: block;
    }
    main {
      padding: 0;
      overflow: visible;
    }
    .page {
      max-width: none;
    }
  }
</style>
