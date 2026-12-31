import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { registerHooks, stripTypeScriptTypes } from 'node:module';
import { extname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { compileScript, parse } from 'vue/compiler-sfc';
import { createRenderer, h, markRaw, nextTick, reactive } from 'vue';

registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier.startsWith('.') && context.parentURL && !extname(specifier)) {
      const candidate = new URL(specifier + '.ts', context.parentURL);
      if (existsSync(candidate)) return nextResolve(candidate.href, context);
    }
    return nextResolve(specifier, context);
  },
  load(url, context, nextLoad) {
    if (url.endsWith('.vue')) {
      const filename = fileURLToPath(url);
      const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
      const { content } = compileScript(descriptor, {
        id: filename,
        inlineTemplate: true,
        templateOptions: { compilerOptions: { hoistStatic: false } },
      });
      return { format: 'module', source: stripTypeScriptTypes(content), shortCircuit: true };
    }
    if (url.endsWith('.ts')) {
      return { format: 'module', source: stripTypeScriptTypes(readFileSync(new URL(url), 'utf8')), shortCircuit: true };
    }
    if (/[.](svg|png)$/.test(url)) {
      return { format: 'module', source: 'export default ' + JSON.stringify(url), shortCircuit: true };
    }
    if (url === new URL('../package.json', import.meta.url).href) {
      const data = JSON.parse(readFileSync(new URL(url), 'utf8'));
      return { format: 'module', source: 'export const version = ' + JSON.stringify(data.version), shortCircuit: true };
    }
    return nextLoad(url, context);
  },
});

function element(tag, text = '') {
  return markRaw({
    tag,
    text,
    children: [],
    parent: null,
    props: {},
    style: {},
    checked: false,
    get options() { return this.children.filter(child => child.tag === 'option'); },
    listeners: new Map(),
    get isConnected() {
      let cur = this;
      while (cur) {
        if (cur === body) return true;
        cur = cur.parent;
      }
      return false;
    },
    getRootNode() { return globalThis.document; },
    addEventListener(name, handler) { this.listeners.set(name, [...(this.listeners.get(name) ?? []), handler]); },
    removeEventListener(name, handler) { this.listeners.set(name, (this.listeners.get(name) ?? []).filter(item => item !== handler)); },
    dispatch(name) { for (const handler of this.listeners.get(name) ?? []) handler({ target: this }); },
    focus() {
      if (this.isConnected && this.props.disabled !== true && this.props.disabled !== '') globalThis.document.activeElement = this;
    },
    select() {},
    closest() { return null; },
    getBoundingClientRect() { return { left: 0, top: 0, right: 200, bottom: 40, width: 200, height: 40 }; },
    clientHeight: 100, scrollTop: 0,
  });
}
const body = element('body');
function containsNode(root, target) {
  for (let cur = target; cur; cur = cur.parent) {
    if (cur === root) return true;
  }
  return false;
}
const renderer = createRenderer({
  createElement: tag => element(tag),
  createText: text => element('#text', text),
  createComment: text => element('#comment', text),
  querySelector: selector => selector === 'body' ? body : null,
  setText: (node, text) => { node.text = text; },
  setElementText: (node, text) => { node.text = text; node.children = []; },
  patchProp(node, key, _previous, value) {
    node.props[key] = value;
    if (key === 'value') { node.value = value; node._value = value; }
    if (key === 'checked') node.checked = value;
    if (key === 'style' && value && typeof value === 'object') Object.assign(node.style, value);
  },
  insert(node, parent, anchor = null) {
    if (node.parent) node.parent.children.splice(node.parent.children.indexOf(node), 1);
    const index = anchor ? parent.children.indexOf(anchor) : -1;
    parent.children.splice(index < 0 ? parent.children.length : index, 0, node);
    node.parent = parent;
  },
  remove(node) {
    if (globalThis.document.activeElement && containsNode(node, globalThis.document.activeElement)) {
      globalThis.document.activeElement = body;
    }
    if (node.parent) node.parent.children.splice(node.parent.children.indexOf(node), 1);
    node.parent = null;
  },
  parentNode: node => node.parent,
  nextSibling: node => node.parent?.children[node.parent.children.indexOf(node) + 1] ?? null,
});

const docListeners = new Map();
globalThis.Document = class Document {};
globalThis.ShadowRoot = class ShadowRoot {};
globalThis.document = Object.assign(new globalThis.Document(), {
  body,
  hidden: false,
  activeElement: body,
  addEventListener(name, handler) { docListeners.set(name, [...(docListeners.get(name) ?? []), handler]); },
  removeEventListener(name, handler) { docListeners.set(name, (docListeners.get(name) ?? []).filter(item => item !== handler)); },
  querySelector: () => null,
});
globalThis.getComputedStyle = () => ({ colorScheme: 'light', getPropertyValue: () => '' });
globalThis.isTauri = true;
globalThis.window = {
  innerWidth: 1440,
  innerHeight: 960,
  addEventListener() {},
  removeEventListener() {},
  matchMedia: () => ({ matches: false, addEventListener() {}, removeEventListener() {} }),
  __TAURI_INTERNALS__: {
    invoke: async (command, args) => {
      calls.push({ command, args });
      return handleInvoke(command, args);
    },
  },
};

const calls = [];
let nextChosenDir = '/Volumes/Test/Project/NewFolder';
let cliScanMissing = false;
let mcpRunning = true;
let memberQuote = '还是使用在线 api 吧';
let memberReadHook = null;
let ruleWriteShouldFail = false;
let manualRuleWritten = false;
let batchFixture = false;

const sampleTopics = [
  {
    id: 'TOP-1',
    repositoryId: 'repo-1',
    title: '检索与向量索引',
    content: '查询向量由在线 API 生成。',
    revision: 5,
    owner: 'manual',
    updatedAt: '2026-12-03T10:00:00Z',
    stale: true,
    members: [
      { memoryId: 'MEM-1', sourceRevision: 'r1', currentRevision: 'r2', title: '向量服务保留在线 API', changed: true },
    ],
  },
];

const sampleTasks = [
  {
    id: 'TASK-1',
    topicId: 'TOP-1',
    inputHash: 'h1',
    topicRevision: 5,
    members: [{ memoryId: 'MEM-1', sourceRevision: 'r1', currentRevision: 'r2', title: '向量服务保留在线 API', changed: true }],
    status: 'review',
    claimant: 'Codex',
    proposal: '查询向量由在线 API 生成；重复查询复用缓存。',
    createdAt: '2026-12-03T10:05:00Z',
  },
];

