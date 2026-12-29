<!-- One field that finds a rush, and the clip it found, to look at. -->
<script lang="ts">
  import { untrack } from 'svelte';

  import type { Commands } from '../lib/agent';
  import type { Project } from '../lib/api';
  import { fileName, find, folderName } from '../lib/find';
  import { t } from '../lib/i18n';
  import { Clips } from './clips.svelte';
  import ClipView from './ClipView.svelte';
  import type { Projects } from './projects.svelte';

  let {
    banc,
    projects,
    project,
    finding = $bindable(false),
    changed,
  }: {
    banc: Commands;
    projects: Projects;
    project: Project;
    /** Something is typed: the results take the place of the rest. */
    finding?: boolean;
    /** Changes when files came or went. */
    changed: unknown;
  } = $props();

  const PAGE = 60;

  let typed = $state('');
  /** The whole list, once. What is typed is then compared here. */
  const clips = untrack(() => new Clips(banc, project.name));
  let open = $state<string | null>(null);
  let shown = $state(PAGE);
  let field: HTMLInputElement;

  const asked = $derived(typed.trim());
  const found = $derived(clips.list === null || asked === '' ? [] : find(clips.list, asked));
  $effect(() => {
    finding = asked !== '';
  });

  // Again only for someone who uses it.
  $effect(() => {
    void changed;
    untrack(() => {
      if (clips.list !== null) void clips.look();
    });
  });

  function clear() {
    typed = '';
    open = null;
    field.focus();
  }
</script>

<div class="find">
  <div class="field">
    <label>
      <span class="sr">{t('find.label')}</span>
      <input
        bind:this={field}
        bind:value={typed}
        maxlength="120"
        autocomplete="off"
        spellcheck="false"
        placeholder={t('find.label')}
        onfocus={() => clips.list === null && void clips.look()}
        oninput={() => {
          open = null;
          shown = PAGE;
          if (clips.list === null) void clips.look();
        }}
        onkeydown={(event) => event.key === 'Escape' && clear()}
      />
    </label>
    {#if finding}
      <button class="link" onclick={clear}>{t('find.clear')}</button>
      <small class="muted" role="status">
        {#if clips.list !== null}
          {found.length === 0 ? t('find.none') : t('find.count', { n: found.length })}
        {:else if clips.looking}
          {t('find.looking')}
        {/if}
      </small>
    {:else}
      <small class="muted">{t('find.placeholder')}</small>
    {/if}
  </div>
  {#if clips.error && finding}
    <p role="alert">{clips.error}</p>
    <button onclick={clips.look} disabled={clips.looking}>{t('common.retry')}</button>
  {/if}
  <ul class="plain">
    {#each found.slice(0, shown) as clip (clip.path)}
      <li>
        <button
          class="row"
          aria-expanded={open === clip.path}
          onclick={() => (open = open === clip.path ? null : clip.path)}
        >
          <strong>
            {fileName(clip.path)}
            {#if clip.good}
              <svg class="good" viewBox="0 0 16 16" role="img" aria-label={t('find.good')}>
                <path d="M3 8.5 6.5 12 13 4.5" />
              </svg>
            {/if}
          </strong>
          <span class="muted">{clip.note || folderName(clip.path)}</span>
          <span class="code">{clip.facts.timecode ?? ''}</span>
          <small class="muted">
            {#if !clip.here}{t(clip.proxy_here ? 'find.proxy_only' : 'find.away')}{/if}
          </small>
        </button>
        {#if open === clip.path}
          <ClipView {banc} {projects} {project} {clip} onNoted={clips.note} />
        {/if}
      </li>
    {/each}
  </ul>
  {#if found.length > shown}
    <button class="link" onclick={() => (shown += PAGE)}>{t('find.more')}</button>
  {/if}
</div>

<style>
  .find {
    display: grid;
    gap: 10px;
    justify-items: start;
    margin-bottom: 18px;
  }
  .find > * {
    max-width: 100%;
  }
  .field {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 14px;
  }
  .field label {
    width: 260px;
  }
  ul.plain {
    width: 100%;
  }
  li {
    border-bottom: 1px solid var(--line);
  }
  .row {
    display: grid;
    grid-template-columns: minmax(0, 1.2fr) minmax(0, 1.4fr) 92px minmax(0, 0.9fr);
    gap: 12px;
    align-items: baseline;
    width: 100%;
    min-height: 34px;
    padding: 7px 0;
    font-weight: 400;
    text-align: left;
    background: none;
    border: 0;
    border-radius: 0;
  }
  .good {
    width: 13px;
    margin-left: 5px;
    vertical-align: -1px;
    fill: none;
    stroke: var(--ok);
    stroke-width: 2.5;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .row:hover,
  .row[aria-expanded='true'] {
    background: var(--raised);
  }
  .row > * {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .row small {
    text-align: right;
  }
  /* The name and the time code, then the place. */
  @media (max-width: 760px) {
    .row {
      grid-template-columns: minmax(0, 1fr) max-content;
      gap: 2px 12px;
    }
    .row span.muted {
      order: 1;
    }
    .row small {
      order: 2;
    }
  }
</style>
