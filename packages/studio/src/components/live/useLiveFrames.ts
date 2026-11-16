import { useEffect, useState } from 'react';

const HEAD_END = new Uint8Array([13, 10, 13, 10]);
const decoder = new TextDecoder();

function indexOf(buf: Uint8Array, seq: Uint8Array): number {
  outer: for (let i = 0; i + seq.length <= buf.length; i++) {
    for (let j = 0; j < seq.length; j++) if (buf[i + j] !== seq[j]) continue outer;
    return i;
  }
  return -1;
}

/**
 * The newest frame of a Live Page stream, as an object URL for an <img>. The stream is read with fetch rather than
 * given to <img> directly: browsers draw a multipart part only when the next one starts, and the Live Page sends a
 * frame only when the page changes, so the last change would stay hidden until the one after it.
 */
export function useLiveFrames(url: string | null): string | null {
  const [src, setSrc] = useState<string | null>(null);

  useEffect(() => {
    if (!url) return;
    const ctl = new AbortController();
    const urls: string[] = [];
    /** Newest frame not yet shown. Frames that arrive faster than the display refreshes are dropped unseen. */
    let pending: Uint8Array | null = null;
    let raf: number | undefined;
    const show = () => {
      raf = undefined;
      if (!pending) return;
      const next = URL.createObjectURL(new Blob([pending], { type: 'image/jpeg' }));
      pending = null;
      urls.push(next);
      // Keep the frame on screen and the one before it (the <img> may still be swapping); free older ones.
      while (urls.length > 2) URL.revokeObjectURL(urls.shift()!);
      setSrc(next);
    };
    void (async () => {
      const res = await fetch(url, { signal: ctl.signal, cache: 'no-store' });
      if (!res.ok || !res.body) return;
      const reader = res.body.getReader();
      let buf = new Uint8Array(0);
      for (;;) {
        const { value, done } = await reader.read();
        if (done) return;
        const joined = new Uint8Array(buf.length + value.length);
        joined.set(buf);
        joined.set(value, buf.length);
        buf = joined;
        // Each part: [boundary line] headers with Content-Length, a blank line, then exactly that many JPEG bytes.
        for (;;) {
          const headEnd = indexOf(buf, HEAD_END);
          if (headEnd < 0) break;
          const length = Number(/content-length:\s*(\d+)/i.exec(decoder.decode(buf.subarray(0, headEnd)))?.[1]);
          const start = headEnd + HEAD_END.length;
          if (!Number.isFinite(length)) {
            buf = buf.subarray(start);
            continue;
          }
          if (buf.length < start + length) break;
          pending = buf.slice(start, start + length);
          buf = buf.subarray(start + length);
          raf ??= requestAnimationFrame(show);
        }
      }
    })().catch(() => {});
    return () => {
      ctl.abort();
      if (raf !== undefined) cancelAnimationFrame(raf);
      for (const u of urls) URL.revokeObjectURL(u);
      setSrc(null);
    };
  }, [url]);

  return src;
}
