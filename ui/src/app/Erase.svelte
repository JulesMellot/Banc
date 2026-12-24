<script lang="ts">
  import { untrack } from 'svelte';

  import type { Commands, Erasable } from '../lib/agent';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';

  let { banc, server, wake }: { banc: Commands; server: string; wake: number } = $props();

  /** The archived projects, once the admin asked for them. */
  let projects = $state<Erasable[] | null>(null);
  /** The one whose list the window holds, ready to be signed. */
  let chosen = $state<Erasable | null>(null);
  let typed = $state('');
  let done = $state<string | null>(null);
  let error = $state('');
  let busy = $state(false);

  async function run(work: () => Promise<void>) {
    busy = true;
    error = '';
    try {
      await work();
    } catch (e) {
      error = errorMessage(e);
    }
    busy = false;
  }

  const list = () =>
    run(async () => {
      chosen = null;
      done = null;
      projects = await banc.eraseList(server);
    });

  // Each time the web admin asks for it.
  $effect(() => {
    if (wake > 0) {
      untrack(() => void list());
    }
  });

  const choose = (project: Erasable) =>
    run(async () => {
      typed = '';
      chosen = await banc.erasePrepare(server, project.project);
    });

  function confirm(event: SubmitEvent) {
    event.preventDefault();
    const name = chosen?.name ?? '';
    void run(async () => {
      try {
        await banc.eraseConfirm(typed);
      } catch (e) {
        if (!(e instanceof Error && 'code' in e && e.code === 'wrong_project_name')) {
          // The window let go of the list: it has to be read again.
          chosen = null;
        }
        throw e;
      }
      done = name;
      chosen = null;
      projects = null;
    });
  }

  async function close() {
    projects = null;
    chosen = null;
    error = '';
    await banc.eraseCancel().catch(() => undefined);
  }
</script>

{#if error}<p role="alert">{error}</p>{/if}
{#if done !== null}<p role="status">{t('erase.done', { name: done })}</p>{/if}

{#if projects === null}
  <button class="ghost" onclick={list} disabled={busy}>{t('erase.action')}</button>
{:else}
  <section>
    <h2>{t('erase.title')}</h2>
    {#if chosen}
      <h3>{chosen.title ?? chosen.name}</h3>
      <p role="alert">
        {t('erase.warning', { files: chosen.files, size: fileSize(chosen.bytes) })}
      </p>
      {#if chosen.shared > 0}<p>{t('erase.shared', { files: chosen.shared })}</p>{/if}
      <p>{t('erase.workstations')}</p>
      <form onsubmit={confirm}>
        <label>
          {t('erase.type_name', { name: chosen.name })}
          <input bind:value={typed} required autocomplete="off" spellcheck="false" />
        </label>
        <button type="submit" disabled={busy || typed.trim() !== chosen.name.trim()}>
          {t('erase.confirm')}
        </button>
      </form>
    {:else if projects.length === 0}
      <p>{t('erase.empty')}</p>
    {:else}
      <p>{t('erase.intro')}</p>
      <ul>
        {#each projects as project (project.project)}
          <li>
            <strong>{project.title ?? project.name}</strong>
            <small>
              {t('projects.content', { files: project.files, size: fileSize(project.bytes) })}
            </small>
            <button class="ghost" onclick={() => choose(project)} disabled={busy}>
              {t('erase.choose')}
            </button>
          </li>
        {/each}
      </ul>
    {/if}
    <button class="ghost" onclick={close} disabled={busy}>{t('erase.cancel')}</button>
  </section>
{/if}
