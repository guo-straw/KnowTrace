use crate::codex::{self, CodexTurn};
use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use std::{fs, io, path::{Path, PathBuf}, time::SystemTime};

pub const SOURCES: [(&str, &str); 4] = [
    ("minimax", "MiniMax Code"), ("gemini", "Gemini CLI"),
    (crate::antigravity_sessions::CLI, "Antigravity CLI"), (crate::antigravity_sessions::APP, "Antigravity 客户端"),
];

pub fn source_key(source: &str) -> String {
    format!("{source}_enabled_at")
}

pub fn client_of(source_id: &str) -> &str {
    match source_id.split_once(':').map(|(prefix, _)| prefix) {
        Some(prefix) if prefix == "harness" || SOURCES.iter().any(|(source, _)| *source == prefix) => prefix,
        _ => "codex",
    }
}

pub fn client_label(source_id: &str) -> &str {
    label_for_client(client_of(source_id))
}

pub fn label_for_client(client: &str) -> &str {
    match client {
        "codex" => "Codex",
        "codex-cli" => "Codex CLI",
        "codex-app" => "Codex 客户端",
        "harness" => "DeepSeek Harness",
        _ => SOURCES.iter().find(|(source, _)| *source == client).map_or(client, |(_, label)| *label),
    }
}

pub fn read(source: &str, since: DateTime<Utc>, last_scan: DateTime<Utc>, scan_until: DateTime<Utc>) -> Result<Vec<CodexTurn>, String> {
    match source {
        "gemini" => read_gemini(&crate::gemini_cli::settings_dir()?, since, last_scan, scan_until),
        "minimax" => read_minimax(&minimax_database()?, since, last_scan, scan_until),
        _ => read_antigravity(source, since, last_scan, scan_until),
    }
}

pub fn minimax_database() -> Result<PathBuf, String> {
    std::env::var_os("MINIMAX_DATA_DIR").filter(|value| !value.is_empty()).map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|home| home.join(".minimax")))
        .map(|home| home.join("v2/sqlite/runtime-state.sqlite"))
        .ok_or_else(|| "无法定位 MiniMax Code 会话目录".into())
}

fn read_antigravity(source: &str, since: DateTime<Utc>, last_scan: DateTime<Utc>, scan_until: DateTime<Utc>) -> Result<Vec<CodexTurn>, String> {
    let directory = crate::antigravity_sessions::directory(source).ok_or("无法定位 Antigravity 会话目录")?;
    read_antigravity_directory(&directory, source, since, last_scan, scan_until)
}

fn read_antigravity_directory(directory: &Path, source: &str, since: DateTime<Utc>, last_scan: DateTime<Utc>, scan_until: DateTime<Utc>) -> Result<Vec<CodexTurn>, String> {
    let mut result = Vec::new();
    for session in crate::antigravity_sessions::read(directory, Some(last_scan))? {
        if !session.idle || !session.parent.is_empty() || session.cwd.is_empty() { continue; }
        let mut steps = session.steps.split_inclusive(|step| step.kind == 14);
        let mut user = steps.next().and_then(|group| group.last()).filter(|step| step.kind == 14);
        for group in steps {
            if let Some(user) = user.filter(|step| step.at.is_some_and(|at| at >= since) && !step.text.trim().is_empty()) {
                if let Some(assistant) = group.iter().rev().find(|step| step.kind == 15 && step.done && !step.text.trim().is_empty()) {
                    if let Some(completed_at) = assistant.at.filter(|at| *at <= scan_until) {
                        result.push(Exchange {
                            started_at:user.at.unwrap(),
                            session_id: session.id.clone(), turn_id: user.index.to_string(), completed_at,
                            user_text: user.text.clone(), assistant_text: assistant.text.clone(),
                        }.into_turn(source, &session.file, &session.cwd));
                    }
                }
            }
            user = group.last().filter(|step| step.kind == 14);
        }
    }
    Ok(result)
}
struct Exchange {
    started_at:DateTime<Utc>,
    session_id: String,
    turn_id: String,
    completed_at: DateTime<Utc>,
    user_text: String,
    assistant_text: String,
}

