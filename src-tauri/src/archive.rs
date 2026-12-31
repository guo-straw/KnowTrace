use crate::{
    codex::{self, CodexTurn, RolloutCursor},
    config::{AppConfig, ServiceConfig, ServiceCredentials, ServiceKind, ServiceProvider},
    harness, external_sessions,
    model_api::{self, ArchiveTopic},
    pipeline::{EmbeddingJob, Pipeline},
    AppState,
};
use chrono::Utc;

#[cfg(test)]
mod tests;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::Ordering,
    time::Duration,
};
use tauri::{AppHandle, Manager};

struct ChatJob {
    root: PathBuf,
    turn: CodexTurn,
    topics: Vec<ArchiveTopic>,
    chat_ready: bool,
    cli_backend: bool,
    cli_provider: String,
    credentials: Result<ServiceCredentials, String>,
    cli: Option<(String, String)>,
    embedding_key: String,
    embedding_ready: bool,
}

trait WorkspaceAccess {
    fn with_workspace<T>(
        &self,
        root: &Path,
        work: impl FnOnce(&mut crate::storage::Vault, &mut Pipeline) -> Result<T, String>,
    ) -> Result<T, String>;
}

impl WorkspaceAccess for AppState {
    fn with_workspace<T>(
        &self,
        root: &Path,
        work: impl FnOnce(&mut crate::storage::Vault, &mut Pipeline) -> Result<T, String>,
    ) -> Result<T, String> {
        AppState::with_workspace(self, root, work)
    }
}

fn service_ready(service: &ServiceConfig) -> bool {
    let builtin = matches!(service.provider, Some(ServiceProvider::Openai | ServiceProvider::Deepseek | ServiceProvider::Minimax | ServiceProvider::Aihubmix))
        || matches!(url::Url::parse(&service.base_url).ok().and_then(|url| url.host_str().map(str::to_string)).as_deref(),
            Some("api.openai.com" | "api.deepseek.com" | "aihubmix.com" | "api.minimax.cn" | "api.minimax.io" | "api.minimaxi.com"));
    service.has_api_key || !builtin
}

pub fn chat_ready(service: &ServiceConfig) -> bool {
    service_ready(service)
}

pub fn embedding_ready(service: &ServiceConfig) -> bool {
    service_ready(service)
}

pub fn embedding_key(service: &ServiceConfig) -> String {
    crate::config::service_fingerprint(&service.base_url, &service.model)
}

