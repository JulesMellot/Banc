<!-- The content of an archived project, deleted for good with the admin key. -->
<script lang="ts">
  import { untrack } from 'svelte';

  import { CommandError, type Commands, type Erasable } from '../lib/agent';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';

  let {
    banc,
    server,
    wake,
    onClose,
  }: { banc: Commands; server: string; wake: number; onClose: () => void } = $props();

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

  // At the start, and each time the web admin asks for it.
  $effect(() => {
    void wake;
    untrack(() => void list());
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
        if (!(e instanceof CommandError && e.code === 'wrong_project_name')) {
          // The window let go of the list: it has to be read again.
          chosen = null;
        }
        throw e;
      }
      done = name;
      chosen = null;
      projects = await banc.eraseList(server).catch(() => null);
    });
  }

  async function close() {
    await banc.eraseCancel().catch(() => undefined);
    onClose();
  }
</script>

<div class="head">
  <div>
    <h1>{t('erase.title')}</h1>
    <p>{t('erase.intro')}</p>
  </div>
</div>
<div class="stack page">
  {#if error}<p role="alert">{error}</p>{/if}
  {#if done !== null}<p class="ok">{t('erase.done', { name: done })}</p>{/if}
  {#if chosen}
    <h2>{chosen.title ?? chosen.name}</h2>
    <p class="bad">{t('erase.warning', { files: chosen.files, size: fileSize(chosen.bytes) })}</p>
    {#if chosen.shared > 0}<p>{t('erase.shared', { files: chosen.shared })}</p>{/if}
    <p>{t('erase.workstations')}</p>
    <form onsubmit={confirm}>
      <label>
        {t('erase.type_name', { name: chosen.name })}
        <input bind:value={typed} required autocomplete="off" spellcheck="false" />
      </label>
      <div class="actions">
        <button type="submit" class="danger" disabled={busy || typed.trim() !== chosen.name.trim()}>
          {t('erase.confirm')}
        </button>
        <button type="button" class="link" onclick={close} disabled={busy}>
          {t('erase.cancel')}
        </button>
      </div>
    </form>
  {:else if projects === null}
    {#if error}
      <button onclick={list} disabled={busy}>{t('common.retry')}</button>
    {:else if done === null}
      <p class="muted">{t('common.loading')}</p>
    {/if}
  {:else if projects.length === 0}
    <p class="muted">{t('erase.empty')}</p>
  {:else}
    <table>
      <tbody>
        {#each projects as project (project.project)}
          <tr>
            <td><strong>{project.title ?? project.name}</strong></td>
            <td class="muted">
              {t('projects.size', { files: project.files, size: fileSize(project.bytes) })}
            </td>
            <td class="n">
              <button class="link" onclick={() => choose(project)} disabled={busy}>
                {t('erase.choose')}
              </button>
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
  {/if}
</div>

<style>
  .page {
    margin-top: 18px;
  }
</style>
