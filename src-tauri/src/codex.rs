use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

pub(crate) mod access;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CodexSurface { Cli, App, Unknown }

impl CodexSurface {
    pub fn source(self) -> &'static str {
        match self { Self::Cli => "codex-cli", Self::App => "codex-app", Self::Unknown => "codex" }
    }

    pub fn from_metadata(meta: &Value) -> Self {
        match (meta["originator"].as_str(), meta["source"].as_str()) {
            (Some("Codex Desktop" | "codex-desktop"), _) => Self::App,
            (Some("codex-tui" | "codex-exec" | "codex_cli_rs" | "codex-cli"), _) | (_, Some("cli" | "exec")) => Self::Cli,
            _ => Self::Unknown,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexTurn {
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub started_at:Option<String>,
    pub source_id: String,
    pub session_id: String,
    pub turn_id: String,
    pub completed_at: String,
    pub cwd: String,
    pub repository_remote: Option<String>,
    pub repository_name: String,
    pub user_text: String,
    pub assistant_text: String,
    pub session_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex_surface: Option<CodexSurface>,
    #[serde(default)]
    pub submission_receipt: Option<String>,
    #[serde(default)]
    pub claim_receipts: Vec<String>,
    #[serde(default)]
    pub code_repositories: Vec<crate::code_context::CodeRepository>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub produced_files: BTreeSet<PathBuf>,
}

impl CodexTurn {
    pub fn file_candidates(&self) -> Vec<String> {
        let mut paths = self.produced_files.clone();
        for text in [&self.user_text, &self.assistant_text] {
            crate::code_context::collect_paths(text, &self.cwd, &mut paths);
        }
        paths
            .into_iter()
            .filter(|path| path.is_absolute() && path.is_file())
            .filter_map(|path| path.canonicalize().ok())
            .map(|path| path.display().to_string())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    pub fn repositories(&self) -> Vec<crate::code_context::CodeRepository> {
        let mut repositories = self.code_repositories.clone();
        if let Some(remote) = self
            .repository_remote
            .as_deref()
            .and_then(|remote| crate::storage::normalize_remote(remote).ok())
        {
            let id = crate::storage::repository_id(&remote);
            if !repositories.iter().any(|repository| repository.id == id) {
                repositories.push(crate::code_context::CodeRepository {
                    id,
                    name: self.repository_name.clone(),
                    remote,
                    root: self.cwd.clone(),
                    files: Vec::new(),
                });
            }
        }
        repositories
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RolloutCursor {
    pub offset: u64,
    session: Option<SessionIdentity>,
    #[serde(default,skip_serializing)]
    active: Option<PendingTurn>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    resume: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionIdentity {
    id: String,
    cwd: String,
    remote: Option<String>,
    eligible: bool,
    created_at: Option<DateTime<Utc>>,
    #[serde(default)]
    surface: Option<CodexSurface>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PendingTurn {
    #[serde(default)] started_at: Option<String>,
    id: String,
    cwd: String,
    user_messages: Vec<String>,
    user_event_text: Option<String>,
    final_text: Option<String>,
    #[serde(default)]
    submission_receipt: Option<String>,
    #[serde(default)]
    submission_call: Option<String>,
    #[serde(default)]
    submission_count: usize,
    #[serde(default)]
    claim_calls: Vec<String>,
    #[serde(default)]
    claim_receipts: Vec<String>,
    #[serde(default)]
    code_paths: BTreeSet<PathBuf>,
    #[serde(default)]
    produced_files: BTreeSet<PathBuf>,
}

pub struct RolloutBatch {
    pub cursor: RolloutCursor,
    pub turns: Vec<CodexTurn>,
    pub ended_claims: Vec<String>,
    pub warnings: Vec<String>,
}

pub fn default_codex_directory() -> PathBuf {
    if let Some(home) = std::env::var_os("CODEX_HOME") {
        return PathBuf::from(home);
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .unwrap_or_default();
    PathBuf::from(home).join(".codex")
}

pub fn list_rollouts(directory: &Path) -> Result<Vec<PathBuf>, String> {
    let mut paths = Vec::new();
    let sessions = directory.join("sessions");
    collect_rollouts(
        if sessions.is_dir() {
            &sessions
        } else {
            directory
        },
        &mut paths,
    )?;
    paths.sort();
    Ok(paths)
}

pub fn snapshot_rollout(path: &Path) -> Result<RolloutCursor, String> {
    let mut file = File::open(path).map_err(|error| error.to_string())?;
    let end = complete_line_end(&mut file)?;
    file.seek(SeekFrom::Start(0))
        .map_err(|error| error.to_string())?;
    let mut cursor = RolloutCursor::default();
    let mut first = Vec::new();
    BufReader::new(&mut file)
        .read_until(b'\n', &mut first)
        .map_err(|error| error.to_string())?;
    if first.last() == Some(&b'\n') {
        if let Ok(event) = serde_json::from_slice::<Value>(&first) {
            set_session(&mut cursor, &event);
        }
    }
    if cursor
        .session
        .as_ref()
        .is_some_and(|session| !session.eligible)
    {
        cursor.offset = end;
        return Ok(cursor);
    }
    if let Some(start) = active_turn_start(&mut file, end)? {
        cursor.offset = start;
        cursor = read_range(path, &mut file, &cursor, end, None)?.cursor;
    }
    cursor.offset = end;
    Ok(cursor)
}

pub fn read_rollout(
    path: &Path,
    cursor: &RolloutCursor,
    enabled_at: &str,
) -> Result<RolloutBatch, String> {
    let enabled_at = DateTime::parse_from_rfc3339(enabled_at)
        .map_err(|error| format!("归档起点格式错误：{error}"))?
        .with_timezone(&Utc);
    let mut file = File::open(path).map_err(|error| error.to_string())?;
    let length = file.metadata().map_err(|error| error.to_string())?.len();
    if length < cursor.offset {
        return Ok(RolloutBatch {
            cursor: snapshot_rollout(path)?,
            turns: Vec::new(),
            ended_claims: Vec::new(),
            warnings: vec![format!("Codex 记录已重写，已重新定位 {}", path.display())],
        });
    }
    if cursor
        .session
        .as_ref()
        .is_some_and(|session| !session.eligible)
    {
        let mut cursor = cursor.clone();
        cursor.offset = length;
        return Ok(RolloutBatch {
            cursor,
            turns: Vec::new(),
            ended_claims: Vec::new(),
            warnings: Vec::new(),
        });
    }
    let mut cursor = cursor.clone();
    if let Some(session) = cursor.session.as_mut().filter(|session| session.surface.is_none()) {
        let mut first = String::new();
        BufReader::new(&mut file).read_line(&mut first).map_err(|e| e.to_string())?;
        if let Ok(event) = serde_json::from_str::<Value>(&first) {
            session.surface = Some(CodexSurface::from_metadata(&event["payload"]));
        }
    }
    read_range(path, &mut file, &cursor, length, Some(enabled_at))
}

fn read_range(
    path: &Path,
    file: &mut File,
    previous: &RolloutCursor,
    end: u64,
    enabled_at: Option<DateTime<Utc>>,
) -> Result<RolloutBatch, String> {
    let mut batch = RolloutBatch {
        cursor: previous.clone(),
        turns: Vec::new(),
        ended_claims: Vec::new(),
        warnings: Vec::new(),
    };
    // Persist a byte position only. Rebuild an unfinished turn from the source log.
    if let Some(resume)=batch.cursor.resume.take(){
        batch.cursor.offset=resume;
        batch.cursor.active=None;
    }
    file.seek(SeekFrom::Start(batch.cursor.offset))
        .map_err(|error| error.to_string())?;
    let mut reader = BufReader::new(file.take(end - batch.cursor.offset));
    let mut line = Vec::new();
    loop {
        line.clear();
        let bytes = reader
            .read_until(b'\n', &mut line)
            .map_err(|error| error.to_string())?;
        if bytes == 0 || line.last() != Some(&b'\n') {
            break;
        }
        let offset = batch.cursor.offset;
        batch.cursor.offset += bytes as u64;
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let event = match serde_json::from_slice::<Value>(&line) {
            Ok(event) => event,
            Err(_) => {
                batch.warnings.push(format!(
                    "{} 的字节 {offset} 处不是有效 JSONL",
                    path.display()
                ));
                continue;
            }
        };
        let payload = &event["payload"];
        if event["type"] == "event_msg" && matches!(payload["type"].as_str(), Some("turn_aborted" | "task_complete")) {
            if let Some(active) = batch.cursor.active.as_ref().filter(|active| payload["turn_id"].as_str().is_none_or(|id| id == active.id)) {
                batch.ended_claims.extend(active.claim_receipts.iter().cloned());
            }
        }
        if let Some(turn) = process_event(&mut batch.cursor, &event, path, enabled_at) {
            batch.turns.push(turn);
        }
        if batch.cursor.active.is_none(){batch.cursor.resume=None}
        else if payload["type"]=="task_started" && event["type"]=="event_msg"{batch.cursor.resume=Some(offset)}
        if batch
            .cursor
            .session
            .as_ref()
            .is_some_and(|session| !session.eligible)
        {
            batch.cursor.offset = end;
            break;
        }
    }
    Ok(batch)
}

fn process_event(
    cursor: &mut RolloutCursor,
    event: &Value,
    path: &Path,
    enabled_at: Option<DateTime<Utc>>,
) -> Option<CodexTurn> {
    let payload = &event["payload"];
    let event_type = event["type"].as_str()?;
    if event_type == "session_meta" {
        set_session(cursor, event);
        return None;
    }
    let session = cursor.session.as_ref()?;
    if !session.eligible {
        return None;
    }
    if event_type == "event_msg" {
        match payload["type"].as_str()? {
            "task_started" => {
                if session
                    .created_at
                    .is_some_and(|created| event_time(event).is_some_and(|time| time < created))
                {
                    return None;
                }
                cursor.active = Some(PendingTurn {
                    started_at:event_time(event).map(|t|t.to_rfc3339()),
                    id: payload["turn_id"].as_str()?.to_string(),
                    cwd: session.cwd.clone(),
                    user_messages: Vec::new(),
                    user_event_text: None,
                    final_text: None,
                    submission_receipt: None,
                    submission_call: None,
                    submission_count: 0,
                    claim_calls: Vec::new(),
                    claim_receipts: Vec::new(),
                    code_paths: BTreeSet::new(),
                    produced_files: BTreeSet::new(),
                });
            }
            "turn_aborted" => {
                if cursor.active.as_ref().is_some_and(|active| {
                    payload["turn_id"].as_str().is_none_or(|id| id == active.id)
                }) {
                    cursor.active = None;
                }
            }
            "user_message" => {
                if let Some(active) = cursor.active.as_mut() {
                    active.user_event_text = payload["message"].as_str().map(str::to_string);
                }
            }
            "item_completed" => {
                let item = &payload["item"];
                if item["type"] == "McpToolCall" && matches!(item["server"].as_str(), Some("knowtrace" | "aimemory")) && item["tool"] == "claim_memory_task" && item["status"] == "completed" {
                    if let Some(active) = cursor.active.as_mut() { active.claim_receipts.extend(claim_receipts(&item["result"])); }
                }
                if item["type"] == "McpToolCall"
                    && matches!(item["server"].as_str(), Some("knowtrace" | "aimemory"))
                    && item["tool"] == "submit_memory"
                {
                    if let Some(active) = cursor.active.as_mut() {
                        active.submission_receipt = Some(if item["status"] == "completed" {
                            submission_receipt(&item["result"]).unwrap_or_default()
                        } else { String::new() });
                    }
                }
            }
            "task_complete" => {
                let active = cursor.active.as_ref()?;
                if payload["turn_id"].as_str()? != active.id {
                    return None;
                }
                let mut active = cursor.active.take()?;
                let completed = event_time(event)?;
                if enabled_at.is_none_or(|start| completed < start) {
                    return None;
                }
                let user_text = if active.user_messages.is_empty() {
                    active.user_event_text.unwrap_or_default()
                } else {
                    active.user_messages.join("\n\n")
                };
                let assistant_text = payload["last_agent_message"]
                    .as_str()
                    .filter(|text| !text.trim().is_empty())
                    .map(str::to_string)
                    .or(active.final_text)
                    .unwrap_or_default();
                if user_text.trim().is_empty() || assistant_text.trim().is_empty() {
                    return None;
                }
                let remote = git_remote(&active.cwd).or_else(|| {
                    (active.cwd == session.cwd)
                        .then(|| session.remote.clone())
                        .flatten()
                });
                crate::code_context::collect_paths(&user_text, &active.cwd, &mut active.code_paths);
                crate::code_context::collect_paths(
                    &assistant_text,
                    &active.cwd,
                    &mut active.code_paths,
                );
                let code_repositories =
                    crate::code_context::resolve_repositories(&active.code_paths);
                let repository_name = remote
                    .as_deref()
                    .and_then(|remote| remote.trim_end_matches('/').rsplit(['/', ':']).next())
                    .map(|name| name.trim_end_matches(".git").to_string())
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| {
                        Path::new(&active.cwd)
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .to_string()
                    });
                return Some(CodexTurn {
                    started_at:active.started_at,
                    source_id: format!("codex:{}:{}", session.id, active.id),
                    session_id: session.id.clone(),
                    turn_id: active.id,
                    completed_at: completed.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true),
                    cwd: active.cwd,
                    repository_remote: remote,
                    repository_name,
                    user_text,
                    assistant_text,
                    session_path: path.display().to_string(),
                    codex_surface: session.surface,
                    submission_receipt: active.submission_receipt,
                    claim_receipts: active.claim_receipts,
                    code_repositories,
                    produced_files: active.produced_files,
                });
            }
            _ => {}
        }
    } else if event_type == "turn_context" {
        if let Some(active) = cursor.active.as_mut() {
            if payload["turn_id"].as_str() == Some(active.id.as_str()) {
                if let Some(cwd) = payload["cwd"].as_str() {
                    active.cwd = cwd.to_string();
                }
            }
        }
    } else if event_type == "response_item" && matches!(payload["type"].as_str(), Some("custom_tool_call_output" | "function_call_output")) {
        let active = cursor.active.as_mut()?;
        if let Some(call_id) = payload["call_id"].as_str() {
            if active.claim_calls.iter().any(|id| id == call_id) {
                active.claim_receipts.extend(claim_receipts(&payload["output"]));
                active.claim_calls.retain(|id| id != call_id);
            }
        }
        if active.submission_call.as_deref() == payload["call_id"].as_str() && active.submission_call.is_some() {
            let mut receipts = submission_receipts(&payload["output"]);
            receipts.dedup();
            active.submission_receipt = Some(if receipts.len() >= active.submission_count { receipts.last().cloned().unwrap_or_default() } else { String::new() });
            active.submission_call = None;
        }
    } else if event_type == "response_item"
        && matches!(
            payload["type"].as_str(),
            Some("function_call" | "custom_tool_call")
        )
    {
        let active = cursor.active.as_mut()?;
        let name = payload["name"].as_str().unwrap_or_default();
        let input = payload["input"].as_str().unwrap_or_default();
        let count = if name == "exec" {
            input.matches("mcp__knowtrace__submit_memory").count() + input.matches("mcp__aimemory__submit_memory").count()
        } else { usize::from(name.ends_with("__submit_memory") || name == "submit_memory") };
        if (name == "exec" && (input.contains("mcp__knowtrace__claim_memory_task") || input.contains("mcp__aimemory__claim_memory_task"))) || name.ends_with("__claim_memory_task") || name == "claim_memory_task" {
            if let Some(id) = payload["call_id"].as_str() { active.claim_calls.push(id.to_owned()); }
        }
        if count > 0 {
            active.submission_call = payload["call_id"].as_str().map(str::to_owned);
            active.submission_count = count;
            active.submission_receipt = Some(String::new());
        }
        let input = payload["arguments"]
            .as_str()
            .or_else(|| payload["input"].as_str())
            .unwrap_or_default();
        crate::code_context::collect_tool_paths(input, &active.cwd, &mut active.code_paths);
        crate::code_context::collect_written_paths(
            payload["name"].as_str().unwrap_or_default(),
            input,
            &active.cwd,
            &mut active.produced_files,
        );
    } else if event_type == "response_item" && payload["type"].as_str() == Some("message") {
        let active = cursor.active.as_mut()?;
        let text = message_text(payload);
        if !text.is_empty() {
            match payload["role"].as_str() {
                Some("user") => active.user_messages.push(text),
                Some("assistant")
                    if matches!(payload["phase"].as_str(), Some("final_answer" | "final")) =>
                {
                    active.final_text = Some(text)
                }
                _ => {}
            }
        }
    }
    None
}

pub(crate) fn submission_receipt(value: &Value) -> Option<String> {
    submission_receipts(value).pop()
}

fn submission_receipts(value: &Value) -> Vec<String> {
    match value {
        Value::Object(object) => {
            if let Some(receipt) = object.get("receipt").and_then(Value::as_str) { return vec![receipt.to_owned()]; }
            object.values().flat_map(submission_receipts).collect()
        }
        Value::Array(values) => values.iter().flat_map(submission_receipts).collect(),
        Value::String(text) => {
            if let Ok(value) = serde_json::from_str::<Value>(text) { return submission_receipts(&value); }
            text.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok()).flat_map(|value| submission_receipts(&value)).collect()
        }
        _ => Vec::new(),
    }
}

pub(crate) fn claim_receipts(value: &Value) -> Vec<String> {
    match value {
        Value::Object(object) => {
            if let Some(receipt) = object.get("claimReceipt").and_then(Value::as_str) { return vec![receipt.to_owned()]; }
            object.values().flat_map(claim_receipts).collect()
        }
        Value::Array(values) => values.iter().flat_map(claim_receipts).collect(),
        Value::String(text) => {
            if let Ok(value) = serde_json::from_str::<Value>(text) { return claim_receipts(&value); }
            text.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok()).flat_map(|value| claim_receipts(&value)).collect()
        }
        _ => Vec::new(),
    }
}

fn set_session(cursor: &mut RolloutCursor, event: &Value) {
    if cursor.session.is_some() || event["type"].as_str() != Some("session_meta") {
        return;
    }
    let meta = &event["payload"];
    let Some(id) = meta["id"].as_str().or_else(|| meta["session_id"].as_str()) else {
        return;
    };
    // Child rollouts replay their parent's metadata after their own first identity record.
    let eligible = match meta["thread_source"].as_str() {
        Some(source) => source == "user",
        None => meta["source"].get("subagent").is_none(),
    };
    cursor.session = Some(SessionIdentity {
        id: id.to_string(),
        cwd: meta["cwd"].as_str().unwrap_or_default().to_string(),
        remote: meta["git"]["repository_url"].as_str().map(str::to_string),
        eligible,
        surface: Some(CodexSurface::from_metadata(meta)),
        created_at: meta["timestamp"]
            .as_str()
            .and_then(|text| DateTime::parse_from_rfc3339(text).ok())
            .map(|time| time.with_timezone(&Utc)),
    });
}

fn event_time(event: &Value) -> Option<DateTime<Utc>> {
    event["timestamp"]
        .as_str()
        .and_then(|text| DateTime::parse_from_rfc3339(text).ok())
        .map(|time| time.with_timezone(&Utc))
        .or_else(|| {
            event["payload"]["completed_at"]
                .as_i64()
                .and_then(|time| DateTime::from_timestamp(time, 0))
        })
}

fn message_text(payload: &Value) -> String {
    payload["content"]
        .as_array()
        .map(|content| {
            content
                .iter()
                .filter(|part| {
                    matches!(
                        part["type"].as_str(),
                        Some("input_text" | "output_text" | "text")
                    )
                })
                .filter_map(|part| part["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

pub(crate) fn git_remote(cwd: &str) -> Option<String> {
    let output = crate::git::command()
        .args(["-C", cwd, "config", "--get", "remote.origin.url"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let remote = String::from_utf8(output.stdout).ok()?.trim().to_string();
    (!remote.is_empty()).then_some(remote)
}

fn collect_rollouts(directory: &Path, paths: &mut Vec<PathBuf>) -> Result<(), String> {
    for entry in fs::read_dir(directory).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let kind = entry.file_type().map_err(|error| error.to_string())?;
        if kind.is_dir() {
            collect_rollouts(&entry.path(), paths)?;
        } else if kind.is_file()
            && entry.file_name().to_string_lossy().starts_with("rollout-")
            && entry
                .path()
                .extension()
                .is_some_and(|extension| extension == "jsonl")
        {
            paths.push(entry.path());
        }
    }
    Ok(())
}

fn complete_line_end(file: &mut File) -> Result<u64, String> {
    let mut position = file.metadata().map_err(|error| error.to_string())?.len();
    let mut buffer = vec![0; 65536];
    while position > 0 {
        let start = position.saturating_sub(buffer.len() as u64);
        let length = (position - start) as usize;
        file.seek(SeekFrom::Start(start))
            .map_err(|error| error.to_string())?;
        file.read_exact(&mut buffer[..length])
            .map_err(|error| error.to_string())?;
        if let Some(index) = buffer[..length].iter().rposition(|byte| *byte == b'\n') {
            return Ok(start + index as u64 + 1);
        }
        position = start;
    }
    Ok(0)
}

fn active_turn_start(file: &mut File, end: u64) -> Result<Option<u64>, String> {
    let mut position = end;
    let mut prefix = Vec::new();
    while position > 0 {
        let start = position.saturating_sub(65536);
        let mut block = vec![0; (position - start) as usize];
        file.seek(SeekFrom::Start(start))
            .map_err(|error| error.to_string())?;
        file.read_exact(&mut block)
            .map_err(|error| error.to_string())?;
        block.extend_from_slice(&prefix);
        let mut line_end = block.len();
        prefix.clear();
        while line_end > 0 {
            let content_end = if block[line_end - 1] == b'\n' {
                line_end - 1
            } else {
                line_end
            };
            let line_start = block[..content_end]
                .iter()
                .rposition(|byte| *byte == b'\n')
                .map(|index| index + 1)
                .unwrap_or(0);
            if line_start == 0 && start > 0 {
                prefix.extend_from_slice(&block[..line_end]);
                break;
            }
            if let Ok(event) = serde_json::from_slice::<Value>(&block[line_start..content_end]) {
                if event["type"].as_str() == Some("event_msg") {
                    match event["payload"]["type"].as_str() {
                        Some("task_started") => return Ok(Some(start + line_start as u64)),
                        Some("task_complete" | "turn_aborted") => return Ok(None),
                        _ => {}
                    }
                }
            }
            line_end = line_start;
        }
        position = start;
    }
    Ok(None)
}

#[cfg(test)]
mod tests;
