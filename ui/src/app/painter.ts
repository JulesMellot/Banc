// Moves and draws the clips of the first launch (`lib/stage.ts`) on a canvas.
// It only works while something moves: a still screen costs nothing.
import {
  blocks,
  card,
  COUNT,
  filledAt,
  flood,
  INKS,
  isOver,
  isUpper,
  largeLogo,
  lines,
  opening,
  playhead,
  shape,
  slot,
  smallLogo,
  team,
  teamSpan,
  trialTracks,
  type Box,
  type Ink,
  type Shape,
  type Size,
} from '../lib/stage';

type Color = [number, number, number];
type Ease = (t: number) => number;

const inOut: Ease = (t) => (t < 0.5 ? 16 * t ** 5 : 1 - (2 - 2 * t) ** 5 / 2);
const sweeping: Ease = (t) => (t < 0.5 ? 4 * t ** 3 : 1 - (2 - 2 * t) ** 3 / 2);
const out: Ease = (t) => (t >= 1 ? 1 : 1 - 2 ** (-10 * t));
/** Goes a little too far, then back. */
const back: Ease = (t) => 1 + 2.1 * (t - 1) ** 3 + 1.1 * (t - 1) ** 2;

const SIDES = [
  'x',
  'y',
  'w',
  'h',
  'left',
  'right',
  'cut',
  'fill',
  'outline',
  'text',
] as const satisfies (keyof Shape)[];

/** sRGB bytes to OKLab and back. Blended there, a color never turns muddy. */
function toLab([red, green, blue]: Color): Color {
  const [r, g, b] = [red, green, blue].map((byte) => {
    const value = byte / 255;
    return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
  }) as Color;
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  return [
    0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
    1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
    0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s,
  ];
}
function toCss([L, a, b]: Color, alpha: number): string {
  const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3;
  const bytes = [
    4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
  ].map((value) => {
    const seen = Math.min(1, Math.max(0, value));
    return Math.round(255 * (seen <= 0.0031308 ? 12.92 * seen : 1.055 * seen ** (1 / 2.4) - 0.055));
  });
  return `rgba(${bytes.join(', ')}, ${Math.min(1, Math.max(0, alpha)).toFixed(3)})`;
}

class Piece {
  at: Shape = shape({ x: 0, y: 0, w: 0, h: 0 }, 'raised', { fill: 0 });
  color: Color = [0, 0, 0];
  to: Shape = this.at;
  private from: Shape = this.at;
  private colorFrom: Color = this.color;
  private colorTo: Color = this.color;
  private start = 0;
  private long = 0;
  private ease: Ease = inOut;
  done = true;

  put(to: Shape, color: Color) {
    this.at = this.from = this.to = to;
    this.color = this.colorFrom = this.colorTo = color;
    this.done = true;
  }
  go(to: Shape, color: Color, start: number, long: number, ease: Ease) {
    this.from = this.at;
    this.colorFrom = this.color;
    this.to = to;
    this.colorTo = color;
    this.start = start;
    this.long = long;
    this.ease = ease;
    this.done = false;
  }
  /** Moves the whole way, the clip goes on along it. */
  shift(x: number) {
    this.at = { ...this.at, x: this.at.x + x };
    this.from = { ...this.from, x: this.from.x + x };
    this.to = { ...this.to, x: this.to.x + x };
  }
  step(now: number) {
    if (this.done) return;
    const part = this.long > 0 ? Math.min(1, Math.max(0, (now - this.start) / this.long)) : 1;
    const moved = now < this.start ? 0 : this.ease(part);
    const at = { ...this.to };
    for (const side of SIDES) {
      at[side] = this.from[side] + (this.to[side] - this.from[side]) * moved;
    }
    this.at = at;
    this.color = this.colorFrom.map((v, i) => v + (this.colorTo[i]! - v) * moved) as Color;
    this.done = part >= 1;
  }
}

export type Scene =
  'opening' | 'welcome' | 'invitation' | 'name' | 'joining' | 'joined' | 'card' | 'leaving';

export class Painter {
  /** What is written on the clip of this workstation, or on the card. */
  label = '';
  /** Names of the two tracks of the card. */
  tracks: [string, string] = ['', ''];
  /** The card was dropped on the tracks. */
  onDrop: () => void = () => undefined;

