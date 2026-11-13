import { createHash } from 'node:crypto';
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import type { VoiceConfig, VoiceProvider } from './voice/types.ts';
import type { Clip } from './voice/types.ts';

interface CacheMeta {
  ext: string;
  duration: number;
}

function isCacheMeta(v: unknown): v is CacheMeta {
  return (
    typeof v === 'object' &&
    v !== null &&
    typeof (v as CacheMeta).ext === 'string' &&
    typeof (v as CacheMeta).duration === 'number'
  );
}

/**
 * Synthesizes one Narration clip to `base` (extension chosen by the provider).
 * With `cacheDir`, identical (provider, voice, model, speed, text) requests reuse the stored audio.
 */
export async function narrate(
  voice: VoiceProvider,
  cfg: VoiceConfig,
  text: string,
  base: string,
  cacheDir?: string,
): Promise<Clip> {
  if (!cacheDir) return voice.synthesize(text, base);
  const key = createHash('sha256')
    .update(JSON.stringify([cfg.provider, cfg.voice ?? '', cfg.model ?? '', cfg.speed ?? 1, text]))
    .digest('hex')
    .slice(0, 32);
  const meta = path.join(cacheDir, `${key}.json`);
  if (existsSync(meta)) {
    const parsed: unknown = JSON.parse(readFileSync(meta, 'utf8'));
    if (isCacheMeta(parsed)) {
      const file = base + parsed.ext;
      copyFileSync(path.join(cacheDir, key + parsed.ext), file);
      return { file, duration: parsed.duration };
    }
  }
  const clip = await voice.synthesize(text, base);
  const ext = path.extname(clip.file);
  mkdirSync(cacheDir, { recursive: true });
  copyFileSync(clip.file, path.join(cacheDir, key + ext));
  writeFileSync(meta, JSON.stringify({ ext, duration: clip.duration } satisfies CacheMeta));
  return clip;
}
