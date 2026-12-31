import { invoke } from '@tauri-apps/api/core';
import type { WorkProject, Project, ProjectInput, ProjectTask, TaskDraft } from './types';
import { open, save } from '@tauri-apps/plugin-dialog';
import type { CompactContext, FileChange, FileView, MemoryGraph, MemoryInput, MemoryRecord, MemoryScope, MemoryStateChange, MemorySummary, ReconcileCandidate, ReconcileSelection, Repository, RepositoryInput, Topic, TopicInput, TopicTask, Workspace } from './types';
import type { AppSettings, CodexCliInfo, SettingsInput, ServiceInput, ConnectionTest, ArchiveStatus, RuleClient, RuleResult, RuleScope } from './types';
import type { SearchRequest, SearchResponse, McpInfo, McpHttpStatus, McpConfigTarget, McpConfigPreview, MemoryAccess, AppUpdateResult, UpdateInstaller } from './types';

export function workspaceOpen(path?: string): Promise<Workspace> {
  return invoke('workspace_open', { path: path ?? null });
}

export function workspaceMigrate(path: string): Promise<Workspace> {
  return invoke('workspace_migrate', { path });
}

export function workspaceRefresh(): Promise<Workspace> {
  return invoke('workspace_refresh');
}

export function saveProject(input: ProjectInput): Promise<Project> {
  return invoke('project_save', { input });
}

export function listProjects(): Promise<WorkProject[]> {
  return invoke('project_list');
}

export function projectTasks(projectId: string): Promise<ProjectTask[]> {
  return invoke('project_tasks', { projectId });
}

export function taskConditions(task: ProjectTask) {
  return { expectedTaskRevision: task.taskRevision, expectedPlanRevision: task.planRevision, requestId: crypto.randomUUID() };
}
export function saveProjectTask(projectId: string, task: ProjectTask | null, input: TaskDraft): Promise<void> {
  return invoke('save_project_task', { projectId, taskId: task?.id ?? null, input, conditions:task ? taskConditions(task) : null });
}
export function projectDecision(task: ProjectTask, action: string, reason='', issue?: string, stage?: ProjectTask['stages'][number], progress?:number): Promise<void> {
  return invoke('project_decision', { projectId: task.projectId, taskId:task.id, action, reason, issue, stageId:stage?.id, progress, conditions:{...taskConditions(task),expectedAssignmentId:stage?.assignmentId} });
}
export function repositoryAdd(input: RepositoryInput): Promise<Repository> {
  return invoke('repository_add', { input });
}

export function repositoryUpdate(id: string, input: RepositoryInput): Promise<Repository> {
  return invoke('repository_update', { id, input });
}

export function repositoryLinkCheckout(id: string, path: string): Promise<Repository> {
  return invoke('repository_link_checkout', { id, path });
}

export function repositoryDelete(id: string): Promise<Workspace> {
  return invoke('repository_delete', { id });
}

export function memorySearch(repositoryId: string | null, query: string, scope?: MemoryScope): Promise<MemorySummary[]> {
  return invoke('memory_search', { repositoryId, query, scope });
}

export function memoryRead(id: string): Promise<MemoryRecord> {
  return invoke('memory_read', { id });
}

export function memoryGraph(): Promise<MemoryGraph> {
  return invoke('memory_graph');
}

export function memorySave(input: MemoryInput): Promise<MemoryRecord> {
  return invoke('memory_save', { input });
}

export function memoryChangeState(id: string, revision: string, change: MemoryStateChange): Promise<MemoryRecord> {
  return invoke('memory_change_state', { id, revision, change });
}

export function memoryAdoptSuggestion(id: string, sourceId: string, revision: string): Promise<MemoryRecord> {
  return invoke('memory_adopt_suggestion', { id, sourceId, revision });
}

export function fileList(): Promise<FileView[]> {
  return invoke('file_list');
}

export function changeMemoryFile(id: string, revision: string, change: FileChange): Promise<MemoryRecord> {
  return invoke('file_change', { id, revision, change });
}

export function openAttachment(fileId: string, versionId: string | null): Promise<void> {
  return invoke('file_open', { fileId, versionId });
}

export function chooseAttachment(): Promise<string | null> {
  return open({ directory: false, multiple: false, title: '选择关联文件' });
}