impl Exchange {
    fn into_turn(self, source: &str, path: &Path, cwd: &str) -> CodexTurn {
        let repository_remote = codex::git_remote(cwd);
        let repository_name = repository_remote.as_deref()
            .and_then(|remote| remote.trim_end_matches('/').rsplit(['/', ':']).next())
            .map(|name| name.trim_end_matches(".git").to_owned())
            .unwrap_or_else(|| Path::new(cwd).file_name().unwrap_or_default().to_string_lossy().into_owned());
        let session_id = format!("{source}:{}", self.session_id);
        let mut paths = Default::default();
        crate::code_context::collect_paths(&self.user_text, cwd, &mut paths);
        crate::code_context::collect_paths(&self.assistant_text, cwd, &mut paths);
        CodexTurn {
            started_at:Some(self.started_at.to_rfc3339()),
            source_id: format!("{session_id}:{}", self.turn_id),
            session_id,
            turn_id: self.turn_id,
            completed_at: self.completed_at.to_rfc3339_opts(SecondsFormat::AutoSi, true),
            cwd: cwd.into(),
            repository_remote,
            repository_name,
            user_text: self.user_text,
            assistant_text: self.assistant_text,
            session_path: path.display().to_string(),
            codex_surface: None,
            submission_receipt: None,
            claim_receipts: Vec::new(),
            code_repositories: crate::code_context::resolve_repositories(&paths),
            produced_files: Default::default(),
        }
    }
}

fn read_minimax(path: &Path, since: DateTime<Utc>, last_scan: DateTime<Utc>, scan_until: DateTime<Utc>) -> Result<Vec<CodexTurn>, String> {
    if !path.try_exists().map_err(|e| e.to_string())? {
        return Ok(Vec::new());
    }
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|e| e.to_string())?;
    let mut statement = db.prepare(
        "SELECT t.session_id,t.turn_id,t.completed_at_ms,
             COALESCE(NULLIF(s.project_workspace_dir,''),s.workspace_dir),
             (SELECT json_extract(u.data_json,'$.msg_content') FROM local_runtime_message_rows u
              WHERE u.session_id=t.session_id AND u.turn_id=t.turn_id AND u.role='user' ORDER BY u.id LIMIT 1),
             (SELECT json_extract(a.data_json,'$.msg_content') FROM local_runtime_message_rows a
              WHERE a.session_id=t.session_id AND a.turn_id=t.turn_id AND a.role='assistant'
                AND json_extract(a.data_json,'$.finish_reason')='stop' ORDER BY a.id DESC LIMIT 1), t.accepted_at_ms
         FROM local_runtime_turn_ingress t JOIN local_runtime_sessions s USING(session_id)
         WHERE t.status='completed' AND t.accepted_at_ms>=?1 AND t.completed_at_ms>=?2 AND t.completed_at_ms<=?3
           AND s.session_kind='conversation' AND COALESCE(s.parent_session_id,'')=''",
    ).map_err(|e| e.to_string())?;
    let rows = statement.query_map([since.timestamp_millis(), last_scan.timestamp_millis(), scan_until.timestamp_millis()], |row| Ok((
        row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?,
        row.get::<_, String>(3)?, row.get::<_, Option<String>>(4)?, row.get::<_, Option<String>>(5)?,row.get::<_, i64>(6)?,
    ))).map_err(|e| e.to_string())?;
    let mut turns = Vec::new();
    for row in rows {
        let (session_id, turn_id, timestamp, cwd, user, assistant,accepted) = row.map_err(|e| e.to_string())?;
        if !Path::new(&cwd).is_absolute()
            || Path::new(&cwd).file_name().is_some_and(|name| name.to_string_lossy().starts_with("knowtrace-minimax-"))
        {
            continue;
        }
        if let (Some(user_text), Some(assistant_text), Some(completed_at)) = (user, assistant, DateTime::from_timestamp_millis(timestamp)) {
            if !user_text.trim().is_empty() && !assistant_text.trim().is_empty() {
                let Some(started_at)=DateTime::from_timestamp_millis(accepted).filter(|s|*s>=since&&*s<=completed_at) else{continue};
                turns.push(Exchange { session_id, turn_id, started_at, completed_at, user_text, assistant_text }.into_turn("minimax", path, &cwd));
            }
        }
    }
    Ok(turns)
}

fn read_gemini(home: &Path, since: DateTime<Utc>, last_scan: DateTime<Utc>, scan_until: DateTime<Utc>) -> Result<Vec<CodexTurn>, String> {
    let projects = match fs::read_dir(home.join("tmp")) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.to_string()),
    };
    let mut turns = Vec::new();
    for project in projects {
        let project = project.map_err(|e| e.to_string())?.path();
        let Ok(cwd) = fs::read_to_string(project.join(".project_root")) else { continue };
        let cwd = cwd.trim();
        if !Path::new(cwd).is_absolute() {
            continue;
        }
        let entries = match fs::read_dir(project.join("chats")) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.to_string()),
        };
        for entry in entries {
            let entry = entry.map_err(|e| e.to_string())?;
            let path = entry.path();
            if !path.extension().is_some_and(|ext| ext == "json" || ext == "jsonl") || !entry.file_type().map_err(|e| e.to_string())?.is_file() {
                continue;
            }
            let modified: SystemTime = entry.metadata().and_then(|meta| meta.modified()).map_err(|e| e.to_string())?;
            let modified = DateTime::<Utc>::from(modified);
            // Gemini records response text immediately before writing its scheduled tool calls.
            if modified < last_scan || modified > scan_until {
                continue;
            }
            let text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
            let Some((session, messages)) = gemini_messages(&text, path.extension().is_some_and(|ext| ext == "jsonl")) else { continue };
            turns.extend(gemini_exchanges(&session, &messages, since).into_iter().map(|exchange| exchange.into_turn("gemini", &path, cwd)));
        }
    }
    Ok(turns)
}

