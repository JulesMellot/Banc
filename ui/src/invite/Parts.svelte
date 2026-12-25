<!-- What the day does not say: when a card is safe, the same tools everywhere,
     and whose machines these are. Same drawing as the timeline: filled is
     there, outlined is not yet. -->
<script lang="ts">
  import type { HomeText } from '../lib/i18n/home';

  let { t }: { t: HomeText } = $props();

  /** What the card, the workstation and the NAS have at each stage. */
  const STAGES = [
    { line: 'copying', tone: 'warn', copies: [1, 0.45, 0] },
    { line: 'waiting', tone: 'warn', copies: [1, 1, 0.6] },
    { line: 'safe', tone: 'ok', copies: [1, 1, 1] },
  ] as const;
  const COPIES = ['card', 'station', 'nas'] as const;

  const TOOLS = ['plugins', 'fonts', 'luts', 'templates'] as const;
  const STATIONS = [
    { name: 'site.lane.lea', here: [1, 1, 1, 1] },
    { name: 'site.lane.paul', here: [1, 1, 1, 1] },
    { name: 'site.tools.new', here: [1, 0.5, 0, 0] },
  ] as const;
</script>

{#snippet bar(here: number)}
  <span class="bar" aria-hidden="true"><i style:--here={here}></i></span>
{/snippet}

<section class="card">
  <div class="words">
    <h2>{t('site.card.title')}</h2>
    <p>{t('site.card.text')}</p>
  </div>
  <div class="stages" aria-hidden="true">
    <div class="stage names">
      {#each COPIES as copy (copy)}<span>{t(`site.card.${copy}`)}</span>{/each}
      <span>{t('site.card.says')}</span>
    </div>
    {#each STAGES as { line, tone, copies } (line)}
      <div class="stage">
        {#each copies as here, index (index)}{@render bar(here)}{/each}
        <strong class={tone}>{t(`site.window.line.${line}`)}</strong>
      </div>
    {/each}
  </div>
</section>

<section class="side">
  <div class="words">
    <h2>{t('site.tools.title')}</h2>
    <p>{t('site.tools.text')}</p>
  </div>
  <div class="tools" aria-hidden="true">
    <span></span>
    {#each TOOLS as tool (tool)}<span class="muted">{t(`site.tools.${tool}`)}</span>{/each}
    {#each STATIONS as { name, here } (name)}
      <strong>{t(name)}</strong>
      {#each here as part, index (index)}{@render bar(part)}{/each}
    {/each}
  </div>
</section>

<section class="side turned">
  <div class="words">
    <h2>{t('site.own.title')}</h2>
    <p>{t('site.own.text')}</p>
    <p class="legend" aria-hidden="true">
      <span><i class="files"></i>{t('site.own.files')}</span>
      <span><i class="orders"></i>{t('site.own.orders')}</span>
    </p>
  </div>
  <svg viewBox="0 0 440 290" role="img" aria-label={t('site.own.alt')}>
    <path class="orders" d="M220 46 60 136M220 46 380 136M220 46 60 246M220 46 380 246" />
    <path class="files" d="M60 136H380M60 136V246M380 136V246M60 246H380M60 136 380 246" />
    {#each [[220, 30, 'site.own.server'], [66, 136, 'site.lane.lea'], [374, 136, 'site.lane.paul'], [66, 246, 'site.lane.render'], [374, 246, 'site.lane.nas']] as const as [x, y, name] (name)}
      <rect x={x - 62} y={y - 21} width="124" height="42" rx="6" />
      <text {x} y={y + 5} text-anchor="middle">{t(name)}</text>
    {/each}
  </svg>
</section>

<style>
  section {
    margin-top: 112px;
  }
  h2 {
    font-size: clamp(24px, 2.4vw, 32px);
    font-weight: 700;
    font-stretch: 114%;
    line-height: 1.12;
    letter-spacing: -0.01em;
    text-wrap: balance;
  }
  .words {
    display: grid;
    align-content: center;
    gap: 14px;
  }
  .words p {
    max-width: 34em;
    font-size: 17px;
  }

  .bar {
    display: block;
    height: 34px;
    overflow: hidden;
    border: 1px solid var(--clip-a);
    border-radius: 4px;
  }
  .bar i {
    display: block;
    height: 100%;
    background: var(--clip-a);
    transform: scaleX(var(--here));
    transform-origin: left;
  }

  .stages {
    margin-top: 32px;
  }
  .stage {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr)) minmax(0, 2.4fr);
    gap: 0 10px;
    align-items: center;
    padding-block: 14px;
    border-bottom: 1px solid var(--line);
  }
  .names {
    padding-block: 0 8px;
    font-size: 13px;
    color: var(--muted);
  }
  .stage > :last-child {
    padding-left: 22px;
  }
  .stage strong {
    font-size: clamp(16px, 1.4vw, 19px);
    font-weight: 650;
    font-stretch: 108%;
    line-height: 1.2;
  }

  .side {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1.25fr);
    gap: 32px clamp(32px, 6vw, 88px);
    align-items: center;
  }
  .turned {
    grid-template-columns: minmax(0, 1.1fr) minmax(0, 1fr);
  }
  .turned .words {
    order: 1;
  }
  .tools {
    --clip-a: var(--clip-b);
    display: grid;
    grid-template-columns: auto repeat(4, minmax(0, 1fr));
    gap: 14px 6px;
    align-items: center;
    font-size: 13px;
  }
  .tools strong {
    padding-right: 14px;
    font-size: 15px;
  }

  svg {
    width: 100%;
    max-width: 540px;
  }
  path {
    fill: none;
  }
  path.files {
    stroke: var(--clip-a);
    stroke-width: 5;
  }
  path.orders {
    stroke: var(--edge);
    stroke-width: 1.5;
    stroke-dasharray: 4 5;
  }
  rect {
    fill: var(--raised);
    stroke: var(--bg);
    stroke-width: 4;
  }
  text {
    font-size: 15px;
    font-weight: 600;
    fill: var(--fg);
  }
  .words .legend {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 22px;
    font-size: 13px;
    color: var(--muted);
  }
  .legend span {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .legend i {
    width: 26px;
    border-top: 5px solid var(--clip-a);
  }
  .legend .orders {
    border-top: 2px dashed var(--edge);
  }

  @media (max-width: 860px) {
    section {
      margin-top: 72px;
    }
    .side,
    .turned {
      grid-template-columns: minmax(0, 1fr);
    }
    .turned .words {
      order: 0;
    }
  }
  @media (max-width: 600px) {
    .stage {
      grid-template-columns: repeat(3, minmax(0, 1fr));
      gap: 10px;
    }
    .stage > :last-child {
      grid-column: 1 / -1;
      padding-left: 0;
    }
    .names > :last-child {
      display: none;
    }
    .tools {
      grid-template-columns: repeat(4, minmax(0, 1fr));
      gap: 6px;
      font-size: 12px;
    }
    .tools > :first-child {
      display: none;
    }
    .tools strong {
      grid-column: 1 / -1;
      margin-top: 10px;
    }
  }
</style>
