import { spawnSync } from 'node:child_process';
import ffmpegStatic from 'ffmpeg-static';

const bin = ffmpegStatic as unknown as string | null; // the typings declare the module, not the path it exports
if (!bin) throw new Error('ffmpeg-static has no binary for this platform');

export const FFMPEG: string = bin;

/** Runs ffmpeg quietly; throws with stderr on failure. */
export function ffmpeg(args: string[], what: string): void {
  const r = spawnSync(FFMPEG, ['-y', '-hide_banner', '-loglevel', 'error', ...args], { encoding: 'utf8' });
  if (r.status !== 0) throw new Error(`ffmpeg (${what}) failed: ${r.stderr}`);
}
