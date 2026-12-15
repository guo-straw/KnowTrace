<script setup lang="ts">
import { memberIds, projectEntries, projectName } from './projects';
import type { Project, ProjectInput } from './types';
import { displayPath } from './paths';
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue';
import { isTauri } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import type { UnlistenFn } from '@tauri-apps/api/event';
import { Activity, ArrowLeft, ArrowRight, Bell, BookOpen, Check, ChevronRight, CircleAlert, Clock3, Database, FileText, FolderOpen, GitBranch, History, Link2, ListChecks, ListTree, Orbit, PanelLeft, Plus, RefreshCw, Search, Settings2, SquarePen, Trash2, X } from 'lucide-vue-next';
import { archiveRetry, archiveStatus, changeMemoryFile, chooseAttachment, chooseWorkspace, memoryGraph, memoryChangeState, memoryRead, memorySave, memoryAdoptSuggestion, memorySearch, openAttachment, openMemoryFile, previewReconciliation, listProjects, saveProject, chooseProjectDirectory, repositoryDelete, repositoryLinkCheckout, repositoryUpdate, settingsGet, settingsSave, topicDraftList, topicList, topicSave, topicTaskList, workspaceMigrate, workspaceOpen, workspaceRefresh } from './api';
import type { AppSettings, ArchiveStatus, FileChange, MemoryGraph, MemoryInput, MemoryPriority, MemoryRecord, MemoryStateChange, MemorySummary, Repository, SettingsInput, Topic, TopicInput, TopicTask, Workspace } from './types';
import { PRIORITY_LABELS } from './types';
import MarkdownView from './components/MarkdownView.vue';
import MemoryEditor from './components/MemoryEditor.vue';
import MemoryProvenance from './components/MemoryProvenance.vue';
import MemoryUpdateLog from './components/MemoryUpdateLog.vue';
import SettingsPanel from './components/SettingsPanel.vue';
import ArchiveUsagePage from './components/ArchiveUsagePage.vue';
import ArchiveSidebarStatus from './components/ArchiveSidebarStatus.vue';
import ReconciliationPage from './components/ReconciliationPage.vue';
import TopicWorkbench from './components/TopicWorkbench.vue';
import ProjectContextPanel from './components/ProjectContextPanel.vue';
import ProjectTasks from './components/ProjectTasks.vue';
import FileManagement from './components/FileManagement.vue';
import AppSelect from './components/AppSelect.vue';
import MemoryAccessPage from './components/MemoryAccessPage.vue';
import { getArchiveSidebarState } from './archive-sidebar';
import { installSmoothWheelScroll } from './smooth-scroll';
import MemoryStarMap from './components/MemoryStarMap.vue';
import { REPOSITORY_COLORS } from './graph';
import ThemePanel from './components/ThemePanel.vue';
import TransferPanel from './components/TransferPanel.vue';
import { applyTheme, DEFAULT_THEME, themeGet, themeSave } from './theme';
import type { ThemeConfig } from './theme';
import type { TransferApplyResult } from './transfer';
import brandMark from '../src-tauri/icons/128x128.png';

const workspace = ref<Workspace | null>(null);
const view = ref<'workbench' | 'graph' | 'tasks' | 'editor' | 'settings' | 'archive' | 'access' | 'files' | 'reconcile'>('workbench');
const workbenchMode = ref<'items' | 'topics' | 'context'>('items');
const taskPanel = ref<InstanceType<typeof ProjectTasks>>();
const topics = ref<Topic[]>([]);
const topicTasks = ref<TopicTask[]>([]);
const topicsLoading = ref(false);
const topicsLoadError = ref('');
const reconcilePendingCount = ref(0);
const topicDraftCount = ref(0);
const fileFocus = ref<{ id: string; version: string | null } | null>(null);
const changingAttachment = ref(false);
const theme = shallowRef<ThemeConfig>({ ...DEFAULT_THEME });
const themeLoadError = ref('');
const savingTheme = ref(false);
const transferPanel = ref<InstanceType<typeof TransferPanel>>();
let themeVersion = 0;
let themeWrites: Promise<void> = Promise.resolve();
const graph = shallowRef<MemoryGraph | null>(null);
const starMap = ref<InstanceType<typeof MemoryStarMap>>();
const graphFocusId = ref<string | null>(null);
const graphLoading = ref(false);
const graphReaderActive = ref(false);
let graphStale = true;
let graphVersion = 0;
let workbenchNeedsRefresh = false;
const appSettings = ref<AppSettings | null>(null);
const settingsLoadError = ref('');
const archive = ref<ArchiveStatus | null>(null);
const archiveTab = ref<'usage' | 'archive'>('usage');
const archiveReadError = ref('');
const archiveSidebarState = computed(() => getArchiveSidebarState(archive.value, !!archiveReadError.value));
const settingsPanel = ref<InstanceType<typeof SettingsPanel>>();
const savingSettings = ref(false);
const retryingArchive = ref(false);
const activeRepositoryId = ref<string | null>(null);
const query = ref('');
const keyword = computed(() => query.value.trim());
const priorityLabels = { ...PRIORITY_LABELS, forgotten: '遗忘' };
const priorityOptions = Object.entries(priorityLabels).map(([value, label]) => ({ value, label }));
const changingMemoryState = ref(false);
const searchError = ref('');
const results = ref<MemorySummary[]>([]);
const adopting = ref(false);
const allMemories = ref<MemorySummary[]>([]);
const selectedMemory = ref<MemoryRecord | null>(null);
const updateLogOpen = ref(false);
const editingMemory = ref<MemoryRecord | null>(null);
const editorKey = ref(0);
const editor = ref<InstanceType<typeof MemoryEditor>>();
const searchInput = ref<HTMLInputElement>();
const resultScroll = ref<HTMLElement>();
const readerScroll = ref<HTMLElement>();
const readerTitle = ref<HTMLElement>();
const readerTitleScrolled = ref(false);
const loading = ref(true);
const changingWorkspace = ref(false);
const searching = ref(false);
const reading = ref(false);
const saving = ref(false);
const operationError = ref('');
const notificationActions = {
  library: '打开记忆库设置',
  archive: '查看归档队列',
  'archive-settings': '打开自动归档设置',
  graph: '打开记忆星图',
  models: '打开模型服务',
  theme: '打开主题与外观',
} as const;
type NotificationTarget = keyof typeof notificationActions;
type WorkspaceNotification = { id: number; message: string } & (
  { kind: 'success'; target?: never } | { kind: 'error'; target: NotificationTarget; read: boolean }
);
const notificationItems = ref<WorkspaceNotification[]>([]);
const notifications = ref<HTMLDetailsElement>();
const unreadCount = computed(() => notificationItems.value.filter(item => item.kind === 'success' || !item.read).length);
const lastError = computed(() => notificationItems.value.find(item => item.kind === 'error' && !item.read)?.message ?? '');
const lastSuccess = computed(() => notificationItems.value.find(item => item.kind === 'success')?.message ?? '');
const viewedNotifications = new Set<number>();
let nextNotificationId = 0;
const narrowReader = ref(false);
const sidebarOpen = ref(false);
const sidebarCollapsed = ref(false);
const sidebarToggle = ref<HTMLButtonElement>();
const sidebarDismiss = ref<HTMLButtonElement>();
const sidebarMedia = window.matchMedia('(max-width: 700px)');
const compactSidebar = ref(sidebarMedia.matches);
const sidebarExpanded = computed(() => compactSidebar.value ? sidebarOpen.value : !sidebarCollapsed.value);
const relatedHistory = ref<string[]>([]);
const pendingNavigation = ref<(() => void) | null>(null);
const repositoryDialog = ref(false);
const activeProjectId = ref<string | null>(null);
const projectForm = ref<ProjectInput>({ root: '', git: true, folder: false, defaultBasis: '' });
const projectBasis = ref('');
const editingProject = ref(false);
const repositoryError = ref('');
const addingRepository = ref(false);
const repositoryMenu = ref<{ repository: Repository; x: number; y: number } | null>(null);
const repositoryAction = ref<{ kind: 'edit' | 'delete'; repository: Repository } | null>(null);
const actionName = ref('');
const actionRemote = ref('');
const actionError = ref('');
const savingRepository = ref(false);
const repositoryMenuElement = ref<HTMLElement>();
const repositoryActionInput = ref<HTMLInputElement>();
const modalOpen = computed(() => !!(repositoryAction.value || repositoryDialog.value || pendingNavigation.value));
let repositoryMenuTrigger: HTMLElement | undefined;
let modalTrigger: HTMLElement | undefined;
let searchVersion = 0;
let readVersion = 0;
let searchTimer: ReturnType<typeof setTimeout>;
let archiveTimer: ReturnType<typeof setInterval>;
let pollingArchive = false;
let archiveRevision = '';
let lastMemoryWrites: number | null = null;
let unlistenClose: UnlistenFn | undefined;
let stopSmoothWheelScroll: (() => void) | undefined;
let discardOnClose = false;

const repositories = computed(() => workspace.value?.repositories ?? []);
const activeRepository = computed(() => repositories.value.find(repo => repo.id === activeRepositoryId.value));
const currentRepository = computed(() => repositories.value.find(repo => repo.id === selectedMemory.value?.repositoryId));
const selectedPriority = computed(() => selectedMemory.value ? memoryPriority(selectedMemory.value) : 'normal');
const totalMemories = computed(() => repositories.value.reduce((sum, repo) => sum + repo.memoryCount, 0));
const projects = computed(() => workspace.value?.projects ?? []);
const projectList = computed(() => projectEntries(workspace.value));
const activeProject = computed(() => projects.value.find(item => item.id === activeProjectId.value));
const unlinkedGit = computed(() => !activeProject.value && activeRepository.value?.remote ? activeRepository.value : null);
const taskProjectOptions = computed(() => projectList.value
  .filter(entry => entry.remote || projects.value.some(p => p.id === entry.id))
  .map(entry => ({ value: entry.id, label: entry.name })));