  private readonly pen: CanvasRenderingContext2D;
  private readonly colors: Record<Ink, Color>;
  private readonly font: string;
  private readonly clips = Array.from({ length: COUNT }, () => new Piece());
  private readonly head = new Piece();
  private size: Size = { w: 1, h: 1 };
  private scene: Scene = 'opening';
  private now = 0;
  private last: number | null = null;
  private frame = 0;
  private sweep: number | null = null;
  private drift = 0;
  private driftTo = 0;
  /** Behind the playhead, the clips of the team are not seen. */
  private behind = false;
  private mark = 0;
  private lit = 0;
  private safe = false;
  private held: { x: number; y: number } | null = null;
  private live = false;
  private pointer = { x: 0, y: 0 };
  private lean = { x: 0, y: 0 };
  private rows: Box[] = [];
  private timers: ReturnType<typeof setTimeout>[] = [];

  constructor(
    private readonly canvas: HTMLCanvasElement,
    /** The person asked their system for less motion. */
    private readonly calm: boolean,
  ) {
    this.pen = canvas.getContext('2d')!;
    const style = getComputedStyle(canvas);
    this.font = style.fontFamily;
    // Drawn, then read: whatever way the engine writes a color.
    const probe = document.createElement('canvas');
    probe.width = probe.height = 1;
    const drop = probe.getContext('2d', { willReadFrequently: true })!;
    this.colors = Object.fromEntries(
      INKS.map((ink) => {
        drop.fillStyle = style.getPropertyValue(`--${ink}`).trim();
        drop.fillRect(0, 0, 1, 1);
        const [red, green, blue] = drop.getImageData(0, 0, 1, 1).data;
        return [ink, toLab([red!, green!, blue!])];
      }),
    ) as Record<Ink, Color>;
  }

  stop() {
    cancelAnimationFrame(this.frame);
    this.frame = -1;
    this.timers.forEach(clearTimeout);
  }

  resize(size: Size) {
    if (size.w === 0 || size.h === 0) return;
    this.size = size;
    const ratio = window.devicePixelRatio || 1;
    this.canvas.width = Math.round(size.w * ratio);
    this.canvas.height = Math.round(size.h * ratio);
    this.pen.setTransform(ratio, 0, 0, ratio, 0, 0);
    this.settle();
    this.paint();
  }

  /** Everything at its place in the scene, at once. */
  private settle() {
    const { size, scene } = this;
    this.held = null;
    if (scene === 'opening') {
      // The end of the opening is a matter of seconds: it goes on from here.
      if (this.sweep === null) return;
      opening(size).forEach((to, i) => this.put(this.clips[i]!, to));
      return;
    }
    const { head, clips } = this.layout();
    this.put(this.head, head);
    clips.forEach((to, i) => this.put(this.clips[i]!, to));
  }

  /** Where the pieces of a scene end. */
  private layout(): { head: Shape; clips: Shape[] } {
    const { size, scene } = this;
    const mine = slot(size);
    const others = () => team(size).map((clip) => (clip.step < this.lit ? clip.lit : clip.waiting));
    const named = shape(mine, 'accent', { left: 8, right: 8, text: 1 });
    const middle = { x: mine.x + mine.w / 2, y: mine.y + mine.h / 2, w: 0, h: 0 };
    switch (scene) {
      case 'opening':
        return smallLogo(size);
      case 'welcome':
        return largeLogo(size);
      case 'invitation':
        return {
          head: playhead(size),
          clips: [shape(middle, 'accent', { fill: 0 }), ...others()],
        };
      case 'name':
      case 'joining':
        return { head: playhead(size), clips: [named, ...others()] };
      case 'joined':
        return { head: playhead(size, 0), clips: [flood(size), ...others()] };
      case 'card':
        return {
          head: playhead(size, 0),
          clips: [
            card(size, this.safe ? 'ok' : 'fg'),
            ...blocks(size, this.lit > 0).map((block) => block.shape),
          ],
        };
      case 'leaving': {
        const [side, ...rows] = this.rows;
        const line = side ?? { x: 0, y: 0, w: 0, h: size.h };
        return {
          head: shape({ x: line.x + line.w - 1, y: 0, w: 1, h: size.h }, 'line', {
            left: 0,
            right: 0,
          }),
          clips: [
            shape({ x: line.x + line.w / 2, y: size.h, w: 0, h: 0 }, 'accent'),
            ...lines(rows, size),
          ],
        };
      }
    }
  }

