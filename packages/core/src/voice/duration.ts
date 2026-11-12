import { spawnSync } from 'node:child_process';
import { FFMPEG } from '../ffmpeg.ts';

/** Audio duration in seconds, read from ffmpeg's `Duration:` banner. */
export function probeDuration(file: string): number {
  const { stderr } = spawnSync(FFMPEG, ['-hide_banner', '-i', file], { encoding: 'utf8' });
  const m = /Duration:\s*(\d+):(\d+):([\d.]+)/.exec(stderr);
  if (!m) throw new Error(`Could not read duration of ${file}`);
  return +m[1]! * 3600 + +m[2]! * 60 + +m[3]!;
}