const combined = computed(() => !!(activeProject.value?.gitId && activeProject.value.folderId && !projectBasis.value));
const scopeName = computed(() => activeProject.value ? projectName(activeProject.value) : activeRepository.value?.name ?? '所有项目');
const primaryId = (project: Project) => project.defaultId ?? project.gitId ?? project.folderId;
const totalOrganizeCount = computed(() =>
  reconcilePendingCount.value + topicDraftCount.value
  + topicTasks.value.filter(t => t.status !== 'applied').length
  + topics.value.filter(t => t.stale && !topicTasks.value.some(task => task.status !== 'applied' && task.topicId === t.id)).length,
);
const relatedMemories = computed(() => selectedMemory.value?.relatedIds.map(id => ({ id, memory: allMemories.value.find(memory => memory.id === id) })) ?? []);
const pageTitle = computed(() => {
  const page = view.value;
  if (page === 'editor') return editingMemory.value ? '编辑记忆' : '新增记忆';
  if (page === 'workbench' && workbenchMode.value === 'topics') return '记忆工作台 / 主题';
  if (page === 'workbench' && workbenchMode.value === 'context') return '记忆工作台 / 项目上下文';
  return { workbench: '记忆工作台', graph: '记忆星图', tasks: '项目任务', settings: '设置与接入', archive: '归档与用量', access: '记忆访问', files: '文件管理', reconcile: '记忆整理' }[page];
});
const canUseNative = isTauri();

function notify(message: string) {
  notificationItems.value = [{ id: ++nextNotificationId, message, kind: 'success' }, ...notificationItems.value];
}

function resolveNotification(target: NotificationTarget) {
  notificationItems.value = notificationItems.value.filter(item => item.target !== target);
}

function reportError(cause: unknown, target?: NotificationTarget) {
  const message = String(cause);
  if (!target) {
    operationError.value = message;
    return;
  }
  if (notificationItems.value.some(item => item.kind === 'error' && item.target === target && item.message === message)) return;
  resolveNotification(target);
  notificationItems.value = [{ id: ++nextNotificationId, message, kind: 'error', target, read: false }, ...notificationItems.value];
}

function openNotificationTarget(target: NotificationTarget) {
  if (notifications.value) notifications.value.open = false;
  if (target === 'archive') openArchiveDestination('archive');
  else if (target === 'graph') showStarMap();
  else if (target === 'library' && !workspace.value) openDirectory();
  else {
    navigate(() => {
      if (!workspace.value) {
        view.value = 'workbench';
        return;
      }
      view.value = 'settings';
      void nextTick(() => settingsPanel.value?.chooseTab(target === 'archive-settings' ? 'mcp' : target));
    });
  }
}

function navigate(action: () => void) {
  if (transferPanel.value?.busy || changingWorkspace.value || savingRepository.value) return;
  if (view.value === 'editor' && editor.value?.dirty || view.value === 'settings' && settingsPanel.value?.dirty) {
    pendingNavigation.value = action;
    return;
  }
  action();
  if (sidebarOpen.value) dismissSidebar();
}

function changeTheme(next: ThemeConfig) {
  const version = ++themeVersion;
  theme.value = next;
  applyTheme(next);
  savingTheme.value = true;
  themeWrites = themeWrites.then(async () => {
    try {
      const saved = await themeSave(next);
      if (version === themeVersion) {
        theme.value = saved;
        themeLoadError.value = '';
        resolveNotification('theme');
      }
    } catch (cause) {
      reportError(cause, 'theme');
    } finally {
      if (version === themeVersion) savingTheme.value = false;
    }
  });
}

function showSettingsSection(section: 'settings') {
  navigate(() => { view.value = section; });
}

function openArchiveDestination(target: 'archive' | 'settings', tab: 'archive' | 'usage' = 'archive') {
  if (target === 'archive') archiveTab.value = tab;
  const showArchiveSettings = () => nextTick(() => settingsPanel.value?.chooseTab('mcp'));
  if (view.value === target) {
    sidebarOpen.value = false;
    if (target === 'settings') void showArchiveSettings();
    return;
  }
  navigate(() => {
    view.value = target;
    if (target === 'settings') void showArchiveSettings();
  });
}

async function importedTransfer(result: TransferApplyResult) {
  if (result.theme) {
    theme.value = result.theme;
    applyTheme(result.theme);
  }
  if (result.settings) appSettings.value = result.settings;
  workbenchNeedsRefresh = true;
  if (result.kind === 'memories') {
    loading.value = true;
    try {
      workspace.value = result.workspace;
      allMemories.value = await memorySearch(null, '');
      await invalidateGraph();
      if (selectedMemory.value) await readMemory(selectedMemory.value.id, false);
    } catch (cause) {
      reportError(cause, 'library');
    } finally {
      loading.value = false;
    }
  }
  await updateArchive();
}

function discardAndNavigate() {
  const action = pendingNavigation.value;
  pendingNavigation.value = null;
  if (view.value === 'settings') settingsPanel.value?.reset();
  action?.();
  sidebarOpen.value = false;
}

function toggleSidebar() {
  if (compactSidebar.value) {
    sidebarOpen.value = !sidebarOpen.value;
    if (sidebarOpen.value) void nextTick(() => sidebarDismiss.value?.focus());
  } else sidebarCollapsed.value = !sidebarCollapsed.value;
}

function dismissSidebar() {
  sidebarOpen.value = false;
  sidebarToggle.value?.focus();
}

function updateSidebarLayout(event: MediaQueryListEvent) {
  compactSidebar.value = event.matches;
  sidebarOpen.value = false;
}

function showProjectView(page: 'workbench' | 'tasks', repositoryId = activeRepositoryId.value, projectId = activeProjectId.value) {
  navigate(() => {
    view.value = page;
    graphReaderActive.value = false;
    narrowReader.value = false;
    if (activeRepositoryId.value !== repositoryId || activeProjectId.value !== projectId) {
      projectBasis.value = '';
      activeProjectId.value = projectId;
      activeRepositoryId.value = repositoryId;
      query.value = '';
      relatedHistory.value = [];
    }
    if (page === 'workbench' && workbenchNeedsRefresh) {
      workbenchNeedsRefresh = false;
      void searchMemories();
    }
  });
}

async function loadGraph() {
  const version = ++graphVersion;
  graphLoading.value = true;
  try {
    const result = await memoryGraph();
    if (version !== graphVersion) return;
    graph.value = result;
    graphStale = false;
    resolveNotification('graph');
  } catch (cause) {
    if (version === graphVersion) reportError(cause, 'graph');
  } finally {
    if (version === graphVersion) graphLoading.value = false;
  }
}

function showStarMap(focusId: string | null = view.value === 'workbench' ? selectedMemory.value?.id ?? null : null) {
  navigate(() => {
    clearTimeout(searchTimer);
    if (searching.value) workbenchNeedsRefresh = true;
    searchVersion++;
    searching.value = false;
    view.value = 'graph';
    graphReaderActive.value = false;
    if (focusId) graphFocusId.value = focusId;
    if (graphStale) void loadGraph();
    if (focusId) void nextTick(() => starMap.value?.focusMemory(focusId));
  });
}

async function invalidateGraph() {
  graphStale = true;
  if (view.value === 'graph') await loadGraph();
}

function openGraphMemory(id: string) {
  view.value = 'workbench';
  graphReaderActive.value = true;
  relatedHistory.value = [];
  void readMemory(id);
}

function showFiles(id?: string, version: string | null = null) {
  navigate(() => {
    fileFocus.value = id ? { id, version } : null;
    view.value = 'files';
  });
}

async function filesChanged() {
  allMemories.value = await memorySearch(null, '');
  await invalidateGraph();
  workbenchNeedsRefresh = true;
}

async function editAttachment(input?: FileChange) {
  const memory = selectedMemory.value;
  if (!memory || changingAttachment.value) return;
  changingAttachment.value = true;
  operationError.value = '';
  try {
    const path = input ? null : await chooseAttachment();
    if (!input && !path) return;
    const saved = await changeMemoryFile(memory.id, memory.revision, input ?? { action: 'add', path: path! });
    if (selectedMemory.value?.id === saved.id) selectedMemory.value = saved;
    await filesChanged();
  } catch (cause) {
    reportError(cause);
  } finally {
    changingAttachment.value = false;
  }
}

async function openBackup(id: string, version: string | null) {
  if (!version) return;
  operationError.value = '';
  try { await openAttachment(id, version); }
  catch (cause) { reportError(cause); }
}

async function readMemory(id: string, reveal = true) {
  const version = ++readVersion;
  reading.value = true;
  if (reveal) operationError.value = '';
  try {
    const memory = await memoryRead(id);
    if (version !== readVersion) return;
    selectedMemory.value = memory;
    if (reveal) {
      narrowReader.value = true;
      if (window.innerWidth <= 1050) {
        await nextTick();
        if (readerScroll.value) readerScroll.value.scrollTop = 0;
        readerTitleScrolled.value = false;
        readerTitle.value?.focus({ preventScroll: true });
      }
    }
  } catch (cause) {
    if (version === readVersion) reportError(cause);
  } finally {
    if (version === readVersion) reading.value = false;
  }
}

function updateReaderTitle() {
  if (!readerScroll.value || !readerTitle.value) return;
  readerTitleScrolled.value = readerTitle.value.getBoundingClientRect().top < readerScroll.value.getBoundingClientRect().top;
}

async function searchMemories() {
  clearTimeout(searchTimer);
  const version = ++searchVersion;
  searching.value = true;
  searchError.value = '';
  try {
    const memories = combined.value && activeProject.value
      ? (await Promise.all(memberIds(activeProject.value).map(id => memorySearch(id, keyword.value))))
        .flat().sort((a, b) => b.updatedAt.localeCompare(a.updatedAt))
      : await memorySearch(activeRepositoryId.value, keyword.value);
    if (version !== searchVersion) return;
    results.value = memories;
    workbenchNeedsRefresh = false;
    if (!graphReaderActive.value && !relatedHistory.value.length && !memories.some(memory => memory.id === selectedMemory.value?.id)) {
      selectedMemory.value = null;
      readVersion++;
      if (memories[0]) await readMemory(memories[0].id, false);
    }
  } catch (cause) {
    if (version === searchVersion) {
      searchError.value = String(cause);
      results.value = [];
    }
  } finally {
    if (version === searchVersion) searching.value = false;
  }
}

