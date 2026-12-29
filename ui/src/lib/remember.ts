// What the window remembers for itself on this workstation. Losing it costs a
// click, never a file.

export function recall<T>(name: string, otherwise: T): T {
  try {
    const text = localStorage.getItem(`banc.${name}`);
    return text === null ? otherwise : (JSON.parse(text) as T);
  } catch {
    return otherwise;
  }
}

export function remember(name: string, value: unknown): void {
  try {
    localStorage.setItem(`banc.${name}`, JSON.stringify(value));
  } catch {
    // Asked again next time.
  }
}