  private put(piece: Piece, to: Shape) {
    piece.put(to, this.colors[to.ink]);
  }
  private go(piece: Piece, to: Shape, long: number, delay = 0, ease: Ease = inOut) {
    if (this.calm) {
      this.put(piece, to);
    } else {
      piece.go(to, this.colors[to.ink], this.now + delay, long, ease);
    }
  }
  private later(seconds: number, does: () => void) {
    this.timers.push(setTimeout(does, seconds * 1000));
  }
  private enter(scene: Scene) {
    this.timers.forEach(clearTimeout);
    this.timers = [];
    this.scene = scene;
    this.sweep = null;
    this.live = false;
    this.held = null;
    this.canvas.style.cursor = '';
  }

  /** The playhead writes a timeline that folds into the B. */
  open(done: () => void) {
    this.enter('opening');
    const { w, h } = this.size;
    opening(this.size).forEach((to, i) => this.put(this.clips[i]!, { ...to, w: 0 }));
    const line = (x: number, tall: number) =>
      shape({ x, y: (h - tall) / 2, w: 4, h: tall }, 'fg', { left: 0, right: 0 });
    this.put(this.head, line(w / 2 - 2, 0));
    this.go(this.head, line(w / 2 - 2, h), 0.55, 0.25, out);
    this.later(0.85, () => this.go(this.head, line(-6, h), 0.5));
    this.later(1.4, () => {
      this.sweep = this.now;
      this.wake();
    });
    this.later(3.65, () => {
      this.sweep = null;
      const { head, clips } = this.layout();
      const from = opening(this.size);
      clips.forEach((to, i) => {
        const far = Math.abs(from[i]!.x + from[i]!.w / 2 - w / 2) / (w / 2);
        this.go(this.clips[i]!, to, 0.95, Math.max(0, 1 - far) * 0.22);
      });
      this.go(this.head, head, 1.15);
      this.wake();
    });
    this.later(5.4, done);
    this.wake();
  }

  /** Goes to a scene from wherever the clips are. */
  show(scene: Exclude<Scene, 'opening' | 'leaving'>) {
    const before = this.scene;
    this.enter(scene);
    if (scene === 'welcome' || scene === 'invitation' || scene === 'name') this.lit = 0;
    if (scene === 'card') {
      this.lit = 0;
      this.safe = false;
    }
    const { head, clips } = this.layout();
    this.driftTo =
      scene === 'joining' ? 0.42 : scene === 'invitation' || scene === 'name' ? 0.016 : 0;
    const wasTeam = this.behind;
    this.behind = ['invitation', 'name', 'joining', 'joined'].includes(scene);
    if (scene === 'welcome') {
      clips.forEach((to, i) => this.go(this.clips[i]!, to, 1.15, isUpper(i) ? 0.04 : 0.09));
      this.go(this.head, head, 1.1);
    } else if (scene === 'joined') {
      // The other clips run on until they are covered.
      this.go(this.clips[0]!, clips[0]!, 0.95);
      this.go(this.head, head, 0.4, 0.5);
      this.later(1, () => (this.drift = 0));
    } else if (scene === 'card') {
      this.drift = 0;
      this.put(this.head, head);
      this.go(this.clips[0]!, clips[0]!, 1.05);
      clips.slice(1).forEach((to, i) => {
        const piece = this.clips[i + 1]!;
        this.put(piece, { ...to, outline: 0 });
        this.go(piece, to, 0.4, 0.5 + (i % 24) * 0.015, out);
      });
      this.later(this.calm ? 0 : 1.05, () => {
        this.live = true;
        this.wake();
      });
    } else {
      if (!wasTeam || before === 'joined') {
        clips.slice(1).forEach((to, i) => {
          this.go(this.clips[i + 1]!, to, 1.1, ((to.x - this.size.w / 2) / this.size.w) * 0.35);
        });
      } else {
        // Already running: only their colors may go back.
        clips.slice(1).forEach((to, i) => {
          const piece = this.clips[i + 1]!;
          this.go(piece, { ...piece.to, ink: to.ink }, 0.3);
        });
      }
      this.go(this.head, head, 1);
      this.go(this.clips[0]!, clips[0]!, 0.7, 0, scene === 'name' ? back : inOut);
    }
    this.wake();
  }

  /** The button that was clicked becomes the clip of this workstation. */
  startFrom(box: Box) {
    this.put(this.clips[0]!, shape(box, 'accent', { left: 6, right: 6 }));
  }

  /** So many thirds of the timeline have their colors. */
  light(thirds: number) {
    if (thirds <= this.lit) return;
    const from = this.lit;
    this.lit = thirds;
    team(this.size).forEach((clip, i) => {
      if (clip.step < from || clip.step >= thirds) return;
      const piece = this.clips[i + 1]!;
      this.go(piece, { ...piece.to, ink: clip.lit.ink }, 0.5, (i % 5) * 0.04, out);
    });
    this.wake();
  }