const configuredMcpTargets = new Set();
const loginStages = ['需求确认', '登录接口', '登录页面', '联调测试'].map((name, i) => ({
  id: 's' + i, name, share: [20, 30, 30, 20][i], weight: [20, 30, 30, 20][i],
  progress: [100, 80, 60, 0][i], owner: ['DeepSeek', 'Codex', 'Gemini', null][i],
}));
const loginTask = {
  projectId: 'a', taskRevision: 7, planRevision: 2, needsReview: true, description: '',
  events: [{
    seq: 7, kind: 'reported', occurredAt: '2026-12-12T08:00:00Z', taskRevision: 7, planRevision: 2,
    snapshot: { title: '开发登录功能', progress: 62, stages: loginStages, detail: { reportId: 5 } },
  }],
  id: 'login', title: '开发登录功能', status: 'running', progress: 62, stages: loginStages,
  history: [1, 2, 1, 2, 0].map((i, n) => ({
    seq: 5 - n, stageId: loginStages[i].id, stageName: loginStages[i].name,
    agent: n === 2 ? 'DeepSeek' : loginStages[i].owner, progress: [80, 60, 40, 25, 100][n],
    reportedAt: '2026-12-12T08:00:00Z', message: '上报 ' + n,
  })),
};

async function handleInvoke(command, args) {
  if (command === 'project_tasks') return args.projectId === 'a'
    ? [loginTask, { ...loginTask, id: 'next', stages: [], history: [], events: [], status: 'pending', progress: 0 }]
    : [];
  if (command === 'plugin:dialog|open') return nextChosenDir;
  if (command === 'api_models') return ['gpt-4o-mini', 'deepseek-v4.1-flash'];
  if (command === 'api_test') return { message: 'ok', latencyMs: 12, inputTokens: 10, outputTokens: 5, usageReported: true };
  if (command === 'codex_cli_scan') return cliScanMissing ? [] : [{ path: '/opt/homebrew/bin/codex', version: 'codex 0.5.0', loginStatus: 'Logged in using ChatGPT' }];
  if (command === 'codex_cli_inspect') return { path: args.path, version: 'codex 0.5.0', loginStatus: 'Logged in using ChatGPT' };
  if (command === 'codex_cli_models') return ['gpt-5.4', 'gpt-5.4-mini'];
  if (command === 'codex_cli_test') return '当前模型测试成功';
  if (command === 'minimax_cli_scan') return [{ path: '/opt/homebrew/bin/mcode', version: 'mcode 0.6.9', loginStatus: '' }];
  if (command === 'minimax_cli_inspect') return { path: args.path, version: 'mcode 0.6.9', loginStatus: '' };
  if (command === 'minimax_cli_models') return ['minimax_oauth/MiniMax-M4'];
  if (command === 'minimax_cli_test') return '当前模型测试成功';
  if (command === 'gemini_cli_scan') return [{ path: '/opt/homebrew/bin/gemini', version: 'Gemini CLI 0.72.0', loginStatus: '' }];
  if (command === 'gemini_cli_inspect') return { path: args.path, version: 'Gemini CLI 0.72.0', loginStatus: '' };
  if (command === 'gemini_cli_models') return ['gemini-2.5-pro'];
  if (command === 'gemini_cli_test') return '当前模型测试成功';
  if (command === 'antigravity_cli_scan') return [{ path: '/Users/test-user/.local/bin/agy', version: 'Antigravity CLI 1.5.24', loginStatus: '' }];
  if (command === 'antigravity_cli_inspect') return { path: args.path, version: 'Antigravity CLI 1.5.24', loginStatus: '' };
  if (command === 'antigravity_cli_models') return ['gemini-4-hydrogen-high'];
  if (command === 'antigravity_cli_test') return '当前模型测试成功';
  if (command === 'mcp_http_status') return { running: mcpRunning, url: 'http://127.0.0.1:37241/mcp' };
  if (command === 'gemini_desktop_mcp_command') return "'/Applications/KnowTrace Dev.app/Contents/MacOS/knowtrace' --gemini-mcp 37241";
  if (command === 'mcp_info') return { dataDirectory: '/data', vaultRoot: '/vault' };
  if (command === 'repository_link_checkout') return { id: args.id, name: '第二个仓库', remote: 'https://github.com/example/other', root: args.path, memoryCount: 0 };
  if (command === 'mcp_config_preview' || command === 'mcp_config_apply') {
    const suffix = { codex: '/.codex/config.toml', minimax: '/.mcp.json', antigravity: '/.agents/mcp_config.json' }[args.target.client];
    const { client, scope, projectPath } = args.target;
    const key = JSON.stringify({ client, scope, projectPath });
    if (command === 'mcp_config_apply') configuredMcpTargets.add(key);
    return { path: `${args.target.projectPath}${suffix}`, serverName: 'knowtrace', snippet: 'url = "http://127.0.0.1:37241/mcp"', action: configuredMcpTargets.has(key) ? 'configured' : 'append', revision: 'snapshot' };
  }
  if (command === 'check_mcp_rules') {
    return {
      path: args.client === 'codex' ? '/Users/test-user/.codex/AGENTS.md' : '/Users/test-user/.dsh/AGENTS.md',
      rule: '<!-- KnowTrace managed rules begin -->\nrule\n<!-- KnowTrace managed rules end -->',
      written: (args.client === 'codex' && !ruleWriteShouldFail) || (args.client === 'harness' && manualRuleWritten),
      error: (args.client === 'codex' && !ruleWriteShouldFail) || (args.client === 'harness' && manualRuleWritten) ? null : '规则未写入或需要更新',
    };
  }
  if (command === 'write_mcp_rules') {
    if (ruleWriteShouldFail) {
      return { path: '/Users/test-user/.dsh/AGENTS.md', rule: '<!-- KnowTrace managed rules begin -->\nrule\n<!-- KnowTrace managed rules end -->', written: false, error: '文件没有写入权限' };
    }
    return { path: '/Users/test-user/.dsh/AGENTS.md', rule: '<!-- KnowTrace managed rules begin -->\nrule\n<!-- KnowTrace managed rules end -->', written: true, error: null };
  }
  if (command === 'topic_draft_list') return [{ id:'DRAFT-1',repositoryId:'repo-1',title:'待审草稿',content:'草稿内容',memoryIds:['MEM-1','MEM-2'],sourceRevisions:['r1','r2'],status:'review',topicId:null,createdAt:'2026-12-03T10:00:00Z' }];
  if (command === 'topic_draft_apply') return sampleTopics[0];
  if (command === 'topic_list') return batchFixture ? [
    ...sampleTopics,
    { ...sampleTopics[0], id: 'TOP-2', title: '冲突主题' },
  ] : sampleTopics;
  if (command === 'topic_read') return sampleTopics[0];
  if (command === 'topic_task_list') return batchFixture ? [
    ...sampleTasks,
    { ...sampleTasks[0], id: 'TASK-2', topicId: 'TOP-2' },
  ] : sampleTasks;
  if (command === 'topic_batch') return args.ids.map(id => ({ id, error: id === 'TASK-2' ? '主题或来源已变更' : null }));
  if (command === 'topic_task_prepare') return sampleTasks[0];
  if (command === 'topic_task_apply') return { ...sampleTopics[0], content: sampleTasks[0].proposal, revision: 6, stale: false };
  if (command === 'topic_context') return { text: '[MEM-1] 向量服务保留在线 API：使用在线 API', estimatedTokens: 18, maxChars: args.maxChars, truncated: false };
  if (command === 'memory_reconcile_preview') return [];
  if (command === 'memory_read' && memberReadHook) return memberReadHook();
  if (command === 'memory_read') return { summary: { id: 'MEM-1', title: '向量服务保留在线 API' }, id: 'MEM-1', evidenceSources: [{ sourceId: 's1', sessionId: 'ses', turnId: 't1', messageRole: 'user', status: 'located', startLine: 1, endLine: 2, quote: memberQuote }] };
  return null;
}