pub enum SourceBaseline {
    Codex(String, Vec<(PathBuf, RolloutCursor)>),
    Harness(String, Vec<(PathBuf, harness::Cursor)>),
    External(&'static str),
}

impl SourceBaseline {
    pub fn apply(&self, pipeline: &mut Pipeline, enabled_at: &str) -> Result<(), String> {
        match self {
            Self::Codex(directory, cursors) => pipeline.baseline(directory, enabled_at, cursors),
            Self::External(source) => pipeline.set_meta(&external_sessions::source_key(source), enabled_at),
            Self::Harness(directory, cursors) => {
                pipeline.baseline_harness(directory, enabled_at, cursors)
            }
        }
    }
}

pub fn collect_activations(
    previous: &AppConfig,
    next: &AppConfig,
) -> Result<Vec<SourceBaseline>, String> {
    let mut baselines = Vec::new();
    let reset_codex = next.archives_codex_logs()
        && (!previous.archives_codex_logs() || previous.codex_directory != next.codex_directory);
    if reset_codex {
        baselines.push(SourceBaseline::Codex(
            next.codex_directory.clone(),
            collect_baseline(&next.codex_directory)?,
        ));
    }
    for source in ["codex-cli", "codex-app"] {
        if !reset_codex && next.archives(source) && !previous.archives(source) {
            baselines.push(SourceBaseline::External(source));
        }
    }
    let harness_directory = harness::root_directory(Path::new(&next.harness_directory))
        .display()
        .to_string();
    let previous_harness = harness::root_directory(Path::new(&previous.harness_directory));
    if next.archives("harness")
        && (!previous.archives("harness") || previous_harness != Path::new(&harness_directory))
    {
        baselines.push(SourceBaseline::Harness(
            harness_directory.clone(),
            collect_harness_baseline(&harness_directory)?,
        ));
    }
    for (source, _) in external_sessions::SOURCES {
        if next.archives(source) && !previous.archives(source) {
            baselines.push(SourceBaseline::External(source));
        }
    }
    Ok(baselines)
}

pub fn started_at(pipeline: &Pipeline, config: &AppConfig) -> Result<Option<String>, String> {
    let mut times = Vec::new();
    for (source, key) in [("codex", "enabled_at"), ("codex-cli", "codex-cli_enabled_at"), ("codex-app", "codex-app_enabled_at"), ("harness", "harness_enabled_at")] {
        if config
            .archive_sources
            .iter()
            .any(|selected| selected == source)
        {
            let time = pipeline.meta(key)?;
            let time = if matches!(source, "codex-cli" | "codex-app") { time.max(pipeline.meta("enabled_at")?) } else { time };
            if let Some(time) = time {
                times.push(time);
            }
        }
    }
    for (source, _) in external_sessions::SOURCES {
        if config.archive_sources.iter().any(|selected| selected == source) {
            times.extend(pipeline.meta(&external_sessions::source_key(source))?);
        }
    }
    Ok(times.into_iter().min())
}

pub fn initialize_baseline(
    state: &AppState,
    root: &Path,
    directory: &str,
) -> Result<String, String> {
    let cursors = collect_baseline(directory)?;
    let enabled_at = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    state.with_workspace(root, |_, pipeline| {
        pipeline.baseline(directory, &enabled_at, &cursors)
    })?;
    Ok(enabled_at)
}

pub fn collect_baseline(directory: &str) -> Result<Vec<(PathBuf, RolloutCursor)>, String> {
    codex::list_rollouts(Path::new(directory))?
        .iter()
        .map(|path| Ok((path.clone(), codex::snapshot_rollout(path)?)))
        .collect()
}

fn collect_harness_baseline(directory: &str) -> Result<Vec<(PathBuf, harness::Cursor)>, String> {
    harness::list_sessions(Path::new(directory))?
        .iter()
        .map(|path| Ok((path.clone(), harness::snapshot_session(path)?)))
        .collect()
}
pub fn start(app: &AppHandle) {
    let chat_app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            let prepared = {
                let handle = chat_app.clone();
                tauri::async_runtime::spawn_blocking(move || prepare_chat(&handle)).await
            };
            match prepared {
                Ok(Ok(Some(job))) => {
                    let cli_extract: fn(&str, &str, &str) -> Result<crate::codex_cli::CliExtraction, crate::codex_cli::CliError> = match job.cli_provider.as_str() {
                        "geminiCli" => crate::gemini_cli::extract,
                        "antigravityCli" => crate::antigravity_cli::extract,
                        "minimaxCli" => crate::minimax_cli::extract,
                        _ => crate::codex_cli::extract,
                    };
                    if let Err(error) = execute_chat_job_with(
                        &*chat_app.state::<AppState>(),
                        job,
                        cli_extract,
                    )
                    .await
                    {
                        set_error(&chat_app.state::<AppState>(), error);
                    }
                }
                Ok(Err(error)) => set_error(&chat_app.state::<AppState>(), error),
                Err(error) => set_error(&chat_app.state::<AppState>(), error.to_string()),
                Ok(Ok(None)) => {}
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    });

    let embedding_app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            let prepared = prepare_embedding(&embedding_app);
            match prepared {
                Ok(Some((root, job, credentials))) => {
                    let state = embedding_app.state::<AppState>();
                    if let Err(error) = state.with_workspace(&root, |_, pipeline| pipeline.record_memory_embedding_request(&job)) {
                        set_error(&state, error);
                        continue;
                    }
                    let result = model_api::embed(&credentials, &job.content).await;
                    let state = embedding_app.state::<AppState>();
                    if let Err(error) = state.with_workspace(&root, |_, pipeline| {
                        pipeline.embedding_complete(&job, result)
                    }) {
                        set_error(&state, error);
                    }
                }
                Err(error) => set_error(&embedding_app.state::<AppState>(), error),
                Ok(None) => {}
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    });
}

