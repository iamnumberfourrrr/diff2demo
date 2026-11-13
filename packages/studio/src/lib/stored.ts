import { useState } from 'react';

/** A boolean kept in localStorage under `key`. `initial` applies until the user first sets it. */
export function useStoredFlag(key: string, initial: () => boolean): [boolean, (value: boolean) => void] {
  const [value, setValue] = useState(() => {
    const saved = localStorage.getItem(key);
    return saved === null ? initial() : saved === 'true';
  });
  function set(next: boolean) {
    setValue(next);
    localStorage.setItem(key, String(next));
  }
  return [value, set];
}