  /** The card is copied: the blocks of both tracks fill. */
  copy() {
    this.live = false;
    this.held = null;
    this.lit = 1;
    this.canvas.style.cursor = '';
    this.go(this.clips[0]!, card(this.size), 0.6, 0, back);
    blocks(this.size, true).forEach((block, i) =>
      this.go(this.clips[i + 1]!, block.shape, 0.28, filledAt(block), out),
    );
    this.wake();
  }
  tellSafe() {
    this.safe = true;
    this.go(this.clips[0]!, card(this.size, 'ok'), 0.5, 0, out);
    this.wake();
  }

  /** The clips become the lines of the window: its side bar, then its rows. */
  leave(rows: Box[], done: () => void) {
    this.enter('leaving');
    this.rows = rows;
    this.behind = false;
    this.driftTo = this.drift = 0;
    const { head, clips } = this.layout();
    this.go(this.head, head, 0.8);
    clips.forEach((to, i) => this.go(this.clips[i]!, to, 0.9, (i % 12) * 0.018));
    this.later(this.calm ? 0 : 1.05, done);
    this.wake();
  }

  private isOnCard(x: number, y: number): boolean {
    const { at } = this.clips[0]!;
    return this.live && x > at.x && x < at.x + at.w && y > at.y && y < at.y + at.h;
  }
  /** Whether the card is taken. */
  down(x: number, y: number): boolean {
    if (!this.isOnCard(x, y)) return false;
    const { at } = this.clips[0]!;
    this.held = { x: x - at.x, y: y - at.y };
    return true;
  }
  move(x: number, y: number) {
    this.pointer = { x: (2 * x) / this.size.w - 1, y: (2 * y) / this.size.h - 1 };
    if (this.held) {
      const hero = this.clips[0]!;
      this.put(hero, { ...hero.at, x: x - this.held.x, y: y - this.held.y });
      this.wake();
    } else if (this.scene === 'welcome' && !this.calm) {
      this.wake();
    }
    this.canvas.style.cursor = this.held ? 'grabbing' : this.isOnCard(x, y) ? 'grab' : '';
  }
  up() {
    if (!this.held) return;
    this.held = null;
    if (isOver(this.size, this.clips[0]!.at)) {
      this.onDrop();
    } else {
      this.go(this.clips[0]!, card(this.size), 0.6, 0, back);
      this.wake();
    }
  }

  /** Something changed: draws again until all is still. */
  wake() {
    if (this.frame === 0) {
      this.last = null;
      this.frame = requestAnimationFrame(this.tick);
    }
  }
  private readonly tick = (time: number) => {
    const passed = this.last === null ? 0 : Math.min(0.05, (time - this.last) / 1000);
    this.last = time;
    this.now += passed;
    this.frame = this.advance(passed) ? requestAnimationFrame(this.tick) : 0;
    this.paint();
  };

  /** Whether something still moves. */
  private advance(passed: number): boolean {
    const { size, calm } = this;
    this.drift += (this.driftTo - this.drift) * Math.min(1, passed * 2.2);
    const drifts = this.behind && !calm && this.drift > 0.001;
    this.clips.forEach((piece, i) => {
      if (i > 0 && drifts) {
        piece.shift(-this.drift * size.w * passed);
        if (piece.done && piece.at.x + piece.at.w < size.w / 2) piece.shift(teamSpan(size));
      }
      piece.step(this.now);
    });
    this.head.step(this.now);
    if (this.sweep !== null) {
      const x = -6 + sweeping(Math.min(1, (this.now - this.sweep) / 2.1)) * (size.w + 12);
      this.put(this.head, { ...this.head.at, x });
      opening(size).forEach((to, i) =>
        this.put(this.clips[i]!, { ...to, w: Math.max(0, Math.min(to.w, x - to.x)) }),
      );
    }
    const wanted = this.scene === 'invitation' ? 1 : 0;
    this.mark = calm ? wanted : this.mark + (wanted - this.mark) * Math.min(1, passed * 4);
    const leans = this.scene === 'welcome' && !calm;
    let leaning = false;
    for (const side of ['x', 'y'] as const) {
      const left = (leans ? this.pointer[side] : 0) - this.lean[side];
      this.lean[side] += left * Math.min(1, passed * 5);
      leaning ||= Math.abs(left) > 0.002;
    }
    return (
      this.sweep !== null ||
      drifts ||
      leaning ||
      (this.live && !calm) ||
      Math.abs(wanted - this.mark) > 0.01 ||
      !this.head.done ||
      this.clips.some((piece) => !piece.done)
    );
  }

