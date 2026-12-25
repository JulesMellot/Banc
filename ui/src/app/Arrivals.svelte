<!-- Files dropped on a project, or chosen for it: how Banc sorted them, what
     the person corrects, then one click to copy them. -->
<script lang="ts">
  import { listen } from '@tauri-apps/api/event';
  import { onMount, untrack } from 'svelte';

  import { rushesBlock } from '../lib/agent';
  import type {
    Brought,
    Commands,
    DropChoice,
    DropGroup,
    DropPlan,
    DropWish,
    IngestProgress,
    Unfinished,
  } from '../lib/agent';
  import {
    canStart,
    doubts,
    dropEnd,
    groupName,
    isBlocked,
    isChoice,
    leftOut,
    wish,
  } from '../lib/drop';
  import { errorMessage, reasonText } from '../lib/format';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import Listing from './Listing.svelte';

  /** The person may still be typing the camera. */
  const TYPING_MS = 400;
  /** Only while a copy runs without this window. */
  const LOOK_EVERY_MS = 10_000;
  const NAMES_SHOWN = 3;

  let {
    banc,
    project,
    resolveOpen,
    dropped,
    shown,
    withDisk,
    onCopied,
    onSend,
  }: {
    banc: Commands;
    project: string;
    resolveOpen: boolean;
    /** What was last dropped on the window: a new object each time. */
    dropped: { paths: string[] } | null;
    shown: boolean;
    withDisk: (then: () => void) => void;
    /** The copy started, or ended. */
    onCopied: () => void;
    onSend: () => void;
  } = $props();

  let sources = $state<string[]>([]);
  let plan = $state<DropPlan | null>(null);
  let choices = $state<DropChoice[]>([]);
  let withResolve = $state(true);
  let reading = $state(false);
  let copying = $state(false);
  let importing = $state(false);
  let progress = $state<IngestProgress | null>(null);
  let brought = $state<Brought | null>(null);
  let unfinished = $state<Unfinished | null>(null);
  let inResolve = $state<number | null>(null);
  let notInResolve = $state('');
  let error = $state('');
  let form = $state<HTMLFormElement | null>(null);
  /** Of the last question: an older answer says nothing any more. */
  let asked = 0;
  let typing: ReturnType<typeof setTimeout> | undefined;

  const busy = $derived(copying || importing || unfinished?.running === true);

  function clear() {
    asked += 1;
    clearTimeout(typing);
    plan = null;
    reading = false;
    brought = null;
    inResolve = null;
    notInResolve = '';
    error = '';
  }

  async function sort(question: DropWish) {
    const mine = ++asked;
    reading = true;
    error = '';
    try {
      const found = await banc.planDrop(project, question);
      if (mine !== asked) {
        return;
      }
      if (plan === null) {
        choices = found.groups.map((group) => ({ ...group.choice }));
      }
      plan = found;
    } catch (e) {
      if (mine !== asked) {
        return;
      }
      plan = null;
      error = errorMessage(e);
    }
    reading = false;
  }

  function begin(paths: string[]) {
    if (busy || paths.length === 0) {
      return;
    }
    withDisk(() => {
      clear();
      sources = paths;
      void sort(wish(paths));
    });
  }

  async function choose(folders: boolean) {
    error = '';
    try {
      begin(await banc.chooseDropped(folders));
    } catch (e) {
      error = errorMessage(e);
    }
  }

  /** The places and the sizes follow from what the person corrects. */
  function changed() {
    asked += 1;
    clearTimeout(typing);
    reading = false;
    if (choices.every(isChoice)) {
      reading = true;
      typing = setTimeout(() => void sort(wish(sources, plan, choices)), TYPING_MS);
    }
  }

  async function look() {
    try {
      unfinished = await banc.lookAtDrop(project);
    } catch {
      unfinished = null;
    }
  }

  async function toResolve() {
    importing = true;
    try {
      const answer = await banc.rushes(project, 'import');
      if (answer.state === 'blocked') {
        const why = rushesBlock(answer.reason, answer.detail);
        notInResolve = t(why.key, why.values);
      } else if (answer.state === 'known') {
        inResolve = answer.import?.imported ?? 0;
      }
    } catch (e) {
      notInResolve = errorMessage(e);
    }
    importing = false;
  }

  async function copy(agreed: DropWish | null) {
    clear();
    copying = true;
    progress = null;
    unfinished = null;
    onCopied();
    try {
      brought = await banc.copyDrop(project, agreed);
    } catch (e) {
      error = errorMessage(e);
    }
    if (brought?.import) {
      await toResolve();
    }
    await look();
    copying = false;
    progress = null;
    onCopied();
  }

  async function forget() {
    error = '';
    try {
      unfinished = await banc.forgetDrop(project);
    } catch (e) {
      error = errorMessage(e);
    }
  }

  $effect(() => {
    const paths = dropped?.paths;
    if (paths) {
      untrack(() => {
        if (busy) {
          error = t('drop.busy');
        } else {
          begin(paths);
        }
      });
    }
  });

  // It may come below what is on the screen.
  $effect(() => form?.scrollIntoView({ block: 'start' }));

  onMount(() => {
    void look();
    let stop: (() => void) | undefined;
    let gone = false;
    void listen<IngestProgress>('banc-drop', (event) => {
      if (event.payload.project === project) {
        progress = event.payload;
      }
    }).then((unlisten) => {
      stop = unlisten;
      if (gone) {
        unlisten();
      }
    });
    const timer = setInterval(() => {
      if (shown && !copying && unfinished?.running) {
        void look().then(() => {
          if (!unfinished?.running) {
            onCopied();
          }
        });
      }
    }, LOOK_EVERY_MS);
    return () => {
      gone = true;
      clearInterval(timer);
      clearTimeout(typing);
      stop?.();
    };
  });
