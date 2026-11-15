// HTTP plumbing: JSON responses and errors, request bodies, routing, media files and the built UI.
import { createReadStream, existsSync, statSync } from 'node:fs';
import type { IncomingMessage, ServerResponse } from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

export class HttpError extends Error {
  readonly status: number;
  readonly details?: string[];
  constructor(status: number, message: string, details?: string[]) {
    super(message);
    this.status = status;
    this.details = details;
  }
}

/** Returned by a handler that wrote the response itself (SSE). */
export const STREAMED = Symbol('streamed');

export interface Req {
  req: IncomingMessage;
  res: ServerResponse;
  params: Record<string, string>;
  url: URL;
}

export type Handler = (r: Req) => Promise<unknown>;

export interface Route {
  method: string;
  re: RegExp;
  keys: string[];
  handler: Handler;
}

export function route(method: string, pattern: string, handler: Handler): Route {
  const keys: string[] = [];
  const source = pattern.replace(/:(\w+)/g, (_, key: string) => {
    keys.push(key);
    return '([^/]+)';
  });
  return { method, re: new RegExp(`^${source}$`), keys, handler };
}

export function sendJson(res: ServerResponse, status: number, body: unknown): void {
  res.writeHead(status, { 'content-type': 'application/json; charset=utf-8', 'cache-control': 'no-store' });
  res.end(JSON.stringify(body));
}

function decode(s: string): string {
  try {
    return decodeURIComponent(s);
  } catch {
    throw new HttpError(400, 'Malformed URL encoding');
  }
}

/** Runs the matching route. False when no route matches the path. */
export async function dispatch(routes: Route[], req: IncomingMessage, res: ServerResponse, url: URL): Promise<boolean> {
  let pathMatched = false;
  for (const r of routes) {
    const m = r.re.exec(url.pathname);
    if (!m) continue;
    pathMatched = true;
    if (r.method !== req.method) continue;
    const params: Record<string, string> = {};
    r.keys.forEach((k, i) => {
      params[k] = decode(m[i + 1] ?? '');
    });
    const out = await r.handler({ req, res, params, url });
    if (out !== STREAMED) sendJson(res, 200, out);
    return true;
  }
  if (pathMatched) throw new HttpError(405, `${req.method} is not allowed here`);
  return false;
}

export async function readJson(req: IncomingMessage): Promise<unknown> {
  const chunks: Buffer[] = [];
  let size = 0;
  for await (const chunk of req) {
    const buf = chunk as Buffer;
    size += buf.length;
    if (size > 2_000_000) throw new HttpError(413, 'Request body too large');
    chunks.push(buf);
  }
  const text = Buffer.concat(chunks).toString('utf8');
  if (!text.trim()) return {};
  try {
    return JSON.parse(text) as unknown;
  } catch {
    throw new HttpError(400, 'Request body is not valid JSON');
  }
}

export function asBody(v: unknown): Record<string, unknown> {
  if (typeof v !== 'object' || v === null || Array.isArray(v)) throw new HttpError(400, 'Expected a JSON object');
  return v as Record<string, unknown>;
}

export function str(b: Record<string, unknown>, key: string): string {
  const v = b[key];
  if (typeof v !== 'string' || !v.trim()) throw new HttpError(400, `"${key}" must be a non-empty string`);
  return v;
}

export function optStr(b: Record<string, unknown>, key: string): string | undefined {
  const v = b[key];
  if (v === undefined || v === null) return undefined;
  if (typeof v !== 'string') throw new HttpError(400, `"${key}" must be a string`);
  return v;
}

export function num(b: Record<string, unknown>, key: string): number {
  const v = b[key];
  if (typeof v !== 'number' || !Number.isFinite(v)) throw new HttpError(400, `"${key}" must be a number`);
  return v;
}

export function int(b: Record<string, unknown>, key: string): number {
  const v = num(b, key);
  if (!Number.isInteger(v)) throw new HttpError(400, `"${key}" must be an integer`);
  return v;
}

