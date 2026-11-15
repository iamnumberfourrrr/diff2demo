import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { appendFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { readChange, readUncommitted, uncommittedFiles } from '../src/change.ts';

test('uncommitted work is a Change, in a repository with no commits and after one, scoped to the project folder', (t) => {
  const root = mkdtempSync(path.join(tmpdir(), 'd2d-change-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const git = (...args: string[]) => execFileSync('git', ['-C', root, '-c', 'user.name=T', '-c', 'user.email=t@t', ...args], { encoding: 'utf8' });
  git('init', '-q');
  const app = path.join(root, 'app');
  mkdirSync(app);
  writeFileSync(path.join(app, 'page.js'), 'one\n');
  writeFileSync(path.join(root, 'outside.txt'), 'not the project\n');

  // Nothing committed yet: new files are the whole Change.
  const first = readUncommitted(app);
  assert.deepEqual(first.files, ['page.js']);
  assert.match(first.diff, /\+one/);

  git('add', '-A');
  git('commit', '-qm', 'App');
  appendFileSync(path.join(app, 'page.js'), 'two\n');
  writeFileSync(path.join(app, 'new.js'), 'a\nb\n');
  const next = readUncommitted(app);
  assert.deepEqual(next.files.sort(), ['new.js', 'page.js']);
  assert.match(next.diff, /\+two/);
  assert.deepEqual(uncommittedFiles(app).sort((a, b) => a.path.localeCompare(b.path)), [
    { path: 'new.js', added: 2, removed: 0 },
    { path: 'page.js', added: 1, removed: 0 },
  ]);

  // A commit's diff uses the same folder-relative paths the planner opens.
  git('add', '-A');
  git('commit', '-qm', 'More');
  assert.deepEqual(readChange(app, 'HEAD~1').files.sort(), ['new.js', 'page.js']);
  assert.throws(() => readUncommitted(app), /No uncommitted changes/);
});
