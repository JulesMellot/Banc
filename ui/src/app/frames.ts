// The first image of the clips on the page. A few are read at a time, those
// that someone looks at first, and each file is let go once its image is
// drawn: a day has hundreds of clips.

import { convertFileSrc } from '@tauri-apps/api/core';

/** Reads one image. It must end, one way or another. */
export type Read<T> = (address: string) => Promise<T>;

const AT_ONCE = 3;
/** Images of 50 KB to 300 KB each. */
const KEPT = 160;

interface Asked<T> {
  address: string;
  /** Those who wait for it. */
  tell: Set<(image: T | null) => void>;
}

export class Frames<T> {
  private readonly read: Read<T>;
  private readonly drop: (image: T) => void;
  private readonly kept = new Map<string, T>();
  /** They will not read better a moment later. */
  private readonly failed = new Set<string>();
  private readonly waiting: Asked<T>[] = [];
  private readonly reading = new Map<string, Asked<T>>();

  constructor(read: Read<T>, drop: (image: T) => void) {
    this.read = read;
    this.drop = drop;
  }

  /** A file that could not be read is tried again. */
  again(): void {
    this.failed.clear();
  }

  /** `tell` gets the image, or `null` if there is none to have. The returned
   * function gives up. */
  ask(address: string, tell: (image: T | null) => void): () => void {
    const known = this.kept.get(address);
    if (known !== undefined) {
      this.kept.delete(address);
      this.kept.set(address, known);
      tell(known);
      return () => undefined;
    }
    if (this.failed.has(address)) {
      tell(null);
      return () => undefined;
    }
    let asked = this.reading.get(address) ?? this.waiting.find((one) => one.address === address);
    if (asked === undefined) {
      asked = { address, tell: new Set() };
      this.waiting.push(asked);
    }
    asked.tell.add(tell);
    const one = asked;
    this.next();
    return () => {
      one.tell.delete(tell);
      const index = this.waiting.indexOf(one);
      if (one.tell.size === 0 && index >= 0) {
        this.waiting.splice(index, 1);
      }
    };
  }

  private next() {
    while (this.reading.size < AT_ONCE) {
      const asked = this.waiting.shift();
      if (asked === undefined) {
        return;
      }
      this.reading.set(asked.address, asked);
      void this.take(asked);
    }
  }

  private async take(asked: Asked<T>) {
    const image = await this.read(asked.address).catch(() => null);
    this.reading.delete(asked.address);
    if (image === null) {
      this.failed.add(asked.address);
    } else {
      this.kept.set(asked.address, image);
    }
    asked.tell.forEach((tell) => tell(image));
    for (const [address, old] of this.kept) {
      if (this.kept.size <= KEPT) {
        break;
      }
      this.kept.delete(address);
      this.drop(old);
    }
    this.next();
  }
}

/** Wide enough for a tile on a dense screen. */
const WIDTH = 480;
/** A disk that wakes up takes a few seconds. */
const PATIENCE_MS = 12_000;

/** Where the window gives a clip to its page (`ui/src-tauri/src/clips.rs`).
 * The time makes the first image appear before one plays. */
export const clipAddress = (project: string, path: string): string =>
  `${convertFileSrc(`${project}/${path}`, 'banc-clip')}#t=0.001`;

/** The first image of a video. */
export function firstImage(address: string): Promise<HTMLCanvasElement> {
  const video = document.createElement('video');
  return new Promise<HTMLCanvasElement>((done, fail) => {
    const timer = setTimeout(() => fail(new Error('too long')), PATIENCE_MS);
    video.onerror = () => {
      clearTimeout(timer);
      fail(new Error('unreadable'));
    };
    video.onloadeddata = () => {
      clearTimeout(timer);
      const image = document.createElement('canvas');
      image.width = WIDTH;
      image.height = Math.round((WIDTH * video.videoHeight) / Math.max(video.videoWidth, 1));
      const pen = image.getContext('2d');
      if (pen === null || image.height === 0) {
        fail(new Error('no picture'));
        return;
      }
      pen.drawImage(video, 0, 0, image.width, image.height);
      done(image);
    };
    video.muted = true;
    video.preload = 'auto';
    video.src = address;
  }).finally(() => {
    // Lets go of the file at once, not when the memory is cleaned.
    video.onerror = null;
    video.onloadeddata = null;
    video.removeAttribute('src');
    video.load();
  });
}

/** Of the whole window: a page that one comes back to has its images. */
export const frames = new Frames(firstImage, (image) => {
  image.width = 0;
});

/** Says when an element comes near what is seen of the page, and leaves. */
export function near(node: HTMLElement, tell: (near: boolean) => void): () => void {
  const watch = new IntersectionObserver((seen) => tell(seen.at(-1)!.isIntersecting), {
    root: node.closest('main'),
    rootMargin: '500px 0px',
  });
  watch.observe(node);
  return () => watch.disconnect();
}
