import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { probeDuration } from './duration.ts';
import type { VoiceConfig, VoiceProvider } from './types.ts';

const run = promisify(execFile);

export function sayVoice(cfg: VoiceConfig): VoiceProvider {
  return {
    id: 'say',
    async synthesize(text, base) {
      if (process.platform !== 'darwin') {
        throw new Error(`The "say" voice only works on macOS (this is ${process.platform}). Use provider "kokoro" (local), "openai" or "elevenlabs".`);
      }
      const file = `${base}.aiff`;
      const rate = Math.round(185 * (cfg.speed ?? 1));
      await run('say', ['-v', cfg.voice ?? 'Samantha', '-r', String(rate), '-o', file, text]);
      return { file, duration: probeDuration(file) };
    },
  };
}