pub fn gemini_messages(text: &str, jsonl: bool) -> Option<(String, Vec<Value>)> {
    if !jsonl {
        let data: Value = serde_json::from_str(text).ok()?;
        return (data["kind"] != "subagent").then_some((data["sessionId"].as_str()?.to_owned(), data["messages"].as_array()?.clone()));
    }
    let mut session = String::new();
    let mut messages = Vec::<Value>::new();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let row: Value = serde_json::from_str(line).ok()?;
        let metadata = row.get("$set").unwrap_or(&row);
        if metadata["kind"] == "subagent" {
            return None;
        }
        if let Some(id) = metadata["sessionId"].as_str() {
            session = id.to_owned();
        }
        if let Some(checkpoint) = metadata["messages"].as_array() {
            messages.clone_from(checkpoint);
        } else if let Some(id) = row["$rewindTo"].as_str() {
            messages.truncate(messages.iter().position(|message| message["id"] == id).unwrap_or(0));
        } else if let Some(patch) = row.get("$patch") {
            for update in std::iter::once(patch).chain(patch["updates"].as_array().into_iter().flatten()) {
                if let (Some(id), Some(content)) = (update["id"].as_str(), update.get("content")) {
                    if let Some(message) = messages.iter_mut().find(|message| message["id"] == id) {
                        message["content"] = content.clone();
                    }
                }
            }
            if let Some(removed) = patch["removeIds"].as_array() {
                messages.retain(|message| !removed.contains(&message["id"]));
            }
            if let Some(order) = patch["orderIds"].as_array() {
                messages.sort_by_key(|message| order.iter().position(|id| *id == message["id"]).map(|index| index + 1).unwrap_or(0));
            }
        } else if row["id"].is_string() && row["type"].is_string() {
            messages.push(row);
        }
    }
    (!session.is_empty()).then_some((session, messages))
}

fn gemini_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts.iter().map(gemini_text).filter(|text| !text.trim().is_empty()).collect::<Vec<_>>().join("\n"),
        _ => value["text"].as_str().unwrap_or_default().into(),
    }
}