export async function chooseWorkspace(migrate = false): Promise<string | null> {
  return open({ directory: true, multiple: false, title: migrate ? '选择迁移目标（空目录）' : '打开已有 Markdown 记忆库' });
}

export function openMemoryFile(id: string): Promise<void> {
  return invoke('memory_open_file', { id });
}

export function settingsGet(): Promise<AppSettings> {
  return invoke('settings_get');
}

export function settingsSave(input: SettingsInput): Promise<AppSettings> {
  return invoke('settings_save', { input });
}

export function autostartGet(): Promise<boolean> {
  return invoke('plugin:autostart|is_enabled');
}

export function autostartSet(enabled: boolean): Promise<void> {
  return invoke(enabled ? 'plugin:autostart|enable' : 'plugin:autostart|disable');
}

export function apiTest(service: 'chat' | 'embedding', input: ServiceInput): Promise<ConnectionTest> {
  return invoke('api_test', { service, input });
}

export function apiModels(service: 'chat' | 'embedding', baseUrl: string, apiKey?: string): Promise<string[]> {
  return invoke('api_models', { service, baseUrl, apiKey: apiKey ?? null });
}

export function codexCliScan(): Promise<CodexCliInfo[]> {
  return invoke('codex_cli_scan');
}

export function codexCliInspect(path: string): Promise<CodexCliInfo> {
  return invoke('codex_cli_inspect', { path });
}

export function codexCliModels(path: string): Promise<string[]> {
  return invoke('codex_cli_models', { path });
}

export function codexCliTest(path: string, model: string): Promise<string> {
  return invoke('codex_cli_test', { path, model });
}

export function chooseCodexCliFile(): Promise<string | null> {
  return open({ directory: false, multiple: false, title: '选择独立 Codex CLI 程序' });
}

export function minimaxCliScan(): Promise<CodexCliInfo[]> {
  return invoke('minimax_cli_scan');
}

export function minimaxCliInspect(path: string): Promise<CodexCliInfo> {
  return invoke('minimax_cli_inspect', { path });
}

export function minimaxCliModels(path: string): Promise<string[]> {
  return invoke('minimax_cli_models', { path });
}

export function minimaxCliTest(path: string, model: string): Promise<string> {
  return invoke('minimax_cli_test', { path, model });
}

export function chooseMiniMaxCliFile(): Promise<string | null> {
  return open({ directory: false, multiple: false, title: '选择 MiniMax Code CLI 程序' });
}

export function geminiCliScan(): Promise<CodexCliInfo[]> {
  return invoke('gemini_cli_scan');
}

export function geminiCliInspect(path: string): Promise<CodexCliInfo> {
  return invoke('gemini_cli_inspect', { path });
}

export function geminiCliModels(path: string): Promise<string[]> {
  return invoke('gemini_cli_models', { path });
}

export function geminiCliTest(path: string, model: string): Promise<string> {
  return invoke('gemini_cli_test', { path, model });
}

export function chooseGeminiCliFile(): Promise<string | null> {
  return open({ directory: false, multiple: false, title: '选择 Gemini CLI 程序' });
}

export function antigravityCliScan(): Promise<CodexCliInfo[]> {
  return invoke('antigravity_cli_scan');
}

export function antigravityCliInspect(path: string): Promise<CodexCliInfo> {
  return invoke('antigravity_cli_inspect', { path });
}

export function antigravityCliModels(path: string): Promise<string[]> {
  return invoke('antigravity_cli_models', { path });
}

export function antigravityCliTest(path: string, model: string): Promise<string> {
  return invoke('antigravity_cli_test', { path, model });
}

export function chooseAntigravityCliFile(): Promise<string | null> {
  return open({ directory: false, multiple: false, title: '选择 Antigravity CLI 程序（agy）' });
}

export function chooseProjectDirectory(): Promise<string | null> {
  return open({ directory: true, multiple: false, title: '选择项目文件夹' });
}

export function writeMcpRules(client: RuleClient, scope: RuleScope, projectPath = ''): Promise<RuleResult> {
  return invoke('write_mcp_rules', { client, scope, projectPath });
}

export function checkMcpRules(client: RuleClient, scope: RuleScope, projectPath = ''): Promise<RuleResult> {
  return invoke('check_mcp_rules', { client, scope, projectPath });
}