async fn execute_chat_job_with<W, F>(
    workspace: &W,
    job: ChatJob,
    cli_extract: F,
) -> Result<(), String>
where
    W: WorkspaceAccess,
    F: FnOnce(&str, &str, &str) -> Result<crate::codex_cli::CliExtraction, crate::codex_cli::CliError>
        + Send
        + 'static,
{
    let ChatJob {
        root,
        turn,
        topics,
        chat_ready,
        cli_backend,
        cli_provider: _,
        credentials,
        cli,
        embedding_key,
        embedding_ready,
    } = job;
    let permitted=|| workspace.with_workspace(&root,|vault,pipeline|pipeline.check_archive(vault,&turn));
    if !permitted()?{return Ok(())}
    let mut cli_success = None;
    let mut cli_error = None;
    let cli_attempted = cli.is_some();
    if let Some((path, model)) = cli {
        let (prompt, truncated) = model_api::extraction_prompt(&turn, &topics);
        let cli_turn = turn.clone();
        let cli_topics = topics.clone();
        let result = tokio::task::spawn_blocking(move || {
            match cli_extract(&path, &model, &prompt) {
                Ok(result) => (
                    model_api::parse_extraction(&result.content, &cli_turn, &cli_topics),
                    result.usage,
                ),
                Err(error) => (Err(error.message), error.usage),
            }
        })
        .await;
        let (result, usage) = result.unwrap_or_else(|error| (Err(error.to_string()), None));
        workspace.with_workspace(&root, |_, pipeline| {
            pipeline.record_cli_usage(&turn.source_id, usage.as_ref())
        })?;
        if let Err(error) = &result { cli_error = Some(error.clone()); }
        if let Ok(memories) = result {
            cli_success = Some(model_api::ChatExtraction {
                memories,
                usage: model_api::ApiUsage::default(),
                latency_ms: 0,
                input_truncated: truncated,
            });
        }
    }
    let from_cli = cli_success.is_some();
    let result = if let Some(extraction) = cli_success {
        Ok(extraction)
    } else {
        if !chat_ready {
            return workspace.with_workspace(&root, |_, pipeline| {
                let reason = cli_error.as_deref().map(|error| format!("CLI 归档失败：{error}；未配置聊天 API 密钥")).unwrap_or_else(|| "未配置聊天 API 密钥".into());
                pipeline.turn_failed(&turn.source_id, &reason)
            });
        }
        match credentials {
            Ok(credentials) => {
                if !permitted()?{return Ok(())}
                workspace.with_workspace(&root, |_, pipeline| {
                    if cli_attempted {
                        pipeline.mark_extracting(&turn.source_id)?;
                    }
                    pipeline.record_chat_request(&turn.source_id)?;
                    if cli_backend { pipeline.set_meta(&format!("cli_fallback:{}", turn.source_id), "1")?; }
                    Ok(())
                })?;
                model_api::chat_extract(&credentials, &turn, &topics).await
            }
            Err(error) => {
                return workspace.with_workspace(&root, |_, pipeline| {
                    let reason = cli_error.as_deref().map(|cli| format!("CLI 归档失败：{cli}；备用 API 不可用：{error}")).unwrap_or(error);
                    pipeline.turn_failed(&turn.source_id, &reason)
                });
            }
        }
    };
    workspace.with_workspace(&root, |vault, pipeline| {
        if !pipeline.check_archive(vault,&turn)?{return Ok(())}
        match result {
            Ok(extraction) => {
                pipeline.extraction_complete_from(
                    &turn.source_id,
                    &extraction,
                    if from_cli { "cli" } else { "api" },
                )?;
                if pipeline.materialize(vault)? {
                    pipeline.sync_embeddings(vault, &embedding_key, embedding_ready)?;
                }
            }
            Err(error) => pipeline.extraction_rejected(&turn.source_id, &error)?,
        }
        Ok(())
    })
}

