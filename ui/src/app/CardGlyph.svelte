<!-- A memory card, with its camera and its number written on it. -->
<script lang="ts">
  let { name, number, safe = false }: { name: string; number: string; safe?: boolean } = $props();
</script>

<span class={['glyph', { safe, long: name.length > 2 }]} aria-hidden="true">
  <svg viewBox="0 0 66 84">
    <path d="M7 1h38l20 19v57a6 6 0 0 1-6 6H7a6 6 0 0 1-6-6V7a6 6 0 0 1 6-6z" />
  </svg>
  <span>{name}<i>{number}</i></span>
</span>

<style>
  .glyph {
    position: relative;
    display: block;
    width: 66px;
    height: 84px;
  }
  svg {
    position: absolute;
    inset: 0;
    overflow: visible;
  }
  path {
    fill: var(--raised);
    stroke: var(--edge);
    stroke-width: 1.5;
  }
  .safe path {
    fill: var(--ok);
    stroke: var(--ok);
  }
  .glyph > span {
    position: absolute;
    bottom: 8px;
    left: 10px;
    max-width: 50px;
    overflow: hidden;
    font-size: 29px;
    font-weight: 720;
    font-stretch: 112%;
    line-height: 0.92;
  }
  .long > span {
    left: 9px;
    font-size: 15px;
    font-stretch: 88%;
  }
  i {
    display: block;
    font-size: 17px;
    font-style: normal;
    font-weight: 600;
  }
  .safe > span {
    color: var(--bg);
  }
  @media (prefers-reduced-motion: no-preference) {
    path {
      transition:
        fill 0.5s,
        stroke 0.5s;
    }
  }
  @media (max-width: 820px) {
    .glyph,
    svg {
      width: 54px;
      height: 69px;
    }
    .glyph > span {
      bottom: 6px;
      left: 8px;
      font-size: 23px;
    }
    .long > span {
      left: 7px;
      font-size: 12.5px;
    }
    i {
      font-size: 14px;
    }
  }
</style>