const apps = [];
function mount(component, initialProps) {
  const container = element('div');
  container.parent = body;
  body.children.push(container);
  const props = reactive(initialProps);
  const vnode = h({ render: () => h(component, { ...props }) });
  renderer.render(vnode, container);
  const unmount = () => {
    renderer.render(null, container);
    const idx = body.children.indexOf(container);
    if (idx >= 0) body.children.splice(idx, 1);
    container.parent = null;
  };
  apps.push({ unmount });
  return {
    root: container,
    props,
    vnode,
    close: unmount,
  };
}

const settle = async () => {
  await nextTick();
  await new Promise(resolve => setTimeout(resolve, 15));
  await nextTick();
};

function* nodes(node) {
  yield node;
  for (const child of node.children ?? []) yield* nodes(child);
}
const text = node => [...nodes(node)].map(item => item.text).join('');
const byId = (root, id) => [...nodes(root)].find(node => node.props['data-testid'] === id);
const clickNode = node => {
  assert.ok(node, 'target node must exist');
  assert.ok(!node.props.disabled, 'target node must not be disabled');
  node.focus();
  node.props.onClick?.({ currentTarget: node, target: node, preventDefault() {}, stopPropagation() {} });
};
const inputNode = (node, value) => {
  assert.ok(node, 'target input node must exist');
  assert.ok(!node.props.disabled, 'target input node must not be disabled');
  node.focus();
  node.value = value;
  node._value = value;
  node.props['onUpdate:modelValue']?.(value);
  node.props.onInput?.({ currentTarget: node, target: node });
  node.dispatch('input');
};
const toggleCheckbox = (node, checked) => {
  assert.ok(node, 'target checkbox node must exist');
  assert.ok(!node.props.disabled, 'target checkbox node must not be disabled');
  node.focus();
  node.checked = checked;
  node.props['onUpdate:modelValue']?.(checked);
  node.props.onChange?.({ currentTarget: node, target: node });
  node.dispatch('change');
};
const byAriaLabel = (root, label) => [...nodes(root)].find(node => node.props['aria-label'] === label);

const { default: SettingsPanel } = await import('../src/components/SettingsPanel.vue');
const { default: ModelService } = await import('../src/components/ModelService.vue');
const { default: McpConnection } = await import('../src/components/McpConnection.vue');
const { default: ArchivePanel } = await import('../src/components/ArchivePanel.vue');
const { default: ProjectTasks } = await import('../src/components/ProjectTasks.vue');
const { default: TopicWorkbench } = await import('../src/components/TopicWorkbench.vue');
const { default: ProjectContextPanel } = await import('../src/components/ProjectContextPanel.vue');
const { default: ReconciliationPage } = await import('../src/components/ReconciliationPage.vue');

