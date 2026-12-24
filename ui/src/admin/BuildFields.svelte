<!-- How a software is installed on one system. -->
<script lang="ts">
  import type { PackageBuild, PackageFile, StoredFile } from '../lib/api';
  import { t } from '../lib/i18n';
  import { ARCHES, kindsFor, parseArgs, PLACES, SYSTEMS, takesArgs } from '../lib/manifest';
  import DetectRules from './DetectRules.svelte';
  import FileButton from './FileButton.svelte';

  let {
    build,
    version,
    files,
    sending,
    onChange,
    onFile,
    onRemove,
  }: {
    build: PackageBuild;
    version: string;
    files: StoredFile[];
    sending: boolean;
    onChange: (change: Partial<PackageBuild>) => void;
    onFile: (file: File) => void;
    onRemove: () => void;
  } = $props();

  function choose(blake3: string) {
    const stored = files.find((file) => file.blake3 === blake3);
    const file: PackageFile | null = stored
      ? { blake3, size: stored.size, name: stored.name }
      : null;
    onChange({ file });
  }
  /** A file that the server lost still has its name here. */
  const lost = $derived(
    build.file !== null && !files.some((file) => file.blake3 === build.file?.blake3),
  );
</script>

<section>
  <div class="part">
    <h3>{t(`os.${build.os}`)}{build.arch ? `, ${build.arch}` : ''}</h3>
    <button type="button" class="link" onclick={onRemove}>{t('packages.remove_build')}</button>
  </div>
  <div class="fields">
    <label>
      {t('packages.os')}
      <select
        value={build.os}
        onchange={(event) => onChange({ os: event.currentTarget.value as PackageBuild['os'] })}
      >
        {#each SYSTEMS as os (os)}<option value={os}>{t(`os.${os}`)}</option>{/each}
      </select>
    </label>
    <label>
      {t('packages.arch')}
      <select
        value={build.arch ?? ''}
        onchange={(event) => onChange({ arch: event.currentTarget.value || null })}
      >
        <option value="">{t('packages.arch_any')}</option>
        {#each ARCHES as arch (arch)}<option value={arch}>
            {t(`packages.arch.${arch}`)}
          </option>{/each}
      </select>
    </label>
    <label>
      {t('packages.kind')}
      <select
        value={build.kind}
        onchange={(event) => onChange({ kind: event.currentTarget.value as PackageBuild['kind'] })}
      >
        {#each kindsFor(build.os) as kind (kind)}
          <option value={kind}>{t(`package_kind.${kind}`)}</option>
        {/each}
      </select>
    </label>
    {#if build.kind === 'copy'}
      <label>
        {t('packages.place')}
        <select
          value={build.place}
          onchange={(event) =>
            onChange({ place: event.currentTarget.value as PackageBuild['place'] })}
        >
          {#each PLACES as place (place)}<option value={place}>{t(`place.${place}`)}</option>{/each}
        </select>
      </label>
    {/if}
    {#if build.kind === 'manual'}
      <label class="whole">
        {t('packages.instructions')}
        <textarea
          value={build.instructions ?? ''}
          maxlength="300"
          required
          oninput={(event) => onChange({ instructions: event.currentTarget.value })}></textarea>
      </label>
    {:else}
      <div class="whole file">
        <label>
          {t('packages.file')}
          <select
            value={build.file?.blake3 ?? ''}
            required
            onchange={(event) => choose(event.currentTarget.value)}
          >
            <option value="">{t('packages.file_choose')}</option>
            {#if lost && build.file}<option value={build.file.blake3}>
                {build.file.name}
              </option>{/if}
            {#each files as file (file.blake3)}
              <option value={file.blake3}>{file.name}</option>
            {/each}
          </select>
          {#if lost}<small class="bad">{t('packages.file_lost')}</small>{/if}
        </label>
        <FileButton
          text={t('packages.send')}
          disabled={sending}
          onFiles={([file]) => file && onFile(file)}
        />
      </div>
    {/if}
    {#if takesArgs(build.kind)}
      <label class="whole">
        {t('packages.args')}
        <input
          value={build.args.join(' ')}
          autocomplete="off"
          spellcheck="false"
          onchange={(event) => onChange({ args: parseArgs(event.currentTarget.value) })}
        />
        <small>{t('packages.args_hint')}</small>
      </label>
    {/if}
  </div>
  <DetectRules
    os={build.os}
    {version}
    rules={build.detect ?? []}
    onChange={(detect) => onChange({ detect })}
  />
</section>

<style>
  section {
    padding-bottom: 18px;
    border-bottom: 1px solid var(--line);
  }
  .part {
    margin: 10px 0 8px;
  }
  .file {
    display: flex;
    flex-wrap: wrap;
    align-items: end;
    gap: 10px;
  }
  .file label {
    flex: 1 1 240px;
  }
  .file > :global(button) {
    min-height: 38px;
  }
</style>