function submitSearch(event?: KeyboardEvent) {
  if (event?.isComposing) return;
  event?.preventDefault();
  if (workspace.value && !loading.value) void searchMemories();
}

function clearSearch() {
  query.value = '';
  searchInput.value?.focus();
}

function moveSearchFocus(event: KeyboardEvent) {
  if (event.isComposing || searching.value) return;
  const buttons = Array.from(resultScroll.value?.querySelectorAll<HTMLButtonElement>('.memory-result') ?? []);
  if (!buttons.length) return;
  const current = buttons.indexOf(event.currentTarget as HTMLButtonElement);
  const down = event.key === 'ArrowDown';
  const next = current < 0 ? (down ? 0 : buttons.length - 1) : current + (down ? 1 : -1);
  const target = next < 0 ? searchInput.value : buttons[next];
  if (!target) return;
  event.preventDefault();
  target.focus();
}

function memoryPriority(memory: MemorySummary): keyof typeof priorityLabels {
  return memory.retentionState === 'forgotten' ? 'forgotten' : memory.priority ?? 'normal';
}

async function changeSelectedMemoryPriority(value: string) {
  const current = selectedMemory.value;
  if (!current || changingMemoryState.value) return;
  const forgotten = current.retentionState === 'forgotten';
  if (value === 'forgotten' && forgotten) return;
  const change: MemoryStateChange = value === 'forgotten'
    ? { action: 'forget' }
    : { action: forgotten ? 'restore' : 'set_priority', priority: value as MemoryPriority };
  changingMemoryState.value = true;
  operationError.value = '';
  try {
    const saved = await memoryChangeState(current.id, current.revision, change);
    allMemories.value = await memorySearch(null, '');
    if (selectedMemory.value?.id === saved.id) selectedMemory.value = saved;
    await invalidateGraph();
    await searchMemories();
  } catch (cause) {
    reportError(cause);
    if (selectedMemory.value?.id === current.id) await readMemory(current.id, false);
  } finally {
    changingMemoryState.value = false;
  }
}

async function adoptSuggestion(sourceId: string) {
  const current = selectedMemory.value;
  if (!current || adopting.value) return;
  adopting.value = true;
  operationError.value = '';
  try {
    const saved = await memoryAdoptSuggestion(current.id, sourceId, current.revision);
    allMemories.value = await memorySearch(null, '');
    await refreshTopicsAndOrganize();
    await invalidateGraph();
    await searchMemories();
    selectedMemory.value = saved;
    notify('已采用建议，当前结论记为人工确认');
  } catch (cause) {
    reportError(cause);
    if (selectedMemory.value?.id === current.id) await readMemory(current.id, false);
  } finally {
    adopting.value = false;
  }
}

async function loadWorkspace(path?: string, migrate = false) {
  loading.value = true;
  try {
    const next = path && migrate ? await workspaceMigrate(path) : await workspaceOpen(path);
    clearTimeout(searchTimer);
    searchVersion++;
    readVersion++;
    searchError.value = '';
    searching.value = false;
    graphVersion++;
    graph.value = null;
    graphLoading.value = false;
    graphStale = true;
    if (!migrate) {
      graphFocusId.value = null;
      graphReaderActive.value = false;
    }
    workspace.value = next;
    archive.value = null;
    archiveReadError.value = '';
    archiveRevision = '';
    lastMemoryWrites = null;
    allMemories.value = await memorySearch(null, '');
    await invalidateGraph();
    if (!migrate) {
      activeProjectId.value = projects.value[0]?.id ?? null;
      projectBasis.value = '';
      activeRepositoryId.value = activeProject.value ? primaryId(activeProject.value) : repositories.value[0]?.id ?? null;
      selectedMemory.value = null;
      relatedHistory.value = [];
      query.value = '';
    } else if (selectedMemory.value) {
      await readMemory(selectedMemory.value.id, false);
    }
    await searchMemories();
    void refreshTopicsAndOrganize();
    if (path) {
      await loadAppSettings();
      await readArchiveStatus();
      notify(migrate ? '记忆库已迁移' : '已打开记忆库');
    }
    resolveNotification('library');
  } catch (cause) {
    reportError(cause, 'library');
  } finally {
    loading.value = false;
  }
}

async function refreshWorkspace() {
  loading.value = true;
  operationError.value = '';
  try {
    workspace.value = await workspaceRefresh();
    allMemories.value = await memorySearch(null, '');
    void refreshTopicsAndOrganize();
    await invalidateGraph();
    if (activeRepositoryId.value && !repositories.value.some(repo => repo.id === activeRepositoryId.value)) activeRepositoryId.value = null;
    const currentId = selectedMemory.value?.id;
    if (currentId && !allMemories.value.some(memory => memory.id === currentId)) {
      selectedMemory.value = null;
      relatedHistory.value = [];
    }
    await searchMemories();
    if (currentId && allMemories.value.some(memory => memory.id === currentId)) await readMemory(currentId, false);
    resolveNotification('library');
    notify('已重新读取本地 Markdown');
  } catch (cause) {
    reportError(cause);
  } finally {
    loading.value = false;
  }
}

async function loadAppSettings() {
  try {
    appSettings.value = await settingsGet();
    settingsLoadError.value = '';
  } catch (cause) {
    settingsLoadError.value = String(cause);
  }
}

async function refreshTopicsAndOrganize() {
  if (!workspace.value) {
    topics.value = [];
    topicTasks.value = [];
    reconcilePendingCount.value = 0;
    topicDraftCount.value = 0;
    return;
  }
  topicsLoading.value = true;
  topicsLoadError.value = '';
  try {
    const [topicRows, taskRows, candidates, drafts] = await Promise.all([
      topicList(activeRepositoryId.value),
      topicTaskList(activeRepositoryId.value),
      previewReconciliation(activeRepositoryId.value),
      topicDraftList(activeRepositoryId.value),
    ]);
    topics.value = topicRows;
    topicTasks.value = taskRows;
    reconcilePendingCount.value = candidates.length;
    topicDraftCount.value = drafts.filter(draft => draft.status === 'review').length;
  } catch (cause) {
    topicsLoadError.value = String(cause);
  } finally {
    topicsLoading.value = false;
  }
}

async function createTopic(input: TopicInput) {
  try {
    await topicSave(input);
    await refreshTopicsAndOrganize();
    notify('主题已创建');
  } catch (cause) {
    reportError(cause);
  }
}

async function handleTopicTaskPrepared(task: TopicTask) {
  topicTasks.value = [task, ...topicTasks.value.filter(item => item.topicId !== task.topicId)];
  await refreshTopicsAndOrganize();
}

async function saveAppSettings(input: SettingsInput, settingsTab: 'models' | 'archive' | 'library') {
  const target = settingsTab === 'archive' ? 'archive-settings' : settingsTab === 'library' ? 'library' : 'models';
  savingSettings.value = true;
  try {
    appSettings.value = await settingsSave(input);
    resolveNotification(target);
    if (settingsTab === 'library' && workspace.value) {
      workspace.value = await workspaceRefresh();
    }
    await updateArchive();
    notify('设置已保存');
  } catch (cause) {
    reportError(cause, target);
  } finally {
    savingSettings.value = false;
  }
}

async function readArchiveStatus() {
  const root = workspace.value?.root;
  try {
    const next = await archiveStatus();
    if (workspace.value?.root !== root) return;
    archive.value = next;
    archiveReadError.value = '';
    return next;
  } catch (cause) {
    if (workspace.value?.root === root) archiveReadError.value = String(cause);
  }
}

async function updateArchive() {
  if (pollingArchive || document.hidden || transferPanel.value?.busy || changingWorkspace.value) return;
  pollingArchive = true;
  try {
    const next = await readArchiveStatus();
    if (!next) return;
    const revision = JSON.stringify([next.memoryWrites, next.pendingEmbeddings, next.processingEmbeddings, next.failedEmbeddings]);
    if (revision !== archiveRevision && workspace.value && view.value !== 'editor' && !loading.value && !saving.value) {
      archiveRevision = revision;
      const writtenChanged = lastMemoryWrites !== null && lastMemoryWrites !== next.memoryWrites;
      if (writtenChanged) {
        workspace.value = await workspaceRefresh();
      }
      lastMemoryWrites = next.memoryWrites;
      allMemories.value = await memorySearch(null, '');
      if (writtenChanged) {
        await invalidateGraph();
        void refreshTopicsAndOrganize();
      }
      if (view.value === 'workbench' && !searching.value) await searchMemories();
      else workbenchNeedsRefresh = true;
      if (selectedMemory.value) await readMemory(selectedMemory.value.id, false);
    }
  } catch (cause) {
    archiveReadError.value = String(cause);
  } finally {
    pollingArchive = false;
  }
}

async function retryArchive() {
  retryingArchive.value = true;
  try {
    await archiveRetry();
    resolveNotification('archive');
    await updateArchive();
    notify('已重新加入后台处理队列');
  } catch (cause) {
    reportError(cause, 'archive');
  } finally {
    retryingArchive.value = false;
  }
}

function selectMemory(id: string) {
  graphReaderActive.value = false;
  relatedHistory.value = [];
  void readMemory(id);
}

async function openRelated(id: string) {
  if (selectedMemory.value) relatedHistory.value.push(selectedMemory.value.id);
  await readMemory(id);
}

function returnToPrevious() {
  const id = relatedHistory.value.pop();
  if (id) void readMemory(id);
  else {
    narrowReader.value = false;
    void nextTick(() => (resultScroll.value?.querySelector<HTMLButtonElement>('.memory-result.selected') ?? searchInput.value)?.focus({ preventScroll: true }));
  }
}

function startEditor(memory: MemoryRecord | null = null) {
  navigate(() => {
    if (!repositories.value.length) {
      openProject();
      return;
    }
    editingMemory.value = memory;
    editorKey.value++;
    view.value = 'editor';
  });
}

