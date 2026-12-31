mod archive;
pub mod code_context;
pub mod codex;
mod codex_cli;
pub mod config;
mod git;
pub mod harness;
#[cfg(test)]
mod integration_tests;
pub mod mcp;
mod mcp_connection;
mod minimax_cli;
mod gemini_cli;
mod antigravity_cli;
mod antigravity_sessions;
mod external_sessions;
mod mcp_http;
mod memory_markdown;
pub mod model_api;
mod projects;
use projects::{ProjectStore,TaskAccess};
pub mod pipeline;
pub mod search;
mod rules;
pub mod storage;
pub mod theme;
mod topics;
pub mod transfer;
#[cfg(test)]
mod transfer_flow_tests;
mod update;
pub mod usage;
mod workspace;

use config::{ServiceInput, ServiceKind, SettingsStore, SettingsView, UpdateSettings};
use pipeline::{ArchiveStatus, Pipeline};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};
use storage::{
    FileChange, FileView, MemoryGraph, MemoryInput, MemoryRecord, MemoryScope, MemoryStateChange,
    MemorySummary, ReconcileCandidate, ReconcileSelection, Repository, RepositoryInput, Vault,
    Workspace,
};
use tauri::{Manager, State};
use tauri_plugin_opener::OpenerExt;

struct AppState {
    vault: Mutex<Option<Vault>>,
    settings_path: PathBuf,
    settings: Mutex<SettingsStore>,
    pipeline: Mutex<Option<Pipeline>>,
    recovered_roots: Mutex<BTreeSet<PathBuf>>,
    scanning: AtomicBool,
    last_error: Mutex<Option<String>>,
    search: Mutex<Option<Arc<search::SearchEngine>>>,
    data_directory: PathBuf,
    transfers: Mutex<transfer::TransferState>,
    workspace_transition: tokio::sync::RwLock<()>,
}

impl AppState {
    fn workspace_root(&self) -> Result<Option<PathBuf>, String> {
        Ok(self
            .vault
            .lock()
            .map_err(|e| e.to_string())?
            .as_ref()
            .map(|vault| vault.root.clone()))
    }

    fn with_workspace<T>(
        &self,
        root: &Path,
        work: impl FnOnce(&mut Vault, &mut Pipeline) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut current = self.vault.lock().map_err(|e| e.to_string())?;
        let mut pipeline = self.pipeline.lock().map_err(|e| e.to_string())?;
        if let (Some(vault), Some(pipeline)) = (current.as_mut(), pipeline.as_mut()) {
            if vault.root == root {
                return work(vault, pipeline);
            }
        }
        Err("记忆库已切换，已停止处理原库任务".into())
    }
}

#[tauri::command]
fn codex_cli_scan() -> Vec<codex_cli::CliInfo> { codex_cli::scan() }
#[tauri::command]
fn codex_cli_inspect(path: String) -> Result<codex_cli::CliInfo, String> { codex_cli::inspect(&path) }
#[tauri::command]
async fn codex_cli_models(path: String) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || codex_cli::models(&path)).await.map_err(|e| e.to_string())?
}
#[tauri::command]
async fn codex_cli_test(path: String, model: String, state: State<'_, AppState>) -> Result<String, String> {
    let result = tauri::async_runtime::spawn_blocking(move || codex_cli::test(&path, &model)).await.map_err(|e| e.to_string())?;
    record_cli_test(result, &state)
}

