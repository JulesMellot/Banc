<!--
  The strokes on the picture, and the pointer that adds one. Placed exactly as
  the video: both are contained, centered, in the same box.
-->
<script lang="ts">
  import {
    hasRoom,
    isDrawn,
    moved,
    pathOf,
    pointAt,
    SIDE,
    THICKNESS,
    type Ink,
    type Point,
    type Stroke,
    type Tool,
  } from '../lib/drawing';

  let {
    width,
    height,
    strokes,
    pad,
    ondraw,
  }: {
    /** Of the picture, in its own pixels. */
    width: number;
    height: number;
    strokes: Stroke[];
    /** The tool in the hand. `null`: only to look at. */
    pad: { tool: Tool; ink: Ink } | null;
    ondraw: (stroke: Stroke) => void;
  } = $props();

  let paper = $state<SVGSVGElement>();
  let current = $state.raw<Stroke | null>(null);
  let pointer = -1;

  const all = $derived(current ? [...strokes, current] : strokes);
  const thick = $derived((width * THICKNESS) / SIDE);

  function place(event: PointerEvent): Point | null {
    const screen = paper?.getScreenCTM();
    if (!screen) return null;
    const { x, y } = new DOMPoint(event.clientX, event.clientY).matrixTransform(screen.inverse());
    return pointAt(x / width, y / height);
  }

  function start(event: PointerEvent) {
    // One finger draws. The others, and the other buttons, do nothing.
    if (!pad || current || event.button !== 0 || !hasRoom(strokes)) return;
    const point = place(event);
    if (!point) return;
    event.preventDefault();
    pointer = event.pointerId;
    paper?.setPointerCapture(pointer);
    current = { tool: pad.tool, color: pad.ink, points: [point] };
  }

  function follow(event: PointerEvent) {
    if (!current || event.pointerId !== pointer) return;
    // A fast pen gives several places at once.
    const seen = event.getCoalescedEvents?.() ?? [];
    for (const one of seen.length > 0 ? seen : [event]) {
      const point = place(one);
      if (point) current = moved(current, point, strokes);
    }
  }

  function end(event: PointerEvent) {
    if (!current || event.pointerId !== pointer) return;
    if (isDrawn(current)) ondraw(current);
    current = null;
  }
</script>

<svg
  class={{ pad }}
  viewBox="0 0 {width} {height}"
  aria-hidden="true"
  bind:this={paper}
  onpointerdown={start}
  onpointermove={follow}
  onpointerup={end}
  onpointercancel={() => (current = null)}
>
  {#if pad}<rect class="sheet" {width} {height} />{/if}
  {#each all as stroke, index (index)}
    {const path = $derived(pathOf(stroke, width, height))}
    <path class="edge" d={path} stroke-width={thick * 1.9} />
    <path class={stroke.color} d={path} stroke-width={thick} />
  {/each}
</svg>

<style>
  svg {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    pointer-events: none;
  }
  .pad {
    pointer-events: auto;
    cursor: crosshair;
    touch-action: none;
  }
  .sheet {
    fill: transparent;
  }
  path {
    fill: none;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .edge {
    stroke: var(--ink-edge);
  }
  .red {
    stroke: var(--ink-red);
  }
  .yellow {
    stroke: var(--ink-yellow);
  }
  .green {
    stroke: var(--ink-green);
  }
  .white {
    stroke: var(--ink-white);
  }
</style>
