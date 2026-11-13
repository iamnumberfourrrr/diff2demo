// Outputs of a Demo: MP4 (narration + one chapter per Step), SRT, Preview, Guide.
import { copyFileSync, mkdirSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import type { Plan } from './plan/types.ts';
import type { Clip } from './voice/types.ts';
import type { Recording, TimelineEntry } from './record.ts';
import { ffmpeg } from './ffmpeg.ts';
import { probeDuration } from './voice/duration.ts';

/** Narration clips laid at their Step's start, muxed with the (already final) video; chapters per Step. */
export function writeDemo(rec: Recording, clips: Clip[], out: string, workDir: string): void {
  const meta = path.join(workDir, 'chapters.ffmeta');
  writeFileSync(meta, chapters(rec.timeline));
  const inputs = ['-i', rec.videoPath, ...clips.flatMap((c) => ['-i', c.file]), '-f', 'ffmetadata', '-i', meta];
  const chains = rec.timeline.map((t, i) => `[${i + 1}:a]aresample=48000,adelay=${Math.max(0, Math.round(t.start * 1000))}:all=1[a${i}]`);
  // An explicit length, not -shortest with an endless apad: ffmpeg 7 never finishes that with a copied video stream.
  const length = probeDuration(rec.videoPath).toFixed(3);
  const mix = rec.timeline.map((_, i) => `[a${i}]`).join('') + `amix=inputs=${rec.timeline.length}:duration=longest:normalize=0,apad=whole_dur=${length}[aout]`;
  ffmpeg([...inputs, '-filter_complex', [...chains, mix].join(';'),
    '-map', '0:v', '-map', '[aout]', '-map_chapters', String(clips.length + 1), '-t', length,
    '-c:v', 'copy', '-c:a', 'aac', '-b:a', '192k', '-movflags', '+faststart', out], 'demo');
}

function chapters(timeline: TimelineEntry[]): string {
  const esc = (s: string) => s.replace(/[=;#\\\n]/g, (c) => (c === '\n' ? ' ' : '\\' + c));
  const title = (s: string) => esc(s.length > 60 ? s.slice(0, 57).trimEnd() + '…' : s);
  return ';FFMETADATA1\n' + timeline.map((t, i) =>
    `[CHAPTER]\nTIMEBASE=1/1000\nSTART=${Math.round(t.start * 1000)}\nEND=${Math.round((timeline[i + 1]?.start ?? t.end) * 1000)}\ntitle=${i + 1}. ${title(t.narration)}\n`).join('');
}

export function writeSrt(timeline: TimelineEntry[], file: string): void {
  const ts = (s: number) => {
    const ms = Math.round(s * 1000);
    const p = (n: number, w = 2) => String(n).padStart(w, '0');
    return `${p(Math.floor(ms / 3.6e6))}:${p(Math.floor(ms / 6e4) % 60)}:${p(Math.floor(ms / 1000) % 60)},${p(ms % 1000, 3)}`;
  };
  writeFileSync(file, timeline.map((t, i) => `${i + 1}\n${ts(t.start)} --> ${ts(t.start + t.duration)}\n${t.narration}\n`).join('\n'));
}

/** Total Preview length cap, seconds. */
const PREVIEW_MAX = 12;

/**
 * A short silent GIF: the opening moments of every Step (where its Actions happen), back to back,
 * small enough to play inline in a pull request.
 */
export function writePreview(rec: Recording, file: string, width = 720): void {
  const per = Math.max(1.2, Math.min(3, PREVIEW_MAX / rec.timeline.length));
  const parts = rec.timeline.map((t) => [t.start, Math.min(per, t.end - t.start)] as const);
  const trims = parts.map(([s, d], i) => `[0:v]trim=start=${s.toFixed(3)}:duration=${d.toFixed(3)},setpts=PTS-STARTPTS[p${i}]`);
  const graph = [...trims,
    parts.map((_, i) => `[p${i}]`).join('') + `concat=n=${parts.length}:v=1:a=0,fps=10,scale=${width}:-2:flags=lanczos,split[x][y]`,
    '[x]palettegen=max_colors=128:stats_mode=diff[pal]',
    '[y][pal]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle'].join(';');
  ffmpeg(['-i', rec.videoPath, '-filter_complex', graph, '-loop', '0', file], 'preview');
}

/** Markdown Guide: one screenshot per Step with its Narration as text. Images go in `<name>.guide/`. */
export function writeGuide(plan: Plan, screenshots: string[], file: string): void {
  const base = path.basename(file, '.md');
  const dir = path.join(path.dirname(file), base);
  mkdirSync(dir, { recursive: true });
  const lines = [`# ${plan.title}`, ''];
  plan.steps.forEach((s, i) => {
    const shot = screenshots[i];
    lines.push(`${i + 1}. ${s.narration}`, '');
    if (shot) {
      const name = path.basename(shot);
      copyFileSync(shot, path.join(dir, name));
      lines.push(`   ![Step ${i + 1}](${encodeURI(`${base}/${name}`)})`, '');
    }
  });
  writeFileSync(file, lines.join('\n'));
}

/** Demo, captions, Preview and Guide beside `out` (`.mp4`); returns the written paths. */
export function writeOutputs(plan: Plan, rec: Recording, clips: Clip[], screenshots: string[], out: string, workDir: string): string[] {
  const base = out.replace(/\.mp4$/i, '');
  const outputs = [out, base + '.srt', base + '.preview.gif', base + '.guide.md'];
  writeDemo(rec, clips, out, workDir);
  writeSrt(rec.timeline, outputs[1]!);
  writePreview(rec, outputs[2]!);
  writeGuide(plan, screenshots, outputs[3]!);
  return outputs;
}