async function saveMemory(input: MemoryInput) {
  saving.value = true;
  operationError.value = '';
  try {
    const saved = await memorySave(input);
    allMemories.value = await memorySearch(null, '');
    if (workspace.value) for (const repo of workspace.value.repositories) repo.memoryCount = allMemories.value.filter(memory => memory.repositoryId === repo.id).length;
    await invalidateGraph();
    if (!activeProject.value || !memberIds(activeProject.value).includes(saved.repositoryId)) {
      activeProjectId.value = projects.value.find(p => memberIds(p).includes(saved.repositoryId))?.id ?? null;
      projectBasis.value = '';
    } else if (projectBasis.value) projectBasis.value = saved.repositoryId;
    activeRepositoryId.value = saved.repositoryId;
    query.value = '';
    relatedHistory.value = [];
    selectedMemory.value = saved;
    view.value = 'workbench';
    narrowReader.value = true;
    await searchMemories();
    void refreshTopicsAndOrganize();
    notify('记忆已保存到 Markdown');
  } catch (cause) {
    reportError(cause);
  } finally {
    saving.value = false;
  }
}

function selectDirectory() {
  if (loading.value || savingSettings.value) return;
  navigate(() => { void pickDirectory(true); });
}

function openDirectory() {
  if (loading.value || savingSettings.value) return;
  navigate(() => { void pickDirectory(false); });
}

async function pickDirectory(migrate: boolean) {
  try {
    const path = await chooseWorkspace(migrate);
    if (path) {
      changingWorkspace.value = true;
      await loadWorkspace(path, migrate);
    }
  } catch (cause) {
    reportError(cause, 'library');
  } finally {
    changingWorkspace.value = false;
  }
}

function openProject(project?: Project) {
  editingProject.value = !!project;
  projectForm.value = {
    root: project?.root ?? '', git: project ? !!project.gitId : true, folder: !!project?.folderId,
    defaultBasis: !project?.defaultId ? '' : project.defaultId === project.gitId ? 'git' : 'folder',
  };
  repositoryError.value = '';
  repositoryDialog.value = true;
}

async function pickProject() {
  try {
    const root = await chooseProjectDirectory();
    if (!root) return;
    const existing = projects.value.find(p => p.root === root);
    if (existing) openProject(existing);
    else projectForm.value.root = root;
  } catch (cause) {
    repositoryError.value = String(cause);
  }
}

function openEntry(event: MouseEvent | KeyboardEvent, entry: Repository) {
  const project = projects.value.find(p => p.id === entry.id);
  if (project) navigate(() => openProject(project));
  else openRepositoryMenu(event, entry);
}

function selectProject(id: string | null) {
  operationError.value = '';
  const project = projects.value.find(p => p.id === id);
  showProjectView(view.value === 'tasks' ? 'tasks' : 'workbench', project ? primaryId(project) : id, project?.id ?? null);
}

async function refreshTaskProjects() {
  const current = workspace.value;
  if (!current || document.hidden || view.value !== 'tasks' || addingRepository.value) return;
  try {
    const next = await listProjects();
    if (workspace.value !== current || view.value !== 'tasks') return;
    if (JSON.stringify(next) !== JSON.stringify(projects.value)) current.projects = next;
    if (unlinkedGit.value) {
      const linked = next.filter(p => p.gitId === unlinkedGit.value?.id);
      if (linked.length) selectProject(linked.length === 1 ? linked[0].id : null);
    }
  } catch (cause) {
    reportError(cause, 'library');
  }
}

async function linkGitForTask() {
  const repo = unlinkedGit.value;
  if (!repo) return;
  operationError.value = '';
  addingRepository.value = true;
  try {
    const path = await chooseProjectDirectory();
    if (!path) return;
    const linked = await repositoryLinkCheckout(repo.id, path);
    workspace.value = await workspaceRefresh();
    const project = projects.value.find(p => p.gitId === repo.id && p.root === linked.root);
    if (!project) return;
    selectProject(project.id);
    await nextTick();
    taskPanel.value?.edit();
  } catch (cause) {
    reportError(cause);
  } finally {
    addingRepository.value = false;
  }
}

function switchBasis(basis: string) {
  projectBasis.value = basis;
  if (activeProject.value) activeRepositoryId.value = basis || primaryId(activeProject.value);
}

async function addRepository() {
  addingRepository.value = true;
  repositoryError.value = '';
  try {
    const project = await saveProject(projectForm.value);
    workspace.value = await workspaceRefresh();
    activeProjectId.value = project.id;
    projectBasis.value = '';
    activeRepositoryId.value = primaryId(project);
    query.value = '';
    relatedHistory.value = [];
    selectedMemory.value = null;
    repositoryDialog.value = false;
    await searchMemories();
    notify('项目已保存');
  } catch (cause) {
    repositoryError.value = String(cause);
  } finally {
    addingRepository.value = false;
  }
}

async function openRepositoryMenu(event: MouseEvent | KeyboardEvent, repository: Repository) {
  repositoryMenuTrigger = event.currentTarget as HTMLElement;
  const rect = repositoryMenuTrigger.getBoundingClientRect();
  const x = 'clientX' in event ? event.clientX : rect.left + 20;
  const y = 'clientY' in event ? event.clientY : rect.bottom;
  repositoryMenu.value = { repository, x, y };
  await nextTick();
  const menu = repositoryMenuElement.value;
  if (menu && repositoryMenu.value) {
    repositoryMenu.value.x = Math.max(8, Math.min(x, window.innerWidth - menu.offsetWidth - 8));
    repositoryMenu.value.y = Math.max(8, Math.min(y, window.innerHeight - menu.offsetHeight - 8));
    menu.querySelector<HTMLButtonElement>('button')?.focus();
  }
}

function moveRepositoryMenuFocus(event: KeyboardEvent) {
  const buttons = Array.from(repositoryMenuElement.value?.querySelectorAll('button') ?? []);
  const current = buttons.indexOf(event.target as HTMLButtonElement);
  buttons[(current + (event.key === 'ArrowDown' ? 1 : -1) + buttons.length) % buttons.length]?.focus();
}

function closeRepositoryMenu() {
  repositoryMenu.value = null;
}

function focusModal(element: Element) {
  element.querySelector<HTMLElement>('[data-initial-focus]')?.focus({ preventScroll: true });
}

function startRepositoryAction(kind: 'edit' | 'delete') {
  const repository = repositoryMenu.value?.repository;
  closeRepositoryMenu();
  if (!repository) return;
  navigate(() => {
    repositoryAction.value = { kind, repository };
    actionName.value = repository.name;
    actionRemote.value = repository.remote;
    actionError.value = '';
    void nextTick(() => { repositoryActionInput.value?.focus(); repositoryActionInput.value?.select(); });
  });
}

async function saveRepositoryAction() {
  const action = repositoryAction.value;
  if (!action) return;
  savingRepository.value = true;
  actionError.value = '';
  try {
    if (action.kind === 'edit') {
      const repository = await repositoryUpdate(action.repository.id, { name: actionName.value, remote: actionRemote.value });
      workspace.value = await workspaceRefresh();
      if (activeRepositoryId.value === action.repository.id) activeRepositoryId.value = repository.id;
    } else {
      workspace.value = await repositoryDelete(action.repository.id);
    }
    if (action.kind === 'delete') {
      if (activeRepositoryId.value === action.repository.id) activeRepositoryId.value = null;
      if (selectedMemory.value?.repositoryId === action.repository.id) {
        readVersion++;
        reading.value = false;
        selectedMemory.value = null;
        graphReaderActive.value = false;
        narrowReader.value = false;
      }
      relatedHistory.value = [];
      if (graphFocusId.value && allMemories.value.some(m => m.id === graphFocusId.value && m.repositoryId === action.repository.id)) graphFocusId.value = null;
    }
    allMemories.value = await memorySearch(null, '');
    await refreshTopicsAndOrganize();
    await invalidateGraph();
    await searchMemories();
    if (selectedMemory.value) await readMemory(selectedMemory.value.id, false);
    repositoryAction.value = null;
    notify(action.kind === 'edit' ? '仓库已更新' : '仓库已删除，记忆已移入本地回收目录');
  } catch (cause) {
    actionError.value = String(cause);
  } finally {
    savingRepository.value = false;
  }
}

async function openOriginal() {
  if (!selectedMemory.value) return;
  operationError.value = '';
  try { await openMemoryFile(selectedMemory.value.id); }
  catch (cause) { reportError(cause); }
}

