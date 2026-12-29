<!-- The media as a timeline. A filled block is on this workstation, an outlined
     one is not. The words beside say the same: the drawing is not read aloud. -->
<script lang="ts">
  import type { Snippet } from 'svelte';

  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import type { Block, Track, TrackName } from '../lib/project';

  let { tracks, offered, offer }: { tracks: Track[]; offered: TrackName | null; offer: Snippet } =
    $props();

  function name(block: Block): string {
    const size = fileSize(block.bytes);
    if (block.folder === null) {
      return size;
    }
    return t(block.here ? 'media.block_here' : 'media.block_away', {
      folder: block.folder || t('media.root'),
      size,
    });
  }
</script>

<ul class="plain">
  {#each tracks as track (track.name)}
    <li class={track.name}>
      <strong>{t(`media.track.${track.name}`)}</strong>
      <div class="bar" aria-hidden="true">
        {#each track.blocks as block, index (index)}
          <i class={{ away: !block.here }} style:flex-grow={block.bytes} title={name(block)}></i>
        {/each}
      </div>
      <div class="text">
        <span>{t(track.text.key, track.text.values)}</span>
        {#if offered === track.name}{@render offer()}{/if}
      </div>
    </li>
  {/each}
</ul>

<style>
  li {
    --clip: var(--clip-a);
    display: grid;
    grid-template-columns: 62px minmax(0, 1fr);
    gap: 6px 12px;
    align-items: center;
    margin-bottom: 12px;
  }
  .sound,
  .image {
    --clip: var(--clip-b);
  }
  .bar {
    display: flex;
    gap: 2px;
    height: 24px;
  }
  i {
    flex: 1 1 0;
    min-width: 4px;
    background: var(--clip);
    border-radius: 3px;
  }
  .away {
    background: none;
    border: 1px solid var(--clip);
    opacity: 0.75;
  }
  .text {
    display: flex;
    flex-wrap: wrap;
    grid-column: 2;
    align-items: baseline;
    justify-content: space-between;
    gap: 0 12px;
    font-size: 13px;
    color: var(--muted);
  }
</style>
