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

/** Size and length of a video, read from ffmpeg's banner. */
export function probeVideo(file: string): { width: number; height: number; duration: number } {
  const { stderr } = spawnSync(FFMPEG, ['-hide_banner', '-i', file], { encoding: 'utf8' });
  const d = /Duration:\s*(\d+):(\d+):([\d.]+)/.exec(stderr);
  const s = /Video:.*?\b(\d{2,5})x(\d{2,5})\b/.exec(stderr);
  if (!d || !s) throw new Error(`Could not read the video ${file}`);
  return { width: +s[1]!, height: +s[2]!, duration: +d[1]! * 3600 + +d[2]! * 60 + +d[3]! };
}