fn prepare_chat_from(
    root: &Path,
    config: &AppConfig,
    credentials: Result<ServiceCredentials, String>,
    vault: &mut crate::storage::Vault,
    pipeline: &mut Pipeline,
) -> Result<Option<ChatJob>, String> {
    assign_waiting_projects(vault, pipeline, config)?;
    if pipeline.materialize(vault)? {
        pipeline.sync_embeddings(
            vault,
            &embedding_key(&config.embedding),
            embedding_ready(&config.embedding),
        )?;
    }
    let Some(turn) = pipeline.next_turn_for_sources(&config.archive_sources)? else {
        return Ok(None);
    };
    if !pipeline.check_archive(vault,&turn)?{return Ok(None)}
    let topics = match pipeline.archive_topics(&turn) {
        Ok(topics) => topics,
        Err(error) => {
            pipeline.turn_failed(&turn.source_id, &error)?;
            return Err(error);
        }
    };
    let cli_backend = config.chat_backend != "api";
    let (path, model) = match config.chat_backend.as_str() {
        "minimaxCli" => (&config.minimax_cli.path, &config.minimax_cli.model),
        "geminiCli" => (&config.gemini_cli.path, &config.gemini_cli.model),
        "antigravityCli" => (&config.antigravity_cli.path, &config.antigravity_cli.model),
        _ => (&config.codex_cli_path, &config.codex_cli_model),
    };
    let cli = (cli_backend && !path.trim().is_empty()).then(|| (path.clone(), model.clone()));
    let ready = chat_ready(&config.chat);
    if cli.is_some() {
        pipeline.mark_cli_extracting(&turn.source_id)?;
    } else {
        if !ready {
            pipeline.turn_failed(&turn.source_id, "未配置聊天 API 密钥")?;
            return Ok(None);
        }
        if let Err(error) = &credentials {
            pipeline.turn_failed(&turn.source_id, error)?;
            return Ok(None);
        }
        pipeline.mark_extracting(&turn.source_id)?;
    }
    Ok(Some(ChatJob {
        root: root.to_path_buf(),
        turn,
        topics,
        chat_ready: ready,
        cli_backend,
        cli_provider: config.chat_backend.clone(),
        credentials,
        cli,
        embedding_key: embedding_key(&config.embedding),
        embedding_ready: embedding_ready(&config.embedding),
    }))
}

fn prepare_chat(app: &AppHandle) -> Result<Option<ChatJob>, String> {
    let state = app.state::<AppState>();
    let Ok(_workspace) = state.workspace_transition.try_read() else {
        return Ok(None);
    };
    let config = state
        .settings
        .lock()
        .map_err(|e| e.to_string())?
        .config()
        .clone();
    let Some(root) = state.workspace_root()? else {
        return Ok(None);
    };
    if let Err(error) = state.with_workspace(&root, |vault, pipeline| {
        if vault.has_active_topic_claims()? { scan_claims(vault, pipeline, &config)?; }
        Ok(())
    }) { set_error(&state, error); }
    if !config.archive_enabled {
        return Ok(None);
    }
    state.scanning.store(true, Ordering::Relaxed);
    let scanned = scan(&state, &root, &config);
    state.scanning.store(false, Ordering::Relaxed);
    if let Ok(mut error) = state.last_error.lock() {
        *error = if scanned.is_empty() {
            None
        } else {
            Some(scanned.join("；"))
        };
    }
    let credentials = state
        .settings
        .lock()
        .map_err(|e| e.to_string())?
        .credentials(ServiceKind::Chat);
    state.with_workspace(&root, |vault, pipeline| {
        prepare_chat_from(&root, &config, credentials, vault, pipeline)
    })
}

fn scan_claims(vault: &mut crate::storage::Vault, pipeline: &Pipeline, config: &AppConfig) -> Result<(), String> {
    let mut errors = Vec::new();
    let codex_cursors = pipeline.claim_codex_cursors()?;
    let harness_cursors = pipeline.claim_harness_cursors()?;
    let codex_root = Path::new(&config.codex_directory);
    if codex_root.exists() {
        for path in codex::list_rollouts(codex_root)? {
            let cursor = codex_cursors.get(&path).cloned().unwrap_or_default();
            let batch = match codex::read_rollout(&path, &cursor, "2000-01-01T00:00:00Z") {
                Ok(batch) => batch,
                Err(error) => { errors.push(error); continue; }
            };
            vault.release_topic_tasks_for_receipts(&batch.ended_claims)?;
            pipeline.save_claim_cursor(false, &path, &batch.cursor)?;
            if !vault.has_active_topic_claims()? { return Ok(()); }
        }
    }
    let harness_root = harness::root_directory(Path::new(&config.harness_directory));
    if harness_root.exists() {
        for path in harness::list_sessions(&harness_root)? {
            let cursor = harness_cursors.get(&path).cloned().unwrap_or_default();
            let batch = match harness::read_turns(&path, &cursor, "2000-01-01T00:00:00Z") {
                Ok(batch) => batch,
                Err(error) => { errors.push(error); continue; }
            };
            vault.release_topic_tasks_for_receipts(&batch.ended_claims)?;
            pipeline.save_claim_cursor(true, &path, &batch.cursor)?;
            if !vault.has_active_topic_claims()? { return Ok(()); }
        }
    }
    if errors.is_empty() { Ok(()) } else { Err(errors.join("；")) }
}