fn gemini_exchanges(session: &str, messages: &[Value], since: DateTime<Utc>) -> Vec<Exchange> {
    let mut user: Option<(&str, String, DateTime<Utc>)> = None;
    let mut reply = None;
    let mut turns = Vec::new();
    for message in messages {
        match message["type"].as_str() {
            Some("user") => {
                let text = gemini_text(&message["content"]);
                if text.trim().is_empty() {
                    continue;
                }
                turns.extend(reply.take());
                let started = message["timestamp"].as_str().and_then(|time| time.parse::<DateTime<Utc>>().ok());
                user = started.filter(|time| *time >= since).and_then(|at| message["id"].as_str().map(|id| (id,text,at)));
            }
            Some("gemini") => {
                reply = None;
                if message["toolCalls"].as_array().is_some_and(|calls| !calls.is_empty()) {
                    continue;
                }
                let Some((id, user_text, started_at)) = user.as_ref() else { continue };
                let text = gemini_text(&message["content"]);
                let completed = message["timestamp"].as_str().and_then(|time| time.parse::<DateTime<Utc>>().ok());
                if let Some(completed_at) = completed.filter(|time| *time >= *started_at && !text.trim().is_empty()) {
                    reply = Some(Exchange { started_at:*started_at,session_id: session.into(), turn_id: (*id).into(), completed_at, user_text: user_text.clone(), assistant_text: text });
                }
            }
            Some("error") => reply = None,
            _ => {}
        }
    }
    turns.extend(reply);
    turns
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn antigravity_archive_preserves_native_turn_evidence_and_baseline() {
        let root = tempfile::tempdir().unwrap();
        let id = "12345678-1234-1234-1234-000000000001";
        crate::antigravity_sessions::fixture(root.path(), id, root.path().to_str().unwrap());
        let raw = crate::antigravity_sessions::read(root.path(), None).unwrap();
        let at = raw[0].steps[0].at.unwrap();
        let before = at - chrono::Duration::seconds(1);
        let after = at + chrono::Duration::seconds(1);
        let turns = read_antigravity_directory(root.path(), "antigravity-app", before, before, after).unwrap();
        assert_eq!(turns.len(), 1);
        assert_eq!(turns[0].source_id, format!("antigravity-app:{id}:0"));
        assert_eq!((turns[0].user_text.as_str(), turns[0].assistant_text.as_str()), ("ask", "yes"));
        assert_eq!(read_antigravity_directory(root.path(), "antigravity-app", at, at, after).unwrap().len(),1);
    }

    #[test]
    fn imports_completed_minimax_turns_without_importing_archive_requests() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("runtime-state.sqlite");
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            r#"CREATE TABLE local_runtime_sessions(session_id,project_workspace_dir,workspace_dir,session_kind,parent_session_id);
               CREATE TABLE local_runtime_turn_ingress(session_id,turn_id,status,accepted_at_ms,completed_at_ms);
               CREATE TABLE local_runtime_message_rows(id,session_id,turn_id,role,data_json);
               INSERT INTO local_runtime_turn_ingress VALUES
                 ('primary','old','completed',10,500),('primary','actual','completed',200,500),
                 ('primary','pending','running',200,NULL),('extract','self','completed',200,500);
               INSERT INTO local_runtime_message_rows VALUES
                 (1,'primary','actual','user','{"msg_content":"request"}'),
                 (2,'primary','actual','assistant','{"msg_content":"partial","finish_reason":"toolUse"}'),
                 (3,'primary','actual','assistant','{"msg_content":"answer","finish_reason":"stop"}'),
                 (4,'extract','self','user','{"msg_content":"recursion"}'),
                 (5,'extract','self','assistant','{"msg_content":"skip me","finish_reason":"stop"}');"#,
        ).unwrap();
        db.execute(
            "INSERT INTO local_runtime_sessions VALUES
             ('primary', NULL, ?1, 'conversation', NULL),
             ('extract', NULL, ?2, 'conversation', NULL)",
            [
                dir.path().join("project"),
                dir.path().join("knowtrace-minimax-fixture"),
            ].map(|path| path.to_str().unwrap().to_owned()),
        ).unwrap();
        let baseline = DateTime::from_timestamp_millis(100).unwrap();
        let cutoff = DateTime::from_timestamp_millis(510).unwrap();
        let turns = read_minimax(&path, baseline, baseline, cutoff).unwrap();
        assert_eq!(turns.len(), 1);
        assert_eq!(turns[0].source_id, "minimax:primary:actual");
        assert_eq!(turns[0].assistant_text, "answer");
        assert!(read_minimax(&path, baseline, cutoff, Utc::now()).unwrap().is_empty());
    }

    #[test]
    fn gemini_archive_uses_completed_assistant_text_and_respects_patches_and_rewinds() {
        let log = r#"{"sessionId":"sample","kind":"main"}
{"id":"user","type":"user","timestamp":"2026-12-04T12:00:00Z","content":[{"text":"request"}]}
{"id":"tool","type":"gemini","timestamp":"2026-12-04T12:00:01Z","content":"intermediate","toolCalls":[{"id":"tool-call","status":"success"}]}
{"id":"finish","type":"gemini","timestamp":"2026-12-04T12:00:02Z","content":"previous"}
{"$rewindTo":"finish"}
{"id":"replacement","type":"gemini","timestamp":"2026-12-04T12:00:03Z","content":"next"}
{"$patch":{"id":"replacement","content":[{"text":"final"},{"text":"answer"}]}}
{"id":"pending","type":"user","timestamp":"2026-12-04T12:00:04Z","content":"next request"}
{"id":"pending-tool","type":"gemini","timestamp":"2026-12-04T12:00:05Z","content":"tool phase","toolCalls":[{"id":"tool-call","status":"scheduled"}]}
"#;
        let (session, messages) = gemini_messages(log, true).unwrap();
        let since = "2026-12-04T11:59:59Z".parse().unwrap();
        let turns = gemini_exchanges(&session, &messages, since);
        assert_eq!(turns.len(), 1);
        assert_eq!(turns[0].turn_id, "user");
        assert_eq!(turns[0].assistant_text, "final\nanswer");
        assert!(gemini_exchanges(&session, &messages, "2026-12-04T12:00:01Z".parse().unwrap()).is_empty());
        let legacy = serde_json::json!({"sessionId":"sample","messages":messages});
        assert_eq!(gemini_messages(&legacy.to_string(), false).unwrap().1.len(), messages.len());
    }
}