function formatDate(value: string) {
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return value;
  return new Intl.DateTimeFormat('zh-CN', { year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', hourCycle: 'h23' }).format(date).replaceAll('/', '-');
}

function closeNotificationsOutside(event: PointerEvent) {
  const panel = notifications.value;
  if (panel?.open && !event.composedPath().includes(panel)) panel.open = false;
}

function recordVisibleNotifications() {
  const entry = notifications.value;
  if (!entry?.open) return;
  const panel = entry.querySelector<HTMLElement>('.notification-panel')!;
  const bounds = panel.getBoundingClientRect();
  for (const item of panel.querySelectorAll<HTMLElement>('[data-read-notification]')) {
    const rect = item.getBoundingClientRect();
    if (rect.top >= bounds.top && rect.bottom <= bounds.bottom) {
      viewedNotifications.add(Number(item.dataset.readNotification));
    }
  }
}

function notificationToggled(event: Event) {
  if ((event.currentTarget as HTMLDetailsElement).open) {
    recordVisibleNotifications();
  } else {
    notificationItems.value = notificationItems.value.filter(item => !viewedNotifications.has(item.id));
    viewedNotifications.clear();
  }
}

function markAllNotificationsRead() {
  notificationItems.value = notificationItems.value.flatMap(item =>
    item.kind === 'error' ? [{ ...item, read: true }] : []);
  viewedNotifications.clear();
  void nextTick(() => (notifications.value?.querySelector('summary') ?? sidebarToggle.value)?.focus({ preventScroll: true }));
}

function keydown(event: KeyboardEvent) {
  if (event.key === 'Escape' && !event.defaultPrevented && !event.isComposing) {
    if (repositoryMenu.value) {
      closeRepositoryMenu();
      repositoryMenuTrigger?.focus({ preventScroll: true });
    }
    else if (notifications.value?.open) {
      notifications.value.open = false;
      notifications.value.querySelector('summary')?.focus({ preventScroll: true });
    }
    else if (repositoryAction.value && !savingRepository.value) repositoryAction.value = null;
    else if (repositoryDialog.value && !addingRepository.value) repositoryDialog.value = false;
    else if (pendingNavigation.value) pendingNavigation.value = null;
    else if (sidebarOpen.value) dismissSidebar();
  }
  if (!(event.metaKey || event.ctrlKey)) return;
  if (event.key.toLowerCase() === 'k') {
    event.preventDefault();
    showProjectView('workbench');
    void nextTick(() => searchInput.value?.focus());
  }
  if (event.key.toLowerCase() === 's' && view.value === 'editor') {
    event.preventDefault();
    editor.value?.submit();
  }
  if (event.key.toLowerCase() === 's' && view.value === 'settings') {
    event.preventDefault();
    settingsPanel.value?.submit();
  }
}

watch(modalOpen, open => {
  if (open) {
    const active = document.activeElement as HTMLElement;
    modalTrigger = repositoryMenuElement.value?.contains(active) ? repositoryMenuTrigger : active;
  } else {
    void nextTick(() => {
      const target = modalTrigger?.isConnected && !modalTrigger.closest('[inert]') ? modalTrigger : sidebarToggle.value;
      target?.focus({ preventScroll: true });
      modalTrigger = undefined;
    });
  }
});

watch(() => selectedMemory.value?.id, () => { readerTitleScrolled.value = false; });
watch(view, () => { operationError.value = ''; }, { flush: 'sync' });
watch(view, page => { if (page === 'tasks') void refreshTaskProjects(); });
watch(notificationItems, recordVisibleNotifications, { flush: 'post' });

watch(activeRepositoryId, () => {
  if (!workspace.value || loading.value) return;
  void refreshTopicsAndOrganize();
});

watch([activeProjectId, activeRepositoryId, projectBasis, keyword], () => {
  clearTimeout(searchTimer);
  if (resultScroll.value) resultScroll.value.scrollTop = 0;
  if (!workspace.value || loading.value) return;
  searchVersion++;
  searchError.value = '';
  searching.value = true;
  searchTimer = setTimeout(searchMemories, 160);
}, { flush: 'sync' });

onMounted(async () => {
  stopSmoothWheelScroll = installSmoothWheelScroll();
  sidebarMedia.addEventListener('change', updateSidebarLayout);
  document.addEventListener('keydown', keydown);
  document.addEventListener('pointerdown', closeRepositoryMenu);
  document.addEventListener('pointerdown', closeNotificationsOutside);
  window.addEventListener('resize', closeRepositoryMenu);
  document.addEventListener('scroll', closeRepositoryMenu, true);
  if (canUseNative) {
    unlistenClose = await getCurrentWindow().onCloseRequested(event => {
      if (discardOnClose) return;
      const dirty = view.value === 'editor' && editor.value?.dirty || view.value === 'settings' && settingsPanel.value?.dirty;
      if (!dirty && !saving.value && !savingSettings.value && !savingTheme.value && !savingRepository.value && !changingWorkspace.value && !transferPanel.value?.busy && !appSettings.value?.runInBackground) return;
      event.preventDefault();
      if (saving.value || savingSettings.value || savingTheme.value || savingRepository.value || changingWorkspace.value || transferPanel.value?.busy) return;
      const closeWindow = () => {
        if (appSettings.value?.runInBackground) {
          view.value = 'workbench';
          void getCurrentWindow().hide();
        } else {
          discardOnClose = true;
          void getCurrentWindow().close();
        }
      };
      if (dirty) pendingNavigation.value = closeWindow;
      else closeWindow();
    });
    await Promise.all([
      loadWorkspace(),
      themeGet().then(value => { theme.value = value; applyTheme(value); }).catch(cause => { themeLoadError.value = String(cause); }),
    ]);
    await loadAppSettings();
    if (appSettings.value) await updateArchive();
    archiveTimer = setInterval(() => {
      void updateArchive();
      void refreshTaskProjects();
    }, 3000);
  } else loading.value = false;
});
onBeforeUnmount(() => {
  clearTimeout(searchTimer);
  clearInterval(archiveTimer);
  document.removeEventListener('keydown', keydown);
  sidebarMedia.removeEventListener('change', updateSidebarLayout);
  document.removeEventListener('pointerdown', closeRepositoryMenu);
  document.removeEventListener('pointerdown', closeNotificationsOutside);
  window.removeEventListener('resize', closeRepositoryMenu);
  document.removeEventListener('scroll', closeRepositoryMenu, true);
  stopSmoothWheelScroll?.();
  unlistenClose?.();
});
</script>

<template>
  <div class="app-shell" :class="{ 'sidebar-collapsed': !sidebarExpanded }">
    <Transition name="scrim">
      <button v-if="sidebarOpen" class="sidebar-scrim" aria-label="收起导航" :inert="modalOpen" @click="dismissSidebar" />
    </Transition>
    <aside id="workspace-sidebar" class="sidebar glass-surface" :inert="modalOpen">
      <div class="brand">
        <span class="brand-mark">
          <img :src="brandMark" width="33" height="33" alt="" />
        </span>
        <div class="brand-name"><strong>知迹</strong><span>KnowTrace</span></div>
        <button v-if="sidebarOpen" ref="sidebarDismiss" class="icon-button sidebar-dismiss" aria-label="收起侧栏" @click="dismissSidebar">
          <PanelLeft :size="17" />
        </button>
      </div>
      <div class="sidebar-section-label">工作空间</div>
      <nav class="primary-nav" aria-label="工作空间">
        <button aria-label="记忆工作台" :title="sidebarExpanded ? undefined : '记忆工作台'" :class="{ active: view === 'workbench' }" :aria-current="view === 'workbench' ? 'page' : undefined" @click="showProjectView('workbench')">
          <BookOpen :size="18" /><span>记忆工作台</span></button>
        <button aria-label="记忆星图" :title="sidebarExpanded ? undefined : '记忆星图'" :class="{ active: view === 'graph' }" :aria-current="view === 'graph' ? 'page' : undefined" :disabled="!workspace" data-testid="star-map-navigation" @click="showStarMap()">
          <Orbit :size="18" /><span>记忆星图</span></button>
        <button aria-label="项目任务" :title="sidebarExpanded ? undefined : '项目任务'" :class="{ active: view === 'tasks' }" :aria-current="view === 'tasks' ? 'page' : undefined" :disabled="!workspace" data-testid="project-tasks-navigation" @click="showProjectView('tasks')">
          <ListChecks :size="18" /><span>项目任务</span></button>
        <button aria-label="文件管理" :title="sidebarExpanded ? undefined : '文件管理'" :class="{ active: view === 'files' }" :aria-current="view === 'files' ? 'page' : undefined" :disabled="!workspace" @click="showFiles()">
          <FolderOpen :size="18" /><span>文件管理</span></button>
        <button aria-label="新增记忆" :title="sidebarExpanded ? undefined : '新增记忆'" :class="{ active: view === 'editor' }" :aria-current="view === 'editor' ? 'page' : undefined" :disabled="!workspace || saving" @click="startEditor()">
          <SquarePen :size="18" /><span>新增记忆</span></button>
        <button aria-label="记忆访问" :title="sidebarExpanded ? undefined : '记忆访问'" :class="{ active: view === 'access' }" :aria-current="view === 'access' ? 'page' : undefined" @click="navigate(() => { view = 'access'; })" data-testid="memory-access-navigation">
          <ListTree :size="18" /><span>记忆访问</span></button>
        <button aria-label="归档与用量" :title="sidebarExpanded ? undefined : '归档与用量'" :class="{ active: view === 'archive' }" :aria-current="view === 'archive' ? 'page' : undefined" @click="navigate(() => { view = 'archive'; })" data-testid="archive-navigation">
          <Activity :size="18" /><span>归档与用量</span></button>
        <button aria-label="设置与接入" :title="sidebarExpanded ? undefined : '设置与接入'" :class="{ active: view === 'settings' }" :aria-current="view === 'settings' ? 'page' : undefined" @click="showSettingsSection('settings')">
          <Settings2 :size="18" /><span>设置与接入</span></button>
      </nav>
      <div class="sidebar-divider" />
      <div class="sidebar-section-label repository-label"><span>项目</span><button class="icon-button" title="接入项目" aria-label="接入项目" :disabled="!workspace" @click="navigate(() => openProject())">
          <Plus :size="16" />
        </button>
      </div>
      <nav class="repository-nav" aria-label="项目">
        <button aria-label="所有项目" :title="sidebarExpanded ? undefined : '所有项目'" :class="{ active: activeRepositoryId === null }" @click="selectProject(null)">
          <Database :size="14" /><span class="repo-name">所有项目</span><span>{{ totalMemories }}</span>
        </button>
        <button v-for="(repo, index) in projectList" :key="repo.id" :class="{ active: (activeProjectId ?? activeRepositoryId) === repo.id }" :title="sidebarExpanded ? (repo.root ?? repo.remote) : repo.name" :aria-label="repo.name" :data-repository-id="repo.id" aria-haspopup="menu" @click="selectProject(repo.id)" @contextmenu.prevent="openEntry($event, repo)" @keydown.shift.f10.prevent="openEntry($event, repo)">
          <i class="repo-dot" :style="{ background: index < 3 ? `var(--repo-${['a', 'b', 'c'][index]}, ${REPOSITORY_COLORS[index]})` : REPOSITORY_COLORS[index % REPOSITORY_COLORS.length] }" />
          <span class="repo-name">{{ repo.name }}</span>
          <ChevronRight v-if="(activeProjectId ?? activeRepositoryId) === repo.id" :size="14" />
          <span v-else class="repo-count">{{ repo.memoryCount }}</span>
        </button>
      </nav>
      <button v-if="!repositories.length && workspace" class="add-repository" @click="openProject()">
        <Plus :size="15" />接入第一个项目</button>
      <ArchiveSidebarStatus v-if="canUseNative && (workspace || loading)" :state="archiveSidebarState" :compact="!sidebarExpanded" @navigate="openArchiveDestination" />
    </aside>
    <main class="main-shell" :inert="modalOpen">
      <header class="topbar glass-surface">
        <button ref="sidebarToggle" class="icon-button sidebar-toggle" aria-label="切换侧栏" :title="sidebarExpanded ? '收起侧栏' : '展开侧栏'" aria-controls="workspace-sidebar" :aria-expanded="sidebarExpanded" @click="toggleSidebar">
          <PanelLeft :size="17" />
        </button>
        <span class="workspace-label">个人空间</span>
        <span class="breadcrumb-slash">/</span>
        <span :key="pageTitle" class="current-page-title">{{ pageTitle }}</span>
        <details v-if="notificationItems.length" ref="notifications" class="topbar-notifications" @toggle="notificationToggled">
          <summary class="text-button notification-trigger" :class="{ 'has-error': lastError }"
            aria-controls="workspace-notification-panel" :aria-label="unreadCount ? `通知，${unreadCount} 条未读` : '通知'">
            <Bell :size="16" aria-hidden="true" />
            <span class="notification-trigger-label">通知</span>
            <span v-if="unreadCount" class="notification-count" aria-hidden="true">{{ unreadCount }}</span>
          </summary>
          <section id="workspace-notification-panel" class="notification-panel glass-raised" aria-label="通知详情" @scroll.passive="recordVisibleNotifications">
            <header class="notification-panel-heading">
              <h2>通知</h2>
              <button v-if="unreadCount" type="button" class="text-button notification-action" @click="markAllNotificationsRead">全部已读</button>
            </header>
            <div v-for="item in notificationItems" :key="item.id" class="notification-row" :data-read-notification="item.target ? undefined : item.id">
              <p :class="`notification-${item.kind}`">
                <CircleAlert v-if="item.kind === 'error'" :size="16" aria-hidden="true" />
                <Check v-else :size="16" aria-hidden="true" />
                <span>{{ item.message }}</span>
              </p>
              <button v-if="item.target" type="button" class="text-button notification-action" @click="openNotificationTarget(item.target)">
                {{ notificationActions[item.target] }}<ChevronRight :size="14" aria-hidden="true" />
              </button>
              <button v-else type="button" class="text-button notification-action" @click="notificationItems = notificationItems.filter(entry => entry.id !== item.id)">已读</button>
            </div>
          </section>
        </details>
        <span class="notification-live" role="alert">{{ lastError }}</span>
        <span class="notification-live" role="status">{{ lastSuccess }}</span>
        <div class="topbar-actions">
          <button v-if="workspace" type="button" class="text-button reconcile-entry" :class="{ active: view === 'reconcile' }" data-testid="reconcile-entry" @click="navigate(() => { view = 'reconcile'; })">
            <ListTree :size="15" aria-hidden="true" /><span>记忆整理</span>
            <b v-if="totalOrganizeCount" class="reconcile-badge">{{ totalOrganizeCount }}</b>
          </button>
          <span class="storage-label"><Database :size="15" aria-hidden="true" /><span>本机存储</span></span>
        </div>
      </header>
      <section v-if="!canUseNative" class="launch-view">
        <span class="welcome-mark">
          <BookOpen :size="34" />
        </span>
        <h1>在桌面端打开记忆工作台</h1>
        <code>pnpm desktop</code>
      </section>
      <section v-else-if="!workspace && view !== 'archive' && view !== 'access'" class="launch-view">
        <span class="welcome-mark">
          <BookOpen :size="34" />
        </span>
        <h1>{{ loading ? '正在打开记忆库…' : '打开本地记忆库' }}</h1>
        <button v-if="!loading" class="button primary" @click="openDirectory">
          <FolderOpen :size="17" />选择记忆库目录</button>
      </section>
      <div v-else-if="view === 'tasks'" class="workbench-shell">
        <header class="workbench-topbar glass-surface">
          <div class="workbench-identity">
            <h1>项目任务</h1>
            <p v-if="activeProject || unlinkedGit" class="repository-subtitle workbench-scope">
              <GitBranch :size="14" /><span>{{ scopeName }}</span>
            </p>
          </div>
          <div v-if="activeProject" class="workbench-topbar-actions">
            <button class="icon-button" title="项目设置" aria-label="项目设置" @click="openProject(activeProject)"><Settings2 :size="16" /></button>
            <button class="icon-button" title="刷新项目任务" aria-label="刷新项目任务" @click="taskPanel?.refresh()"><RefreshCw :size="17" /></button>
          </div>
        </header>
        <ProjectTasks v-if="activeProject" :key="workspace?.root + activeProject.id" ref="taskPanel" :project-id="activeProject.id" />
        <section v-else-if="unlinkedGit" class="launch-view">
          <span class="welcome-mark"><GitBranch :size="34" /></span>
          <h1>选择此 Git 仓库的本地目录</h1>
          <p>{{ unlinkedGit.remote }}</p>
          <button class="button primary" data-testid="link-git-task" :disabled="addingRepository" @click="linkGitForTask">
            <FolderOpen :size="16" />关联目录并新建任务
          </button>
          <p v-if="operationError" class="inline-error" role="alert">{{ operationError }}</p>
        </section>
        <section v-else class="launch-view">
          <span class="welcome-mark"><ListChecks :size="34" /></span>
          <h1>{{ taskProjectOptions.length ? '选择项目查看任务' : '接入项目后即可创建任务' }}</h1>
          <AppSelect v-if="taskProjectOptions.length" class="task-project-picker" aria-label="选择任务项目" placeholder="选择项目"
            model-value="" :options="taskProjectOptions" @update:model-value="selectProject" />
          <button v-else class="button primary" @click="openProject()"><Plus :size="16" />接入项目</button>
        </section>
      </div>
      <div v-else-if="view === 'workbench'" class="workbench-shell">
        <header class="workbench-topbar glass-surface">
          <div class="workbench-identity">
            <h1>仓库记忆</h1>
            <p class="repository-subtitle workbench-scope">
              <GitBranch :size="14" />
              <span>{{ scopeName }}</span>
            </p>
          </div>
          <nav class="workbench-mode-bar" aria-label="工作台视图">
            <button type="button" :class="{ active: workbenchMode === 'items' }" :aria-current="workbenchMode === 'items' ? 'page' : undefined" data-testid="workbench-tab-items" @click="workbenchMode = 'items'">事项</button>
            <button type="button" :class="{ active: workbenchMode === 'topics' }" :aria-current="workbenchMode === 'topics' ? 'page' : undefined" data-testid="workbench-tab-topics" @click="workbenchMode = 'topics'">主题</button>
            <button type="button" :class="{ active: workbenchMode === 'context' }" :aria-current="workbenchMode === 'context' ? 'page' : undefined" data-testid="workbench-tab-context" @click="workbenchMode = 'context'">项目上下文</button>
          </nav>
          <div class="workbench-topbar-actions">
            <AppSelect v-if="activeProject?.gitId && activeProject.folderId" class="project-scope" aria-label="项目记忆仓库"
              :model-value="projectBasis" :options="[
                { value: '', label: workbenchMode === 'items' ? '全部记忆' : '默认仓库' },
                { value: activeProject.gitId, label: 'Git' },
                { value: activeProject.folderId, label: '文件夹' },
              ]" @update:model-value="switchBasis" />
            <button v-if="activeProject" class="icon-button" title="项目设置" aria-label="项目设置" @click="openProject(activeProject)"><Settings2 :size="16" /></button>
            <button class="icon-button" title="重新读取本地文件" aria-label="刷新记忆库" :disabled="loading" @click="refreshWorkspace">
              <RefreshCw :size="17" :class="{ spinning: loading }" />
            </button>
          </div>
        </header>
        <div v-show="workbenchMode === 'items'" class="workbench" :class="{ 'reader-visible': narrowReader }">
          <section class="memory-list glass-surface" aria-label="仓库记忆">
            <div class="list-head">
              <div class="search-field" :class="{ 'is-searching': searching }">
                <Search :size="18" />
                <input ref="searchInput" v-model="query" aria-label="搜索记忆" :placeholder="combined ? '搜索当前项目的记忆' : activeRepository ? '搜索当前仓库的记忆' : '搜索所有仓库的记忆'" data-testid="memory-search" @keydown.enter="submitSearch($event)" @keydown.up="moveSearchFocus" @keydown.down="moveSearchFocus" />
                <button v-if="query" class="icon-button" aria-label="清空搜索" @click="clearSearch">
                  <X :size="15" />
                </button>
                <kbd v-else>⌘ K</kbd>
              </div>
              <div class="list-result-label">
                <span>{{ keyword ? '搜索结果' : '全部记忆' }}<b>{{ results.length }}</b>
                </span>
                <span role="status">{{ searching ? '正在检索…' : searchError ? '检索未完成' : keyword ? '关键词匹配' : '按更新时间' }}</span>
              </div>
            </div>
            <div ref="resultScroll" class="result-scroll" :aria-busy="searching">
              <p v-if="operationError && !narrowReader" class="search-error" role="alert">{{ operationError }}</p>
              <div v-if="searchError" class="search-error" role="alert" data-testid="search-error">
                <h2>检索暂不可用</h2>
                <p>{{ searchError }}</p>
                <button class="button" @click="submitSearch()">重新检索</button>
              </div>
              <button v-for="memory in results" :key="memory.id" class="memory-result" :class="{ selected: selectedMemory?.id === memory.id }" :aria-current="selectedMemory?.id === memory.id || undefined" :data-memory-id="memory.id" :data-priority="memoryPriority(memory)" @click="selectMemory(memory.id)" @keydown.up="moveSearchFocus" @keydown.down="moveSearchFocus">
                <span class="result-meta">
                  <span>
                    <i />{{ memory.kind || '工作记录' }} · {{ priorityLabels[memoryPriority(memory)] }}</span>
                  <time>{{ formatDate(memory.updatedAt) }}</time>
                </span>
                <h2>{{ memory.title }}</h2>
                <p v-if="memory.summary">{{ memory.summary }}</p>
                <span v-if="memory.conclusionState === 'superseded' || memory.conclusionState === 'withdrawn' || memory.embeddingStatus === 'pending' || memory.embeddingStatus === 'processing' || memory.embeddingStatus === 'failed' || !activeRepositoryId || combined" class="result-tags">
                  <span v-if="memory.conclusionState === 'superseded'" class="result-index-state">已被替代</span>
                  <span v-else-if="memory.conclusionState === 'withdrawn'" class="result-index-state">已撤销</span>
                  <span v-if="memory.embeddingStatus === 'pending' || memory.embeddingStatus === 'processing'" class="result-index-state"><Clock3 :size="11" />向量{{ memory.embeddingStatus === 'processing' ? '生成中' : '待生成' }}</span>
                  <span v-else-if="memory.embeddingStatus === 'failed'" class="result-index-state failed">向量生成失败</span>
                  <span v-if="combined" class="result-repository">{{ activeProject?.gitId === memory.repositoryId ? 'Git' : '文件夹' }}</span>
                  <span v-else-if="!activeRepositoryId" class="result-repository">{{ repositories.find(repo => repo.id === memory.repositoryId)?.name }}</span>
                </span>
              </button>
              <div v-if="!results.length && !searching && !searchError" class="list-empty">
                <Search v-if="keyword" :size="24" />
                <FolderOpen v-else :size="24" />
                <h2>{{ keyword ? '没有找到相关记忆' : '仓库记忆会出现在这里' }}</h2>
                <button v-if="keyword" class="button" @click="clearSearch">清空搜索</button>
                <button v-else class="button" :class="{ 'workbench-empty-action-redundant': !totalMemories }" @click="startEditor()">
                  <Plus :size="15" />新增记忆</button>
              </div>
            </div>
            <footer class="list-footer">
              <Check :size="15" />
              <span>本地关键词检索</span>
              <span class="zero-token">不调用模型</span>
            </footer>
          </section>
          <section class="memory-reader" aria-label="记忆详情" :aria-busy="reading">
            <header class="reader-toolbar">
              <button class="reader-back" @click="returnToPrevious">
                <ArrowLeft :size="16" />返回{{ relatedHistory.length ? '上一条记忆' : keyword ? '搜索结果' : '记忆列表' }}</button>
              <span class="reader-label" :class="{ 'is-scrolled': readerTitleScrolled }" :title="readerTitleScrolled ? selectedMemory?.title : undefined" :aria-hidden="readerTitleScrolled || undefined">
                <BookOpen v-if="!readerTitleScrolled" :size="16" /><span>{{ readerTitleScrolled ? selectedMemory?.title : '记忆详情' }}</span></span>
              <div v-if="selectedMemory" class="reader-actions">
                <button v-if="selectedMemory.retentionState !== 'forgotten'" class="icon-button" aria-label="在星图中查看记忆" title="在星图中查看记忆" data-testid="memory-open-star-map" @click="showStarMap(selectedMemory.id)">
                  <Orbit :size="17" />
                </button>
                <button class="text-button original-file" aria-label="打开原文件" title="打开原文件" @click="openOriginal">
                  <FileText :size="15" /><span>打开原文件</span></button>
                <button class="icon-button" aria-label="编辑记忆" title="编辑记忆" @click="startEditor(selectedMemory)">
                  <SquarePen :size="17" />
                </button>
                <button class="icon-button" aria-label="查看更新日志" title="查看更新日志" data-testid="memory-open-update-log" @click="updateLogOpen = true">
                  <History :size="17" />
                </button>
              </div>
            </header>
            <p v-if="operationError && narrowReader" class="inline-error reader-action-error" role="alert">{{ operationError }}</p>
            <div v-if="selectedMemory" :key="selectedMemory.id" ref="readerScroll" class="reader-scroll" :class="{ 'is-reading': reading, 'title-scrolled': readerTitleScrolled }" data-testid="memory-detail" @scroll.passive="updateReaderTitle">
              <article class="reader-content">
                <button v-if="graphReaderActive" class="related-return" data-testid="memory-return-star-map" @click="showStarMap(null)">
                  <ArrowLeft :size="15" />返回记忆星图
                </button>
                <button v-if="relatedHistory.length" class="related-return" @click="returnToPrevious">
                  <ArrowLeft :size="15" />返回上一条记忆
                </button>
                <header class="memory-heading">
                  <div class="memory-kicker">
                    <AppSelect class="priority-select priority-tag" :data-priority="selectedPriority"
                      :model-value="selectedPriority" :options="priorityOptions" :disabled="changingMemoryState" match-trigger-width
                      aria-label="记忆优先级" @update:model-value="changeSelectedMemoryPriority">
                      <template #option="{ option }">
                        <span class="kind-chip priority-tag" :data-priority="option.value">{{ option.label }}</span>
                      </template>
                    </AppSelect>
                    <span class="kind-chip">{{ selectedMemory.kind }}</span>
                    <span class="memory-id">{{ selectedMemory.id }}</span>
                  </div>
                  <h1 ref="readerTitle" tabindex="-1">{{ selectedMemory.title }}</h1>
                  <div class="memory-meta">
                    <span>
                      <GitBranch :size="15" />{{ currentRepository?.name }}</span>
                    <span>
                      <Clock3 :size="15" />更新于 {{ formatDate(selectedMemory.updatedAt) }}</span>
                    <span>结论依据 {{ selectedMemory.conclusionAsOf ? formatDate(selectedMemory.conclusionAsOf) : '未记录' }}</span>
                    <div v-if="selectedMemory.conclusionState === 'superseded' || selectedMemory.conclusionState === 'withdrawn' || selectedMemory.supersededBy" class="memory-state-actions">
                      <span v-if="selectedMemory.conclusionState === 'superseded'" class="kind-chip">已被替代</span>
                      <span v-if="selectedMemory.conclusionState === 'withdrawn'" class="kind-chip">已撤销</span>
                      <button v-if="selectedMemory.supersededBy" class="text-button" @click="selectMemory(selectedMemory.supersededBy)">查看承接记忆</button>
                    </div>
                  </div>
                  <div v-if="selectedMemory.tags.length" class="memory-tags">
                    <span v-for="tag in selectedMemory.tags" :key="tag"># {{ tag }}</span>
                  </div>
                </header>
                <div v-if="selectedMemory.embeddingStatus === 'unconfigured'" class="memory-index-banner" role="status">
                  <Clock3 :size="16" />
                  <span>正文已保存，配置向量 API 后可生成检索索引。</span>
                  <button @click="navigate(() => { view = 'settings'; })">配置向量 API</button>
                </div>
                <div v-else-if="selectedMemory.embeddingStatus === 'pending' || selectedMemory.embeddingStatus === 'processing'" class="memory-index-banner" role="status">
                  <Clock3 :size="16" />
                  <span>正文已保存，向量{{ selectedMemory.embeddingStatus === 'processing' ? '正在后台生成' : '等待后台生成' }}。</span>
                  <button @click="openArchiveDestination('archive')">查看归档</button>
                </div>
                <div v-else-if="selectedMemory.embeddingStatus === 'failed'" class="memory-index-banner failed" role="status">
                  <span>正文已保存，向量生成失败。{{ selectedMemory.embeddingError }}</span>
                  <button @click="navigate(() => { view = 'archive'; })">查看处理队列</button>
                </div>
                <MemoryProvenance :memory="selectedMemory" :adopting="adopting" @adopt="adoptSuggestion" />
                <MarkdownView :markdown="selectedMemory.markdown" :title="selectedMemory.title" />
                <div v-if="selectedMemory.source" class="memory-source">
                  <FileText :size="16" />
                  <div>
                    <span>来源说明</span>
                    <p>{{ selectedMemory.source }}</p>
                  </div>
                </div>
                <section class="related-section memory-attachments">
                  <h2><FolderOpen :size="16" />关联文件<span>{{ selectedMemory.attachments?.length ?? 0 }}</span>
                    <button class="text-button" :disabled="changingAttachment" @click="editAttachment()">添加文件</button>
                  </h2>
                  <div v-for="file in selectedMemory.attachments ?? []" :key="file.fileId" class="related-link attachment-row">
                    <FileText :size="16" />
                    <button class="text-button" @click="showFiles(file.fileId, file.versionId)">{{ file.name }}</button>
                    <small v-if="file.capturedAt">{{ formatDate(file.capturedAt) }}</small>
                    <small v-if="file.error">{{ file.error }}</small>
                    <button v-if="file.available" class="text-button" @click="openBackup(file.fileId, file.versionId)">打开备份</button>
                    <button v-else class="text-button" :disabled="changingAttachment" @click="editAttachment({ action: 'retry', fileId: file.fileId, sourceId: file.sourceId })">重试备份</button>
                  </div>
                </section>
                <section v-if="relatedMemories.length" class="related-section">
                  <h2>
                    <Link2 :size="16" />关联记忆<span>{{ relatedMemories.length }}</span>
                  </h2>
                  <button v-for="item in relatedMemories" :key="item.id" class="related-link" :disabled="!item.memory" @click="openRelated(item.id)">
                    <FileText :size="16" />
                    <span>{{ item.memory?.title ?? item.id }}<small>{{ item.memory ? repositories.find(repo => repo.id === item.memory?.repositoryId)?.name : '关联条目暂未找到' }}</small>
                    </span>
                    <ArrowRight :size="16" />
                  </button>
                </section>
                <div class="file-location" :title="displayPath(selectedMemory.path)">
                  <FileText :size="13" />{{ displayPath(selectedMemory.path) }}</div>
              </article>
            </div>
            <div v-else class="reader-empty">
              <span class="welcome-mark">
                <BookOpen :size="31" />
              </span>
              <h1>{{ totalMemories ? '选择一条记忆查看详情' : '建立你的记忆库' }}</h1>
              <button v-if="!totalMemories" class="button primary" @click="startEditor()">
                <Plus :size="16" />记录第一条记忆</button>
            </div>
          </section>
        </div>
        <div v-if="workbenchMode !== 'items'" class="workbench-subview">
          <TopicWorkbench
            v-if="workbenchMode === 'topics'"
            :repository-id="activeRepositoryId"
            :repositories="repositories"
            :memories="allMemories"
            :topics="topics"
            :tasks="topicTasks"
            :loading="topicsLoading"
            :load-error="topicsLoadError"
            @create-topic="createTopic"
            @task-prepared="handleTopicTaskPrepared"
            @open-memory="id => { workbenchMode = 'items'; selectMemory(id); }"
            @open-reconcile="navigate(() => { view = 'reconcile'; })"
          />
          <ProjectContextPanel
            v-else
            :repository-id="activeRepositoryId"
            :repositories="repositories"
            :topics="topics"
            @open-topic="() => { workbenchMode = 'topics'; }"
          />
        </div>
      </div>
      <MemoryEditor v-else-if="view === 'editor'" :key="editorKey" ref="editor" :memory="editingMemory" :repositories="repositories" :active-repository-id="activeRepositoryId" :all-memories="allMemories" :saving="saving" :save-error="operationError" @save="saveMemory" @cancel="showProjectView('workbench')" />
      <ReconciliationPage v-else-if="view === 'reconcile'" :repository-id="activeRepositoryId" @back="showProjectView('workbench')" @open-memory="id => { view = 'workbench'; workbenchMode = 'items'; selectMemory(id); }" @topic-applied="async () => { await refreshTopicsAndOrganize(); notify('主题更新已采用'); }" @batch-changed="refreshTopicsAndOrganize" @applied="async count => { await filesChanged(); await refreshTopicsAndOrganize(); notify(`已整理 ${count} 条记忆`); }" />
      <FileManagement v-else-if="view === 'files'" :key="fileFocus?.id ?? 'files'" :repositories="repositories" :memories="allMemories" :initial-file="fileFocus?.id ?? null" :initial-version="fileFocus?.version ?? null" @changed="filesChanged" @open-memory="id => { view = 'workbench'; graphReaderActive = false; void readMemory(id); }" />
      <MemoryAccessPage v-else-if="view === 'access'" :codex-directory="appSettings?.codexDirectory" />
      <ArchiveUsagePage v-else-if="view === 'archive'" v-model="archiveTab" :status="archive" :archive-sources="appSettings?.archiveSources" :memories="allMemories" :read-error="archiveReadError" :retrying="retryingArchive" @retry="retryArchive" @open-memory="id => navigate(() => { view = 'workbench'; selectMemory(id); })" @settings="openArchiveDestination('settings')" />
      <SettingsPanel v-else-if="view === 'settings' && workspace" ref="settingsPanel" :settings="appSettings" :workspace="workspace" :archive="archive" :saving="savingSettings" :loading="loading" :load-error="settingsLoadError" :refresh-error="operationError" :transferring="transferPanel?.busy" @save="saveAppSettings" @choose-workspace="selectDirectory" @open-workspace="openDirectory" @refresh="refreshWorkspace" @add-repository="navigate(() => openProject())" @edit-project="project => navigate(() => openProject(project))" @repository-menu="openRepositoryMenu" @repository-linked="refreshWorkspace" @open-archive="openArchiveDestination('archive')" @open-usage="openArchiveDestination('archive', 'usage')">
        <template #theme="{ back }">
          <p v-if="themeLoadError" class="inline-error" role="alert">{{ themeLoadError }}</p>
          <ThemePanel embedded :theme="theme" :saving="savingTheme" @change="changeTheme" @back="back" />
        </template>
        <template #transfer="{ back }">
          <TransferPanel v-if="!savingTheme" ref="transferPanel" embedded :workspace="workspace" :settings="appSettings" :theme="theme" @imported="importedTransfer" @back="back" />
          <p v-else class="settings-empty" aria-busy="true">正在保存主题…</p>
        </template>
      </SettingsPanel>
      <section v-else-if="view === 'graph' && !graph" class="launch-view" :aria-busy="graphLoading">
        <Orbit :size="34" />
        <h1>{{ graphLoading ? '正在读取记忆星图…' : '读取星图未完成' }}</h1>
        <button v-if="!graphLoading" class="button" @click="loadGraph">重新读取</button>
      </section>
      <MemoryStarMap v-if="workspace && graph" v-show="view === 'graph'" ref="starMap" :active="view === 'graph'" :graph="graph" :repositories="repositories" :initial-memory-id="graphFocusId" @open-memory="openGraphMemory" @open-attachment="showFiles" />
    </main>
    <MemoryUpdateLog v-if="updateLogOpen && selectedMemory" :memory="selectedMemory" @close="updateLogOpen = false" />
    <Transition name="popover">
      <div v-if="repositoryMenu" ref="repositoryMenuElement" class="repository-menu glass-raised" role="menu" aria-label="仓库操作" :style="{ left: `${repositoryMenu.x}px`, top: `${repositoryMenu.y}px` }" @pointerdown.stop @contextmenu.prevent @keydown.down.prevent="moveRepositoryMenuFocus" @keydown.up.prevent="moveRepositoryMenuFocus">
        <button role="menuitem" @click="startRepositoryAction('edit')"><SquarePen :size="15" />编辑</button>
        <button role="menuitem" class="danger-text" @click="startRepositoryAction('delete')"><Trash2 :size="15" />删除仓库</button>
      </div>
    </Transition>
    <Transition name="overlay" @enter="focusModal">
      <div v-if="repositoryAction" class="modal-backdrop">
        <form class="modal glass-raised" :role="repositoryAction.kind === 'delete' ? 'alertdialog' : 'dialog'" aria-modal="true" aria-labelledby="repository-action-title" @submit.prevent="saveRepositoryAction">
          <div class="modal-heading"><h2 id="repository-action-title">{{ repositoryAction.kind === 'edit' ? '编辑仓库' : '删除仓库' }}</h2><button type="button" class="icon-button" aria-label="关闭仓库操作" :disabled="savingRepository" @click="repositoryAction = null"><X :size="18" /></button></div>
          <template v-if="repositoryAction.kind === 'edit'">
            <label class="field">仓库名称<input ref="repositoryActionInput" v-model="actionName" required :disabled="savingRepository" data-initial-focus data-testid="repository-edit-name" /></label>
            <label class="field">Git 远程地址<input v-model="actionRemote" :required="!!repositoryAction.repository.remote" :disabled="savingRepository" placeholder="https://github.com/team/project.git" data-testid="repository-edit-remote" /></label>
          </template>
          <template v-else><p>删除「{{ repositoryAction.repository.name }}」及其 {{ repositoryAction.repository.memoryCount }} 条记忆？相关记忆的关联也会移除。</p><p>记忆文件将移入本地记忆库的 .aimemory/trash 目录。原始 Git 项目不受影响；后续新归档仍可重新接入此仓库。</p></template>
          <p v-if="actionError" class="inline-error" role="alert">{{ actionError }}</p>
          <footer><button type="button" class="button" :disabled="savingRepository" :data-initial-focus="repositoryAction.kind === 'delete' ? '' : undefined" @click="repositoryAction = null">取消</button><button class="button" :class="repositoryAction.kind === 'delete' ? 'danger-button' : 'primary'" :disabled="savingRepository">{{ savingRepository ? '正在处理…' : repositoryAction.kind === 'edit' ? '保存修改' : '删除仓库' }}</button></footer>
        </form>
      </div>
    </Transition>
    <Transition name="overlay" @enter="focusModal">
      <div v-if="pendingNavigation" class="modal-backdrop">
        <section class="modal glass-raised" role="alertdialog" aria-modal="true" aria-labelledby="discard-title">
          <h2 id="discard-title">有未保存的更改</h2>
          <p>离开此页面后，本次更改会被放弃。</p>
          <footer>
            <button class="button" data-initial-focus @click="pendingNavigation = null">继续编辑</button>
            <button class="button primary" @click="discardAndNavigate">放弃更改并离开</button>
          </footer>
        </section>
      </div>
    </Transition>
    <Transition name="overlay" @enter="focusModal">
      <div v-if="repositoryDialog" class="modal-backdrop">
        <form class="modal glass-raised" role="dialog" aria-modal="true" aria-labelledby="repository-title" @submit.prevent="addRepository">
          <div class="modal-heading">
            <h2 id="repository-title">{{ editingProject ? '项目设置' : '接入项目' }}</h2>
            <button type="button" class="icon-button" aria-label="关闭接入项目" :disabled="addingRepository" @click="repositoryDialog = false"><X :size="18" /></button>
          </div>
          <div class="field">项目目录
            <button type="button" class="button project-path" :disabled="editingProject" data-initial-focus data-testid="project-directory" @click="pickProject">
              <FolderOpen :size="16" />{{ projectForm.root ? displayPath(projectForm.root) : '选择项目目录' }}
            </button>
          </div>
          <fieldset class="project-bases"><legend>仓库依据</legend>
            <label><input v-model="projectForm.git" type="checkbox" data-testid="project-git" />Git 远程地址</label>
            <label><input v-model="projectForm.folder" type="checkbox" data-testid="project-folder" />文件夹</label>
          </fieldset>
          <fieldset v-if="projectForm.git && projectForm.folder" class="project-bases"><legend>新记忆默认归档至</legend>
            <label><input v-model="projectForm.defaultBasis" type="radio" name="write" value="git" />Git 仓库</label>
            <label><input v-model="projectForm.defaultBasis" type="radio" name="write" value="folder" />文件夹仓库</label>
          </fieldset>
          <p v-if="repositoryError" class="inline-error" role="alert">{{ repositoryError }}</p>
          <footer>
            <button type="button" class="button" :disabled="addingRepository" @click="repositoryDialog = false">取消</button>
            <button class="button primary" data-testid="project-save" :disabled="addingRepository || !projectForm.root || !(projectForm.git || projectForm.folder) || (projectForm.git && projectForm.folder && !projectForm.defaultBasis)">{{ addingRepository ? '正在保存…' : '保存项目' }}</button>
          </footer>
        </form>
      </div>
    </Transition>
  </div>
</template>
