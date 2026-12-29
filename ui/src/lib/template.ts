// What the form of a project template offers, and what it saves.
import type { ColorDetails, NewTemplate, ProjectTemplate, TemplateSettings } from './api';

/** The usual sizes. Any other is typed. */
export const sizes = {
  hd: [1920, 1080],
  uhd: [3840, 2160],
  dci_2k: [2048, 1080],
  dci_4k: [4096, 2160],
  vertical: [1080, 1920],
  vertical_uhd: [2160, 3840],
  square: [1080, 1080],
  portrait: [1080, 1350],
} as const;
export type Size = keyof typeof sizes;
export const sizeNames = Object.keys(sizes) as Size[];

export function sizeOf({ width, height }: Pick<TemplateSettings, 'width' | 'height'>) {
  return sizeNames.find((name) => sizes[name][0] === width && sizes[name][1] === height);
}

/** The settings that each color management has, in the order of the form. */
export function colorFields(color: TemplateSettings['color']): (keyof ColorDetails)[] {
  switch (color) {
    case 'davinci_yrgb':
      return ['timeline', 'output'];
    case 'davinci_yrgb_color_managed':
      return ['input', 'timeline', 'output', 'tone_mapping'];
    default:
      return ['aces_output'];
  }
}

/** The values of a list, `undefined` when nothing was chosen. */
type Filled<T> = { [K in keyof T]?: T[K] | undefined };
export type Draft = Omit<NewTemplate, 'details' | 'scaling'> & {
  details: Filled<ColorDetails>;
  scaling: NewTemplate['scaling'] | undefined;
};

export function emptyDraft(): Draft {
  return {
    name: '',
    width: 1920,
    height: 1080,
    frame_rate: '25',
    color: 'davinci_yrgb',
    proxy: 'dnxhr_lb',
    details: {},
    scaling: undefined,
  };
}

export function draftOf(template: ProjectTemplate): Draft {
  const { name, width, height, frame_rate, color, proxy, details, scaling } = template;
  return { name, width, height, frame_rate, color, proxy, details: { ...details }, scaling };
}

/** Without what the person chose for another color management. */
export function toSave({ details, scaling, ...draft }: Draft): NewTemplate {
  const kept = colorFields(draft.color)
    .filter((field) => details[field] !== undefined)
    .map((field) => [field, details[field]]);
  return {
    ...draft,
    name: draft.name.trim(),
    details: Object.fromEntries(kept) as ColorDetails,
    ...(scaling ? { scaling } : {}),
  };
}

/** What to know of a proxy format, by its family. */
export function proxyHelp(proxy: TemplateSettings['proxy']): 'dnxhr' | 'prores' | 'h26x' {
  if (proxy.startsWith('dnxhr')) return 'dnxhr';
  return proxy.startsWith('prores') ? 'prores' : 'h26x';
}
