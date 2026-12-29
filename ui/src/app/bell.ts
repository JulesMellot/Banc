// A card may be formatted: one short sound, for someone whose hands and eyes
// are on a camera. Its source is in `public/licenses/ready-CC0.txt`.
import { recall, remember } from '../lib/remember';
import url from './ready.wav?url';

export const rings = (): boolean => recall('bell', true);
export const setRings = (on: boolean): void => remember('bell', on);

export function ring(): void {
  if (rings()) {
    // The words say it too: a system that plays nothing loses nothing.
    void new Audio(url).play().catch(() => undefined);
  }
}