  private trace({ x, y, w, h, left, right, cut }: Shape) {
    const { pen } = this;
    const most = Math.min(w, h) / 2;
    const [l, r] = [Math.min(left, most), Math.min(right, most)];
    const corner = Math.min(cut, most);
    pen.beginPath();
    pen.moveTo(x + l, y);
    if (corner > 0.5) {
      pen.lineTo(x + w - corner, y);
      pen.lineTo(x + w, y + corner);
    } else {
      pen.arcTo(x + w, y, x + w, y + h, r);
    }
    pen.arcTo(x + w, y + h, x, y + h, r);
    pen.arcTo(x, y + h, x, y, l);
    pen.arcTo(x, y, x + w, y, l);
    pen.closePath();
  }
  private piece({ at, color }: Piece, x: number, y: number, over = false) {
    if (at.w <= 0 || at.h <= 0) return;
    this.trace({ ...at, x: at.x + x, y: at.y + y });
    if (at.fill > 0.005) {
      this.pen.fillStyle = toCss(color, at.fill);
      this.pen.fill();
    }
    if (at.outline > 0.005) {
      this.pen.strokeStyle = toCss(over ? this.colors.fg : color, at.outline * (over ? 1 : 0.6));
      this.pen.lineWidth = 1.5;
      this.pen.stroke();
    }
  }

  private paint() {
    const { pen, size, scene, clips } = this;
    pen.clearRect(0, 0, size.w, size.h);
    const over = this.held !== null && isOver(size, clips[0]!.at);
    // Until the team's timeline, the first clip is one among the others.
    const heroApart = scene !== 'opening' && scene !== 'welcome';
    pen.save();
    if (this.behind) {
      pen.beginPath();
      pen.rect(this.head.at.x, 0, size.w * 2, size.h);
      pen.clip();
    }
    clips.forEach((piece, i) => {
      if (i === 0 && heroApart) return;
      const depth = isUpper(i) ? 10 : 18;
      this.piece(piece, this.lean.x * depth, this.lean.y * depth * 0.6, over);
    });
    pen.restore();
    if (this.mark > 0.01) this.paintMark();
    if (scene === 'card') this.paintTracks();
    this.piece(this.head, this.lean.x * 5, this.lean.y * 3);
    if (heroApart) this.paintHero();
  }
  /** The place that waits for this workstation. */
  private paintMark() {
    const { pen } = this;
    pen.save();
    pen.strokeStyle = toCss(this.colors.accent, this.mark);
    pen.lineWidth = 2;
    pen.setLineDash([9, 8]);
    this.trace(shape(slot(this.size), 'accent', { left: 8, right: 8 }));
    pen.stroke();
    pen.restore();
  }
  private paintTracks() {
    const { pen } = this;
    const { at } = this.clips[1]!;
    pen.fillStyle = toCss(this.colors.fg, 0.75 * Math.min(1, at.outline + at.fill));
    pen.font = `600 14px ${this.font}`;
    pen.textBaseline = 'alphabetic';
    trialTracks(this.size).forEach((track, i) =>
      pen.fillText(this.tracks[i]!, track.x, track.y - 9),
    );
  }
  private paintHero() {
    const { pen } = this;
    const hero = this.clips[0]!;
    const { at } = hero;
    const waits = this.live && !this.held && !this.calm ? Math.sin(this.now * 2.4) * 5 : 0;
    this.piece(hero, 0, waits);
    if (this.label === '' || at.text < 0.02 || at.w < 40) return;
    pen.save();
    this.trace({ ...at, y: at.y + waits });
    pen.clip();
    pen.fillStyle = toCss(this.colors['on-accent'], at.text);
    if (at.cut > 8) {
      pen.font = `650 ${Math.round(at.h / 9.5)}px ${this.font}`;
      pen.textBaseline = 'alphabetic';
      pen.fillText(this.label, at.x + 18, at.y + at.h - 20 + waits);
      pen.fillStyle = toCss(this.colors['on-accent'], at.text * 0.5);
      for (let i = 0; i < 5; i++) {
        pen.fillRect(at.x + 18 + i * at.w * 0.12, at.y + 18 + waits, at.w * 0.065, at.h * 0.15);
      }
    } else {
      pen.font = `650 ${Math.round(at.h / 3)}px ${this.font}`;
      pen.textBaseline = 'middle';
      pen.fillText(this.label, at.x + 22, at.y + at.h / 2 + 2);
    }
    pen.restore();
  }
}