fn scan(state: &AppState, root: &Path, config: &AppConfig) -> Vec<String> {
    let mut errors = Vec::new();
    if config.archives_codex_logs() {
        if let Err(error) = scan_codex(state, root, config) {
            errors.push(format!("Codex：{error}"));
        }
    }
    if config.archives("harness") {
        if let Err(error) = scan_harness(state, root, config) {
            errors.push(format!("DeepSeek Harness：{error}"));
        }
    }
    for (source, label) in external_sessions::SOURCES {
        if config.archives(source) {
            if let Err(error) = scan_external(state, root, config, source) {
                errors.push(format!("{label}：{error}"));
            }
        }
    }
    errors
}

fn scan_external(
    state: &AppState,
    root: &Path,
    config: &AppConfig,
    source: &str,
) -> Result<(), String> {
    let key = external_sessions::source_key(source);
    let cursor = format!("{source}_scan_cursor");
    let (enabled_at, last_scan) = state.with_workspace(root, |_, pipeline| {
        if let Some(time) = pipeline.meta(&key)? {
            return Ok((time, pipeline.meta(&cursor)?));
        }
        let time = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        pipeline.set_meta(&key, &time)?;
        Ok((time, None))
    })?;
    let since = enabled_at
        .parse()
        .map_err(|error: chrono::ParseError| error.to_string())?;
    let last_scan = last_scan
        .and_then(|time| time.parse::<chrono::DateTime<Utc>>().ok())
        .unwrap_or(since)
        .max(since);
    let scan_until = Utc::now() - chrono::Duration::seconds(2);
    if scan_until <= last_scan {
        return Ok(());
    }
    let mut turns = external_sessions::read(source, since, (last_scan-chrono::Duration::seconds(5)).max(since), scan_until)?;
    state.with_workspace(root, |vault, pipeline| {
        let originals = turns.clone();
        let track = route_authorized(vault,pipeline,&mut turns,config,&enabled_at)?;
        if pipeline.meta(&key)?.as_deref() == Some(enabled_at.as_str()) {
            if !turns.is_empty() {
                pipeline.ingest_external(&turns, track.then_some(originals.as_slice()))?;
            }
            pipeline.set_meta(
                &cursor,
                &scan_until.to_rfc3339_opts(chrono::SecondsFormat::Nanos, true),
            )?;
        }
        Ok(())
    })
}

fn scan_codex(state: &AppState, root: &Path, config: &AppConfig) -> Result<(), String> {
    let initialized = state.with_workspace(root, |_, pipeline| {
        Ok(pipeline.meta("codex_directory")?.as_deref() == Some(&config.codex_directory))
    })?;
    if !initialized {
        initialize_baseline(state, root, &config.codex_directory)?;
    }
    let (enabled_at, cli_enabled_at, app_enabled_at, cursors) =
        state.with_workspace(root, |_, pipeline| {
            Ok((
                pipeline.meta("enabled_at")?.ok_or("归档起点尚未建立")?,
                pipeline.meta("codex-cli_enabled_at")?,
                pipeline.meta("codex-app_enabled_at")?,
                pipeline.cursors()?,
            ))
        })?;
    for path in codex::list_rollouts(Path::new(&config.codex_directory))? {
        let cursor = cursors
            .get(&path)
            .cloned()
            .unwrap_or_else(RolloutCursor::default);
        if fs::metadata(&path).map_err(|e| e.to_string())?.len() == cursor.offset {
            continue;
        }
        let mut batch = codex::read_rollout(&path, &cursor, &enabled_at)?;
        batch.turns.retain(|turn| {
            let surface = turn.codex_surface.unwrap_or(codex::CodexSurface::Unknown);
            let surface_cutoff = match surface {
                codex::CodexSurface::Cli => cli_enabled_at.as_deref(),
                codex::CodexSurface::App => app_enabled_at.as_deref(),
                codex::CodexSurface::Unknown => None,
            };
            config.archives(surface.source())
                && surface_cutoff.is_none_or(|cutoff| starts_after(turn,cutoff))
        });
        let originals = batch.turns.clone();
        state.with_workspace(root, |vault, pipeline| {
            if pipeline.meta("enabled_at")?.as_deref() != Some(&enabled_at) {
                return Ok(());
            }
            vault.release_topic_tasks_for_receipts(&batch.ended_claims)?;
            if route_authorized(vault,pipeline,&mut batch.turns,config,&enabled_at)? {
                pipeline.ingest_folder(false, &path, &batch.cursor, &batch.turns, &originals)?;
            } else {
                pipeline.ingest(&path, &batch.cursor, &batch.turns)?;
            }
            if let Some(warning) = batch.warnings.last() {
                pipeline.set_meta("scan_warning", warning)?;
            }
            Ok(())
        })?;
    }
    Ok(())
}

