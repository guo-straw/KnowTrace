import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { setTimeout as wait } from 'node:timers/promises';

const [, , phase, exe, appData] = process.argv;
assert.ok(['baseline', 'candidate'].includes(phase));
const project = join(process.env.RUNNER_TEMP, 'KnowTrace test project');
const library = join(process.env.RUNNER_TEMP, 'KnowTrace upgrade library');
const workspace = join(appData, 'workspace.json');
const meta = join(library, '.aimemory');
const repo = 'folder-0123456789abcdef0123456789abcdef';
const id = 'MEM-0123456789abcdef0123456789abcdef';
const memory = join(library, repo, id + '.md');
const contents = [
  '---', 'id: ' + id, 'repository_id: ' + repo, 'repository_name: upgrade', "repository_remote: ''",
  'title: Upgrade check', 'kind: decision', 'tags: []', 'related_ids: []',
  'created_at: 2026-12-01T00:00:00Z', 'updated_at: 2026-12-01T00:00:00Z',
  '---', '## 结论', '', 'Keep original memory.', '', '## 原文依据', '', '> Keep original evidence.', '',
].join('\n');

if (phase === 'baseline') {
  mkdirSync(project);
  mkdirSync(meta, { recursive: true });
  mkdirSync(join(library, repo));
  writeFileSync(workspace, JSON.stringify({ root: library }), { flag: 'wx' });
  writeFileSync(join(meta, 'repositories.json'), JSON.stringify([
    { id: repo, name: 'upgrade', remote: '', basis: 'folder', root: project, memoryCount: 0 },
  ]));
  writeFileSync(memory, contents);
}
const nativePath = path => path.replace(/^\\\\\?\\/, '');
assert.equal(nativePath(JSON.parse(readFileSync(workspace)).root), library);
assert.equal(readFileSync(memory, 'utf8'), contents);
const child = spawn(exe, [], { stdio: 'inherit' });
await once(child, 'spawn');
try {
  const dbPath = join(meta, 'index.sqlite');
  let loaded = false;
  for (let i = 0; i < 100 && !loaded; i++) {
    assert.equal(child.exitCode, null, 'The installed app exited before loading the library');
    await wait(300);
    if (!existsSync(dbPath)) continue;
    const db = new DatabaseSync(dbPath, { readOnly: true });
    try {
      const table = phase === 'baseline' ? 'memories' : 'projects';
      if (!db.prepare('SELECT 1 FROM sqlite_master WHERE name=?').get(table)) continue;
      const row = db.prepare('SELECT repository_id, markdown FROM memories WHERE id=?').get(id);
      if (!row) continue;
      assert.equal(row.repository_id, repo);
      assert.match(row.markdown, /Keep original evidence/);
      if (phase === 'candidate') {
        const linked = db.prepare('SELECT root FROM projects WHERE folder_id=?').get(repo);
        if (!linked) continue;
        assert.equal(nativePath(linked.root), project);
        // Wait for the new binary, since the baseline also has a projects table.
        const tasksPath = join(appData, 'projects.sqlite');
        if (!existsSync(tasksPath)) continue;
        if (!db.prepare("SELECT 1 FROM sqlite_master WHERE type='table' AND name='binding_periods'").get()) continue;
        const tasks = new DatabaseSync(tasksPath, { readOnly: true });
        try {
          if (!tasks.prepare("SELECT 1 FROM sqlite_master WHERE type='table' AND name='task_events'").get()) continue;
          assert.equal(tasks.prepare('SELECT count(*) AS n FROM project_tasks').get().n, 0);
          assert.equal(db.prepare('SELECT count(*) AS n FROM binding_periods').get().n, 0);
        } finally {
          tasks.close();
        }
      }
      loaded = true;
    } finally {
      db.close();
    }
  }
  assert.ok(loaded, phase + ' did not load the upgrade fixture');
  assert.equal(readFileSync(memory, 'utf8'), contents);
} finally {
  if (child.exitCode === null) {
    const exited = once(child, 'exit');
    child.kill();
    await exited;
  }
}
