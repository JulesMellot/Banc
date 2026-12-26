<!-- What Banc will copy of a project begun without it. Nothing is copied
     before the person agrees. -->
<script lang="ts">
  import { type Snippet, untrack } from 'svelte';

  import type { Commands } from '../lib/agent';
  import { choiceOf, handLines, leftLines, toDecide, type ExistingPlan } from '../lib/existing';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import type { Existing } from './existing.svelte';
  import Listing from './Listing.svelte';

  let {
    banc,
    existing,
    plan,
    busy,
    children,
  }: {
    banc: Commands;
    existing: Existing;
    plan: ExistingPlan;
    busy: boolean;
    children: Snippet;
  } = $props();

  let rushes = $state<Record<string, boolean>>(
    untrack(() => Object.fromEntries(plan.videos.map((one) => [one.folder, one.rushes]))),
  );
  let picked = $state<Record<string, string>>({});
  let error = $state('');

  const missing = $derived(toDecide(plan.missing));
  const left = $derived(leftLines(plan.left));
  const hand = $derived(handLines(plan));

  async function search() {
    error = '';
    try {
      const folder = await banc.chooseSource();
      if (folder !== null) {
        await existing.run({ step: 'look', search: folder });
      }
    } catch (e) {
      error = errorMessage(e);
    }
  }

  const copy = () => existing.run({ step: 'bring', choice: choiceOf(plan, rushes, picked) });
</script>

<div class="head">
  <div>
    <h1>{t('existing.title', { project: plan.project })}</h1>
    <p>
      {#if plan.count > 0}
        {t('existing.summary', {
          files: plan.files,
          count: plan.count,
          size: fileSize(plan.bytes),
          free: fileSize(plan.available),
        })}
      {:else}
        {t('existing.summary_none', { files: plan.files })}
      {/if}
    </p>
  </div>
  <button class="primary" onclick={copy} disabled={busy || !plan.fits}>
    {plan.count > 0 ? t('existing.copy', { n: plan.count }) : t('existing.copy_none')}
  </button>
</div>

<div class="stack first">
  {#if !plan.fits}<p role="alert">{t('error.existing_no_space')}</p>{/if}
  {#if plan.duplicate !== null}
    <p class="warn">{t('existing.duplicate', { name: plan.duplicate })}</p>
  {/if}
  {#if plan.replace !== 'on'}<p class="warn">{t(`existing.replace.${plan.replace}`)}</p>{/if}
  {@render children()}
</div>

{#if plan.missing.length > 0}
  <div class="part">
    <h2>{t('existing.missing')}</h2>
    <button onclick={search} disabled={busy}>{t('existing.search')}</button>
  </div>
  <p class="muted">{t('existing.missing_hint')}</p>
  {#if error}<p role="alert">{error}</p>{/if}
  {#if plan.search_cut}<p class="warn">{t('existing.search_cut')}</p>{/if}
  <ul class="plain missing">
    {#each missing as file (file.path)}
      <li>
        <strong>{file.name}</strong>
        <small>{file.path}</small>
        {#if file.lead === 'found'}
          <p class="ok">{t('existing.lead.found', { at: file.at })}</p>
        {:else if file.lead === 'other'}
          <p class="warn">{t('existing.lead.other', { at: file.at })}</p>
        {:else if file.lead === 'doubt'}
          <fieldset>
            <legend class="warn">{t('existing.lead.doubt')}</legend>
            {#each file.files as one (one.at)}
              <label class="check">
                <input
                  type="radio"
                  name={file.path}
                  value={one.at}
                  bind:group={picked[file.path]}
                />
                {one.at}, {fileSize(one.bytes)}
              </label>
            {/each}
            <label class="check">
              <input
                type="radio"
                name={file.path}
                checked={picked[file.path] === undefined}
                onchange={() => delete picked[file.path]}
              />
              {t('existing.lead.doubt_none')}
            </label>
          </fieldset>
        {/if}
      </li>
    {/each}
  </ul>
{/if}

{#if plan.places.length > 0}
  <div class="part"><h2>{t('existing.where')}</h2></div>
  <table>
    <tbody>
      {#each plan.places as place (place.kind)}
        <tr>
          <td>{t(`existing.place.${place.kind}`)}</td>
          <td class="muted">
            {t(`existing.folder.${place.kind}`, { folder: place.folder ?? '' })}
          </td>
          <td class="n">{t('existing.files', { n: place.files })}</td>
        </tr>
      {/each}
    </tbody>
  </table>
{/if}

{#if plan.cards.length > 0}
  <div class="part"><h2>{t('existing.cards')}</h2></div>
  <p class="muted">{t('existing.cards_hint')}</p>
  <table>
    <tbody>
      {#each plan.cards as card (card.folder)}
        <tr>
          <td>{card.folder}</td>
          <td class="n muted">{t('existing.files', { n: card.files })}</td>
          <td class="n muted">{fileSize(card.bytes)}</td>
        </tr>
      {/each}
    </tbody>
  </table>
{/if}

{#if plan.videos.length > 0}
  <div class="part"><h2>{t('existing.videos')}</h2></div>
  <p class="muted">{t('existing.videos_hint')}</p>
  <table>
    <tbody>
      {#each plan.videos as folder (folder.folder)}
        <tr>
          <td>
            <label class="check">
              <input type="checkbox" bind:checked={rushes[folder.folder]} disabled={busy} />
              {folder.folder}
            </label>
          </td>
          <td class="n muted">{t('existing.files', { n: folder.files })}</td>
          <td class="n muted">{fileSize(folder.bytes)}</td>
        </tr>
      {/each}
    </tbody>
  </table>
{/if}

{#if left.length > 0 || plan.proxies_left > 0}
  <div class="part"><h2>{t('existing.not_copied')}</h2></div>
  <div class="stack">
    {#each left as line (line.key)}<Listing text={line.key} names={line.names} />{/each}
    {#if plan.proxies_left > 0}
      <p>{t('existing.proxies_left', { n: plan.proxies_left })}</p>
    {/if}
  </div>
{/if}

{#if hand.length > 0}
  <div class="part"><h2>{t('existing.by_hand')}</h2></div>
  <div class="stack">
    {#each hand as line (line.key)}<Listing text={line.key} names={line.names} />{/each}
  </div>
{/if}

<style>
  .first > :global(:first-child) {
    margin-top: 16px;
  }
  .missing {
    display: grid;
    gap: 12px;
    max-height: 26rem;
    margin-top: 10px;
    overflow-y: auto;
  }
  .missing li {
    display: grid;
    gap: 3px;
    overflow-wrap: anywhere;
  }
  legend {
    font-weight: 400;
  }
  .missing small {
    color: var(--muted);
  }
</style>