fn scan_harness(state: &AppState, root: &Path, config: &AppConfig) -> Result<(), String> {
    let directory = harness::root_directory(Path::new(&config.harness_directory))
        .display()
        .to_string();
    let initialized = state.with_workspace(root, |_, pipeline| {
        Ok(pipeline.meta("harness_directory")?.as_deref() == Some(&directory))
    })?;
    if !initialized {
        let baseline =
            SourceBaseline::Harness(directory.clone(), collect_harness_baseline(&directory)?);
        let enabled_at = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        state.with_workspace(root, |_, pipeline| baseline.apply(pipeline, &enabled_at))?;
    }
    let (enabled_at, cursors) = state.with_workspace(root, |_, pipeline| {
        Ok((
            pipeline
                .meta("harness_enabled_at")?
                .ok_or("Harness 归档起点尚未建立")?,
            pipeline.harness_cursors()?,
        ))
    })?;
    let mut errors = Vec::new();
    for path in harness::list_sessions(Path::new(&directory))? {
        let cursor = cursors.get(&path).cloned().unwrap_or_default();
        match harness::read_turns(&path, &cursor, &enabled_at) {
            Ok(mut batch) => {
                let originals = batch.turns.clone();
                state.with_workspace(root, |vault, pipeline| {
                    if pipeline.meta("harness_enabled_at")?.as_deref() != Some(&enabled_at) {
                        return Ok(());
                    }
                    vault.release_topic_tasks_for_receipts(&batch.ended_claims)?;
                    if route_authorized(vault,pipeline,&mut batch.turns,config,&enabled_at)? {
                        pipeline.ingest_folder(
                            true,
                            &path,
                            &batch.cursor,
                            &batch.turns,
                            &originals,
                        )?;
                    } else {
                        pipeline.ingest_harness(&path, &batch.cursor, &batch.turns)?;
                    }
                    if let Some(warning) = batch.warnings.last() {
                        pipeline.set_meta("scan_warning", warning)?;
                    }
                    Ok(())
                })?
            }
            Err(error) => errors.push(format!("{}：{error}", path.display())),
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("；"))
    }
}

fn starts_after(turn:&CodexTurn,cutoff:&str)->bool{
   let parse=|s:&str|s.parse::<chrono::DateTime<Utc>>().ok();
   turn.started_at.as_deref().and_then(parse).zip(parse(cutoff)).is_some_and(|(a,b)|a>=b)
}

fn route_authorized(vault:&crate::storage::Vault,pipeline:&Pipeline,turns:&mut Vec<CodexTurn>,config:&AppConfig,enabled:&str)->Result<bool,String>{
    if vault.project_directory.is_none(){return route_turns(vault,turns,config)}
    let mut allowed=Vec::new();
    for mut turn in turns.drain(..){
        if !starts_after(&turn,enabled){continue}
        if let Some(project)=vault.archive_project(&turn,pipeline)?{
            vault.route_project_turn(&project,&mut turn);
            if !turn.repositories().is_empty(){allowed.push(turn)}
        }
    }
    *turns=allowed;
    Ok(false)
}