try {
  {
    const panel = mount(ProjectTasks, { projectId: 'a' });
    await settle();
    const reports = () => [...nodes(panel.root)].filter(item => item.props['data-testid'] === 'task-report');
    const blocks = [...nodes(panel.root)].filter(item => item.props['data-stage-id']);
    assert.equal(blocks.length, 4);
    assert.deepEqual(blocks.map(item => item.children[0].props.style.width), ['100%', '80%', '60%', '0%']);
    assert.equal(reports().length, 5);
    assert.ok(text(panel.root).includes('计划与验收历史 · 1'));
    assert.ok(text(panel.root).includes('计划 2 / 修订 7'));
    assert.ok(text(panel.root).includes('查看检查建议'));
    assert.ok(!text(panel.root).includes('检索与向量索引'));
    for (const [index, count] of [[1,1],[1,5],[1,1],[2,2],[0,1],[3,0],[3,5]]) {
      clickNode(blocks[index]);
      await nextTick();
      assert.equal(reports().length, count);
      assert.ok(text(panel.root).includes('62%'));
      if (!count) assert.ok(text(panel.root).includes('联调测试尚未领取'));
      if (count === 1 && index === 1) assert.ok(text(reports()[0]).includes('Codex'));
      if (count === 5) assert.ok(text(reports()[2]).includes('DeepSeek'));
      if (count === 1 && index === 0) assert.ok(text(reports()[0]).includes('需求确认'));
    }
    clickNode(byAriaLabel(panel.root, '收起进度详情'));
    await nextTick();
    assert.equal(reports().length, 0);
    clickNode(blocks[1]);
    await nextTick();
    assert.equal(reports().length, 1);
    assert.ok(text(reports()[0]).includes('Codex'));
    clickNode(byAriaLabel(panel.root, '展开进度详情'));
    await nextTick();
    assert.equal(reports().length, 0);
    assert.ok(text(panel.root).includes('全部阶段'));
    panel.close();
    const other = mount(ProjectTasks, { projectId: 'b' });
    await settle();
    assert.ok(text(other.root).includes('暂无项目任务'));
    assert.ok(!text(other.root).includes('登录'));
    other.close();
  }
  // 1. SettingsPanel: AiHubMix + Key guide + Codex CLI + Folder mode editing keeping ID
  const saves = [];
  const baseSettings = {
    chat: { provider: 'openai', baseUrl: 'https://api.openai.com/v1', model: 'gpt-6.2-astra', hasApiKey: true },
    embedding: { provider: 'openai', baseUrl: 'https://api.openai.com/v1', model: 'text-embedding-3-large', hasApiKey: true },
    codexDirectory: '/Users/test-user/.codex/sessions',
    harnessDirectory: '/Users/test-user/.dsh',
    archiveSources: ['codex'],
    archiveEnabled: true,
    archiveStartedAt: null,
    runInBackground: false,
    chatBackend: 'api',
    codexCliPath: '',
    codexCliModel: '',
    repositoryMode: 'git',
    repositoryRoots: [{ id: 'folder-abc', path: '/Volumes/Test/Project/AiMemory' }],
  };
  const sp = mount(SettingsPanel, {
    settings: baseSettings,
    workspace: { root: '/vault', projects: [{ id: 'project-abc', root: '/Volumes/Test/Project/AiMemory', gitId: 'git-abc', folderId: 'folder-abc', defaultId: 'folder-abc' }], repositories: [{ id: 'folder-abc', name: 'AiMemory', remote: '', memoryCount: 3 }], warnings: [] },
    saving: false,
    loading: false,
    onSave: input => saves.push(input),
  });
  await settle();

  clickNode(byId(sp.root, 'chat-provider-aihubmix')); await settle();
  clickNode(byId(sp.root, 'chat-fetch-models')); await settle();
  assert.equal(calls.at(-1).command, 'api_models');
  assert.equal(calls.at(-1).args.baseUrl, 'https://aihubmix.com/v1');

  // Defect 6 regression: manual model mode + apiKey/clearKey vs provider/endpoint switch
  clickNode(byId(sp.root, 'chat-provider-openai')); await settle();
  clickNode(byId(sp.root, 'chat-toggle-manual-model')); await settle();
  assert.ok(byId(sp.root, 'chat-manual-model'));
  inputNode(byId(sp.root, 'chat-manual-model'), 'custom-manual-model-id'); await settle();
  inputNode(byId(sp.root, 'chat-api-key'), 'sk-unsaved-123'); await settle();
  clickNode(byId(sp.root, 'chat-fetch-models')); await settle();
  assert.match(text(byId(sp.root, 'chat-service')), /列表已更新（2 个）/);
  clickNode(byId(sp.root, 'test-chat')); await settle();
  assert.ok(byId(sp.root, 'chat-test-result'));

  inputNode(byId(sp.root, 'chat-api-key'), 'sk-unsaved-456'); await settle();
  assert.ok(byId(sp.root, 'chat-manual-model'), 'modifying apiKey must keep manual model input visible');
  assert.equal(byId(sp.root, 'chat-manual-model').value, 'custom-manual-model-id');
  assert.equal(byId(sp.root, 'chat-api-key').value, 'sk-unsaved-456');
  assert.equal(byId(sp.root, 'chat-test-result'), undefined, 'modifying apiKey must invalidate test cache');
  assert.doesNotMatch(text(byId(sp.root, 'chat-service')), /列表已更新/, 'modifying apiKey must invalidate catalog cache');

  clickNode(byId(sp.root, 'chat-fetch-models')); await settle();
  assert.match(text(byId(sp.root, 'chat-service')), /列表已更新（2 个）/);
  clickNode(byId(sp.root, 'test-chat')); await settle();
  assert.ok(byId(sp.root, 'chat-test-result'));

  toggleCheckbox(byId(sp.root, 'chat-clear-key'), true); await settle();
  assert.ok(byId(sp.root, 'chat-manual-model'), 'checking clearKey must keep manual model input visible');
  assert.equal(byId(sp.root, 'chat-manual-model').value, 'custom-manual-model-id');
  assert.equal(byId(sp.root, 'chat-test-result'), undefined, 'checking clearKey must invalidate test cache');
  assert.doesNotMatch(text(byId(sp.root, 'chat-service')), /列表已更新/, 'checking clearKey must invalidate catalog cache');
  toggleCheckbox(byId(sp.root, 'chat-clear-key'), false); await settle();
  assert.ok(byId(sp.root, 'chat-manual-model'), 'unchecking clearKey must keep manual model input visible');
  assert.equal(byId(sp.root, 'chat-api-key').value, 'sk-unsaved-456');

  clickNode(byId(sp.root, 'chat-provider-custom')); await settle();
  assert.equal(byId(sp.root, 'chat-manual-model'), undefined, 'switching provider should reset manual mode');
  inputNode(byId(sp.root, 'chat-base-url'), 'http://localhost:11434/v1'); await settle();
  clickNode(byId(sp.root, 'chat-toggle-manual-model')); await settle();
  inputNode(byId(sp.root, 'chat-manual-model'), 'local-qwen-32b'); await settle();
  inputNode(byId(sp.root, 'chat-api-key'), 'sk-local-1'); await settle();
  inputNode(byId(sp.root, 'chat-api-key'), 'sk-local-2'); await settle();
  assert.ok(byId(sp.root, 'chat-manual-model'));
  assert.equal(byId(sp.root, 'chat-manual-model').value, 'local-qwen-32b');
  assert.equal(byId(sp.root, 'chat-base-url').value, 'http://localhost:11434/v1');
  inputNode(byId(sp.root, 'chat-base-url'), 'http://localhost:8000/v1'); await settle();
  assert.equal(byId(sp.root, 'chat-manual-model'), undefined, 'switching endpoint should reset manual mode');
  assert.equal(byId(sp.root, 'chat-api-key').value, 'sk-local-2');

  clickNode(byId(sp.root, 'chat-provider-openai')); await settle();
  assert.equal(byId(sp.root, 'chat-api-key').value, 'sk-unsaved-456');
  clickNode(byId(sp.root, 'chat-provider-aihubmix')); await settle();

  clickNode(byId(sp.root, 'chat-key-guide')); await settle();
  assert.ok(byId(sp.root, 'api-key-guide-drawer'));
  assert.match(text(byId(sp.root, 'api-key-guide-drawer')), /AiHubMix/);
  clickNode(byId(sp.root, 'close-key-guide')); await settle();
  assert.equal(byId(sp.root, 'api-key-guide-drawer'), undefined);

  clickNode(byId(sp.root, 'chat-provider-minimax')); await settle();
  assert.ok(byId(sp.root, 'minimax-region'));
  inputNode(byId(sp.root, 'chat-api-key'), 'minimax-test-key'); await settle();
  clickNode(byId(sp.root, 'minimax-region')); await settle();
  const international = [...nodes(byId(body, 'minimax-region-options'))].find(node => node.props.title === '国际站');
  clickNode(international); await settle();
  assert.equal(byId(sp.root, 'chat-api-key').value, '');
  inputNode(byId(sp.root, 'chat-api-key'), 'minimax-global-test-key'); await settle();
  clickNode(byId(sp.root, 'test-chat')); await settle();
  assert.equal(calls.filter(call => call.command === 'api_test').at(-1).args.input.baseUrl, 'https://api.minimax.io/v1');

  clickNode(byId(sp.root, 'chat-backend-codexCli')); await settle();
  assert.ok(calls.some(c => c.command === 'codex_cli_scan'));
  assert.match(text(byId(sp.root, 'codex-cli-status')), /已登录/);
  clickNode(byId(sp.root, 'codex-cli-test')); await settle();
  assert.equal(text(byId(sp.root, 'codex-cli-test-result')), '当前模型测试成功');
  assert.match(text(byId(sp.root, 'codex-cli-test-usage')), /归档统计/);

  assert.match(text(byId(sp.root, 'chat-backend-codexCli')), /^CLI$/);
  clickNode(byId(sp.root, 'cli-provider-minimax')); await settle();
  assert.match(text(byId(sp.root, 'codex-cli-status')), /mcode 0\.6\.9/);
  assert.doesNotMatch(text(byId(sp.root, 'codex-cli-status')), /已登录/);
  clickNode(byId(sp.root, 'codex-cli-fetch-models')); await settle();
  clickNode(byId(sp.root, 'codex-cli-test')); await settle();
  assert.deepEqual(calls.findLast(call => call.command === 'minimax_cli_test').args, { path: '/opt/homebrew/bin/mcode', model: '' });
  clickNode(byId(sp.root, 'save-settings')); await settle();
  assert.equal(saves.at(-1).chatBackend, 'minimaxCli');
  assert.deepEqual(saves.at(-1).minimaxCli, { path: '/opt/homebrew/bin/mcode', model: '' });
  clickNode(byId(sp.root, 'cli-provider-gemini')); await settle();
  assert.match(text(byId(sp.root, 'codex-cli-status')), /Gemini CLI 0\.72\.0/);
  clickNode(byId(sp.root, 'codex-cli-fetch-models')); await settle();
  clickNode(byId(sp.root, 'codex-cli-model')); await settle();
  const geminiMenu = byId(body, 'codex-cli-model-options');
  assert.ok(geminiMenu);
  assert.equal(byId(sp.root, 'codex-cli-model-options'), undefined);
  assert.equal(geminiMenu.props.style.top, '46px');
  clickNode([...nodes(geminiMenu)].find(node => node.props.role === 'option' && text(node).includes('gemini-2.5-pro')));
  await settle();
  assert.equal(byId(body, 'codex-cli-model-options'), undefined);
  clickNode(byId(sp.root, 'codex-cli-test')); await settle();
  assert.deepEqual(calls.findLast(call => call.command === 'gemini_cli_test').args, { path: '/opt/homebrew/bin/gemini', model: 'gemini-2.5-pro' });
  clickNode(byId(sp.root, 'save-settings')); await settle();
  assert.equal(saves.at(-1).chatBackend, 'geminiCli');
  assert.deepEqual(saves.at(-1).geminiCli, { path: '/opt/homebrew/bin/gemini', model: 'gemini-2.5-pro' });
  clickNode(byId(sp.root, 'cli-provider-antigravity')); await settle();
  assert.match(text(byId(sp.root, 'codex-cli-status')), /Antigravity CLI 1\.5\.24/);
  clickNode(byId(sp.root, 'codex-cli-fetch-models')); await settle();
  clickNode(byId(sp.root, 'codex-cli-model')); await settle();
  const agyOption = [...nodes(byId(body, 'codex-cli-model-options'))].find(node => node.props.role === 'option' && text(node).includes('gemini-4-hydrogen-high'));
  clickNode(agyOption); await settle();
  clickNode(byId(sp.root, 'codex-cli-test')); await settle();
  assert.deepEqual(calls.findLast(call => call.command === 'antigravity_cli_test').args, { path: '/Users/test-user/.local/bin/agy', model: 'gemini-4-hydrogen-high' });
  clickNode(byId(sp.root, 'save-settings')); await settle();
  assert.equal(saves.at(-1).chatBackend, 'antigravityCli');
  assert.deepEqual(saves.at(-1).antigravityCli, { path: '/Users/test-user/.local/bin/agy', model: 'gemini-4-hydrogen-high' });
  clickNode(byId(sp.root, 'chat-backend-api')); await settle();
  assert.equal(text(byId(sp.root, 'test-chat')).trim(), '测试所选模型');
  clickNode(byId(sp.root, 'chat-backend-codexCli')); await settle();
  assert.equal(byId(sp.root, 'cli-provider-antigravity').props['aria-pressed'], true);
  assert.match(text(byId(sp.root, 'codex-cli-model')), /gemini-4-hydrogen-high/);
  assert.equal(text(byId(sp.root, 'codex-cli-test')).trim(), '测试所选模型');
  clickNode(byId(sp.root, 'cli-provider-codex')); await settle();
  assert.match(text(byId(sp.root, 'codex-cli-status')), /已登录/);

  clickNode(byId(sp.root, 'settings-tab-library')); await settle();
  assert.match(text(byId(sp.root, 'registered-project')), /Git · 文件夹/);
  assert.match(text(byId(sp.root, 'registered-project')), /默认归档至文件夹/);
  assert.match(text(byId(sp.root, 'connect-project')), /接入项目/);
  assert.doesNotMatch(text(sp.root), /按远程仓库 origin 规范化归组/);
  sp.close();

  // An unavailable CLI must not imply that an API request happened.
  cliScanMissing = true;
  const savedBackup = { provider: 'openai', baseUrl: 'https://api.openai.com/v1', model: 'gpt-6.1-terra', hasApiKey: false };
  const missing = mount(ModelService, {
    kind: 'chat', saved: savedBackup, disabled: false, chatBackend: 'codexCli', codexCliPath: '', codexCliModel: '',
    modelValue: { provider: 'openai', baseUrl: savedBackup.baseUrl, model: savedBackup.model, apiKey: '', clearKey: false },
  });
  await settle();
  assert.match(text(byId(missing.root, 'codex-cli-fallback-note')), /未配置备用 API，暂无法自动兜底/);
  assert.doesNotMatch(text(missing.root), /当前使用备用 API/);
  missing.props.modelValue.apiKey = 'synthetic-key'; await settle();
  assert.match(text(byId(missing.root, 'codex-cli-fallback-note')), /CLI 不可用时可使用备用 API/);
  missing.props.modelValue.clearKey = true; await settle();
  assert.match(text(byId(missing.root, 'codex-cli-fallback-note')), /未配置备用 API/);
  missing.close();
  cliScanMissing = false;

  // 2. McpConnection: rule write failure drawer -> copy / failed check / manual verify written=true close & focus restore -> retry success
  ruleWriteShouldFail = true;
  const project = { id: 'folder-abc', name: '示例仓库', remote: '', root: '/project', memoryCount: 0 };
  const mcp = mount(McpConnection, { workspaceRoot: '/vault', repositories: [project] });
  await settle();
  assert.equal(text(byId(mcp.root, 'mcp-http-status')), '运行中');
  assert.doesNotMatch(text(mcp.root), /尚无写回记录|配置目录|连接器 → 自定义 → 本地 MCP/);
  assert.equal(text(byId(mcp.root, 'mcp-project-repository')), '示例仓库');
  assert.equal(text(byId(mcp.root, 'mcp-rule-scope')), '项目级');
  assert.ok(byId(mcp.root, 'mcp-write-rule-harness'));
  assert.equal(byId(mcp.root, 'mcp-detail-dialog'), undefined);
  const scopeHelp = byId(mcp.root, 'mcp-scope-help');
  const scopeTooltip = [...nodes(scopeHelp)].find(node => node.props.role === 'tooltip');
  assert.match(text(scopeTooltip), /MiniMax Code 仅支持项目级/);
  assert.equal(byAriaLabel(scopeHelp, '写入范围说明').props['aria-describedby'], scopeTooltip.props.id);
  assert.ok(byAriaLabel(byId(mcp.root, 'mcp-harness-help'), 'DeepSeek Harness 接入说明'));
  assert.equal(byId(mcp.root, 'minimax-cli-config'), undefined);
  assert.equal(text(byId(mcp.root, 'mcp-config-state-gemini-app')), '客户端 · 本地 MCP');
  assert.equal(byId(mcp.root, 'mcp-client-gemini'), undefined);
  assert.ok(byId(mcp.root, 'mcp-harness-copy-address'));

  const openDetail = async id => { clickNode(byId(mcp.root, id)); await settle(); };
  const closeDetail = async () => { clickNode(byId(mcp.root, 'mcp-close-detail')); await settle(); };
  await openDetail('mcp-service-details');
  assert.match(text(byId(mcp.root, 'mcp-detail-dialog')), /配置目录.*\/data/);
  await closeDetail();
  await openDetail('mcp-details-minimax');
  const miniMaxConfig = [...nodes(byId(mcp.root, 'minimax-cli-config'))].find(node => node.tag === 'textarea');
  assert.deepEqual(JSON.parse(miniMaxConfig.value), { mcpServers: { knowtrace: { type: 'http', url: 'http://127.0.0.1:37241/mcp' } } });
  await closeDetail();
  await openDetail('mcp-details-gemini');
  assert.match(text(byId(mcp.root, 'mcp-detail-dialog')), /连接器 → 自定义 → 本地 MCP/);
  assert.equal(byAriaLabel(mcp.root, 'Gemini 本地 MCP 启动命令').value, "'/Applications/KnowTrace Dev.app/Contents/MacOS/knowtrace' --gemini-mcp 37241");
  assert.ok(byId(mcp.root, 'mcp-gemini-copy-command'));
  assert.ok(byId(mcp.root, 'mcp-gemini-export'));
  await closeDetail();
  assert.equal(globalThis.document.activeElement, byId(mcp.root, 'mcp-details-gemini'));
  for (const client of ['codex', 'minimax']) {
    const configure = byId(mcp.root, `mcp-configure-${client}`);
    assert.equal(text(byId(mcp.root, `mcp-config-state-${client}`)), '未配置');
    const previousWrites = calls.filter(call => call.command === 'mcp_config_apply').length;
    clickNode(configure); await settle();
    const dialog = byId(mcp.root, 'mcp-config-preview-dialog');
    assert.ok(dialog);
    assert.match(text(byId(dialog, 'mcp-config-target')), ({ codex: /\/project\/\.codex\/config\.toml/, minimax: /\/project\/\.mcp\.json/ })[client]);
    assert.equal(calls.filter(call => call.command === 'mcp_config_apply').length, previousWrites);
    clickNode(byId(dialog, 'mcp-config-confirm')); await settle();
    assert.deepEqual(calls.findLast(call => call.command === 'mcp_config_apply').args, { target: { client, scope: 'project', projectPath: '/project' }, revision: 'snapshot' });
    assert.match(text(byId(mcp.root, 'mcp-config-notice')), /已写入并回读确认/);
    assert.equal(byId(mcp.root, 'mcp-config-preview-dialog'), undefined);
    assert.equal(text(byId(mcp.root, `mcp-config-state-${client}`)), '已配置');
    assert.equal(text(byId(mcp.root, `mcp-configure-${client}`)).trim(), '查看配置');
  }
  configuredMcpTargets.delete(JSON.stringify({ client: 'minimax', scope: 'project', projectPath: '/project' }));
  clickNode(byId(mcp.root, 'mcp-refresh-status')); await settle();
  assert.equal(text(byId(mcp.root, 'mcp-config-state-minimax')), '未配置');
  clickNode(byId(mcp.root, 'mcp-rule-scope')); await settle();
  const userOption = [...nodes(byId(body, 'mcp-rule-scope-options'))].find(node => node.props.title === '用户级');
  clickNode(userOption); await settle();
  assert.equal(byId(mcp.root, 'mcp-project-repository'), undefined);
  assert.equal(byId(mcp.root, 'mcp-write-rule-minimax'), undefined);
  assert.equal(byId(mcp.root, 'mcp-rule-state-minimax'), undefined);
  assert.equal(text(byId(mcp.root, 'mcp-config-state-minimax')), '仅项目级');
  assert.equal(text(byId(mcp.root, 'mcp-rule-state-harness')), '待写入');
  assert.equal(text(byId(mcp.root, 'mcp-config-state-codex')), '未配置');
  const initialRuleText = '<!-- KnowTrace managed rules begin -->\nrule\n<!-- KnowTrace managed rules end -->';
  clickNode(byId(mcp.root, 'mcp-write-rule-harness')); await settle();
  assert.ok(byId(mcp.root, 'mcp-rule-failure-drawer'));
  const closeBtn = byAriaLabel(mcp.root, '关闭抽屉');
  assert.ok(closeBtn, 'close button must exist');
  assert.ok(closeBtn.isConnected, 'close button must be connected');
  assert.equal(
    globalThis.document.activeElement?.props?.['aria-label'] ?? globalThis.document.activeElement?.props?.['data-testid'] ?? globalThis.document.activeElement?.tag,
    '关闭抽屉',
    'opening drawer should focus close button',
  );
  assert.match(text(byId(mcp.root, 'mcp-rule-error-reason')), /文件没有写入权限/);
  assert.equal(text(byId(mcp.root, 'mcp-rule-failure-path')), '/Users/test-user/.dsh/AGENTS.md');
  assert.equal(text(byId(mcp.root, 'mcp-rule-block')), initialRuleText);

  clickNode(byId(mcp.root, 'mcp-copy-rule-block')); await settle();
  assert.ok(byId(mcp.root, 'mcp-rule-failure-drawer'), 'copy must not close failure drawer');
  assert.equal(text(byId(mcp.root, 'mcp-rule-state-harness')), '写入失败', 'copy must not mark rule written');

  clickNode(byId(mcp.root, 'mcp-check-write-rule')); await settle();
  assert.ok(byId(mcp.root, 'mcp-rule-failure-drawer'), 'failed check must keep drawer open');
  assert.equal(text(byId(mcp.root, 'mcp-rule-state-harness')), '写入失败');
  assert.equal(text(byId(mcp.root, 'mcp-rule-failure-path')), '/Users/test-user/.dsh/AGENTS.md');
  assert.match(text(byId(mcp.root, 'mcp-rule-error-reason')), /规则未写入或需要更新/);
  assert.equal(text(byId(mcp.root, 'mcp-rule-block')), initialRuleText);

  clickNode(byAriaLabel(mcp.root, '关闭抽屉')); await settle();
  assert.equal(byId(mcp.root, 'mcp-rule-failure-drawer'), undefined);
  assert.ok(globalThis.document.activeElement === byId(mcp.root, 'mcp-manual-rule-harness'), 'closing drawer should restore trigger button focus');

  clickNode(byId(mcp.root, 'mcp-manual-rule-harness')); await settle();
  assert.ok(byId(mcp.root, 'mcp-rule-failure-drawer'));
  assert.ok(globalThis.document.activeElement === byAriaLabel(mcp.root, '关闭抽屉'));
  ruleWriteShouldFail = false;
  manualRuleWritten = true;
  clickNode(byId(mcp.root, 'mcp-check-write-rule')); await settle();
  assert.equal(byId(mcp.root, 'mcp-rule-failure-drawer'), undefined, 'manual verify written=true must close drawer');
  assert.equal(text(byId(mcp.root, 'mcp-rule-state-harness')), '手动写入已验证');
  assert.ok(globalThis.document.activeElement === byId(mcp.root, 'mcp-write-rule-harness'), 'manual verify close must restore trigger focus');

  ruleWriteShouldFail = true;
  clickNode(byId(mcp.root, 'mcp-write-rule-harness')); await settle();
  assert.ok(byId(mcp.root, 'mcp-rule-failure-drawer'));
  assert.doesNotMatch(text(mcp.root), /规则已手动写入并验证/, 'a new failed write clears previous verification feedback');
  ruleWriteShouldFail = false;
  clickNode(byId(mcp.root, 'mcp-retry-write-rule')); await settle();
  assert.equal(byId(mcp.root, 'mcp-rule-failure-drawer'), undefined);
  assert.equal(text(byId(mcp.root, 'mcp-rule-state-harness')), '已写入');
  assert.equal(text(byId(mcp.root, 'mcp-write-rule-harness')).trim(), '更新规则');
  assert.ok(globalThis.document.activeElement === byId(mcp.root, 'mcp-write-rule-harness'));
  assert.match(text(mcp.root), /DeepSeek Harness 规则已写入/);
  clickNode(byId(mcp.root, 'mcp-rule-scope')); await settle();
  const options = byId(body, 'mcp-rule-scope-options');
  const projectOption = [...nodes(options)].find(node => node.props.title === '项目级');
  clickNode(projectOption); await settle();
  assert.equal(text(byId(mcp.root, 'mcp-project-repository')), '示例仓库');
  assert.doesNotMatch(text(mcp.root), /DeepSeek Harness 规则已写入/, 'changing rule scope must clear old success feedback');
  clickNode(byId(mcp.root, 'mcp-write-rule-minimax')); await settle();
  assert.deepEqual(calls.filter(call => call.command === 'write_mcp_rules').at(-1).args, { client: 'minimax', scope: 'project', projectPath: '/project' });
  ruleWriteShouldFail = true;
  clickNode(byId(mcp.root, 'mcp-write-rule-harness')); await settle();
  assert.equal(text(byId(mcp.root, 'mcp-rule-state-harness')), '写入失败');
  assert.doesNotMatch(text(mcp.root), /DeepSeek Harness 规则已写入/, 'failed write must not display previous success');
  clickNode(byAriaLabel(mcp.root, '关闭抽屉')); await settle();
  const otherProject = { id: 'other-project', name: '第二个仓库', remote: 'https://github.com/example/other', memoryCount: 0 };
  mcp.props.repositories = [project, otherProject];
  mcp.props.onRepositoryLinked = linked => { mcp.props.repositories = [project, linked]; };
  await settle();
  clickNode(byId(mcp.root, 'mcp-project-repository')); await settle();
  clickNode([...nodes(byId(body, 'mcp-project-repository-options'))].find(node => node.props.title === otherProject.name)); await settle();
  assert.equal(text(byId(mcp.root, 'mcp-config-state-codex')), '待关联目录');
  assert.equal(byId(mcp.root, 'mcp-configure-codex').props.disabled, true);
  assert.equal(byId(mcp.root, 'mcp-write-rule-harness').props.disabled, true);
  nextChosenDir = '/other-project';
  clickNode(byId(mcp.root, 'mcp-link-repository')); await settle();
  assert.deepEqual(calls.findLast(call => call.command === 'repository_link_checkout').args, { id: otherProject.id, path: '/other-project' });
  clickNode(byId(mcp.root, 'mcp-configure-codex')); await settle();
  assert.match(text(byId(mcp.root, 'mcp-config-target')), /\/other-project\/\.codex\/config\.toml/);
  clickNode(byAriaLabel(mcp.root, '关闭预览')); await settle();
  ruleWriteShouldFail = false;
  clickNode(byId(mcp.root, 'mcp-write-rule-harness')); await settle();
  assert.equal(calls.findLast(call => call.command === 'write_mcp_rules').args.projectPath, '/other-project');
  mcp.close();
  mcpRunning = false;
  const stoppedMcp = mount(McpConnection, { workspaceRoot: '/vault' });
  await settle();
  assert.equal(text(byId(stoppedMcp.root, 'mcp-http-status')), '未启动');
  assert.equal(text(byId(stoppedMcp.root, 'mcp-project-repository')), '暂无仓库');
  stoppedMcp.close();
  mcpRunning = true;

  // 3. ArchivePanel: assistant/cli/api breakdown & cli usage
  const ap = mount(ArchivePanel, {
    status: {
      enabled: true,
      startedAt: '2026-12-03T08:00:00Z',
      scanning: false,
      processedTurns: 12,
      writtenMemories: 8,
      memoryWrites: 8,
      assistantTurns: 7,
      cliTurns: 3,
      apiTurns: 2,
      cliRequests: 4,
      cliInputTokens: 600,
      cliOutputTokens: 120,
      cliUsageIncomplete: false,
      pendingEmbeddings: 0,
      failedEmbeddings: 0,
      failedEmbeddingDetails: [],
      processingEmbeddings: 0,
      chatInputTokens: 900,
      chatOutputTokens: 200,
      embeddingInputTokens: 450,
      recentTurns: [
        { client: 'codex', sourceId: 's1', repository: 'AiMemory', sessionId: 'ses1', turnId: 't1', completedAt: '2026-12-03T10:00:00Z', status: 'saved', archiveSource: 'cli', fallbackReason: null, memoryCount: 1, chatInputTokens: 0, chatOutputTokens: 0, embeddingInputTokens: 50, chatLatencyMs: 0, embeddingLatencyMs: 20, error: null, usageIncomplete: false },
      ],
      lastError: null,
      usageIncomplete: false,
    },
    memories: [],
    readError: '',
    retrying: false,
  });
  await settle();
  assert.match(text(byId(ap.root, 'assistant-turns')), /7/);
  assert.match(text(byId(ap.root, 'api-turns')), /2/);
  assert.match(text(byId(ap.root, 'codex-cli-usage-card')), /720/);
  ap.close();

  // A selected topic can be refreshed while this component stays mounted.
  const workbench = mount(TopicWorkbench, { repositoryId: 'repo-1', repositories: [{ id: 'repo-1', name: 'AiMemory', remote: '', memoryCount: 1 }], memories: [], topics: structuredClone(sampleTopics), tasks: [] });
  await settle();
  assert.match(text(workbench.root), /查询向量由在线 API 生成/);
  clickNode(byId(workbench.root, 'view-topic-evidence')); await settle();
  assert.match(text(workbench.root), /还是使用在线 api 吧/);
  memberQuote = '新的来源原文';
  workbench.props.topics = [{ ...structuredClone(sampleTopics[0]), revision: 6, content: '主题的新结论', stale: false, members: [{ ...sampleTopics[0].members[0], currentRevision: 'r3', changed: false }] }];
  await settle();
  assert.match(text(workbench.root), /主题的新结论/, 'same-id refreshed topic must display its latest conclusion');
  assert.match(text(workbench.root), /新的来源原文/, 'changed member revision must refresh its evidence');
  assert.doesNotMatch(text(workbench.root), /还是使用在线 api 吧/);
  let finishOldRead;
  memberReadHook = () => new Promise(resolve => { finishOldRead = resolve; });
  workbench.props.topics = [{ ...workbench.props.topics[0], members: [{ ...workbench.props.topics[0].members[0], currentRevision: 'r4' }] }];
  await settle();
  assert.doesNotMatch(text(workbench.root), /新的来源原文/, 'stale evidence must be removed while the new revision loads');
  memberReadHook = null;
  memberQuote = '第五版原文';
  workbench.props.topics = [{ ...workbench.props.topics[0], members: [{ ...workbench.props.topics[0].members[0], currentRevision: 'r5' }] }];
  await settle();
  assert.match(text(workbench.root), /第五版原文/);
  finishOldRead({ evidenceSources: [{ sourceId: 'late', quote: '过期异步原文' }] });
  await settle();
  assert.doesNotMatch(text(workbench.root), /过期异步原文/, 'an older request must not restore stale evidence');
  workbench.props.topics = [{ ...workbench.props.topics[0], members: [{ ...workbench.props.topics[0].members[0], currentRevision: null, changed: true }] }];
  await settle();
  assert.doesNotMatch(text(workbench.root), /第五版原文/, 'unavailable member must not retain cached evidence');
  workbench.close();

  // 4. ProjectContextPanel & ReconciliationPage: real topic_context & topic_task_apply
  const ctx = mount(ProjectContextPanel, { repositoryId: 'repo-1', repositories: [{ id: 'repo-1', name: 'AiMemory', remote: '', memoryCount: 1 }], topics: sampleTopics });
  await settle();
  assert.equal(calls.at(-1).command, 'topic_context');
  assert.match(text(byId(ctx.root, 'context-preview-text')), /MEM-1/);
  ctx.close();

  const rec = mount(ReconciliationPage, { repositoryId: 'repo-1', onTopicApplied() {} });
  await settle();
  assert.match(text(byId(rec.root, 'topic-task-review')), /待审阅/);
  clickNode(byId(rec.root, 'apply-topic-task')); await settle();
  assert.equal(calls.some(c => c.command === 'topic_task_apply' && c.args.id === 'TASK-1'), true);
  clickNode(byId(rec.root, 'reconcile-tab-drafts')); await settle();
  clickNode(byId(rec.root, 'apply-topic-draft')); await settle();
  assert.ok(calls.some(c => c.command === 'topic_draft_apply' && c.args.id === 'DRAFT-1'));
  rec.close();

  batchFixture = true;
  const batch = mount(ReconciliationPage, { repositoryId: 'repo-1' });
  await settle();
  toggleCheckbox(byId(batch.root, 'reconcile-batch-all'), true); await settle();
  clickNode(byId(batch.root, 'reconcile-batch-applyTask')); await settle();
  assert.deepEqual(calls.findLast(call => call.command === 'topic_batch').args, { action: 'applyTask', ids: ['TASK-1', 'TASK-2'] });
  assert.match(text(batch.root), /采用主题更新 1 项，1 项未完成/);
  assert.match(text(batch.root), /冲突主题 · 主题或来源已变更/);
  batch.close();

  console.log('前端 UI 检查通过：项目任务时间线与筛选、MiniMax 站点、Codex、MiniMax Code、Gemini CLI 和 Antigravity CLI、模型悬浮层、MCP 预览与确认、批量整理、分项用量和主题上下文');
} finally {
  for (const app of apps) app.unmount();
}