export function bool(b: Record<string, unknown>, key: string): boolean {
  const v = b[key];
  if (typeof v !== 'boolean') throw new HttpError(400, `"${key}" must be true or false`);
  return v;
}

const TYPES: Record<string, string> = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.md': 'text/markdown; charset=utf-8',
  '.srt': 'application/x-subrip; charset=utf-8',
  '.png': 'image/png',
  '.jpg': 'image/jpeg',
  '.gif': 'image/gif',
  '.svg': 'image/svg+xml',
  '.ico': 'image/x-icon',
  '.mp4': 'video/mp4',
  '.webm': 'video/webm',
  '.wav': 'audio/wav',
  '.mp3': 'audio/mpeg',
  '.aiff': 'audio/aiff',
  '.m4a': 'audio/mp4',
  '.ogg': 'audio/ogg',
  '.woff2': 'font/woff2',
};

function sendFile(req: IncomingMessage, res: ServerResponse, file: string): void {
  const { size } = statSync(file);
  const type = TYPES[path.extname(file).toLowerCase()] ?? 'application/octet-stream';
  const range = /^bytes=(\d*)-(\d*)$/.exec(req.headers.range ?? '');
  if (range && (range[1] || range[2])) {
    const start = range[1] ? Number(range[1]) : Math.max(0, size - Number(range[2]));
    const end = range[1] && range[2] ? Math.min(Number(range[2]), size - 1) : size - 1;
    if (start > end || start >= size) {
      res.writeHead(416, { 'content-range': `bytes */${size}` });
      res.end();
      return;
    }
    res.writeHead(206, {
      'content-type': type,
      'content-range': `bytes ${start}-${end}/${size}`,
      'content-length': end - start + 1,
      'accept-ranges': 'bytes',
    });
    createReadStream(file, { start, end }).pipe(res);
    return;
  }
  // index.html names the hashed bundles of the current build: never reuse an old copy after a rebuild.
  const fresh = path.basename(file) === 'index.html' ? { 'cache-control': 'no-cache' } : {};
  res.writeHead(200, { 'content-type': type, 'content-length': size, 'accept-ranges': 'bytes', ...fresh });
  createReadStream(file).pipe(res);
}

/** Serves `root/rel` (URL-decoded). Anything that resolves outside `root` is a 404. */
export function serveFile(req: IncomingMessage, res: ServerResponse, root: string, rel: string): void {
  const decoded = decode(rel);
  if (decoded.includes('\0') || decoded.split(/[\\/]/).includes('..')) throw new HttpError(404, 'Not found');
  const file = path.resolve(root, decoded);
  if (!file.startsWith(root + path.sep) || !existsSync(file) || !statSync(file).isFile()) throw new HttpError(404, 'Not found');
  sendFile(req, res, file);
}

const DIST = path.resolve(fileURLToPath(new URL('../dist', import.meta.url)));

const NOT_BUILT = `<!doctype html><meta charset="utf-8"><title>diff2demo Studio</title>
<body style="font-family:system-ui;padding:2rem;max-width:40rem">
<h1>Studio UI not built</h1>
<p>Run <code>npm run build -w @diff2demo/studio</code>, or use the dev server with <code>npm run dev -w @diff2demo/studio</code>.</p>
</body>`;

/** The built UI, with SPA fallback to index.html. */
export function serveUi(req: IncomingMessage, res: ServerResponse, url: URL): void {
  if (req.method !== 'GET' && req.method !== 'HEAD') throw new HttpError(405, `${req.method} is not allowed here`);
  const index = path.join(DIST, 'index.html');
  if (!existsSync(index)) {
    res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
    res.end(NOT_BUILT);
    return;
  }
  const rel = decode(url.pathname);
  const file = path.resolve(DIST, `.${rel}`);
  const isAsset = file.startsWith(DIST + path.sep) && existsSync(file) && statSync(file).isFile();
  sendFile(req, res, isAsset ? file : index);
}