fn route_turns(
    vault: &crate::storage::Vault,
    turns: &mut [CodexTurn],
    config: &AppConfig,
) -> Result<bool, String> {
    let projects = vault.projects()?;
    for turn in turns {
        if let Some(project) = crate::storage::Project::matching(&projects, Path::new(&turn.cwd)) {
            vault.route_project_turn(project, turn);
        } else {
            apply_repository_mode(std::slice::from_mut(turn), config);
        }
    }
    Ok(!projects.is_empty() || config.repository_mode == "folder")
}

pub(crate) fn assign_waiting_projects(
    vault: &crate::storage::Vault,
    pipeline: &mut Pipeline,
    config: &AppConfig,
) -> Result<(), String> {
    if vault.project_directory.is_some(){return Ok(())}
    let projects = vault.projects()?;
    if projects.is_empty() {
        return assign_waiting_folders(pipeline, config);
    }
    for mut turn in pipeline.unassigned_turns()? {
        if let Some(project) = crate::storage::Project::matching(&projects, Path::new(&turn.cwd)) {
            vault.route_project_turn(project, &mut turn);
            pipeline.assign_folder_turn(&turn)?;
        }
    }
    Ok(())
}

pub(crate) fn assign_waiting_folders(pipeline: &mut Pipeline, config: &AppConfig) -> Result<(), String> {
    if config.repository_mode != "folder" { return Ok(()); }
    for mut turn in pipeline.unassigned_turns()? {
        apply_repository_mode(std::slice::from_mut(&mut turn), config);
        pipeline.assign_folder_turn(&turn)?;
    }
    Ok(())
}

fn apply_repository_mode(turns: &mut [CodexTurn], config: &AppConfig) {
    if config.repository_mode != "folder" { return; }
    for turn in turns {
        let mut paths = turn.produced_files.clone();
        crate::code_context::collect_paths(&turn.user_text, &turn.cwd, &mut paths);
        crate::code_context::collect_paths(&turn.assistant_text, &turn.cwd, &mut paths);
        for repository in &turn.code_repositories {
            for file in &repository.files { paths.insert(Path::new(&repository.root).join(file)); }
        }
        let Some(repository) = crate::git::folder_repository(Path::new(&turn.cwd), &config.repository_roots) else {
            turn.repository_remote = None;
            turn.code_repositories.clear();
            continue;
        };
        turn.repository_name = repository.name.clone();
        let mut repositories = vec![repository];
        for path in paths {
            if let Some(mut repository) = crate::git::folder_repository(&path, &config.repository_roots) {
                let relative = path.strip_prefix(&repository.root).ok().map(|path| path.to_string_lossy().into_owned());
                if let Some(existing) = repositories.iter_mut().find(|existing| existing.id == repository.id) {
                    if let Some(relative) = relative { if !existing.files.contains(&relative) { existing.files.push(relative); } }
                } else {
                    if let Some(relative) = relative { repository.files.push(relative); }
                    repositories.push(repository);
                }
            }
        }
        turn.repository_remote = None;
        turn.code_repositories = repositories;
    }
}

fn prepare_embedding(
    app: &AppHandle,
) -> Result<Option<(PathBuf, EmbeddingJob, ServiceCredentials)>, String> {
    let state = app.state::<AppState>();
    let Ok(_workspace) = state.workspace_transition.try_read() else {
        return Ok(None);
    };
    let config = state
        .settings
        .lock()
        .map_err(|e| e.to_string())?
        .config()
        .clone();
    if !embedding_ready(&config.embedding) {
        return Ok(None);
    }
    let Some(root) = state.workspace_root()? else {
        return Ok(None);
    };
    let job = state.with_workspace(&root, |_, pipeline| pipeline.next_embedding())?;
    let Some(job) = job else {
        return Ok(None);
    };
    let credentials = match state
        .settings
        .lock()
        .map_err(|e| e.to_string())?
        .credentials(ServiceKind::Embedding)
    {
        Ok(credentials) => credentials,
        Err(error) => {
            state.with_workspace(&root, |_, pipeline| {
                pipeline.embedding_configuration_failed(&job.service_key, &error)
            })?;
            return Err(error);
        }
    };
    Ok(Some((root, job, credentials)))
}

fn set_error(state: &AppState, message: String) {
    if let Ok(mut error) = state.last_error.lock() {
        *error = Some(message);
    }
}
