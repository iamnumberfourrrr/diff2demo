import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { listChanges } from '../server/git.ts';
import { projectSummary } from '../server/store.ts';

test('a project in a subfolder of a git repository plans from the commits that touch that folder', async (t) => {
  const root = mkdtempSync(path.join(tmpdir(), 'd2d-mono-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const git = (...args: string[]) => execFileSync('git', ['-C', root, '-c', 'user.name=T', '-c', 'user.email=t@t', ...args]);
  git('init', '-q');
  const app = path.join(root, 'app');
  mkdirSync(path.join(app, 'src'), { recursive: true });
  writeFileSync(path.join(app, 'src', 'page.js'), 'one\n');
  git('add', '-A');
  git('commit', '-qm', 'App');
  writeFileSync(path.join(root, 'README.md'), 'outside\n');
  git('add', '-A');
  git('commit', '-qm', 'Outside the app');

  assert.equal(projectSummary(app).isGit, true);
  const changes = await listChanges(app, 10);
  assert.deepEqual(changes.map((c) => [c.subject, c.files.map((f) => f.path)]), [['App', ['src/page.js']]]);
});
