import { mkdirSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { userDir } from '../user.ts';

export function requireKey(key: string | undefined, envVar: string): string {
  if (!key) throw new Error(`Missing API key: set ${envVar} or add it to ${path.join(userDir(), 'keys.json')}`);
  return key;
}

/** POST JSON, require 2xx, write the response bytes to `file`. */
export async function postToFile(url: string, headers: Record<string, string>, body: unknown, file: string): Promise<void> {
  const res = await fetch(url, {
    method: 'POST',
    headers: { 'content-type': 'application/json', ...headers },
    body: JSON.stringify(body),
  });
  if (!res.ok) throw new Error(`${new URL(url).host} responded ${res.status} ${res.statusText}: ${await res.text()}`);
  mkdirSync(path.dirname(file), { recursive: true });
  writeFileSync(file, Buffer.from(await res.arrayBuffer()));
}
