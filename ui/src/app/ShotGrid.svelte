<!-- The clips of one card. They are only made once they are near what is seen:
     a long shoot has thousands of them. -->
<script lang="ts">
  import type { Clip } from '../lib/find';
  import { gridHeight, TILE } from '../lib/shots';
  import ClipTile from './ClipTile.svelte';
  import { near } from './frames';

  let {
    project,
    clips,
    day,
    onOpen,
  }: {
    project: string;
    clips: Clip[];
    day: number | null;
    onOpen: (clip: Clip) => void;
  } = $props();

  let made = $state(false);
  let width = $state(0);
</script>

<div
  bind:clientWidth={width}
  class="grid"
  style:min-height={made || width === 0 ? null : `${gridHeight(clips.length, width)}px`}
  style:--least="{TILE.least}px"
  style:gap="{TILE.down}px {TILE.across}px"
  {@attach (node) => near(node, (is) => (made ||= is))}
>
  {#if made}
    {#each clips as clip (clip.path)}
      <ClipTile {project} {clip} {day} onOpen={() => onOpen(clip)} />
    {/each}
  {/if}
</div>

<style>
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(var(--least), 100%), 1fr));
    align-items: start;
    margin-top: 10px;
  }
</style>
