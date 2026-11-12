// `init`: guess how a repository's Target App starts, where it listens, and which paths are UI.
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import type { ProjectConfig } from './config.ts';
import { asObject } from './plan/validate.ts';

export interface Detected {
  config: ProjectConfig;
  /** What the guess was based on, for the author to confirm. */
  basis: string;
}

const JS_PORTS: [dep: string, port: number, name: string][] = [
  ['next', 3000, 'Next.js'], ['nuxt', 3000, 'Nuxt'], ['@remix-run/dev', 3000, 'Remix'], ['react-scripts', 3000, 'Create React App'],
  ['@angular/core', 4200, 'Angular'], ['astro', 4321, 'Astro'], ['gatsby', 8000, 'Gatsby'],
  ['@sveltejs/kit', 5173, 'SvelteKit'], ['vite', 5173, 'Vite'], ['webpack-dev-server', 8080, 'webpack'],
];

const JS_UI_DIRS = ['src', 'app', 'pages', 'components', 'public', 'static', 'styles', 'views', 'layouts'];

export function detectProject(repo: string): Detected {
  const has = (p: string) => existsSync(path.join(repo, p));
  const read = (p: string) => readFileSync(path.join(repo, p), 'utf8');
  const dirs = (names: string[]) => names.filter(has).map((d) => `${d}/**`);

  if (has('package.json')) {
    const pkg = asObject(JSON.parse(read('package.json'))) ?? {};
    const scripts = (asObject(pkg.scripts) ?? {}) as Record<string, string>;
    const deps = { ...asObject(pkg.dependencies), ...asObject(pkg.devDependencies) };
    const script = ['dev', 'start', 'serve', 'preview'].find((s) => scripts[s]);
    const pm = has('pnpm-lock.yaml') ? 'pnpm' : has('yarn.lock') ? 'yarn' : has('bun.lockb') || has('bun.lock') ? 'bun' : 'npm';
    const fw = JS_PORTS.find(([dep]) => dep in deps);
    const explicit = script && /(?:--port|-p)[ =](\d{2,5})/.exec(scripts[script]);
    const port = explicit ? Number(explicit[1]) : fw?.[1] ?? 3000;
    const rootFiles = readdirSync(repo).filter((f) => /\.(html|css)$/.test(f));
    return {
      config: {
        url: `http://localhost:${port}`,
        ...(script && { start: `${pm} run ${script}` }),
        uiPaths: [...dirs(JS_UI_DIRS), ...rootFiles],
      },
      basis: `package.json${script ? ` script "${script}"` : ' (no dev script)'}${fw ? `, ${fw[2]}` : ''}${explicit ? `, port from script` : ''}`,
    };
  }
  if (has('Gemfile') && /\brails\b/.test(read('Gemfile'))) {
    return {
      config: { url: 'http://localhost:3000', start: 'bin/rails server', uiPaths: dirs(['app/views', 'app/javascript', 'app/assets', 'app/components', 'app/helpers']) },
      basis: 'Gemfile (Rails)',
    };
  }
  if (has('manage.py')) {
    return {
      config: { url: 'http://localhost:8000', start: 'python manage.py runserver', uiPaths: ['**/templates/**', '**/static/**'] },
      basis: 'manage.py (Django)',
    };
  }
  if (has('mix.exs') && /:phoenix\b/.test(read('mix.exs'))) {
    const web = has('lib') ? readdirSync(path.join(repo, 'lib')).filter((d) => d.endsWith('_web')).map((d) => `lib/${d}/**`) : [];
    return { config: { url: 'http://localhost:4000', start: 'mix phx.server', uiPaths: [...web, ...dirs(['assets'])] }, basis: 'mix.exs (Phoenix)' };
  }
  if (has('index.html')) {
    const files = readdirSync(repo).filter((f) => /\.(html|css|js)$/.test(f));
    return { config: { url: 'http://localhost:8000', start: 'python3 -m http.server 8000', uiPaths: [...files, ...dirs(['css', 'js', 'assets'])] }, basis: 'static index.html' };
  }
  return { config: { url: 'http://localhost:3000', uiPaths: [] }, basis: 'nothing recognised' };
}