#[tauri::command]
async fn minimax_cli_scan() -> Result<Vec<codex_cli::CliInfo>, String> {
    tauri::async_runtime::spawn_blocking(minimax_cli::scan).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn minimax_cli_inspect(path: String) -> Result<codex_cli::CliInfo, String> {
    tauri::async_runtime::spawn_blocking(move || minimax_cli::inspect(&path)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn minimax_cli_models(path: String) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || minimax_cli::models(&path)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn minimax_cli_test(path: String, model: String, state: State<'_, AppState>) -> Result<String, String> {
    let result = tauri::async_runtime::spawn_blocking(move || minimax_cli::test(&path, &model)).await.map_err(|e| e.to_string())?;
    record_cli_test(result, &state)
}

#[tauri::command]
async fn gemini_cli_scan() -> Result<Vec<codex_cli::CliInfo>, String> {
    tauri::async_runtime::spawn_blocking(gemini_cli::scan).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn gemini_cli_inspect(path: String) -> Result<codex_cli::CliInfo, String> {
    tauri::async_runtime::spawn_blocking(move || gemini_cli::inspect(&path)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn gemini_cli_models(path: String) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || gemini_cli::models(&path)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn gemini_cli_test(path: String, model: String, state: State<'_, AppState>) -> Result<String, String> {
    let result = tauri::async_runtime::spawn_blocking(move || gemini_cli::test(&path, &model)).await.map_err(|e| e.to_string())?;
    record_cli_test(result, &state)
}

#[tauri::command]
async fn antigravity_cli_scan() -> Result<Vec<codex_cli::CliInfo>, String> {
    tauri::async_runtime::spawn_blocking(antigravity_cli::scan).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn antigravity_cli_inspect(path: String) -> Result<codex_cli::CliInfo, String> {
    tauri::async_runtime::spawn_blocking(move || antigravity_cli::inspect(&path)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn antigravity_cli_models(path: String) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || antigravity_cli::models(&path)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn antigravity_cli_test(path: String, model: String, state: State<'_, AppState>) -> Result<String, String> {
    let result = tauri::async_runtime::spawn_blocking(move || antigravity_cli::test(&path, &model)).await.map_err(|e| e.to_string())?;
    record_cli_test(result, &state)
}

fn record_cli_test(result: codex_cli::CliTestResult, state: &AppState) -> Result<String, String> {
    if let Some(root) = state.workspace_root()? { state.with_workspace(&root, |_, pipeline| pipeline.record_test_usage("cli", result.usage.as_ref()))?; }
    if result.success { Ok(result.message) } else { Err(result.message) }
}
#[tauri::command]
fn write_mcp_rules(client: String, scope: String, project_path: String) -> Result<rules::RuleResult, String> { rules::write(&client, &scope, &project_path) }
#[tauri::command]
fn check_mcp_rules(client: String, scope: String, project_path: String) -> Result<rules::RuleResult, String> { rules::check(&client, &scope, &project_path) }

#[tauri::command]
async fn workspace_open(
    path: Option<String>,
    state: State<'_, AppState>,
) -> Result<Workspace, String> {
    let _transition = state.workspace_transition.write().await;
    workspace::open(&state, path)
}

#[tauri::command]
async fn workspace_migrate(path: String, state: State<'_, AppState>) -> Result<Workspace, String> {
    workspace::migrate(&state, Path::new(&path))
}

#[tauri::command]
async fn workspace_refresh(state: State<'_, AppState>) -> Result<Workspace, String> {
    let config = state
        .settings
        .lock()
        .map_err(|e| e.to_string())?
        .config()
        .clone();
    let mut vault = state.vault.lock().map_err(|e| e.to_string())?;
    let vault = vault.as_mut().ok_or("请先打开记忆库")?;
    vault.refresh()?;
    if let Some(pipeline) = state.pipeline.lock().map_err(|e| e.to_string())?.as_ref() {
        pipeline.sync_embeddings(
            vault,
            &archive::embedding_key(&config.embedding),
            archive::embedding_ready(&config.embedding),
        )?;
    }
    vault.workspace()
}

#[tauri::command]
async fn project_save(
    input: storage::ProjectInput,
    state: State<'_, AppState>,
) -> Result<storage::Project, String> {
    let _transition = state.workspace_transition.write().await;
    let config = state
        .settings
        .lock()
        .map_err(|e| e.to_string())?
        .config()
        .clone();
    let mut current = state.vault.lock().map_err(|e| e.to_string())?;
    let vault = current.as_mut().ok_or("请先打开记忆库")?;
    let mut store=ProjectStore::open(&state.data_directory)?;
    let work=store.register(&input.root)?;
    let project = vault.save_project(input)?;
    let old=vault.permissions(&work.id,&work.root)?;
    let items=project.repositories().map(|id|old.iter().find(|r|r.target==*id).cloned().unwrap_or(storage::Permission{target:id.clone(),can_read:true,can_archive:true,can_review:false,generation:0,start:None})).collect();
    vault.set_permissions(&work.id,&work.root,items,false)?;
    if let Some(pipeline) = state.pipeline.lock().map_err(|e| e.to_string())?.as_mut() {
        archive::assign_waiting_projects(vault, pipeline, &config)?;
    }
    Ok(project)
}

#[tauri::command]
async fn project_access(project_id:String,workspace:String,items:Option<Vec<storage::Permission>>,unlink:bool,state:State<'_,AppState>)->Result<Vec<storage::Permission>,String>{
    let _transition=state.workspace_transition.write().await;
    let p=ProjectStore::open(&state.data_directory)?.projects()?.into_iter().find(|p|p.id==project_id&&!p.archived).ok_or("项目未激活")?;
    let mut guard=state.vault.lock().map_err(|e|e.to_string())?;
    let vault=guard.as_mut().filter(|v|v.root==Path::new(&workspace)).ok_or("记忆库已变化，请刷新")?;
    if let Some(next)=items{
      let prior=vault.permissions(&p.id,&p.root)?;
      if prior.iter().map(|i|(&i.target,i.generation)).ne(next.iter().map(|i|(&i.target,i.generation))){return Err("授权已变化，请刷新".into())}
      vault.set_permissions(&p.id,&p.root,next,unlink)?;
    }
    vault.permissions(&p.id,&p.root)
}
#[tauri::command]
fn project_review(project_id:String,input:serde_json::Value,state:State<'_,AppState>)->Result<serde_json::Value,String>{
 if input["action"]=="hints"{
   let project=ProjectStore::open(&state.data_directory)?.projects()?.into_iter().find(|p|p.id==project_id).ok_or("项目不存在")?;
   let mut v=input;v["cwd"]=serde_json::json!(project.root);
   return projects::review::hints(&state.data_directory,v)
 }
 projects::review::command(&state.data_directory,&project_id,input)
}
#[tauri::command]
fn project_backup(action:String,backup:Option<String>,state:State<'_,AppState>)->Result<serde_json::Value,String>{
  projects::migration::backup(&state.data_directory,&action,backup.as_deref())
}
#[tauri::command]
fn project_migration(root:String,expected:Option<String>,keep_current:bool,trusted:bool,state:State<'_,AppState>)->Result<serde_json::Value,String>{
  let path=Path::new(&root);
  if expected.is_none(){projects::migration::discover(&state.data_directory,path)?;}
  projects::migration::transfer(&state.data_directory,path,expected.as_deref(),keep_current,trusted)
}
#[tauri::command]
fn project_register(root:String,state:State<'_,AppState>)->Result<projects::WorkProject,String>{
    ProjectStore::open(&state.data_directory)?.register(&root)
}
#[tauri::command]
fn project_revise(id:String,revision:i64,root:Option<String>,archived:bool,state:State<'_,AppState>)->Result<(),String>{
    ProjectStore::open(&state.data_directory)?.revise(&id,revision,root,archived)
}
#[tauri::command]
fn project_list(state: State<'_, AppState>) -> Result<Vec<projects::WorkProject>, String> {
    ProjectStore::open(&state.data_directory)?.projects()
}
#[tauri::command]
fn project_tasks(project_id:String,state:State<'_,AppState>)->Result<Vec<projects::ProjectTask>,String>{
    ProjectStore::open(&state.data_directory)?.project_tasks(&project_id,true)
}
#[tauri::command]
fn save_project_task(project_id:String,task_id:Option<String>,input:projects::TaskDraft,conditions:Option<projects::Conditions>,state:State<'_,AppState>)->Result<(),String>{
   let mut store=ProjectStore::open(&state.data_directory)?;
   if let Some(id)=task_id{
      let c=conditions.ok_or("请刷新任务后再编辑")?;
      c.desktop()?;
      store.apply_task(&project_id,&id,projects::TaskChange::UserEdit(input),c)?;
   }else{store.create_project_task(&project_id,input,None)?;}
   Ok(())
}
#[tauri::command]
fn project_decision(project_id:String,task_id:String,action:String,reason:String,issue:Option<String>,stage_id:Option<String>,progress:Option<u8>,conditions:projects::Conditions,state:State<'_,AppState>)->Result<(),String>{
   conditions.desktop()?;
   let change=match action.as_str(){
     "accept"=>projects::TaskChange::Accept,
     "work"=>projects::TaskChange::Desktop{stage_id:stage_id.ok_or("请选择阶段")?,progress,message:reason},
     "rework"=>projects::TaskChange::Rework{reason,same_cause:issue.is_some(),issue},
     "feedback"=>projects::TaskChange::Feedback{message:reason},
     _=>return Err("未知操作".into())
   };
   ProjectStore::open(&state.data_directory)?.apply_task(&project_id,&task_id,change,conditions)?;
   Ok(())
}
#[tauri::command]
fn workspace_configured(state:State<'_,AppState>)->bool{state.settings_path.is_file()}

#[tauri::command]
async fn repository_add(
    input: RepositoryInput,
    state: State<'_, AppState>,
) -> Result<Repository, String> {
    let mut vault = state.vault.lock().map_err(|e| e.to_string())?;
    vault
        .as_mut()
        .ok_or("请先打开记忆库")?
        .add_repository(input)
}

#[tauri::command]
async fn repository_link_checkout(
    id: String,
    path: String,
    state: State<'_, AppState>,
) -> Result<Repository, String> {
    let mut vault = state.vault.lock().map_err(|e| e.to_string())?;
    let vault = vault.as_mut().ok_or("请先打开记忆库")?;
    vault.link_project_checkout(&id, &path)
}

#[tauri::command]
async fn repository_update(
    id: String,
    input: RepositoryInput,
    state: State<'_, AppState>,
) -> Result<Repository, String> {
    let mut vault = state.vault.lock().map_err(|e| e.to_string())?;
    let vault = vault.as_mut().ok_or("请先打开记忆库")?;
    vault.update_repository(&id, input)
}

#[tauri::command]
async fn repository_delete(id: String, state: State<'_, AppState>) -> Result<Workspace, String> {
    let _transition = state.workspace_transition.write().await;
    let mut vault = state.vault.lock().map_err(|e| e.to_string())?;
    let vault = vault.as_mut().ok_or("请先打开记忆库")?;
    let pipeline = state.pipeline.lock().map_err(|e| e.to_string())?;
    if let Some(pipeline) = pipeline.as_ref() {
        if pipeline.has_in_flight_requests()? {
            return Err("后台归档请求正在完成，请稍后再删除仓库".into());
        }
    }
    vault.delete_repository(&id)?;
    if let Some(pipeline) = pipeline.as_ref() {
        pipeline.remove_deleted_memories(&id)?;
    }
    vault.workspace()
}

#[tauri::command]
async fn memory_search(
    repository_id: Option<String>,
    query: String,
    scope: Option<MemoryScope>,
    state: State<'_, AppState>,
) -> Result<Vec<MemorySummary>, String> {
    let vault = state.vault.lock().map_err(|e| e.to_string())?;
    let mut memories = vault.as_ref().ok_or("请先打开记忆库")?.search_in(
        repository_id.as_deref(),
        &query,
        scope,
    )?;
    if let Some(pipeline) = state.pipeline.lock().map_err(|e| e.to_string())?.as_ref() {
        for memory in &mut memories {
            pipeline.annotate(memory)?;
        }
    }
    Ok(memories)
}

#[tauri::command]
async fn memory_graph(state: State<'_, AppState>) -> Result<MemoryGraph, String> {
    let vault = state.vault.lock().map_err(|e| e.to_string())?;
    vault.as_ref().ok_or("请先打开记忆库")?.graph()
}

#[tauri::command]
async fn semantic_search(
    request: search::SearchRequest,
    state: State<'_, AppState>,
) -> Result<search::SearchResponse, String> {
    let _workspace = state.workspace_transition.read().await;
    let engine = state
        .search
        .lock()
        .map_err(|e| e.to_string())?
        .as_ref()
        .cloned()
        .ok_or("请先打开记忆库")?;
    let key = archive::embedding_key(
        &state
            .settings
            .lock()
            .map_err(|e| e.to_string())?
            .config()
            .embedding,
    );
    engine
        .search_with(request, Some(key), || {
            let settings = state.settings.lock().map_err(|e| e.to_string())?;
            if !archive::embedding_ready(&settings.config().embedding) {
                return Err("未配置向量服务凭据".into());
            }
            settings.credentials(ServiceKind::Embedding)
        })
        .await
}

#[tauri::command]
async fn mcp_info(state: State<'_, AppState>) -> Result<mcp_connection::McpInfo, String> {
    let root = state.workspace_root()?.unwrap_or_default();
    Ok(mcp_connection::connection_info(
        &state.data_directory,
        &root,
    ))
}

#[cfg(target_os = "macos")]
pub use mcp_connection::gemini_stdio::run as run_gemini_mcp;

#[tauri::command]
async fn gemini_desktop_mcp_command(
    runtime: State<'_, mcp_http::HttpRuntime>,
) -> Result<Option<String>, String> {
    #[cfg(target_os = "macos")]
    {
        let status = runtime.0.lock().await.status().await?;
        let command = mcp_connection::gemini_stdio::launch_command(&std::env::current_exe().map_err(|e| e.to_string())?, &status.url)?;
        Ok(Some(command))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = runtime;
        Ok(None)
    }
}

#[tauri::command]
async fn gemini_desktop_export_launcher(
    folder: String,
    runtime: State<'_, mcp_http::HttpRuntime>,
) -> Result<String, String> {
    #[cfg(target_os = "macos")]
    {
        let status = runtime.0.lock().await.status().await?;
        let path = tauri::async_runtime::spawn_blocking(move || {
            mcp_connection::gemini_stdio::export_launcher(Path::new(&folder))
        })
        .await
        .map_err(|error| error.to_string())??;
        mcp_connection::gemini_stdio::launch_command(&path, &status.url)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (folder, runtime);
        Err("Gemini 本地 MCP 启动程序仅支持 macOS".into())
    }
}

#[tauri::command]
async fn mcp_http_status(
    runtime: State<'_, mcp_http::HttpRuntime>,
) -> Result<mcp_http::HttpStatus, String> {
    runtime.0.lock().await.status().await
}

#[tauri::command]
async fn mcp_http_start(
    state: State<'_, AppState>,
    runtime: State<'_, mcp_http::HttpRuntime>,
) -> Result<mcp_http::HttpStatus, String> {
    runtime.start(&state.data_directory).await
}

#[tauri::command]
async fn mcp_http_stop(
    runtime: State<'_, mcp_http::HttpRuntime>,
) -> Result<mcp_http::HttpStatus, String> {
    runtime.0.lock().await.stop().await
}

#[tauri::command]
async fn mcp_config_preview(
    target: mcp_connection::setup::Target,
    runtime: State<'_, mcp_http::HttpRuntime>,
) -> Result<mcp_connection::setup::Preview, String> {
    let status = runtime.0.lock().await.status().await?;
    mcp_connection::setup::preview(&target, &status.url)
}

#[tauri::command]
async fn mcp_config_apply(
    target: mcp_connection::setup::Target,
    revision: String,
    runtime: State<'_, mcp_http::HttpRuntime>,
) -> Result<mcp_connection::setup::Preview, String> {
    let status = runtime.0.lock().await.status().await?;
    mcp_connection::setup::apply(&target, &status.url, &revision)
}

#[tauri::command]
async fn memory_read(id: String, state: State<'_, AppState>) -> Result<MemoryRecord, String> {
    let vault = state.vault.lock().map_err(|e| e.to_string())?;
    let mut memory = vault.as_ref().ok_or("请先打开记忆库")?.read(&id)?;
    if let Some(pipeline) = state.pipeline.lock().map_err(|e| e.to_string())?.as_ref() {
        pipeline.annotate(&mut memory.summary)?;
    }
    Ok(memory)
}

#[tauri::command]
async fn memory_save(
    input: MemoryInput,
    state: State<'_, AppState>,
) -> Result<MemoryRecord, String> {
    let config = state
        .settings
        .lock()
        .map_err(|e| e.to_string())?
        .config()
        .clone();
    let mut vault = state.vault.lock().map_err(|e| e.to_string())?;
    let vault = vault.as_mut().ok_or("请先打开记忆库")?;
    let mut memory = vault.save(input)?;
    if let Some(pipeline) = state.pipeline.lock().map_err(|e| e.to_string())?.as_ref() {
        pipeline.sync_memory_embedding(
            &memory.summary.id,
            &archive::embedding_key(&config.embedding),
            archive::embedding_ready(&config.embedding),
        )?;
        pipeline.annotate(&mut memory.summary)?;
    }
    Ok(memory)
}

#[tauri::command]
async fn memory_change_state(
    id: String,
    revision: String,
    change: MemoryStateChange,
    state: State<'_, AppState>,
) -> Result<MemoryRecord, String> {
    let mut vault = state.vault.lock().map_err(|e| e.to_string())?;
    let mut memory = vault
        .as_mut()
        .ok_or("请先打开记忆库")?
        .change_state(&id, &revision, change)?;
    if let Some(pipeline) = state.pipeline.lock().map_err(|e| e.to_string())?.as_ref() {
        pipeline.annotate(&mut memory.summary)?;
    }
    Ok(memory)
}

#[tauri::command]
async fn memory_reconcile_preview(
    repository_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<Vec<ReconcileCandidate>, String> {
    let vault = state.vault.lock().map_err(|e| e.to_string())?;
    vault
        .as_ref()
        .ok_or("请先打开记忆库")?
        .preview_reconciliation(repository_id.as_deref())
}

#[tauri::command]
async fn memory_reconcile_apply(
    selections: Vec<ReconcileSelection>,
    state: State<'_, AppState>,
) -> Result<usize, String> {
    let mut vault = state.vault.lock().map_err(|e| e.to_string())?;
    vault
        .as_mut()
        .ok_or("请先打开记忆库")?
        .apply_reconciliation(&selections)
}

#[tauri::command]
async fn memory_adopt_suggestion(
    id: String,
    source_id: String,
    revision: String,
    state: State<'_, AppState>,
) -> Result<MemoryRecord, String> {
    let config = state
        .settings
        .lock()
        .map_err(|e| e.to_string())?
        .config()
        .clone();
    let mut vault = state.vault.lock().map_err(|e| e.to_string())?;
    let mut memory = vault
        .as_mut()
        .ok_or("请先打开记忆库")?
        .adopt_suggestion(&id, &source_id, &revision)?;
    if let Some(pipeline) = state.pipeline.lock().map_err(|e| e.to_string())?.as_ref() {
        pipeline.sync_memory_embedding(
            &id,
            &archive::embedding_key(&config.embedding),
            archive::embedding_ready(&config.embedding),
        )?;
        pipeline.annotate(&mut memory.summary)?;
    }
    Ok(memory)
}

#[tauri::command]
async fn settings_get(state: State<'_, AppState>) -> Result<SettingsView, String> {
    settings_view(&state)
}

fn settings_view(state: &AppState) -> Result<SettingsView, String> {
    let mut view = state
        .settings
        .lock()
        .map_err(|error| error.to_string())?
        .view()?;
    if let Some(pipeline) = state
        .pipeline
        .lock()
        .map_err(|error| error.to_string())?
        .as_ref()
    {
        view.archive_started_at = archive::started_at(pipeline, &view)?;
    }
    Ok(view)
}

#[tauri::command]
async fn theme_get(state: State<'_, AppState>) -> Result<theme::ThemeConfig, String> {
    theme::load(&state.data_directory)
}

#[tauri::command]
async fn theme_save(
    theme: theme::ThemeConfig,
    state: State<'_, AppState>,
) -> Result<theme::ThemeConfig, String> {
    theme::save(&state.data_directory, theme)
}

#[tauri::command]
async fn settings_save(
    input: UpdateSettings,
    state: State<'_, AppState>,
) -> Result<SettingsView, String> {
    apply_settings_change(&state, SettingsChange::Form(input))
}

enum SettingsChange {
    Form(UpdateSettings),
    Import(transfer::PortableConfig),
}

fn apply_settings_change(state: &AppState, change: SettingsChange) -> Result<SettingsView, String> {
    let previous = state
        .settings
        .lock()
        .map_err(|e| e.to_string())?
        .config()
        .clone();
    let mut requested = previous.clone();
    match &change {
        SettingsChange::Form(input) => {
            requested.archive_enabled = input.archive_enabled;
            requested.archive_sources = input.archive_sources.clone();
            requested.codex_directory = input.codex_directory.trim().into();
            requested.harness_directory = input.harness_directory.trim().into();
        }
        SettingsChange::Import(input) => requested.archive_enabled = input.archive_enabled,
    }
    let baselines = archive::collect_activations(&previous, &requested)?;
    let activation = if baselines.is_empty() {
        None
    } else {
        Some((state.workspace_root()?.ok_or("请先打开记忆库")?, baselines))
    };
    let config = {
        let mut settings = state.settings.lock().map_err(|e| e.to_string())?;
        match change {
            SettingsChange::Form(input) => {
                settings.update(input)?;
            }
            SettingsChange::Import(input) => {
                let mut next = previous.clone();
                next.chat.base_url = input.chat.base_url;
                next.chat.model = input.chat.model;
                next.chat.provider = input.chat.provider;
                next.embedding.base_url = input.embedding.base_url;
                next.embedding.model = input.embedding.model;
                next.embedding.provider = input.embedding.provider;
                next.archive_enabled = input.archive_enabled;
                next.run_in_background = input.keep_in_tray;
                settings.apply_import(next)?;
            }
        }
        if let Some((root, baselines)) = activation {
            let enabled_at =
                chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
            state.with_workspace(&root, |_, pipeline| {
                for baseline in &baselines {
                    baseline.apply(pipeline, &enabled_at)?;
                }
                Ok(())
            })?;
            settings.set_archive_started_at(Some(enabled_at))?;
        }
        settings.view()?
    };
    if let Some(root) = state.workspace_root()? {
        state.with_workspace(&root, |vault, pipeline| {
            archive::assign_waiting_projects(vault, pipeline, &config)?;
            pipeline.sync_embeddings(
                vault,
                &archive::embedding_key(&config.embedding),
                archive::embedding_ready(&config.embedding),
            )
        })?;
    }
    settings_view(state)
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct TransferApplyResult {
    kind: transfer::TransferKind,
    added_memories: usize,
    existing_memories: usize,
    new_links: usize,
    invalid_links: usize,
    settings: Option<SettingsView>,
    theme: Option<theme::ThemeConfig>,
    workspace: Option<Workspace>,
}

#[tauri::command]
async fn transfer_export(
    kind: transfer::TransferKind,
    path: String,
    app: tauri::AppHandle,
) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let path = Path::new(&path);
        match kind {
            transfer::TransferKind::Memories => {
                let vault = state.vault.lock().map_err(|error| error.to_string())?;
                transfer::export_memories(path, vault.as_ref().ok_or("请先打开记忆库")?)
            }
            transfer::TransferKind::Config => {
                let settings = state.settings.lock().map_err(|error| error.to_string())?;
                let theme = theme::load(&state.data_directory)?;
                transfer::export_config(path, settings.config(), &theme)
            }
            transfer::TransferKind::Theme => {
                transfer::export_theme(path, &theme::load(&state.data_directory)?)
            }
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn theme_export(path: String, theme: theme::ThemeConfig) -> Result<String, String> {
    transfer::export_theme(Path::new(&path), &theme.validate()?)
}

#[tauri::command]
async fn theme_import(path: String) -> Result<theme::ThemeConfig, String> {
    transfer::read_theme(Path::new(&path))
}

#[tauri::command]
async fn transfer_preview(
    kind: transfer::TransferKind,
    path: String,
    app: tauri::AppHandle,
) -> Result<transfer::ImportPreview, String> {
    tokio::task::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let config = state
            .settings
            .lock()
            .map_err(|error| error.to_string())?
            .config()
            .clone();
        let theme = theme::load(&state.data_directory)?;
        let vault = state.vault.lock().map_err(|error| error.to_string())?;
        let mut transfers = state.transfers.lock().map_err(|error| error.to_string())?;
        transfers.preview(
            kind,
            Path::new(&path),
            vault.as_ref().ok_or("请先打开记忆库")?,
            &config,
            &theme,
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn transfer_discard(token: String, state: State<'_, AppState>) -> Result<(), String> {
    state
        .transfers
        .lock()
        .map_err(|error| error.to_string())?
        .discard(&token);
    Ok(())
}

#[tauri::command]
async fn transfer_apply(
    token: String,
    app: tauri::AppHandle,
) -> Result<TransferApplyResult, String> {
    tokio::task::spawn_blocking(move || apply_transfer(&app.state::<AppState>(), &token))
        .await
        .map_err(|e| e.to_string())?
}

fn apply_transfer(state: &AppState, token: &str) -> Result<TransferApplyResult, String> {
    let root = state.workspace_root()?.ok_or("请先打开记忆库")?;
    let prepared = state
        .transfers
        .lock()
        .map_err(|error| error.to_string())?
        .take(token, &root)?;
    let mut result = TransferApplyResult {
        kind: transfer::TransferKind::Memories,
        added_memories: 0,
        existing_memories: 0,
        new_links: 0,
        invalid_links: 0,
        settings: None,
        theme: None,
        workspace: None,
    };
    match prepared {
        transfer::PreparedImport::Memories(plan) => {
            let config = state
                .settings
                .lock()
                .map_err(|error| error.to_string())?
                .config()
                .clone();
            let (counts, workspace) = state.with_workspace(&root, |vault, pipeline| {
                let counts = plan.apply(vault)?;
                pipeline.sync_embeddings(
                    vault,
                    &archive::embedding_key(&config.embedding),
                    archive::embedding_ready(&config.embedding),
                )?;
                Ok((counts, vault.workspace()?))
            })?;
            result.added_memories = counts.added_memories;
            result.existing_memories = counts.existing_memories;
            result.new_links = counts.new_links;
            result.invalid_links = counts.invalid_links;
            result.workspace = Some(workspace);
        }
        transfer::PreparedImport::Config(config) => {
            result.kind = transfer::TransferKind::Config;
            let appearance = config.theme.clone();
            result.settings = Some(apply_settings_change(
                &state,
                SettingsChange::Import(config),
            )?);
            if let Some(theme) = appearance {
                theme::save_validated(&state.data_directory, &theme)?;
                result.theme = Some(theme);
            }
        }
        transfer::PreparedImport::Theme(theme) => {
            result.kind = transfer::TransferKind::Theme;
            theme::save_validated(&state.data_directory, &theme)?;
            result.theme = Some(theme);
        }
    }
    Ok(result)
}

#[tauri::command]
async fn api_test(
    service: ServiceKind,
    input: ServiceInput,
    state: State<'_, AppState>,
) -> Result<model_api::ConnectionTest, String> {
    let credentials = {
        state
            .settings
            .lock()
            .map_err(|e| e.to_string())?
            .test_credentials(service, input)?
    };
    let result = model_api::test_connection(&credentials, service).await;
    let usage = result.as_ref().ok().map(|result| model_api::ApiUsage { input_tokens: result.input_tokens, output_tokens: result.output_tokens, reported: result.usage_reported });
    if let Some(root) = state.workspace_root()? { state.with_workspace(&root, |_, pipeline| pipeline.record_test_usage("api", usage.as_ref()))?; }
    result
}

#[tauri::command]
async fn api_models(
    service: ServiceKind,
    base_url: String,
    api_key: Option<String>,
    state: State<'_, AppState>,
) -> Result<Vec<String>, String> {
    let credentials = state
        .settings
        .lock()
        .map_err(|e| e.to_string())?
        .models_credentials(service, &base_url, api_key)?;
    model_api::list_models(&credentials, service).await
}

#[tauri::command]
async fn archive_status(state: State<'_, AppState>) -> Result<ArchiveStatus, String> {
    let config = state
        .settings
        .lock()
        .map_err(|e| e.to_string())?
        .config()
        .clone();
    let error = state.last_error.lock().map_err(|e| e.to_string())?.clone();
    let pipeline = state.pipeline.lock().map_err(|e| e.to_string())?;
    let Some(pipeline) = pipeline.as_ref() else {
        return Ok(ArchiveStatus {
            enabled: config.archive_enabled,
            started_at: config.archive_started_at,
            ..ArchiveStatus::default()
        });
    };
    let started_at = archive::started_at(pipeline, &config)?;
    pipeline.status(
        config.archive_enabled,
        started_at,
        state.scanning.load(Ordering::Relaxed),
        error.or(pipeline.meta("scan_warning")?),
    )
}

#[tauri::command]
async fn archive_retry(state: State<'_, AppState>) -> Result<(), String> {
    if let Some(pipeline) = state.pipeline.lock().map_err(|e| e.to_string())?.as_ref() {
        pipeline.retry_failed()?;
    }
    *state.last_error.lock().map_err(|e| e.to_string())? = None;
    Ok(())
}

#[tauri::command]
async fn file_list(state: State<'_, AppState>) -> Result<Vec<FileView>, String> {
    let vault = state.vault.lock().map_err(|e| e.to_string())?;
    vault.as_ref().ok_or("请先打开记忆库")?.list_files()
}

#[tauri::command]
async fn file_change(
    id: String,
    revision: String,
    change: FileChange,
    state: State<'_, AppState>,
) -> Result<MemoryRecord, String> {
    let mut vault = state.vault.lock().map_err(|e| e.to_string())?;
    let mut record = vault
        .as_mut()
        .ok_or("请先打开记忆库")?
        .change_file(&id, &revision, change)?;
    if let Some(pipeline) = state.pipeline.lock().map_err(|e| e.to_string())?.as_ref() {
        pipeline.annotate(&mut record.summary)?;
    }
    Ok(record)
}

#[tauri::command]
async fn file_open(
    file_id: String,
    version_id: Option<String>,
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let path = {
        let vault = state.vault.lock().map_err(|e| e.to_string())?;
        vault
            .as_ref()
            .ok_or("请先打开记忆库")?
            .file_path(&file_id, version_id.as_deref())?
    };
    app.opener()
        .open_path(path.display().to_string(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn memory_open_file(
    id: String,
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let vault = state.vault.lock().map_err(|e| e.to_string())?;
    let memory = vault.as_ref().ok_or("请先打开记忆库")?.read(&id)?;
    app.opener()
        .open_path(memory.summary.path, None::<&str>)
        .map_err(|e| e.to_string())
}

#[derive(serde::Serialize, serde::Deserialize)]
struct SavedWorkspace {
    root: PathBuf,
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .app_name(if cfg!(debug_assertions) {
                    "KnowTrace Dev"
                } else {
                    "KnowTrace"
                })
                .build(),
        )
        .setup(|app| {
            let data_dir = config::application_data_dir()?;
            #[cfg(debug_assertions)]
            if let Some(window)=app.get_webview_window("main"){
                use tauri::Listener;
                window.set_title(&format!("知迹 · KnowTrace {} 开发版",env!("CARGO_PKG_VERSION")))?;
                app.listen("knowtrace-ready",move |event|{
                    eprintln!("KnowTrace dev ready. Visible={:?} {}",window.is_visible(),event.payload());
                });
            }
            fs::create_dir_all(&data_dir)?;
            let settings = SettingsStore::load(&data_dir, codex::default_codex_directory()).unwrap_or_else(|error|SettingsStore::disabled(&data_dir,error));
            if let Err(error)=ProjectStore::open(&data_dir){eprintln!("项目中心不可用 {error}");}
            let old=fs::read(data_dir.join("workspace.json")).ok().and_then(|v|serde_json::from_slice::<SavedWorkspace>(&v).ok()).map(|s|s.root).unwrap_or_else(||data_dir.join("memories"));
            if let Err(error)=projects::migration::discover(&data_dir,&old){eprintln!("旧任务核对：{error}");}
            let mcp_runtime = mcp_http::HttpRuntime::default();
            let _ = tauri::async_runtime::block_on(mcp_runtime.start(&data_dir));
            app.manage(mcp_runtime);
            app.manage(Mutex::new(codex::access::History::default()));
            app.manage(update::Runtime::default());
            let usage=usage::Runtime::new(&data_dir);
            let usage_ready=usage.is_ok();
            app.manage(usage.unwrap_or_else(|e|usage::Runtime::unavailable(&data_dir,e)));
            app.manage(AppState {
                vault: Mutex::new(None),
                settings_path: data_dir.join("workspace.json"),
                settings: Mutex::new(settings),
                pipeline: Mutex::new(None),
                recovered_roots: Mutex::new(BTreeSet::new()),
                scanning: AtomicBool::new(false),
                last_error: Mutex::new(None),
                search: Mutex::new(None),
                data_directory: data_dir.clone(),
                transfers: Mutex::new(transfer::TransferState::default()),
                workspace_transition: tokio::sync::RwLock::new(()),
            });
            let open = tauri::menu::MenuItem::with_id(app, "open", "打开知迹", true, None::<&str>)?;
            let quit = tauri::menu::MenuItem::with_id(app, "quit", "完全退出", true, None::<&str>)?;
            let menu = tauri::menu::Menu::with_items(app, &[&open, &quit])?;
            tauri::tray::TrayIconBuilder::new()
                .icon(app.default_window_icon().unwrap().clone())
                .tooltip("知迹 · KnowTrace · 本地记忆归档")
                .menu(&menu)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "open" => {
                        if let Some(window) = app.get_webview_window("main") {
                            let _ = window.show();
                            let _ = window.unminimize();
                            let _ = window.set_focus();
                        }
                    }
                    "quit" => app.exit(0),
                    _ => {}
                })
                .build(app)?;
            archive::start(app.handle());
            if usage_ready && !(cfg!(debug_assertions) && std::env::var_os("KNOWTRACE_DEV_SKIP_USAGE").is_some()){usage::start(app.handle());}
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            codex_cli_scan, codex_cli_inspect, codex_cli_models, codex_cli_test, write_mcp_rules, check_mcp_rules,
            minimax_cli_scan, minimax_cli_inspect, minimax_cli_models, minimax_cli_test,
            gemini_cli_scan, gemini_cli_inspect, gemini_cli_models, gemini_cli_test,
            antigravity_cli_scan, antigravity_cli_inspect, antigravity_cli_models, antigravity_cli_test,
            mcp_config_preview, mcp_config_apply, gemini_desktop_mcp_command, gemini_desktop_export_launcher,
            topics::topic_list, topics::topic_read, topics::topic_save, topics::topic_member_read, topics::topic_task_prepare, topics::topic_batch, topics::topic_task_list, topics::topic_task_claim, topics::topic_task_submit, topics::topic_task_apply, topics::topic_context, topics::topic_draft_list, topics::topic_draft_apply,
            usage::usage_scan,
            usage::usage_overview,
            usage::usage_sessions,
            usage::usage_detail,
            usage::usage_preferences_save,
            usage::usage_prices_get,
            usage::usage_prices_save,
            usage::usage_issues,
            usage::usage_open_source,
            usage::usage_export,
            update::app_update_check,
            update::app_update_download,
            update::app_update_open,
            workspace_open,
            workspace_migrate,
            workspace_refresh,
            repository_add,
            project_save,
            project_list,
            project_tasks,
            save_project_task,
            project_backup, project_review, project_access, project_migration, project_decision, project_register, project_revise, workspace_configured,
            repository_link_checkout,
            repository_update,
            repository_delete,
            memory_search,
            memory_graph,
            semantic_search,
            mcp_info,
            mcp_http_status,
            mcp_http_start,
            mcp_http_stop,
            codex::access::memory_access_history,
            memory_read,
            memory_save,
            memory_adopt_suggestion,
            memory_change_state,
            memory_reconcile_preview,
            memory_reconcile_apply,
            memory_open_file,
            file_list,
            file_change,
            file_open,
            settings_get,
            settings_save,
            theme_get,
            theme_save,
            theme_export,
            theme_import,
            transfer_export,
            transfer_preview,
            transfer_apply,
            transfer_discard,
            api_test,
            api_models,
            archive_status,
            archive_retry
        ])
        .run(tauri::generate_context!())
        .expect("无法启动知迹 KnowTrace");
}
