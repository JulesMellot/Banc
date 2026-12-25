<!-- What to draw with. -->
<script lang="ts">
  import { INKS, TOOLS, type Ink, type Stroke, type Tool } from '../lib/drawing';
  import { t } from '../lib/i18n';

  let {
    tool = $bindable(),
    ink = $bindable(),
    strokes = $bindable(),
  }: { tool: Tool; ink: Ink; strokes: Stroke[] } = $props();

  const ICONS: Record<Tool, string> = {
    pen: 'M3 14c3-9 6-9 6-3s3 4 8-5',
    arrow: 'M4 16L16 4M8 4h8v8',
    rect: 'M3 5h14v10H3z',
  };
</script>

<div class="tools">
  <div class="group" role="group" aria-label={t('review.draw')}>
    {#each TOOLS as one (one)}
      <button
        type="button"
        class="icon"
        aria-pressed={tool === one}
        aria-label={t(`review.tool.${one}`)}
        title={t(`review.tool.${one}`)}
        onclick={() => (tool = one)}
      >
        <svg viewBox="0 0 20 20" aria-hidden="true"><path d={ICONS[one]} /></svg>
      </button>
    {/each}
  </div>
  <div class="group">
    {#each INKS as one (one)}
      <button
        type="button"
        class="icon"
        aria-pressed={ink === one}
        aria-label={t(`review.ink.${one}`)}
        title={t(`review.ink.${one}`)}
        onclick={() => (ink = one)}
      >
        <span class="ink {one}"></span>
      </button>
    {/each}
  </div>
  <div class="group words">
    <button
      type="button"
      class="link"
      disabled={strokes.length === 0}
      onclick={() => (strokes = strokes.slice(0, -1))}
    >
      {t('review.undo')}
    </button>
    <button
      type="button"
      class="link"
      disabled={strokes.length === 0}
      onclick={() => (strokes = [])}
    >
      {t('review.clear')}
    </button>
  </div>
</div>

<style>
  .tools {
    display: flex;
    flex-wrap: wrap;
    gap: 8px 14px;
  }
  .group {
    display: flex;
    gap: 2px;
  }
  .words {
    gap: 16px;
    align-items: center;
  }
  .icon {
    width: 36px;
    min-height: 36px;
    padding: 0;
    background: none;
  }
  .icon[aria-pressed='true'] {
    background: var(--raised);
    border-color: var(--edge);
  }
  svg {
    width: 20px;
    height: 20px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.8;
  }
  .ink {
    width: 16px;
    height: 16px;
    border-radius: 50%;
  }
  .red {
    background: var(--ink-red);
  }
  .yellow {
    background: var(--ink-yellow);
  }
  .green {
    background: var(--ink-green);
  }
  .white {
    background: var(--ink-white);
  }
  @media (max-width: 700px) {
    .icon {
      width: 42px;
      min-height: 42px;
    }
  }
</style>
