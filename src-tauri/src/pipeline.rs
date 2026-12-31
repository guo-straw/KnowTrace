use crate::{
    codex::{CodexTurn, RolloutCursor},
    harness::Cursor as HarnessCursor,
    model_api::{ApiUsage, ArchiveTopic, ChatExtraction, EmbeddingResult, ExtractedMemory},
    storage::{ArchiveSource, KeywordQuery, MemoryInput, MemorySummary, RepositoryInput, Vault},
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

// Non-empty submissions are provisional until both timestamps and the active binding are known.
static SUBMISSIONS:std::sync::LazyLock<std::sync::Mutex<BTreeMap<String,(std::time::Instant,String)>>>=std::sync::LazyLock::new(Default::default);

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveTurn {
    pub source_id: String,
    pub client: String,
    pub repository: String,
    pub session_id: String,
    pub turn_id: String,
    pub completed_at: String,
    pub status: String,
    pub archive_source: Option<String>,
    pub fallback_reason: Option<String>,
    pub cli_fallback: bool,
    pub memory_count: usize,
    pub chat_input_tokens: u64,
    pub chat_output_tokens: u64,
    pub embedding_input_tokens: u64,
    pub chat_latency_ms: Option<u64>,
    pub embedding_latency_ms: Option<u64>,
    pub error: Option<String>,
    pub usage_incomplete: bool,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveStatus {
    pub enabled: bool,
    pub started_at: Option<String>,
    pub scanning: bool,
    pub processed_turns: usize,
    pub written_memories: usize,
    pub memory_writes: usize,
    pub assistant_turns: usize,
    pub cli_turns: usize,
    pub api_turns: usize,
    pub api_requests: usize,
    pub cli_requests: usize,
    pub cli_input_tokens: u64,
    pub cli_output_tokens: u64,
    pub cli_usage_incomplete: bool,
    pub test_requests: usize,
    pub test_input_tokens: u64,
    pub test_output_tokens: u64,
    pub test_usage_incomplete: bool,
    pub memory_embedding_requests: usize,
    pub memory_embedding_input_tokens: u64,
    pub memory_embedding_usage_incomplete: bool,
    pub query_embedding_requests: usize,
    pub query_embedding_input_tokens: u64,
    pub query_embedding_usage_incomplete: bool,
    pub pending_embeddings: usize,
    pub failed_embeddings: usize,
    pub failed_embedding_details: Vec<FailedEmbedding>,
    pub processing_embeddings: usize,
    pub chat_input_tokens: u64,
    pub chat_output_tokens: u64,
    pub embedding_input_tokens: u64,
    pub recent_turns: Vec<ArchiveTurn>,
    pub last_error: Option<String>,
    pub usage_incomplete: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FailedEmbedding {
    pub memory_id: String,
    pub error: Option<String>,
}

pub struct Pipeline {
    pub root: PathBuf,
    db: Connection,
}

#[derive(Clone)]
pub struct EmbeddingJob {
    pub request_id: String,
    pub source_id: Option<String>,
    pub memory_id: String,
    pub input_hash: String,
    pub service_key: String,
    pub content: String,
}

impl Pipeline {
    pub fn open(root: &Path) -> Result<Self, String> {
        let db =
            Connection::open(root.join(".aimemory/pipeline.sqlite")).map_err(|e| e.to_string())?;
        db.execute(
            "ATTACH DATABASE ?1 AS memory_index",
            [root
                .join(".aimemory/index.sqlite")
                .to_string_lossy()
                .as_ref()],
        )
        .map_err(|e| e.to_string())?;
        db.execute_batch("PRAGMA journal_mode=WAL;
            CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS cursors (path TEXT PRIMARY KEY, value TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS harness_cursors (path TEXT PRIMARY KEY, value TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS claim_codex_cursors (path TEXT PRIMARY KEY, value TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS claim_harness_cursors (path TEXT PRIMARY KEY, value TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS turns (
                source_id TEXT PRIMARY KEY, repository TEXT NOT NULL, session_id TEXT NOT NULL,
                turn_id TEXT NOT NULL, completed_at TEXT NOT NULL, status TEXT NOT NULL,
                turn_json TEXT NOT NULL, extraction TEXT, memory_count INTEGER NOT NULL DEFAULT 0,
                chat_input INTEGER NOT NULL DEFAULT 0, chat_output INTEGER NOT NULL DEFAULT 0,
                embedding_input INTEGER NOT NULL DEFAULT 0, chat_latency INTEGER,
                embedding_latency INTEGER, error TEXT, usage_incomplete INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS archive_submissions (
                receipt TEXT PRIMARY KEY, cwd TEXT NOT NULL, memories TEXT NOT NULL, created_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS query_embedding_usage (request_id TEXT PRIMARY KEY,input_tokens INTEGER NOT NULL,incomplete INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS memory_embedding_usage (request_id TEXT PRIMARY KEY,input_tokens INTEGER NOT NULL,incomplete INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS chat_requests (source_id TEXT PRIMARY KEY, requests INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS model_test_usage (id TEXT PRIMARY KEY, kind TEXT NOT NULL, input_tokens INTEGER NOT NULL, output_tokens INTEGER NOT NULL, incomplete INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS cli_usage (source_id TEXT PRIMARY KEY, requests INTEGER NOT NULL, input_tokens INTEGER NOT NULL, output_tokens INTEGER NOT NULL, incomplete INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS archive_submission_adoptions (receipt TEXT PRIMARY KEY, source_id TEXT NOT NULL UNIQUE);
            CREATE TABLE IF NOT EXISTS unassigned_turns (source_id TEXT PRIMARY KEY, original_turn_json TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS archive_memories (memory_id TEXT PRIMARY KEY, source_id TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS embeddings (
                memory_id TEXT PRIMARY KEY, input_hash TEXT NOT NULL, service_key TEXT NOT NULL,
                content TEXT NOT NULL, source_id TEXT, status TEXT NOT NULL, vector BLOB,
                dimensions INTEGER, error TEXT
            );
            CREATE INDEX IF NOT EXISTS embeddings_status ON embeddings(status);
            CREATE TABLE IF NOT EXISTS api_usage (request_id TEXT PRIMARY KEY, input_tokens INTEGER NOT NULL, latency INTEGER NOT NULL);
            ")
            .map_err(|e| e.to_string())?;
        Ok(Self {
            root: root.to_path_buf(),
            db,
        })
    }

    pub fn recover_interrupted(&self) -> Result<(), String> {
        self.db.execute_batch("INSERT OR IGNORE INTO meta SELECT 'unknown_usage:'||source_id,'1' FROM turns WHERE status='extracting';
            UPDATE turns SET status='failed',error='应用在提取请求期间退出，可重试此轮',usage_incomplete=1 WHERE status='extracting';
            UPDATE turns SET status='pending',error=NULL WHERE status='cli_extracting';
            INSERT OR IGNORE INTO meta SELECT 'embedding_usage_incomplete','1' FROM embeddings WHERE status='processing' LIMIT 1;
            UPDATE embeddings SET status='failed',error='应用在向量请求期间退出，可单独重试' WHERE status='processing';").map_err(|e|e.to_string())
    }

    pub fn meta(&self, key: &str) -> Result<Option<String>, String> {
        self.db
            .query_row("SELECT value FROM meta WHERE key=?1", [key], |r| r.get(0))
            .optional()
            .map_err(|e| e.to_string())
    }

    pub fn has_in_flight_requests(&self) -> Result<bool, String> {
        self.db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM turns WHERE status IN ('extracting','cli_extracting'))
                    OR EXISTS(SELECT 1 FROM embeddings WHERE status='processing')",
                [],
                |row| row.get(0),
            )
            .map_err(|error| error.to_string())
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<(), String> {
        self.db.execute("INSERT INTO meta VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [key,value]).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn cursors(&self) -> Result<BTreeMap<PathBuf, RolloutCursor>, String> {
        self.source_cursors("cursors")
    }

    pub fn harness_cursors(&self) -> Result<BTreeMap<PathBuf, HarnessCursor>, String> {
        self.source_cursors("harness_cursors")
    }

    pub fn claim_codex_cursors(&self) -> Result<BTreeMap<PathBuf, RolloutCursor>, String> { self.source_cursors("claim_codex_cursors") }
    pub fn claim_harness_cursors(&self) -> Result<BTreeMap<PathBuf, HarnessCursor>, String> { self.source_cursors("claim_harness_cursors") }
    pub fn save_claim_cursor<T: Serialize>(&self, harness: bool, path: &Path, cursor: &T) -> Result<(), String> {
        let table = if harness { "claim_harness_cursors" } else { "claim_codex_cursors" };
        self.db.execute(&format!("INSERT INTO {table} VALUES(?1,?2) ON CONFLICT(path) DO UPDATE SET value=excluded.value"), params![path.display().to_string(), serde_json::to_string(cursor).map_err(|e| e.to_string())?]).map_err(|e| e.to_string())?;
        Ok(())
    }

    fn source_cursors<T: serde::de::DeserializeOwned>(
        &self,
        table: &str,
    ) -> Result<BTreeMap<PathBuf, T>, String> {
        let mut statement = self
            .db
            .prepare(&format!("SELECT path,value FROM {table}"))
            .map_err(|e| e.to_string())?;
        let rows = statement
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(|e| e.to_string())?;
        let mut cursors = BTreeMap::new();
        for row in rows {
            let (path, value) = row.map_err(|e| e.to_string())?;
            cursors.insert(
                PathBuf::from(path),
                serde_json::from_str(&value).map_err(|e| format!("归档读取位置格式错误：{e}"))?,
            );
        }
        Ok(cursors)
    }

    pub fn baseline(
        &mut self,
        directory: &str,
        enabled_at: &str,
        cursors: &[(PathBuf, RolloutCursor)],
    ) -> Result<(), String> {
        self.baseline_source(
            "cursors",
            &[("codex_directory", directory), ("enabled_at", enabled_at)],
            cursors,
        )
    }

    pub fn baseline_harness(
        &mut self,
        directory: &str,
        enabled_at: &str,
        cursors: &[(PathBuf, HarnessCursor)],
    ) -> Result<(), String> {
        self.baseline_source(
            "harness_cursors",
            &[
                ("harness_directory", directory),
                ("harness_enabled_at", enabled_at),
            ],
            cursors,
        )
    }

    fn baseline_source<T: Serialize>(
        &mut self,
        table: &str,
        metadata: &[(&str, &str)],
        cursors: &[(PathBuf, T)],
    ) -> Result<(), String> {
        let transaction = self.db.transaction().map_err(|e| e.to_string())?;
        transaction
            .execute(&format!("DELETE FROM {table}"), [])
            .map_err(|e| e.to_string())?;
        for (path, cursor) in cursors {
            transaction
                .execute(
                    &format!("INSERT INTO {table} VALUES(?1,?2)"),
                    params![
                        path.display().to_string(),
                        serde_json::to_string(cursor).map_err(|e| e.to_string())?
                    ],
                )
                .map_err(|e| e.to_string())?;
        }
        for (key, value) in metadata {
            transaction.execute("INSERT INTO meta VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [key,value])
                .map_err(|e| e.to_string())?;
        }
        transaction.commit().map_err(|e| e.to_string())
    }

    pub fn submit_memory(&self, cwd: &str, memories: &[ExtractedMemory]) -> Result<String, String> {
        let receipt = uuid::Uuid::new_v4().to_string();
        let mut body=serde_json::to_string(memories).map_err(|e|e.to_string())?;
        if !memories.is_empty(){
            let mut pending=SUBMISSIONS.lock().map_err(|e|e.to_string())?;
            pending.retain(|_,(t,_)|t.elapsed().as_secs()<86400);
            pending.insert(receipt.clone(),(std::time::Instant::now(),body));
            body="null".into();
        }
        self.db.execute("INSERT INTO archive_submissions VALUES(?1,?2,?3,?4)",
            params![receipt, cwd, body, chrono::Utc::now().to_rfc3339()])
            .map_err(|e| e.to_string())?;
        Ok(receipt)
    }

    fn submitted_extraction(&self, turn: &CodexTurn) -> Result<Option<ChatExtraction>, String> {
        let Some(receipt) = &turn.submission_receipt else { return Ok(None) };
        let submitted: Option<(String, String)> = self.db.query_row(
            "SELECT cwd,memories FROM archive_submissions WHERE receipt=?1 AND NOT EXISTS (SELECT 1 FROM archive_submission_adoptions WHERE receipt=?1 AND source_id<>?2)", params![receipt, turn.source_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        ).optional().map_err(|e| e.to_string())?;
        let Some((cwd, json)) = submitted else { return Ok(None) };
        match (Path::new(&cwd).canonicalize(), Path::new(&turn.cwd).canonicalize()) {
            (Ok(submitted), Ok(actual)) if submitted == actual => {},
            _ => return Ok(None),
        }
        let json=if json=="null"{
            let pending=SUBMISSIONS.lock().map_err(|e|e.to_string())?;
            let Some((_,body))=pending.get(receipt) else{return Ok(None)};
            body.clone()
        }else{json};
        let mut memories: Vec<ExtractedMemory> = serde_json::from_str(&json).map_err(|e| e.to_string())?;
        let targets = memories.iter().filter_map(|memory| memory.target_id.as_deref()).collect();
        let topics = self.archive_topics_with_targets(turn, &targets)?;
        crate::model_api::resolve_project_targets(&mut memories, turn, &topics, true);
        if crate::model_api::validate_memories(&memories, turn, &topics).is_err() {
            return Ok(None);
        }
        Ok(Some(ChatExtraction { memories, usage: ApiUsage::default(), latency_ms: 0, input_truncated: false }))
    }

    pub fn ingest(
        &mut self,
        path: &Path,
        cursor: &RolloutCursor,
        turns: &[CodexTurn],
    ) -> Result<(), String> {
        self.ingest_source(Some(("cursors", path, cursor)), turns, None)
    }

    pub fn ingest_harness(
        &mut self,
        path: &Path,
        cursor: &HarnessCursor,
        turns: &[CodexTurn],
    ) -> Result<(), String> {
        self.ingest_source(Some(("harness_cursors", path, cursor)), turns, None)
    }

    pub fn ingest_folder<T: Serialize>(&mut self, harness: bool, path: &Path, cursor: &T, turns: &[CodexTurn], originals: &[CodexTurn]) -> Result<(), String> {
        self.ingest_source(Some((if harness { "harness_cursors" } else { "cursors" }, path, cursor)), turns, Some(originals))
    }

    pub fn unassigned_turns(&self) -> Result<Vec<CodexTurn>, String> {
        let mut statement = self.db.prepare("SELECT u.original_turn_json FROM unassigned_turns u JOIN turns t ON t.source_id=u.source_id WHERE t.status='unassigned' ORDER BY t.completed_at,t.rowid").map_err(|e| e.to_string())?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0)).map_err(|e| e.to_string())?;
        rows.map(|row| serde_json::from_str(&row.map_err(|e| e.to_string())?).map_err(|e| e.to_string())).collect()
    }

    pub fn assign_folder_turn(&mut self, turn: &CodexTurn) -> Result<bool, String> {
        if turn.repositories().is_empty() { return Ok(false); }
        let submission = self.submitted_extraction(turn)?;
        let extraction = submission.as_ref().map(serde_json::to_string).transpose().map_err(|e| e.to_string())?;
        let transaction = self.db.transaction().map_err(|e| e.to_string())?;
        let changed = transaction.execute("UPDATE turns SET repository=?2,turn_json=?3,status='pending',error=NULL,extraction=?4 WHERE source_id=?1 AND status='unassigned'", params![turn.source_id,turn.repository_name,serde_json::to_string(turn).map_err(|e| e.to_string())?,extraction]).map_err(|e| e.to_string())?;
        if changed > 0 {
            let adopted = if submission.is_some() {
                transaction.execute("INSERT OR IGNORE INTO archive_submission_adoptions VALUES(?1,?2)", params![turn.submission_receipt,turn.source_id]).map_err(|e| e.to_string())? == 1
            } else { false };
            if adopted {
                transaction.execute("INSERT OR IGNORE INTO meta VALUES(?1,'assistant')", [format!("archive_source:{}",turn.source_id)]).map_err(|e| e.to_string())?;
            } else {
                transaction.execute("UPDATE turns SET extraction=NULL WHERE source_id=?1", [&turn.source_id]).map_err(|e| e.to_string())?;
                let reason = if turn.submission_receipt.is_some() { "invalid_submission" } else { "missing_submission" };
                transaction.execute("INSERT OR IGNORE INTO meta VALUES(?1,?2)", params![format!("archive_fallback:{}",turn.source_id),reason]).map_err(|e| e.to_string())?;
            }
            transaction.execute("DELETE FROM unassigned_turns WHERE source_id=?1", [&turn.source_id]).map_err(|e| e.to_string())?;
        }
        transaction.commit().map_err(|e| e.to_string())?;
        Ok(changed > 0)
    }

    pub fn ingest_external(&mut self, turns: &[CodexTurn], originals: Option<&[CodexTurn]>) -> Result<(), String> {
        self.ingest_source::<()>(None, turns, originals)
    }

    fn ingest_source<T: Serialize>(
        &mut self,
        cursor: Option<(&str, &Path, &T)>,
        turns: &[CodexTurn],
        originals: Option<&[CodexTurn]>,
    ) -> Result<(), String> {
        let managed=self.meta("active_since")?.is_some();
        let submissions = turns.iter().map(|turn| self.submitted_extraction(turn)).collect::<Result<Vec<_>, _>>()?;
        let transaction = self.db.transaction().map_err(|e| e.to_string())?;
        for (turn,submission) in turns.iter().zip(submissions) {
            if managed && turn.submission_receipt.is_some() && submission.is_none(){continue}
            let (status, error) = if turn.repositories().is_empty() && originals.is_some() {
                ("unassigned", Some(format!("未匹配项目文件夹：{}，请在设置中添加项目根目录", turn.cwd)))
            } else if turn.repositories().is_empty() {
                ("skipped", Some("该轮工作目录没有 Git 远程仓库".to_string()))
            } else {
                ("pending", None)
            };
            let has_submission = submission.is_some();
            let extraction = submission.map(|value| serde_json::to_string(&value)).transpose().map_err(|e| e.to_string())?;
            let inserted = transaction.execute("INSERT OR IGNORE INTO turns(source_id,repository,session_id,turn_id,completed_at,status,turn_json,error,extraction) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)", params![turn.source_id,turn.repository_name,turn.session_id,turn.turn_id,turn.completed_at,status,serde_json::to_string(turn).map_err(|e| e.to_string())?,error,extraction]).map_err(|e| e.to_string())?;
            if inserted == 1 && status == "unassigned" {
                transaction.execute("INSERT INTO unassigned_turns VALUES(?1,?2)", params![turn.source_id,serde_json::to_string(originals.unwrap().iter().find(|item|item.source_id==turn.source_id).ok_or("缺少轮次来源")?).map_err(|e| e.to_string())?]).map_err(|e| e.to_string())?;
            }
            if inserted == 1 && !has_submission && status == "pending" {
                let reason = if turn.submission_receipt.is_some() { "invalid_submission" } else { "missing_submission" };
                transaction.execute("INSERT OR IGNORE INTO meta VALUES(?1,?2)", params![format!("archive_fallback:{}", turn.source_id), reason]).map_err(|e| e.to_string())?;
            }
            if inserted == 1 && has_submission && status == "pending" {
                let adopted = transaction.execute("INSERT OR IGNORE INTO archive_submission_adoptions VALUES(?1,?2)", params![turn.submission_receipt, turn.source_id]).map_err(|e| e.to_string())?;
                if adopted == 1 {
                    transaction.execute("INSERT OR IGNORE INTO meta VALUES(?1,'assistant')", [format!("archive_source:{}", turn.source_id)]).map_err(|e| e.to_string())?;
                } else {
                    transaction.execute("UPDATE turns SET extraction=NULL WHERE source_id=?1", [&turn.source_id]).map_err(|e| e.to_string())?;
                    transaction.execute("INSERT OR IGNORE INTO meta VALUES(?1,'invalid_submission')", [format!("archive_fallback:{}", turn.source_id)]).map_err(|e| e.to_string())?;
                }
            }
        }
        if let Some((table, path, cursor)) = cursor {
            transaction.execute(&format!("INSERT INTO {table} VALUES(?1,?2) ON CONFLICT(path) DO UPDATE SET value=excluded.value"), params![path.display().to_string(),serde_json::to_string(cursor).map_err(|e| e.to_string())?]).map_err(|e| e.to_string())?;
        }
        transaction.commit().map_err(|e|e.to_string())?;
        if managed{
           let mut pending=SUBMISSIONS.lock().map_err(|e|e.to_string())?;
           for id in turns.iter().filter_map(|t|t.submission_receipt.as_ref()){pending.remove(id);}
        }
        Ok(())
    }

    pub fn next_turn(&self) -> Result<Option<CodexTurn>, String> {
        self.next_turn_for_sources(&["codex".into(), "harness".into()])
    }

    pub fn next_turn_for_sources(&self, clients: &[String]) -> Result<Option<CodexTurn>, String> {
        let shared_codex = clients.iter().any(|client| client == "codex");
        let harness = clients.iter().any(|client| client == "harness");
        let minimax = clients.iter().any(|client| client == "minimax");
        let gemini = clients.iter().any(|client| client == "gemini");
        let agy_cli = clients.iter().any(|client| client == crate::antigravity_sessions::CLI);
        let agy_app = clients.iter().any(|client| client == crate::antigravity_sessions::APP);
        let codex_cli = shared_codex || clients.iter().any(|client| client == "codex-cli");
        let codex_app = shared_codex || clients.iter().any(|client| client == "codex-app");
        let json: Option<String> = self
            .db
            .query_row(
                "SELECT turn_json FROM turns WHERE status='pending' AND extraction IS NULL
             AND CASE
               WHEN source_id LIKE 'harness:%' THEN ?2
               WHEN source_id LIKE 'minimax:%' THEN ?3
               WHEN source_id LIKE 'gemini:%' THEN ?4
               WHEN source_id LIKE 'antigravity-cli:%' THEN ?5
               WHEN source_id LIKE 'antigravity-app:%' THEN ?6
               WHEN json_extract(turn_json,'$.codexSurface') = 'cli' THEN ?7
               WHEN json_extract(turn_json,'$.codexSurface') = 'app' THEN ?8
               ELSE ?1 END
             ORDER BY completed_at, rowid LIMIT 1",
                params![codex_cli && codex_app, harness, minimax, gemini, agy_cli, agy_app, codex_cli, codex_app],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        json.map(|s| serde_json::from_str(&s).map_err(|e| e.to_string()))
            .transpose()
    }

    pub fn archive_topics(&self, turn: &CodexTurn) -> Result<Vec<ArchiveTopic>, String> {
        self.archive_topics_with_targets(turn, &Default::default())
    }

    fn archive_topics_with_targets(
        &self,
        turn: &CodexTurn,
        targets: &std::collections::BTreeSet<&str>,
    ) -> Result<Vec<ArchiveTopic>, String> {
        let repositories = turn.repositories();
        let user = KeywordQuery::new(&turn.user_text);
        let assistant = KeywordQuery::new(&turn.assistant_text);
        let mut statement = self.db.prepare(
            "SELECT m.id,m.title,m.summary,m.tags,m.markdown,m.repository_id,
                    (SELECT json_group_array(path) FROM memory_index.memory_code_paths p WHERE p.memory_id=m.id),
                    EXISTS(SELECT 1 FROM memory_index.memory_sources s WHERE s.memory_id=m.id AND s.session_id=?1),
                    json_extract(m.memory_state,'$.retentionState') IS 'forgotten'
             FROM memory_index.memories m ORDER BY m.updated_at DESC,m.id"
        ).map_err(|e| e.to_string())?;
        let rows = statement
            .query_map([&turn.session_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, bool>(7)?,
                    row.get::<_, bool>(8)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        let mut candidates = Vec::new();
        for row in rows {
            let (
                id,
                title,
                summary,
                tags,
                markdown,
                repository_id,
                paths,
                same_session,
                forgotten,
            ) = row.map_err(|e| e.to_string())?;
            let code_paths: Vec<String> =
                serde_json::from_str(&paths).map_err(|e| e.to_string())?;
            let repository = repositories
                .iter()
                .find(|repository| repository.id == repository_id);
            let shared_code = repository.map_or(0, |repository| {
                code_paths
                    .iter()
                    .filter(|path| repository.files.contains(path))
                    .count()
            });
            let current_title = title.to_lowercase();
            let current_text = format!("{summary} {tags}").to_lowercase();
            let scope_match = repository.is_some() || same_session;
            let subject = user.score(&current_title, &current_text) * 3
                + assistant.score(&current_title, &current_text) * 2;
            let supporting_text = user.score("", &markdown.to_lowercase()).min(8);
            let exact = if user.literal_match(&current_title) || user.literal_match(&current_text) {
                80
            } else {
                0
            };
            let score = subject
                + exact
                + supporting_text
                + shared_code.min(3) * 8
                + usize::from(same_session) * 4;
            if scope_match || score > 0 || targets.contains(id.as_str()) {
                candidates.push((
                    ArchiveTopic {
                        id,
                        title,
                        summary,
                        repository_id,
                        code_paths,
                        can_update: repository.is_some() && !forgotten,
                        forgotten,
                    },
                    score,
                    scope_match,
                ));
            }
        }
        let mut ranked = candidates
            .iter()
            .filter(|(_, score, _)| *score > 0)
            .collect::<Vec<_>>();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.id.cmp(&b.0.id)));
        let mut topics = ranked
            .into_iter()
            .take(6)
            .map(|(topic, _, _)| topic.clone())
            .collect::<Vec<_>>();
        for (topic, _, in_scope) in &candidates {
            if topics.len() >= 8 {
                break;
            }
            if *in_scope && !topics.iter().any(|existing| existing.id == topic.id) {
                topics.push(topic.clone());
            }
        }
        for (topic, _, _) in candidates {
            if targets.contains(topic.id.as_str()) && !topics.iter().any(|existing| existing.id == topic.id) {
                topics.push(topic);
            }
        }
        Ok(topics)
    }

    pub fn mark_extracting(&self, source_id: &str) -> Result<(), String> {
        let changed = self.db.execute("UPDATE turns SET status='extracting',error=NULL,usage_incomplete=1 WHERE source_id=?1 AND status IN ('pending','cli_extracting') AND extraction IS NULL", [source_id]).map_err(|e| e.to_string())?;
        if changed == 0 { return Err("归档轮次已被处理或领取".into()); }
        Ok(())
    }

    pub fn record_chat_request(&self, source_id: &str) -> Result<(), String> {
        self.db.execute("INSERT INTO chat_requests VALUES(?1,1) ON CONFLICT(source_id) DO UPDATE SET requests=requests+1", [source_id]).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn record_test_usage(&self, kind: &str, usage: Option<&ApiUsage>) -> Result<(), String> {
        let known = usage.filter(|usage| usage.reported);
        self.db.execute("INSERT INTO model_test_usage VALUES(?1,?2,?3,?4,?5)", params![uuid::Uuid::new_v4().to_string(),kind,known.map_or(0, |u| u.input_tokens) as i64,known.map_or(0, |u| u.output_tokens) as i64,known.is_none()]).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn record_cli_usage(&self, source_id: &str, usage: Option<&ApiUsage>) -> Result<(), String> {
        let known = usage.filter(|usage| usage.reported);
        self.db.execute("INSERT INTO cli_usage VALUES(?1,1,?2,?3,?4) ON CONFLICT(source_id) DO UPDATE SET requests=requests+1,input_tokens=input_tokens+excluded.input_tokens,output_tokens=output_tokens+excluded.output_tokens,incomplete=incomplete OR excluded.incomplete", params![source_id, known.map_or(0, |u| u.input_tokens) as i64, known.map_or(0, |u| u.output_tokens) as i64, known.is_none()]).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn mark_cli_extracting(&self, source_id: &str) -> Result<(), String> {
        let changed = self.db.execute("UPDATE turns SET status='cli_extracting',error=NULL WHERE source_id=?1 AND status='pending' AND extraction IS NULL", [source_id]).map_err(|e| e.to_string())?;
        if changed == 0 { return Err("归档轮次已被处理或领取".into()); }
        Ok(())
    }

    pub fn extraction_complete(
        &self,
        source_id: &str,
        extraction: &ChatExtraction,
    ) -> Result<(), String> {
        self.extraction_complete_from(source_id, extraction, "api")
    }

    pub fn extraction_complete_from(&self, source_id: &str, extraction: &ChatExtraction, source: &str) -> Result<(), String> {
        let incomplete = self.meta(&format!("unknown_usage:{source_id}"))?.is_some()
            || (source == "api" && !extraction.usage.reported);
        let changed = self.db.execute("UPDATE turns SET extraction=?2,status='pending',chat_input=chat_input+?3,chat_output=chat_output+?4,chat_latency=?5,error=NULL,usage_incomplete=?6 WHERE source_id=?1 AND extraction IS NULL", params![source_id,serde_json::to_string(extraction).map_err(|e| e.to_string())?,extraction.usage.input_tokens as i64,extraction.usage.output_tokens as i64,extraction.latency_ms as i64,incomplete]).map_err(|e| e.to_string())?;
        if changed > 0 {
            self.set_meta(&format!("archive_source:{source_id}"), source)?;
            if source == "cli" {
                self.db
                    .execute("DELETE FROM meta WHERE key=?1", [format!("cli_fallback:{source_id}")])
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    pub fn extraction_rejected(
        &self,
        source_id: &str,
        error: &crate::model_api::ChatError,
    ) -> Result<(), String> {
        if let Some(usage) = &error.usage {
            self.db.execute("UPDATE turns SET chat_input=chat_input+?2,chat_output=chat_output+?3,chat_latency=?4,usage_incomplete=?5 WHERE source_id=?1 AND extraction IS NULL",params![source_id,usage.input_tokens as i64,usage.output_tokens as i64,error.latency_ms as i64,!usage.reported || self.meta(&format!("unknown_usage:{source_id}"))?.is_some()]).map_err(|e|e.to_string())?;
            self.turn_failed(source_id, &error.message)
        } else {
            self.extraction_failed(source_id, &error.message)
        }
    }

    pub fn extraction_failed(&self, source_id: &str, error: &str) -> Result<(), String> {
        self.set_meta(&format!("unknown_usage:{source_id}"), "1")?;
        self.turn_failed(source_id, error)
    }

    pub fn turn_failed(&self, source_id: &str, error: &str) -> Result<(), String> {
        self.db
            .execute(
                "UPDATE turns SET status='failed',error=?2 WHERE source_id=?1",
                [source_id, error],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub(crate) fn check_archive(&self,vault:&Vault,turn:&CodexTurn)->Result<bool,String>{
       if vault.still_allowed(turn,self)?{return Ok(true)}
       let written:i64=self.db.query_row("SELECT count(*) FROM archive_memories WHERE source_id=?1",[&turn.source_id],|r|r.get(0)).map_err(|e|e.to_string())?;
       self.db.execute("UPDATE turns SET status='skipped',memory_count=?2,turn_json='{}',extraction=NULL,error=?3 WHERE source_id=?1",params![turn.source_id,written,if written>0{"授权已变化，保留已写入的部分"}else{"归档授权已失效"}]).map_err(|e|e.to_string())?;
       Ok(false)
    }
    pub fn materialize(&self, vault: &mut Vault) -> Result<bool, String> {
        let mut statement = self.db.prepare("SELECT turn_json,extraction FROM turns WHERE extraction IS NOT NULL AND status='pending' ORDER BY completed_at").map_err(|e| e.to_string())?;
        let records = statement
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        let mut changed = false;
        for (turn, extraction) in records {
            let turn: CodexTurn = serde_json::from_str(&turn).map_err(|e| e.to_string())?;
            if !self.check_archive(vault,&turn)?{continue}
            let extraction: ChatExtraction =
                serde_json::from_str(&extraction).map_err(|e| e.to_string())?;
            changed |= !extraction.memories.is_empty();
            let result = self.write_memories(vault, &turn, &extraction);
            match result {
                Ok(count) => {
                    self.db.execute("UPDATE turns SET status='saved',memory_count=?2,error=NULL WHERE source_id=?1", params![turn.source_id,count as i64]).map_err(|e| e.to_string())?;
                }
                Err(error) if error=="archive_revoked"=>continue,
                Err(error) => self.turn_failed(&turn.source_id, &error)?,
            }
        }
        Ok(changed)
    }

    fn write_memories(
        &self,
        vault: &mut Vault,
        turn: &CodexTurn,
        extraction: &ChatExtraction,
    ) -> Result<usize, String> {
        if extraction.memories.is_empty() {
            return Ok(0);
        }
        let repositories = turn.repositories();
        let ids = extraction
            .memories
            .iter()
            .enumerate()
            .map(|(index, memory)| {
                memory.target_id.clone().unwrap_or_else(|| {
                    format!(
                        "ARC-{}",
                        &blake3::hash(format!("{}:{index}", turn.source_id).as_bytes()).to_hex()
                            [..24]
                    )
                })
            })
            .collect::<Vec<_>>();
        let plans = extraction
            .memories
            .iter()
            .enumerate()
            .map(|(index, memory)| {
                let target = memory.repository_id.as_deref().or_else(|| {
                    repositories
                        .first()
                        .map(|repository| repository.id.as_str())
                });
                let repository = repositories
                    .iter()
                    .find(|repository| Some(repository.id.as_str()) == target)
                    .ok_or("该条记忆缺少所属 Git 仓库")?;
                Ok((index, memory, repository))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let mut excluded = std::collections::BTreeSet::new();
        for (index, _, repository) in &plans {
            if self
                .meta(&format!(
                    "excluded_repository:{}:{}",
                    repository.id, turn.source_id
                ))?
                .is_some()
            {
                excluded.insert(ids[*index].clone());
            }
        }
        let client = match turn.codex_surface {
            Some(surface) => surface.source(),
            None => crate::external_sessions::client_of(&turn.source_id),
        };
        let source = ArchiveSource {
            completed_at: Some(turn.completed_at.clone()),
            client: Some(client.into()),
            source_id: turn.source_id.clone(),
            session_id: turn.session_id.clone(),
            turn_id: turn.turn_id.clone(),
            input_truncated: extraction.input_truncated,
            message_role: None,
        };
        let mut written = 0;
        let mut replacements = Vec::new();
        for (index, extracted, repository) in plans {
            if excluded.contains(&ids[index]) {
                continue;
            }
            if !self.check_archive(vault,turn)?{return Err("archive_revoked".into())}
            let repository = if repository.remote.is_empty() {
                vault.ensure_folder_repository(&repository.id, &repository.root)?
            } else {
                vault.add_repository(RepositoryInput { name: repository.name.clone(), remote: repository.remote.clone() })?
            };
            let id = &ids[index];
            let mut memory = extracted.clone();
            memory.related_ids.extend(memory.supersedes.iter().cloned());
            memory.related_ids.extend(
                memory
                    .related_indices
                    .iter()
                    .map(|index| ids[*index].clone()),
            );
            memory
                .related_ids
                .extend(vault.memories_for_code(&repository.id, &memory.code_paths)?);
            let mut statement = self.db.prepare("SELECT id FROM memory_index.memories WHERE id IN (SELECT value FROM json_each(?1))").map_err(|e| e.to_string())?;
            let existing = statement
                .query_map(
                    [serde_json::to_string(&memory.related_ids).map_err(|e| e.to_string())?],
                    |row| row.get::<_, String>(0),
                )
                .map_err(|e| e.to_string())?
                .collect::<Result<std::collections::BTreeSet<_>, _>>()
                .map_err(|e| e.to_string())?;
            memory.related_ids.retain(|related| {
                related != id
                    && !excluded.contains(related)
                    && (existing.contains(related) || (vault.project_directory.is_none() && ids.contains(related)))
            });
            memory.related_ids.sort();
            memory.related_ids.dedup();
            let mut source = source.clone();
            source.message_role = Some(
                if turn.user_text.contains(&memory.evidence) {
                    "user"
                } else {
                    "assistant"
                }
                .into(),
            );
            if let Some(id) = &memory.target_id {
                let baseline = self.archive_baseline(id)?;
                let saved = vault.extend_archive(
                    id,
                    &repository.id,
                    &memory,
                    &source,
                    baseline.as_deref(),
                )?;
                if !saved
                    .evidence_sources
                    .iter()
                    .any(|origin| origin.source_id == source.source_id)
                {
                    continue;
                }
                written += 1;
                replacements.extend(
                    memory
                        .supersedes
                        .iter()
                        .map(|old| (old.clone(), id.clone())),
                );
                self.db
                    .execute(
                        "INSERT INTO archive_memories VALUES(?1,?2) ON CONFLICT(memory_id) DO UPDATE SET source_id=excluded.source_id",
                        params![id, turn.source_id],
                    )
                    .map_err(|e| e.to_string())?;
                continue;
            }
            let quote = memory
                .evidence
                .split('\n')
                .map(|line| format!("> {line}"))
                .collect::<Vec<_>>()
                .join("\n");
            let markdown = format!(
                "## 结论\n\n{}\n\n## 详细说明\n\n{}\n\n## 原文依据\n\n{quote}\n",
                memory.summary, memory.details
            );
            written += 1;
            replacements.extend(
                memory
                    .supersedes
                    .iter()
                    .map(|old| (old.clone(), id.clone())),
            );
            vault.save_archive(
                &id,
                MemoryInput {
                    id: None,
                    repository_id: repository.id.clone(),
                    title: memory.title.clone(),
                    kind: memory.kind.clone(),
                    tags: memory.tags.clone(),
                    markdown,
                    related_ids: memory.related_ids.clone(),
                    revision: None,
                    source: Some(format!(
                        "{} · 会话 {} · 轮次 {}",
                        crate::external_sessions::label_for_client(source.client()),
                        turn.session_id.split_once(':').map_or(turn.session_id.as_str(), |(_, session)| session),
                        turn.turn_id
                    )),
                },
                &source,
                &memory.code_paths,
                Some(&memory),
            )?;
            self.db
                .execute(
                    "INSERT OR IGNORE INTO archive_memories VALUES(?1,?2)",
                    params![id, turn.source_id],
                )
                .map_err(|e| e.to_string())?;
        }
        for (previous, current) in replacements {
            vault.reconcile_archive(&previous, &current, &turn.completed_at)?;
        }
        Ok(written)
    }

    fn archive_baseline(&self, id: &str) -> Result<Option<String>, String> {
        let mut statement = self.db.prepare("SELECT t.source_id,t.extraction FROM turns t JOIN archive_memories a ON a.source_id=t.source_id WHERE a.memory_id=?1 AND t.extraction IS NOT NULL AND t.status='saved'").map_err(|e|e.to_string())?;
        let rows = statement
            .query_map([id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(|e| e.to_string())?;
        for row in rows {
            let (source, json) = row.map_err(|e| e.to_string())?;
            let extraction: ChatExtraction =
                serde_json::from_str(&json).map_err(|e| e.to_string())?;
            let matching = extraction
                .memories
                .iter()
                .enumerate()
                .filter(|(index, m)| {
                    m.target_id.as_deref() == Some(id)
                        || m.target_id.is_none()
                            && format!(
                                "ARC-{}",
                                &blake3::hash(format!("{source}:{index}").as_bytes()).to_hex()
                                    [..24]
                            ) == id
                })
                .map(|(_, m)| &m.summary)
                .collect::<Vec<_>>();
            if let [summary] = matching.as_slice() {
                return Ok(Some((*summary).clone()));
            }
        }
        Ok(None)
    }

    pub fn sync_embeddings(
        &self,
        _vault: &Vault,
        service_key: &str,
        configured: bool,
    ) -> Result<(), String> {
        let mut statement = self.db.prepare("SELECT m.id,i.content FROM memory_index.memories m JOIN memory_index.memory_inputs i ON i.memory_id=m.id").map_err(|e| e.to_string())?;
        let rows = statement
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(|e| e.to_string())?;
        for row in rows {
            let (id, content) = row.map_err(|e| e.to_string())?;
            self.sync_embedding_content(&id, &content, service_key, configured)?;
        }
        self.db.execute("DELETE FROM embeddings WHERE NOT EXISTS(SELECT 1 FROM memory_index.memories m WHERE m.id=embeddings.memory_id)",[]).map_err(|e|e.to_string())?;
        Ok(())
    }

    pub fn sync_memory_embedding(
        &self,
        id: &str,
        service_key: &str,
        configured: bool,
    ) -> Result<(), String> {
        let content: String = self
            .db
            .query_row(
                "SELECT content FROM memory_index.memory_inputs WHERE memory_id=?1",
                [id],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        self.sync_embedding_content(id, &content, service_key, configured)
    }

    pub fn remove_deleted_memories(&self, repository_id: &str) -> Result<(), String> {
        self.db.execute("INSERT OR IGNORE INTO meta SELECT 'excluded_repository:'||?1||':'||source_id,'1' FROM turns WHERE status IN ('pending','failed')", [repository_id]).map_err(|e| e.to_string())?;
        self.db.execute_batch(
            "DELETE FROM embeddings WHERE NOT EXISTS(SELECT 1 FROM memory_index.memories m WHERE m.id=embeddings.memory_id);
             DELETE FROM archive_memories WHERE NOT EXISTS(SELECT 1 FROM memory_index.memories m WHERE m.id=archive_memories.memory_id);"
        ).map_err(|e| e.to_string())
    }

    fn sync_embedding_content(
        &self,
        id: &str,
        content: &str,
        service_key: &str,
        configured: bool,
    ) -> Result<(), String> {
        let hash = blake3::hash(content.as_bytes()).to_hex().to_string();
        self.db.execute("INSERT INTO embeddings(memory_id,input_hash,service_key,content,source_id,status) VALUES(?1,?2,?3,?4,(SELECT source_id FROM archive_memories WHERE memory_id=?1),?5)
            ON CONFLICT(memory_id) DO UPDATE SET input_hash=excluded.input_hash,service_key=excluded.service_key,content=excluded.content,source_id=COALESCE(excluded.source_id,embeddings.source_id),status=excluded.status,vector=NULL,dimensions=NULL,error=CASE WHEN excluded.status='unconfigured' THEN embeddings.error ELSE NULL END
            WHERE embeddings.input_hash<>excluded.input_hash OR embeddings.service_key<>excluded.service_key OR (embeddings.status='unconfigured' AND excluded.status='pending') OR (embeddings.status IN ('pending','failed') AND excluded.status='unconfigured')",
            params![id,hash,service_key,content,if configured {"pending"} else {"unconfigured"}]).map_err(|e|e.to_string())?;
        Ok(())
    }

    pub fn next_embedding(&self) -> Result<Option<EmbeddingJob>, String> {
        let job=self.db.query_row("SELECT memory_id,input_hash,service_key,content,source_id FROM embeddings WHERE status='pending' ORDER BY rowid LIMIT 1",[],|r|Ok(EmbeddingJob {request_id:uuid::Uuid::new_v4().to_string(),memory_id:r.get(0)?,input_hash:r.get(1)?,service_key:r.get(2)?,content:r.get(3)?,source_id:r.get(4)?})).optional().map_err(|e| e.to_string())?;
        if let Some(job) = &job {
            self.db
                .execute(
                    "UPDATE embeddings SET status='processing' WHERE memory_id=?1",
                    [&job.memory_id],
                )
                .map_err(|e| e.to_string())?;
        }
        Ok(job)
    }

    pub fn record_memory_embedding_request(&self, job: &EmbeddingJob) -> Result<(), String> {
        self.db.execute("INSERT OR IGNORE INTO memory_embedding_usage VALUES(?1,0,1)", [&job.request_id]).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn embedding_complete(
        &mut self,
        job: &EmbeddingJob,
        result: Result<EmbeddingResult, String>,
    ) -> Result<(), String> {
        self.record_memory_embedding_request(job)?;
        if let Ok(result) = &result {
            self.db.execute("UPDATE memory_embedding_usage SET input_tokens=?2,incomplete=?3 WHERE request_id=?1", params![job.request_id,result.usage.input_tokens as i64,!result.usage.reported]).map_err(|e| e.to_string())?;
        }
        match result {
            Ok(result) => {
                let vector: Vec<u8> = result.vector.iter().flat_map(|n| n.to_le_bytes()).collect();
                let current: Option<String> = self
                    .db
                    .query_row(
                        "SELECT content FROM memory_index.memory_inputs WHERE memory_id=?1",
                        [&job.memory_id],
                        |r| r.get(0),
                    )
                    .optional()
                    .map_err(|e| e.to_string())?;
                let transaction = self.db.transaction().map_err(|e| e.to_string())?;
                let inserted = transaction
                    .execute(
                        "INSERT OR IGNORE INTO api_usage VALUES(?1,?2,?3)",
                        params![
                            job.request_id,
                            result.usage.input_tokens as i64,
                            result.latency_ms as i64
                        ],
                    )
                    .map_err(|e| e.to_string())?;
                if inserted > 0 {
                    if let Some(content) = current {
                        let hash = blake3::hash(content.as_bytes()).to_hex().to_string();
                        if hash != job.input_hash {
                            transaction.execute("UPDATE embeddings SET content=?4,input_hash=?5,status='pending',vector=NULL,dimensions=NULL,error=NULL WHERE memory_id=?1 AND input_hash=?2 AND service_key=?3", params![job.memory_id,job.input_hash,job.service_key,content,hash]).map_err(|e|e.to_string())?;
                        }
                    }
                    transaction.execute("UPDATE embeddings SET status='ready',vector=?4,dimensions=?5,error=NULL WHERE memory_id=?1 AND input_hash=?2 AND service_key=?3 AND status='processing'",params![job.memory_id,job.input_hash,job.service_key,vector,result.vector.len() as i64]).map_err(|e|e.to_string())?;
                    transaction.execute("UPDATE turns SET embedding_input=embedding_input+?2,embedding_latency=COALESCE(embedding_latency,0)+?3,usage_incomplete=usage_incomplete OR ?4 WHERE source_id=?1",params![job.source_id,result.usage.input_tokens as i64,result.latency_ms as i64,!result.usage.reported]).map_err(|e|e.to_string())?;
                    if !result.usage.reported {
                        transaction.execute("INSERT OR IGNORE INTO meta VALUES('embedding_usage_incomplete','1')",[]).map_err(|e|e.to_string())?;
                    }
                }
                transaction.commit().map_err(|e| e.to_string())?;
            }
            Err(error) => {
                self.db.execute("UPDATE embeddings SET status='failed',error=?4 WHERE memory_id=?1 AND input_hash=?2 AND service_key=?3",params![job.memory_id,job.input_hash,job.service_key,error]).map_err(|e|e.to_string())?;
                self.set_meta("embedding_usage_incomplete", "1")?;
                self.db
                    .execute(
                        "UPDATE turns SET usage_incomplete=1 WHERE source_id=?1",
                        [&job.source_id],
                    )
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    pub fn embedding_configuration_failed(
        &self,
        service_key: &str,
        error: &str,
    ) -> Result<(), String> {
        self.db.execute("UPDATE embeddings SET status='failed',error=?2 WHERE service_key=?1 AND status IN ('pending','processing')",[service_key,error]).map_err(|e|e.to_string())?;
        Ok(())
    }

    pub fn annotate(&self, memory: &mut MemorySummary) -> Result<(), String> {
        let status: Option<(String, Option<String>)> = self
            .db
            .query_row(
                "SELECT status,error FROM embeddings WHERE memory_id=?1",
                [&memory.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if let Some((status, error)) = status {
            memory.embedding_status = status;
            memory.embedding_error = error;
        }
        Ok(())
    }

    pub fn retry_failed(&self) -> Result<(), String> {
        self.db.execute_batch("UPDATE turns SET status='pending',error=NULL WHERE status='failed'; UPDATE embeddings SET status='pending',error=NULL WHERE status='failed';").map_err(|e|e.to_string())
    }

    pub fn status(
        &self,
        enabled: bool,
        started_at: Option<String>,
        scanning: bool,
        last_error: Option<String>,
    ) -> Result<ArchiveStatus, String> {
        let (processed, written, writes, chat_in, chat_out): (i64, i64, i64, i64, i64) = self.db.query_row(
            "SELECT COALESCE(SUM(status IN ('saved','skipped')),0), (SELECT COUNT(*) FROM archive_memories),
                    COALESCE(SUM(memory_count),0), COALESCE(SUM(chat_input),0), COALESCE(SUM(chat_output),0)
             FROM turns",
            [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        ).map_err(|e| e.to_string())?;
        let pending:i64=self.db.query_row("SELECT COUNT(*) FROM embeddings WHERE status IN ('pending','processing','unconfigured')",[],|r|r.get(0)).map_err(|e|e.to_string())?;
        let failed: i64 = self
            .db
            .query_row(
                "SELECT COUNT(*) FROM embeddings WHERE status='failed'",
                [],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        let processing: i64 = self
            .db
            .query_row(
                "SELECT COUNT(*) FROM embeddings WHERE status='processing'",
                [],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        let mut failures = self.db.prepare("SELECT memory_id,error FROM embeddings WHERE status='failed' ORDER BY memory_id LIMIT 30").map_err(|e| e.to_string())?;
        let failed_embedding_details = failures
            .query_map([], |row| {
                Ok(FailedEmbedding {
                    memory_id: row.get(0)?,
                    error: row.get(1)?,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        let mut statement=self.db.prepare("SELECT source_id,repository,session_id,turn_id,completed_at,status,memory_count,chat_input,chat_output,embedding_input,chat_latency,embedding_latency,error,usage_incomplete,(SELECT value FROM meta WHERE key='archive_source:'||turns.source_id),(SELECT value FROM meta WHERE key='archive_fallback:'||turns.source_id),(EXISTS(SELECT 1 FROM meta WHERE key='cli_fallback:'||turns.source_id) AND EXISTS(SELECT 1 FROM chat_requests WHERE source_id=turns.source_id AND requests>0)),json_extract(turn_json,'$.codexSurface') FROM turns ORDER BY completed_at DESC LIMIT 30").map_err(|e|e.to_string())?;
        let recent_turns = statement
            .query_map([], |r| {
                let source_id: String = r.get(0)?;
                Ok(ArchiveTurn {
                    client: match r.get::<_, Option<String>>(17)?.as_deref() {
                        Some("cli") => "codex-cli",
                        Some("app") => "codex-app",
                        _ => crate::external_sessions::client_of(&source_id),
                    }.into(),
                    source_id,
                    repository: r.get(1)?,
                    session_id: r.get(2)?,
                    turn_id: r.get(3)?,
                    completed_at: r.get(4)?,
                    status: r.get(5)?,
                    memory_count: r.get::<_, i64>(6)? as usize,
                    chat_input_tokens: r.get::<_, i64>(7)? as u64,
                    chat_output_tokens: r.get::<_, i64>(8)? as u64,
                    embedding_input_tokens: r.get::<_, i64>(9)? as u64,
                    chat_latency_ms: r.get::<_, Option<i64>>(10)?.map(|value| value as u64),
                    embedding_latency_ms: r.get::<_, Option<i64>>(11)?.map(|value| value as u64),
                    error: r.get(12)?,
                    usage_incomplete: r.get(13)?,
                    archive_source: r.get(14)?,
                    fallback_reason: r.get(15)?,
                    cli_fallback: r.get(16)?,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        let embedding_total: i64 = self
            .db
            .query_row(
                "SELECT COALESCE(SUM(input_tokens),0) FROM api_usage",
                [],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        let incomplete: i64 = self
            .db
            .query_row(
                "SELECT COUNT(*) FROM turns WHERE usage_incomplete=1",
                [],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        let usage_incomplete = incomplete > 0 || self.meta("embedding_usage_incomplete")?.is_some();
        let source_count = |source: &str| -> Result<usize, String> {
            self.db.query_row("SELECT COUNT(*) FROM meta WHERE key LIKE 'archive_source:%' AND value=?1", [source], |row| row.get::<_, i64>(0))
                .map(|count| count as usize).map_err(|e| e.to_string())
        };
        let (cli_requests, cli_input, cli_output, cli_incomplete): (i64, i64, i64, i64) = self.db.query_row(
            "SELECT COALESCE(SUM(requests),0),COALESCE(SUM(input_tokens),0),COALESCE(SUM(output_tokens),0),COALESCE(MAX(incomplete),0) FROM cli_usage", [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        ).map_err(|e| e.to_string())?;
        let api_requests: i64 = self.db.query_row("SELECT COALESCE(SUM(requests),0) FROM chat_requests", [], |row| row.get(0)).map_err(|e| e.to_string())?;
        let (test_requests, test_input, test_output, test_incomplete): (i64, i64, i64, i64) = self.db.query_row(
            "SELECT COUNT(*),COALESCE(SUM(input_tokens),0),COALESCE(SUM(output_tokens),0),COALESCE(MAX(incomplete),0) FROM model_test_usage", [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        ).map_err(|e| e.to_string())?;
        let embedding_usage = |table: &str| -> Result<(i64, i64, i64), String> {
            self.db.query_row(&format!("SELECT COUNT(*),COALESCE(SUM(input_tokens),0),COALESCE(MAX(incomplete),0) FROM {table}"), [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).map_err(|e| e.to_string())
        };
        let (memory_requests, memory_input, memory_incomplete) = embedding_usage("memory_embedding_usage")?;
        let (query_requests, query_input, query_incomplete) = embedding_usage("query_embedding_usage")?;
        Ok(ArchiveStatus {
            memory_embedding_requests: memory_requests as usize,
            memory_embedding_input_tokens: memory_input as u64,
            memory_embedding_usage_incomplete: memory_incomplete != 0,
            query_embedding_requests: query_requests as usize,
            query_embedding_input_tokens: query_input as u64,
            query_embedding_usage_incomplete: query_incomplete != 0,
            test_requests: test_requests as usize,
            test_input_tokens: test_input as u64,
            test_output_tokens: test_output as u64,
            test_usage_incomplete: test_incomplete != 0,
            api_requests: api_requests as usize,
            cli_requests: cli_requests as usize,
            cli_input_tokens: cli_input as u64,
            cli_output_tokens: cli_output as u64,
            cli_usage_incomplete: cli_incomplete != 0,
            assistant_turns: source_count("assistant")?,
            cli_turns: source_count("cli")?,
            api_turns: source_count("api")?,
            enabled,
            started_at,
            scanning,
            processed_turns: processed as usize,
            written_memories: written as usize,
            memory_writes: writes as usize,
            pending_embeddings: pending as usize,
            failed_embeddings: failed as usize,
            failed_embedding_details,
            processing_embeddings: processing as usize,
            chat_input_tokens: chat_in as u64,
            chat_output_tokens: chat_out as u64,
            embedding_input_tokens: embedding_total as u64,
            recent_turns,
            last_error,
            usage_incomplete,
        })
    }
}

#[cfg(test)]
mod tests;
