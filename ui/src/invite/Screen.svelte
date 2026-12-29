<!-- The Banc window of the person that the moment is about. A drawing, with the
     words and the colors of the real one: nothing in it can be clicked. -->
<script lang="ts">
  import { lineAt, momentAt, screenOf, subjectOf, toneOf, tracksAt } from '../lib/day';
  import type { HomeText } from '../lib/i18n/home';

  let { t, position }: { t: HomeText; position: number } = $props();

  const person = $derived(screenOf(momentAt(position)));
  const line = $derived(lineAt(position));
  const subject = $derived(subjectOf(line));
</script>

<figure class="screen">
  <div class="window" data-theme="dark" aria-hidden="true">
    <div class="side">
      <strong>Banc</strong>
      <span>{t('site.window.projects')}</span>
      <span class="project">{t('site.window.other')}</span>
      <span class="project chosen">{t('site.window.project')}</span>
    </div>
    <div class="main">
      <div class="head">
        <b>{t('site.window.project')}</b>
        <span class="open">{t('site.window.open')}</span>
      </div>
      {#each tracksAt(position, person) as track (track.name)}
        <div class="track {track.name}">
          <span>{t(`site.window.track.${track.name}`)}</span>
          <div>
            {#each track.blocks as block, index (index)}
              <i style:flex-grow={block.size}><i style:--here={block.here}></i></i>
            {/each}
          </div>
        </div>
      {/each}
      <div class="line">
        <b>{t(`site.window.${subject}`)}</b>
        <span class={toneOf(line)}>{t(`site.window.line.${line}`)}</span>
      </div>
    </div>
  </div>
  <figcaption>
    <strong>{t(`site.screen.${person}`)}</strong>
    <span class="muted">{t('site.screen.note')}</span>
  </figcaption>
</figure>

<style>
  .screen {
    margin: 0;
  }
  .window {
    display: grid;
    grid-template-columns: 24% minmax(0, 1fr);
    overflow: hidden;
    color: var(--fg);
    background: var(--bg);
    border: 1px solid var(--line);
    border-radius: var(--radius-large);
    user-select: none;
    font-size: 13px;
  }
  .side {
    display: grid;
    align-content: start;
    gap: 2px;
    padding: 18px 8px;
    background: var(--side);
  }
  .side > * {
    padding: 5px 10px;
  }
  .side strong {
    font-size: 15px;
    font-stretch: 118%;
  }
  .side span {
    color: var(--muted);
  }
  .side .chosen {
    font-weight: 600;
    color: var(--fg);
    background: var(--raised);
    border-radius: var(--radius);
  }
  .main {
    display: grid;
    align-content: start;
    gap: 14px;
    padding: 20px 22px 14px;
  }
  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    margin-bottom: 8px;
  }
  .head b {
    font-size: 24px;
    font-weight: 650;
    font-stretch: 112%;
  }
  .open {
    padding: 8px 13px;
    font-weight: 650;
    color: var(--on-accent);
    background: var(--accent);
    border-radius: var(--radius);
  }
  .track {
    --color: var(--clip-a);
    display: grid;
    grid-template-columns: 66px minmax(0, 1fr);
    align-items: center;
    font-weight: 600;
  }
  .track.sound {
    --color: var(--clip-b);
  }
  .track > div {
    display: flex;
    gap: 2px;
    height: 26px;
    border-bottom: 1px solid var(--line);
  }
  .track div > i {
    flex: 1 1 0;
    overflow: hidden;
    border: 1px solid var(--color);
    border-radius: 3px;
  }
  .track i > i {
    display: block;
    height: 100%;
    background: var(--color);
    transform: scaleX(var(--here));
    transform-origin: left;
  }
  .line {
    display: flex;
    flex-wrap: wrap;
    align-content: center;
    align-items: baseline;
    justify-content: space-between;
    gap: 0 16px;
    min-height: 58px;
    margin-top: 4px;
    border-top: 1px solid var(--line);
  }
  figcaption {
    display: flex;
    flex-wrap: wrap;
    gap: 0 10px;
    margin-top: 10px;
    font-size: 13px;
  }
  @media (max-width: 480px) {
    .window {
      grid-template-columns: minmax(0, 1fr);
    }
    .side {
      display: none;
    }
    .main {
      padding: 16px 16px 10px;
    }
  }
</style>