export function archiveStatus(): Promise<ArchiveStatus> {
  return invoke('archive_status');
}

export function archiveRetry(): Promise<void> {
  return invoke('archive_retry');
}

export async function chooseCodexDirectory(): Promise<string | null> {
  return open({ directory: true, multiple: false, title: '选择 Codex 数据目录（包含 sessions）' });
}

export async function chooseHarnessDirectory(): Promise<string | null> {
  return open({ directory: true, multiple: false, title: '选择 DeepSeek Harness 数据目录' });
}

export function semanticSearch(request: SearchRequest): Promise<SearchResponse> {
  return invoke('semantic_search', { request });
}

export function mcpInfo(): Promise<McpInfo> {
  return invoke('mcp_info');
}

export function mcpHttpStatus(): Promise<McpHttpStatus> {
  return invoke('mcp_http_status');
}

export function geminiDesktopMcpCommand(): Promise<string | null> {
  return invoke('gemini_desktop_mcp_command');
}

export function exportGeminiMcpLauncher(folder: string): Promise<string> {
  return invoke('gemini_desktop_export_launcher', { folder });
}

export function mcpHttpStart(): Promise<McpHttpStatus> {
  return invoke('mcp_http_start');
}

export function mcpHttpStop(): Promise<McpHttpStatus> {
  return invoke('mcp_http_stop');
}

export function mcpConfigPreview(target: McpConfigTarget): Promise<McpConfigPreview> {
  return invoke('mcp_config_preview', { target });
}

export function mcpConfigApply(target: McpConfigTarget, revision: string): Promise<McpConfigPreview> {
  return invoke('mcp_config_apply', { target, revision });
}

export function memoryAccessHistory(): Promise<MemoryAccess[]> {
  return invoke('memory_access_history');
}

export function checkAppUpdate(token: string | null): Promise<AppUpdateResult> {
  return invoke('app_update_check', { token });
}

export async function downloadAppUpdate(installer: UpdateInstaller, token: string | null): Promise<string | null> {
  const windows = installer.name.endsWith('.exe');
  const path = await save({
    title: '保存知迹 KnowTrace 安装包',
    defaultPath: installer.name,
    filters: [{ name: windows ? 'Windows 安装程序' : 'macOS 磁盘映像', extensions: [windows ? 'exe' : 'dmg'] }],
  });
  if (!path) return null;
  await invoke('app_update_download', { assetId: installer.assetId, path, token });
  return path;
}

export function openAppUpdate(): Promise<void> {
  return invoke('app_update_open');
}

export function previewReconciliation(repositoryId: string | null): Promise<ReconcileCandidate[]> {
  return invoke('memory_reconcile_preview', { repositoryId });
}

export function applyReconciliation(selections: ReconcileSelection[]): Promise<number> {
  return invoke('memory_reconcile_apply', { selections });
}

export function topicList(repositoryId: string | null): Promise<Topic[]> {
  return invoke('topic_list', { repositoryId });
}

export function topicRead(id: string): Promise<Topic> {
  return invoke('topic_read', { id });
}

export function topicSave(input: TopicInput): Promise<Topic> {
  return invoke('topic_save', { input });
}

export function topicTaskPrepare(topicId: string): Promise<TopicTask> {
  return invoke('topic_task_prepare', { topicId });
}

export function topicTaskList(repositoryId: string | null): Promise<TopicTask[]> {
  return invoke('topic_task_list', { repositoryId });
}

export function topicTaskApply(id: string): Promise<Topic> {
  return invoke('topic_task_apply', { id });
}

export type TopicBatchAction = 'prepare' | 'applyTask' | 'applyDraft';

export function topicBatch(action: TopicBatchAction, ids: string[]): Promise<{ id: string; error: string | null }[]> {
  return invoke('topic_batch', { action, ids });
}

export function topicContext(repositoryId: string, query: string, maxChars: number): Promise<CompactContext> {
  return invoke('topic_context', { repositoryId, query, maxChars });
}

export function topicDraftList(repositoryId: string | null): Promise<import('./types').TopicDraft[]> {
  return invoke('topic_draft_list', { repositoryId });
}
export function topicDraftApply(id: string): Promise<import('./types').Topic> {
  return invoke('topic_draft_apply', { id });
}
