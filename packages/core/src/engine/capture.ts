// Recording capture via the CDP screencast: works for every browser source.
import { mkdirSync, rmSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { setTimeout as sleep } from 'node:timers/promises';
import type { CDPSession, Page } from 'playwright';
import { FFMPEG } from '../ffmpeg.ts';

interface Frame { file: string; t: number }

const wall = () => Date.now() / 1000;

export class Screencast {
  readonly frames: Frame[] = [];
  readonly dir: string;
  readonly cdp: CDPSession;
  t0 = 0;
  /** Seconds left out of the video by cuts so far. */
  private cutTotal = 0;
  /** Wall clock when the current cut began, or null while filming. */
  private cutSince: number | null = null;
  /** The newest frame painted during the current cut: what the screen shows when filming resumes. */
  private held: Buffer | null = null;

  private constructor(cdp: CDPSession, dir: string) {
    this.cdp = cdp;
    this.dir = dir;
  }

  static async start(page: Page, dir: string): Promise<Screencast> {
    mkdirSync(dir, { recursive: true });
    const sc = new Screencast(await page.context().newCDPSession(page), dir);
    sc.cdp.on('Page.screencastFrame', (f) => {
      const data = Buffer.from(f.data, 'base64');
      if (sc.cutSince !== null) sc.held = data;
      else sc.push(data);
      sc.cdp.send('Page.screencastFrameAck', { sessionId: f.sessionId }).catch(() => {});
    });
    await sc.cdp.send('Page.startScreencast', { format: 'jpeg', quality: 92, everyNthFrame: 1 });
    // Frames only arrive on repaint: nudge one out so the clock can start.
    for (let i = 0; i < 60 && !sc.frames.length; i++) {
      await page.evaluate((n) => window.__d2d?.cursor(window.__d2d_pos?.x ?? n, window.__d2d_pos?.y ?? n), i).catch(() => {});
      await sleep(50);
    }
    if (!sc.frames.length) throw new Error('Screencast produced no frames');
    sc.t0 = sc.frames[0].t;
    return sc;
  }

  private push(data: Buffer): void {
    const file = path.join(this.dir, `f${String(this.frames.length).padStart(5, '0')}.jpg`);
    writeFileSync(file, data);
    this.frames.push({ file, t: wall() - this.cutTotal });
  }

  /** Seconds of video so far (cut time excluded). */
  now(): number { return (this.cutSince ?? wall()) - this.cutTotal - this.t0; }

  /** Leaves what follows out of the video until `resume`. */
  cut(): void {
    if (this.cutSince === null) this.cutSince = wall();
  }

  /** Films again; the video jumps straight to the current screen. */
  resume(): void {
    if (this.cutSince === null) return;
    this.cutTotal += wall() - this.cutSince;
    this.cutSince = null;
    if (this.held) this.push(this.held);
    this.held = null;
  }

  /** Stops capture and throws the frames away (a failed Step is never filmed). */
  async discard(): Promise<void> {
    await this.cdp.send('Page.stopScreencast').catch(() => {});
    await this.cdp.detach().catch(() => {});
    rmSync(this.dir, { recursive: true, force: true });
  }

  /** Stops capture and encodes frames (each held until the next) into a silent H.264 MP4. */
  async stop(out: string, o: { width: number; height: number; outWidth: number }): Promise<void> {
    await this.cdp.send('Page.stopScreencast').catch(() => {});
    await this.cdp.detach().catch(() => {});
    const end = (this.cutSince ?? wall()) - this.cutTotal;
    const list = path.join(this.dir, 'frames.ffconcat');
    const esc = (f: string) => `file '${f.replace(/'/g, "'\\''")}'`;
    const lines = ['ffconcat version 1.0'];
    this.frames.forEach((f, i) => {
      const next = i + 1 < this.frames.length ? this.frames[i + 1].t : end;
      lines.push(esc(f.file), `duration ${Math.max(0.001, next - f.t).toFixed(4)}`);
    });
    lines.push(esc(this.frames.at(-1)!.file));
    writeFileSync(list, lines.join('\n'));
    // Attached tabs deliver the whole tab surface: keep the viewport (top-left), then downscale (never up).
    const ow = Math.min(o.outWidth || o.width, o.width);
    const vf = `crop='min(iw,${o.width})':'min(ih,${o.height})':0:0,fps=30,scale=${ow - (ow % 2)}:-2:flags=lanczos,setsar=1,format=yuv420p`;
    const r = spawnSync(FFMPEG, ['-y', '-hide_banner', '-loglevel', 'error', '-f', 'concat', '-safe', '0', '-i', list,
      '-vf', vf, '-c:v', 'libx264', '-preset', 'medium', '-crf', '16', '-tune', 'stillimage',
      '-colorspace', 'bt709', '-color_primaries', 'bt709', '-color_trc', 'bt709', out], { encoding: 'utf8' });
    rmSync(this.dir, { recursive: true, force: true });
    if (r.status !== 0) throw new Error('ffmpeg (frames) failed: ' + r.stderr);
  }
}