</script>

{#snippet place(group: DropGroup, choice: DropChoice)}
  {@const name = groupName(group)}
  <div class="fields">
    <select bind:value={choice.goes} onchange={changed} aria-label={t('drop.goes', { name })}>
      {#each group.may_go as goes (goes)}
        <option value={goes}>{t(`drop.goes.${goes}`)}</option>
      {/each}
    </select>
    {#if choice.goes === 'rushes'}
      <label>
        {t('drop.day')}
        <input type="number" bind:value={choice.day} oninput={changed} min="1" max="999" required />
      </label>
      <label>
        {t('drop.camera')}
        <input
          bind:value={choice.camera}
          oninput={changed}
          maxlength="8"
          pattern="[A-Za-z0-9]+"
          required
          autocomplete="off"
        />
      </label>
    {/if}
  </div>
  {#if choice.goes !== 'nowhere' && !reading}
    <small class="muted">
      {#if group.destination}
        {group.destination.folder}
        {#if group.destination.again}<br />{t('drop.again')}{/if}
      {:else if group.folders.length > 0}
        {group.folders.join(', ')}
        {#if group.folders_total > group.folders.length}
          {t('drop.more_folders', { n: group.folders_total - group.folders.length })}
        {/if}
      {/if}
    </small>
  {/if}
{/snippet}

<div class="part">
  <h2>{t('drop.title')}</h2>
  <div class="actions">
    <button onclick={() => choose(true)} disabled={busy || reading}>{t('drop.folders')}</button>
    <button onclick={() => choose(false)} disabled={busy || reading}>{t('drop.files')}</button>
  </div>
</div>

<div class="stack" aria-live="polite">
  {#if copying && !importing}
    {@const percent = progress?.step === 'copy' ? progress.progress.percent : undefined}
    <p>
      {progress
        ? t(`drop.step.${progress.step}`, { ...progress.progress })
        : t('drop.step.starting')}
    </p>
    {#if percent !== undefined}
      <progress max="100" value={percent} aria-label={t('drop.title')}></progress>
    {/if}
    <p class="muted">{t('drop.background')}</p>
  {:else if importing}
    <p>{t('drop.importing')}</p>
  {:else if unfinished?.running}
    <p>{t('drop.running')}</p>
  {:else if reading && plan === null}
    <p>{t('drop.reading')}</p>
  {:else if plan === null && brought === null && unfinished === null}
    <p class="muted">{t('drop.hint')}</p>
  {/if}

  {#if error}<p role="alert">{error}</p>{/if}

  {#if unfinished && !unfinished.running && !copying && plan === null}
    <div class="note">
      <p>{t('drop.unfinished')}</p>
      <ul class="names">
        {#each unfinished.sources as source (source)}<li>{source}</li>{/each}
      </ul>
      <div class="actions">
        <button onclick={() => withDisk(() => void copy(null))}>{t('drop.resume')}</button>
        <button class="link" onclick={forget}>{t('drop.forget')}</button>
      </div>
    </div>
  {/if}

  {#if brought && !importing}
    {#each dropEnd(brought) as line, index (index)}
      <p class={line.level} role={line.level === 'bad' ? 'alert' : undefined}>
        {t(line.text.key, line.text.values)}
      </p>
    {/each}
    {#if brought.cards.some((card) => card.ended === 'copied')}
      <p>{t('drop.cards_below')}</p>
    {/if}
    {#if brought.failed_total > 0}
      <Listing
        text="drop.failed"
        names={brought.assets.failed.map((one) => `${one.path} : ${reasonText(one.code)}`)}
        n={brought.failed_total}
      />
    {/if}
    {#if brought.renamed_total > 0}
      <Listing
        text="drop.new_names"
        names={brought.assets.renamed.map((one) => one.path)}
        n={brought.renamed_total}
      />
    {/if}
    {#if brought.publish_error}
      <p role="alert">
        {t('ingest.publish_failed', { reason: reasonText(brought.publish_error) })}
        <button class="link" onclick={onSend}>{t('ingest.send')}</button>
      </p>
    {/if}
    {#if inResolve !== null}<p>{t('drop.in_resolve', { n: inResolve })}</p>{/if}
    {#if notInResolve}
      <p role="alert">{t('drop.not_in_resolve', { reason: notInResolve })}</p>
    {/if}
  {/if}
</div>

{#if plan}
  <form
    bind:this={form}
    class="note"
    onsubmit={(event) => {
      event.preventDefault();
      const agreed = wish(sources, plan, choices, resolveOpen && withResolve);
      withDisk(() => void copy(agreed));
    }}
  >
    {#if plan.groups.length > 0}
      <table>
        <thead>
          <tr><th>{t('drop.what')}</th><th>{t('drop.where')}</th></tr>
        </thead>
        <tbody>
          {#each plan.groups as group, index (index)}
            {@const choice = choices[index]}
            <tr>
              <td>
                <strong title={group.source}>{groupName(group)}</strong>
                <small class="muted">
                  {t('drop.count', { files: group.files, size: fileSize(group.bytes) })}
                </small>
                {#if group.kind !== 'card'}
                  <small class="muted">
                    {group.names.slice(0, NAMES_SHOWN).join(', ')}{group.files > NAMES_SHOWN
                      ? '…'
                      : ''}
                  </small>
                {/if}
                {#each doubts(group) as doubt (doubt.key)}
                  <small class="warn">{t(doubt.key, doubt.values)}</small>
                {/each}
              </td>
              <td>
                {#if choice}{@render place(group, choice)}{/if}
                {#if !reading && isBlocked(group)}
                  <small class="bad">
                    {t('drop.problem')}
                    {group.error === null ? '' : reasonText(group.error)}
                  </small>
                  <ul class="names">
                    {#each group.problems as problem, at (at)}
                      <li>{t(`ingest.problem.${problem.kind}`, { path: problem.path })}</li>
                    {/each}
                  </ul>
                {:else if !reading && group.choice.goes !== 'nowhere'}
                  {#if group.already > 0}
                    <small class="muted">{t('drop.already', { n: group.already })}</small>
                  {/if}
                  {#if group.renamed > 0}
                    <small class="muted">{t('drop.renamed', { n: group.renamed })}</small>
                  {/if}
                {/if}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    {/if}

    {#each leftOut(plan) as out (out.key)}
      <Listing text={out.key} names={out.names} />
    {/each}
    {#if plan.left_out_total > plan.left_out.length}
      <p class="muted">{t('drop.left.more', { n: plan.left_out_total - plan.left_out.length })}</p>
    {/if}

    <p aria-live="polite">
      {#if reading}
        {t('drop.reading')}
      {:else if plan.files === 0}
        {t('drop.nothing')}
      {:else}
        {t('drop.total', {
          files: plan.files,
          needed: fileSize(plan.needed),
          available: fileSize(plan.available),
        })}
      {/if}
    </p>
    {#if !plan.fits}<p role="alert">{t('drop.no_space')}</p>{/if}
    {#if resolveOpen}
      <label class="check">
        <input type="checkbox" bind:checked={withResolve} />
        {t('drop.import')}
      </label>
    {/if}
    <div class="actions">
      <button type="submit" disabled={reading || !canStart(plan, choices)}>
        {t('drop.start')}
      </button>
      <button type="button" class="link" onclick={clear}>{t('drop.cancel')}</button>
    </div>
  </form>
{/if}

<style>
  .part h2 {
    font-size: 14px;
    font-stretch: 100%;
  }
  form.note {
    max-width: none;
    margin-top: 12px;
  }
  td {
    vertical-align: top;
  }
  td:first-child {
    width: 45%;
  }
  small {
    display: block;
    margin-top: 3px;
    overflow-wrap: anywhere;
  }
  .fields {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 12px;
  }
  .fields select {
    width: auto;
    max-width: 100%;
  }
  .fields label {
    display: flex;
    flex: none;
    white-space: nowrap;
    align-items: center;
    gap: 6px;
  }
  .fields label input:not([type='file']) {
    width: 72px;
    min-width: 0;
    padding-inline: 8px;
  }
  @media (max-width: 800px) {
    thead {
      display: none;
    }
    tr,
    td,
    td:first-child {
      display: block;
      width: auto;
    }
    td:first-child {
      padding-bottom: 0;
      border-bottom: 0;
    }
  }
</style>
