<!-- What waits for the admin's signature, to be read before it is signed. -->
<script lang="ts">
  import type { RequiredResolve } from '../lib/api';
  import { ruleText } from '../lib/detect';
  import { nowSeconds } from '../lib/format';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import { whenText } from '../lib/when';
  import type { Signing } from './signing.svelte';

  let { signing, onRead, onDone }: { signing: Signing; onRead: () => void; onDone: () => void } =
    $props();

  const manifest = $derived(signing.manifest);

  async function later() {
    await signing.later();
    onDone();
  }
</script>

{#snippet installers(resolve: RequiredResolve)}
  {#if resolve.builds?.length}
    <ul class="plain builds">
      {#each resolve.builds as build, index (index)}
        <li>
          <p>
            {t(`os.${build.os}`)}{build.arch ? ` ${build.arch}` : ''},
            {t(`package_kind.${build.kind}`)}
          </p>
          {#if build.file}
            <p class="muted">{build.file.name} ({fileSize(build.file.size)})</p>
            <p><small>{t('publish.hash')} <code>{build.file.blake3}</code></small></p>
          {/if}
          {#if build.args.length > 0}<p><code>{build.args.join(' ')}</code></p>{/if}
        </li>
      {/each}
    </ul>
    <p class="muted">{t('publish.resolve_installers')}</p>
  {/if}
  {#if resolve.allow_downgrade}
    <p class="warn">{t('publish.allow_downgrade', { version: resolve.version })}</p>
  {/if}
{/snippet}

<div class="head">
  <div>
    <h1>{t('publish.waiting')}</h1>
    <p>{t('publish.intro')}</p>
  </div>
  {#if manifest}
    <button class="primary" onclick={signing.sign} disabled={signing.busy} aria-busy={signing.busy}>
      {t('publish.sign')}
    </button>
  {/if}
</div>

<div class="stack page">
  {#if signing.error}<p role="alert">{signing.error}</p>{/if}
  {#if signing.published !== null}
    <p class="ok">{t('publish.done', { version: signing.published })}</p>
  {/if}
  {#if manifest === null}
    {#if !signing.looked}
      <p class="muted">{t('common.loading')}</p>
    {:else if signing.error}
      <button onclick={onRead}>{t('common.retry')}</button>
    {:else if signing.published === null}
      <p class="muted">{t('publish.nothing')}</p>
    {/if}
  {:else}
    <h2>{t('publish.review', { version: manifest.version })}</h2>
    <p>
      {manifest.resolve
        ? t('publish.resolve', { version: manifest.resolve.version })
        : t('publish.resolve_none')}
    </p>
    {#if manifest.resolve}{@render installers(manifest.resolve)}{/if}
    {#if manifest.resolve_next}
      {const { at, resolve } = $derived(manifest.resolve_next)}
      <h3>{t('publish.next', { version: resolve.version, when: whenText(at, nowSeconds()) })}</h3>
      <p>{t('publish.next_hint')}</p>
      {#if at <= nowSeconds()}<p class="warn">{t('publish.next_past')}</p>{/if}
      {@render installers(resolve)}
    {/if}
    {#if manifest.limits?.consolidation_ask_above_gb != null}
      <p>{t('publish.ask_above', { size: manifest.limits.consolidation_ask_above_gb })}</p>
    {/if}
    {#if manifest.limits?.free_archived}<p>{t('publish.free_archived')}</p>{/if}
    {#if manifest.packages.length === 0}
      <p class="warn">{t('publish.no_packages')}</p>
    {:else}
      <table>
        <tbody>
          {#each manifest.packages as item (item.id)}
            <tr>
              <td>
                <strong>{item.id}</strong>
                {item.version}
                {#if item.required}<br /><small>{t('packages.required')}</small>{/if}
              </td>
              <td>
                <ul class="plain builds">
                  {#each item.builds as build, index (index)}
                    <li>
                      <p>
                        {t(`os.${build.os}`)}{build.arch ? ` ${build.arch}` : ''},
                        {t(`package_kind.${build.kind}`)}
                        {#if build.place}→ {t(`place.${build.place}`)}{/if}
                      </p>
                      {#if build.file}
                        <p class="muted">{build.file.name} ({fileSize(build.file.size)})</p>
                        <p>
                          <small>{t('publish.hash')} <code>{build.file.blake3}</code></small>
                        </p>
                      {/if}
                      {#if build.args.length > 0}
                        <p><code>{build.args.join(' ')}</code></p>
                      {/if}
                      {#if build.instructions}<p>{build.instructions}</p>{/if}
                      {#if build.detect && build.detect.length > 0}
                        <p>{t('publish.detect')}</p>
                        <ul>
                          {#each build.detect as rule, at (at)}
                            {const text = $derived(ruleText(rule))}
                            <li>{t(text.key, text.values)}</li>
                          {/each}
                        </ul>
                      {/if}
                    </li>
                  {/each}
                </ul>
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    {/if}
    <button class="link" onclick={later} disabled={signing.busy}>{t('publish.later')}</button>
  {/if}
</div>

<style>
  .page {
    margin-top: 18px;
  }
  h3 {
    margin-top: 8px;
  }
  td {
    vertical-align: top;
  }
  td:first-child {
    width: 32%;
  }
  .builds {
    display: grid;
    gap: 10px;
  }
  ul ul {
    margin: 0;
    padding-left: 18px;
  }
</style>
