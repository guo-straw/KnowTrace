mod topics;
pub use topics::*;
mod permissions;
pub(crate) use permissions::Permission;
mod projects;
pub use projects::{Project, ProjectInput};
#[cfg(test)]
pub(crate) use crate::projects::{TaskDraft,TaskChange,TaskAccess};
#[cfg(test)]
impl TaskAccess for Vault{
 fn task_db(&self)->&Connection{&self.db}
 fn writable(&self,db:&Connection,id:&str)->Result<(),String>{db.query_row("SELECT 1 FROM projects WHERE id=?1",[id],|_|Ok(())).map_err(|e|e.to_string())}
}
use self::files::AttachmentLink;
pub use self::files::{Attachment, FileChange, FileView};
use crate::memory_markdown::{self, conclusion, excerpt, EvidenceSource, Suggestion};
use crate::model_api::{ArchivePriority, ConclusionChange, ExtractedMemory};
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_yaml_ng::{Mapping, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Repository {
    pub id: String,
    pub name: String,
    pub remote: String,
    #[serde(default = "git_basis")]
    pub basis: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    #[serde(default)]
    pub memory_count: usize,
}

fn git_basis() -> String { "git".into() }

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryInput {
    pub name: String,
    pub remote: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Workspace {
    pub root: String,
    pub projects: Vec<Project>,
    pub repositories: Vec<Repository>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemorySummary {
    pub id: String,
    pub repository_id: String,
    pub title: String,
    pub summary: String,
    pub kind: String,
    pub tags: Vec<String>,
    pub updated_at: String,
    pub path: String,
    pub embedding_status: String,
    pub embedding_error: Option<String>,
    #[serde(flatten)]
    pub state: MemoryState,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    Reference,
    #[default]
    Normal,
    Important,
    Core,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Owner {
    #[default]
    Auto,
    Manual,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RetentionState {
    #[default]
    Active,
    Forgotten,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ConclusionState {
    #[default]
    Current,
    Superseded,
    Withdrawn,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct MemoryState {
    #[serde(rename = "priorityOwner", alias = "priority_owner")]
    pub priority_owner: Owner,
    pub priority: Priority,
    #[serde(rename = "priorityReason", alias = "priority_reason")]
    pub priority_reason: Option<String>,
    #[serde(rename = "retentionState", alias = "retention_state")]
    pub retention_state: RetentionState,
    #[serde(rename = "retentionOwner", alias = "retention_owner")]
    pub retention_owner: Owner,
    #[serde(rename = "retentionReason", alias = "retention_reason")]
    pub retention_reason: Option<String>,
    #[serde(rename = "retentionChangedAt", alias = "retention_changed_at")]
    pub retention_changed_at: Option<String>,
    #[serde(rename = "conclusionState", alias = "conclusion_state")]
    pub conclusion_state: ConclusionState,
    #[serde(rename = "conclusionAsOf", alias = "conclusion_as_of")]
    pub conclusion_as_of: Option<String>,
    #[serde(rename = "supersededBy", alias = "superseded_by")]
    pub superseded_by: Option<String>,
    #[serde(rename = "attachmentCount")]
    pub attachment_count: usize,
}

impl MemoryState {
    fn from_meta(meta: &Mapping) -> Result<Self, String> {
        let mut state: Self =
            serde_yaml_ng::from_value(Value::Mapping(meta.clone())).map_err(|e| e.to_string())?;
        if state.priority == Priority::Core {
            state.priority_owner = Owner::Manual;
        }
        Ok(state)
    }

    pub fn forgotten(&self) -> bool {
        self.retention_state == RetentionState::Forgotten
    }

    pub fn current(&self) -> bool {
        self.conclusion_state == ConclusionState::Current
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryScope {
    #[default]
    Current,
    Historical,
    Forgotten,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum MemoryStateChange {
    SetPriority { priority: Priority },
    Forget,
    Restore { priority: Option<Priority> },
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryGraph {
    pub nodes: Vec<MemorySummary>,
    pub edges: Vec<MemoryGraphEdge>,
    pub files: Vec<files::FileManifest>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryGraphEdge {
    pub source: String,
    pub target: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attachment: Option<AttachmentEdge>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentEdge {
    pub version_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryRecord {
    #[serde(flatten)]
    pub summary: MemorySummary,
    pub markdown: String,
    pub related_ids: Vec<String>,
    pub outgoing_related_ids: Vec<String>,
    pub code_paths: Vec<String>,
    pub source: Option<String>,
    pub revision: String,
    pub conclusion_owner: String,
    pub suggestions: Vec<Suggestion>,
    pub evidence_sources: Vec<EvidenceSource>,
    pub current_conclusion: String,
    pub attachments: Vec<Attachment>,
    #[serde(skip)]
    file_links: Vec<AttachmentLink>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryInput {
    pub id: Option<String>,
    pub repository_id: String,
    pub title: String,
    pub kind: String,
    pub tags: Vec<String>,
    pub markdown: String,
    pub related_ids: Vec<String>,
    pub revision: Option<String>,
    pub source: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ArchiveSource {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<String>,
    pub source_id: String,
    pub session_id: String,
    pub turn_id: String,
    pub input_truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_role: Option<String>,
}

impl ArchiveSource {
    pub fn client(&self) -> &str {
        self.client.as_deref().unwrap_or_else(|| crate::external_sessions::client_of(&self.source_id))
    }
}

#[derive(Clone)]
struct Document {
    meta: Mapping,
    markdown: String,
    revision: String,
}

pub struct Vault {
    pub(crate) project_directory:Option<PathBuf>,
    pub root: PathBuf,
    db: Connection,
    repositories: BTreeMap<String, Repository>,
    warnings: Vec<String>,
}

impl Vault {
    pub fn open(root: &Path) -> Result<Self, String> {
        fs::create_dir_all(root).map_err(|e| format!("无法打开记忆库：{e}"))?;
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        let internal = root.join(".aimemory");
        fs::create_dir_all(&internal).map_err(|e| e.to_string())?;
        let repositories: Vec<Repository> =
            match fs::read_to_string(internal.join("repositories.json")) {
                Ok(json) => {
                    serde_json::from_str(&json).map_err(|e| format!("仓库配置格式错误：{e}"))?
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
                Err(error) => return Err(error.to_string()),
            };
        let mut db = Connection::open(internal.join("index.sqlite")).map_err(|e| e.to_string())?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL;
            CREATE TABLE IF NOT EXISTS memories (
                id TEXT PRIMARY KEY, repository_id TEXT NOT NULL, path TEXT NOT NULL UNIQUE,
                title TEXT NOT NULL, summary TEXT NOT NULL, kind TEXT NOT NULL,
                tags TEXT NOT NULL, updated_at TEXT NOT NULL, markdown TEXT NOT NULL,
                source TEXT, revision TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS memories_repository ON memories(repository_id, updated_at);
            CREATE TABLE IF NOT EXISTS relations (from_id TEXT NOT NULL, to_id TEXT NOT NULL,
                PRIMARY KEY(from_id, to_id));
            CREATE INDEX IF NOT EXISTS relations_target ON relations(to_id);
            CREATE TABLE IF NOT EXISTS memory_inputs (memory_id TEXT PRIMARY KEY, content TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS memory_sources (memory_id TEXT NOT NULL, source_id TEXT NOT NULL, session_id TEXT NOT NULL, PRIMARY KEY(memory_id,source_id));
            CREATE TABLE IF NOT EXISTS registered_files (id TEXT PRIMARY KEY, payload TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS memory_file_links (
                memory_id TEXT NOT NULL, file_id TEXT NOT NULL, source_id TEXT NOT NULL,
                is_current INTEGER NOT NULL, payload TEXT NOT NULL, PRIMARY KEY(memory_id,file_id,source_id)
            );",
        )
        .map_err(|e| e.to_string())?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS memory_code_paths (memory_id TEXT NOT NULL, path TEXT NOT NULL, PRIMARY KEY(memory_id,path));
            CREATE INDEX IF NOT EXISTS memory_code_path ON memory_code_paths(path);")
            .map_err(|e| e.to_string())?;
        let version: i64 = db
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if version < 2 {
            let upgrade = db
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(|e| e.to_string())?;
            let version: i64 = upgrade
                .query_row("PRAGMA user_version", [], |row| row.get(0))
                .map_err(|e| e.to_string())?;
            if version < 2 {
                upgrade
                    .execute_batch(
                        "ALTER TABLE memories ADD COLUMN memory_state TEXT NOT NULL DEFAULT '{}';
                     UPDATE memories SET revision='';
                     PRAGMA user_version=2;",
                    )
                    .map_err(|e| e.to_string())?;
            }
            upgrade.commit().map_err(|e| e.to_string())?;
        }
        topics::initialize(&db, &root)?;
        projects::initialize(&db)?;
        permissions::initialize(&db)?;
        #[cfg(test)]
        crate::projects::initialize(&db)?;
        let mut vault = Self {
            project_directory:None,
            root,
            db,
            repositories: repositories
                .into_iter()
                .map(|r| (r.id.clone(), r))
                .collect(),
            warnings: Vec::new(),
        };
        vault.refresh()?;
        Ok(vault)
    }

    pub fn workspace(&self) -> Result<Workspace, String> {
        let mut repositories: Vec<_> = self.repositories.values().cloned().collect();
        for repository in &mut repositories {
            let count: i64 = self
                .db
                .query_row(
                    "SELECT COUNT(*) FROM memories WHERE repository_id=?1",
                    [&repository.id],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            repository.memory_count = count as usize;
        }
        repositories.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(Workspace {
            root: self.root.display().to_string(),
            projects: self.projects()?,
            repositories,
            warnings: self.warnings.clone(),
        })
    }

    pub fn add_repository(&mut self, input: RepositoryInput) -> Result<Repository, String> {
        let name = repository_name(&input.name)?;
        let remote = normalize_remote(&input.remote)?;
        if let Some(repository) = self.repositories.values().find(|r| r.remote == remote) {
            return Ok(repository.clone());
        }
        let repository = Repository {
            id: repository_id(&remote),
            name: name.into(),
            remote,
            basis: git_basis(), root: None,
            memory_count: 0,
        };
        fs::create_dir_all(self.root.join(&repository.id)).map_err(|e| e.to_string())?;
        self.repositories
            .insert(repository.id.clone(), repository.clone());
        self.persist_repositories()?;
        Ok(repository)
    }

    pub fn ensure_folder_repository(&mut self, id: &str, root: &str) -> Result<Repository, String> {
        let path = Path::new(root).canonicalize().map_err(|e| format!("项目目录 {root} 无法访问：{e}"))?;
        if !path.is_dir() { return Err("项目根目录不是文件夹".into()); }
        let root = path.display().to_string();
        if let Some(other) = self.repositories.values().find(|r| r.id != id && r.basis == "folder" && r.root.as_deref() == Some(&root)) {
            return Err(format!("该目录已属于仓库「{}」", other.name));
        }
        let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
        let repository = match self.repositories.get(id) {
            Some(existing) if existing.basis != "folder" => return Err("仓库身份与文件夹身份冲突".into()),
            Some(existing) => Repository { root: Some(root), ..existing.clone() },
            None => Repository { id: id.into(), name, remote: String::new(), basis: "folder".into(), root: Some(root), memory_count: 0 },
        };
        fs::create_dir_all(self.root.join(id)).map_err(|e| e.to_string())?;
        self.repositories.insert(id.into(), repository.clone());
        self.persist_repositories()?;
        Ok(repository)
    }

    pub fn link_repository_checkout(&mut self, id: &str, path: &str) -> Result<Repository, String> {
        let previous = self.repositories.get(id).ok_or("未找到这个仓库")?;
        let directory = Path::new(path).canonicalize().map_err(|e| e.to_string())?;
        let checkout = crate::code_context::resolve_repositories(&BTreeSet::from([directory]))
            .into_iter()
            .next()
            .ok_or("所选目录不在带有远程地址的 Git 仓库内")?;
        if previous.remote != checkout.remote {
            return Err(format!("所选目录的 Git 地址与「{}」不匹配", previous.name));
        }
        let repository = Repository { root: Some(checkout.root), ..previous.clone() };
        let previous = self.repositories.insert(id.into(), repository.clone()).unwrap();
        if let Err(error) = self.persist_repositories() {
            self.repositories.insert(id.into(), previous);
            return Err(error);
        }
        Ok(repository)
    }

    pub fn update_repository(
        &mut self,
        id: &str,
        input: RepositoryInput,
    ) -> Result<Repository, String> {
        let repository = self.validate_repository_update(id, input)?;
        let previous = &self.repositories[id];
        if previous.name == repository.name && previous.remote == repository.remote {
            return Ok(repository);
        }
        fs::create_dir_all(self.root.join(&repository.id)).map_err(|e| e.to_string())?;
        let mut revisions = BTreeMap::new();
        for memory in self.search(Some(id), "")? {
            let path = Path::new(&memory.path);
            let mut document = parse_document(path)?;
            set(&mut document.meta, "repository_id", &repository.id)?;
            set(&mut document.meta, "repository_name", &repository.name)?;
            set(&mut document.meta, "repository_remote", &repository.remote)?;
            let updated = self.persist_document(
                &memory.id,
                path,
                &document.meta,
                &document.markdown,
                Some(&document.revision),
                &format!("编辑仓库 · {} · {}", repository.name, repository.remote),
            )?;
            revisions.insert(memory.id, (document.revision, updated.revision));
        }
        topics::update_repository(&mut self.db, &self.root, id, &repository.id, &revisions)?;
        if repository.id != id {
            self.update_file_repository(id, &repository.id)?;
            self.db.execute("UPDATE projects SET git_id=?2, default_id=CASE WHEN default_id=?1 THEN ?2 ELSE default_id END WHERE git_id=?1",params![id,repository.id]).map_err(|e|e.to_string())?;
            self.repositories.remove(id);
        }
        self.repositories
            .insert(repository.id.clone(), repository.clone());
        self.persist_repositories()?;
        Ok(repository)
    }

    fn validate_repository_update(
        &self,
        id: &str,
        input: RepositoryInput,
    ) -> Result<Repository, String> {
        let previous = self.repositories.get(id).ok_or("未找到这个仓库")?;
        let name = repository_name(&input.name)?.to_owned();
        if previous.basis == "folder" && !input.remote.trim().is_empty() {
            return Err("文件夹仓库不使用 Git 地址，请在设置中修改项目根目录".into());
        }
        let remote = if previous.remote.is_empty() && input.remote.trim().is_empty() {
            String::new()
        } else {
            normalize_remote(&input.remote)?
        };
        let updated_id = if remote.is_empty() {
            id.to_owned()
        } else {
            repository_id(&remote)
        };
        if updated_id != id {
            if let Some(existing) = self.repositories.get(&updated_id) {
                return Err(format!("该 Git 远程地址已接入仓库「{}」", existing.name));
            }
        }
        let root = (remote == previous.remote).then(|| previous.root.clone()).flatten();
        Ok(Repository {
            id: updated_id,
            name,
            remote,
            basis: previous.basis.clone(), root,
            memory_count: previous.memory_count,
        })
    }

    pub fn delete_repository(&mut self, id: &str) -> Result<(), String> {
        if self.projects()?.iter().any(|p| p.contains(id)) {
            return Err("仓库仍关联项目，请先调整项目的仓库依据".into());
        }
        let repository = self.repositories.get(id).ok_or("未找到这个仓库")?;
        let memories = self.search(Some(id), "")?;
        let ids: BTreeSet<_> = memories.iter().map(|memory| memory.id.as_str()).collect();
        let trash = self.root.join(".aimemory/trash").join(format!(
            "{}-{}",
            id,
            uuid::Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&trash).map_err(|e| e.to_string())?;
        write_atomic(
            &trash.join("repository.json"),
            &serde_json::to_vec_pretty(repository).map_err(|e| e.to_string())?,
        )?;
        topics::trash_repository_files(&self.db, &self.root, id, &trash)?;
        let others = self
            .search(None, "")?
            .into_iter()
            .filter(|m| m.repository_id != id)
            .collect::<Vec<_>>();
        for memory in &others {
            let path = Path::new(&memory.path);
            let mut document = parse_document(path)?;
            let related = strings(&document.meta, "related_ids")?;
            let remaining: Vec<_> = related
                .iter()
                .filter(|target| !ids.contains(target.as_str()))
                .collect();
            if remaining.len() != related.len() {
                set(&mut document.meta, "related_ids", &remaining)?;
                self.persist_document(
                    &memory.id,
                    path,
                    &document.meta,
                    &document.markdown,
                    Some(&document.revision),
                    "删除关联仓库 · 移除已删除记忆的关联",
                )?;
            }
        }
        let mut paths = memories
            .iter()
            .map(|memory| PathBuf::from(&memory.path))
            .collect::<Vec<_>>();
        let directory = self.root.join(id);
        if directory.is_dir() {
            markdown_files(&directory, &mut paths)?;
        }
        paths.sort();
        paths.dedup();
        let other_paths = others
            .iter()
            .map(|memory| Path::new(&memory.path))
            .collect::<BTreeSet<_>>();
        for path in paths
            .iter()
            .filter(|path| !other_paths.contains(path.as_path()))
        {
            let destination = trash
                .join("memories")
                .join(path.strip_prefix(&self.root).map_err(|e| e.to_string())?);
            fs::create_dir_all(destination.parent().unwrap()).map_err(|e| e.to_string())?;
            fs::rename(path, &destination).map_err(|e| e.to_string())?;
        }
        let transaction = self.db.transaction().map_err(|e| e.to_string())?;
        topics::delete_repository_records(&transaction, id)?;
        for memory in &memories {
            for sql in [
                "DELETE FROM relations WHERE from_id=?1 OR to_id=?1",
                "DELETE FROM memory_inputs WHERE memory_id=?1",
                "DELETE FROM memory_sources WHERE memory_id=?1",
                "DELETE FROM memory_code_paths WHERE memory_id=?1",
                "DELETE FROM memory_file_links WHERE memory_id=?1",
                "DELETE FROM memories WHERE id=?1",
            ] {
                transaction
                    .execute(sql, [&memory.id])
                    .map_err(|e| e.to_string())?;
            }
        }
        transaction.commit().map_err(|e| e.to_string())?;
        self.repositories.remove(id);
        self.refresh()
    }

    pub fn refresh(&mut self) -> Result<(), String> {
        let existing = {
            let mut statement = self
                .db
                .prepare("SELECT path,id,revision,markdown,source,memory_state FROM memories")
                .map_err(|e| e.to_string())?;
            let rows = statement
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        (
                            r.get::<_, String>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, String>(3)?,
                            r.get::<_, Option<String>>(4)?,
                            state_row(r)?,
                        ),
                    ))
                })
                .map_err(|e| e.to_string())?;
            rows.collect::<Result<BTreeMap<_, _>, _>>()
                .map_err(|e| e.to_string())?
        };
        let mut paths = Vec::new();
        markdown_files(&self.root, &mut paths)?;
        paths.sort_by_cached_key(|path| {
            (!existing.contains_key(path.to_string_lossy().as_ref()), path.clone())
        });
        let mut records = Vec::new();
        let mut ids = BTreeSet::new();
        self.warnings.clear();
        for path in paths {
            let result = (|| {
                let raw = fs::read_to_string(&path).map_err(|e| e.to_string())?;
                let previous = existing.get(&path.display().to_string());
                if let Some((id, revision, _, _, _)) = previous {
                    if blake3::hash(raw.as_bytes()).to_hex().as_str() == revision
                        && ids.insert(id.clone())
                    {
                        return Ok(None);
                    }
                }
                let mut document = parse_document_text(&raw)?;
                let declared_id = field(&document.meta, "id");
                if let Some(id) = declared_id.as_ref().filter(|id| ids.contains(*id)) {
                    self.warnings.push(format!(
                        "重复记忆 ID {id}，已跳过 {}",
                        path.display()
                    ));
                    return Ok(None);
                }
                let moved = if previous.is_none() {
                    declared_id.and_then(|id| {
                        existing.iter().find(|(old_path, entry)| {
                            let old_path = Path::new(old_path);
                            entry.0 == id && old_path.starts_with(&self.root) && !old_path.is_file()
                        })
                    })
                } else {
                    None
                };
                let observed = previous.or_else(|| moved.map(|(_, entry)| entry));
                if let Some((_, _, old, source, state)) = observed.filter(|entry| {
                    !entry.1.is_empty() && (entry.1 != document.revision || moved.is_some())
                }) {
                    if field(&document.meta, "codex_source_id").is_some()
                        && conclusion(old) != conclusion(&document.markdown)
                    {
                        if let Some(old) = conclusion(old) {
                            document.markdown = memory_markdown::record_change(
                                &document.markdown,
                                old,
                                &format!(
                                    "外部编辑；此前来源：{}",
                                    source.as_deref().unwrap_or("人工内容")
                                ),
                            );
                        }
                        set(&mut document.meta, "conclusion_owner", &"manual")?;
                    }
                    if conclusion(old) != conclusion(&document.markdown) {
                        set(
                            &mut document.meta,
                            "conclusion_as_of",
                            &Utc::now().to_rfc3339(),
                        )?;
                        set(
                            &mut document.meta,
                            "conclusion_state",
                            &ConclusionState::Current,
                        )?;
                        document.meta.remove("superseded_by");
                    }
                    let priority = MemoryState::from_meta(&document.meta)?.priority;
                    if priority != state.priority {
                        set(&mut document.meta, "priority_owner", &Owner::Manual)?;
                        document.meta.remove("priority_reason");
                    }
                    let event = moved
                        .map(|(old_path, _)| {
                            format!("文件移动 · {} → {}", old_path, path.display())
                        })
                        .unwrap_or_else(|| "文件更新 · 刷新记忆库时识别到文件修改".into());
                    document.markdown = memory_markdown::record_update(&document.markdown, &event);
                    set(&mut document.meta, "updated_at", &Utc::now().to_rfc3339())?;
                    let raw = format!(
                        "---\n{}---\n{}",
                        serde_yaml_ng::to_string(&document.meta).map_err(|e| e.to_string())?,
                        document.markdown
                    );
                    write_atomic(&path, raw.as_bytes())?;
                    document = parse_document_text(&raw)?;
                }
                self.load_document(&path, document).map(Some)
            })();
            match result {
                Ok(Some((record, related))) if ids.insert(record.summary.id.clone()) => {
                    records.push((record, related))
                }
                Ok(Some((record, _))) => self.warnings.push(format!(
                    "重复记忆 ID {}，已跳过 {}",
                    record.summary.id,
                    path.display()
                )),
                Ok(None) => {}
                Err(error) => self.warnings.push(format!("{}：{error}", path.display())),
            }
        }
        let changed: BTreeSet<_> = records.iter().map(|(r, _)| r.summary.id.as_str()).collect();
        let transaction = self.db.transaction().map_err(|e| e.to_string())?;
        for (id, _, _, _, _) in existing.values() {
            if !ids.contains(id) || changed.contains(id.as_str()) {
                transaction
                    .execute("DELETE FROM memories WHERE id=?1", [id])
                    .map_err(|e| e.to_string())?;
                transaction
                    .execute("DELETE FROM relations WHERE from_id=?1", [id])
                    .map_err(|e| e.to_string())?;
                transaction
                    .execute("DELETE FROM memory_inputs WHERE memory_id=?1", [id])
                    .map_err(|e| e.to_string())?;
                transaction
                    .execute("DELETE FROM memory_sources WHERE memory_id=?1", [id])
                    .map_err(|e| e.to_string())?;
                files::index_links(&transaction, id, &[])?;
                transaction
                    .execute("DELETE FROM memory_code_paths WHERE memory_id=?1", [id])
                    .map_err(|e| e.to_string())?;
            }
        }
        for (record, related) in &records {
            index_record(&transaction, record, related)?;
        }
        transaction.commit().map_err(|e| e.to_string())?;
        self.refresh_file_index()?;
        self.warnings.extend(topics::sync(&self.db, &self.root)?);
        self.persist_repositories()
    }

    pub fn rebuild(&mut self) -> Result<(), String> {
        self.db.execute_batch("DELETE FROM relations; DELETE FROM memories; DELETE FROM memory_inputs; DELETE FROM memory_sources; DELETE FROM memory_code_paths; DELETE FROM memory_file_links; DELETE FROM registered_files;").map_err(|e| e.to_string())?;
        self.refresh()
    }

    pub fn search(
        &self,
        repository_id: Option<&str>,
        query: &str,
    ) -> Result<Vec<MemorySummary>, String> {
        self.search_in(repository_id, query, None)
    }

    pub fn search_in(
        &self,
        repository_id: Option<&str>,
        query: &str,
        scope: Option<MemoryScope>,
    ) -> Result<Vec<MemorySummary>, String> {
        let mut statement = self.db.prepare("SELECT id,repository_id,title,summary,kind,tags,updated_at,path,markdown,memory_state FROM memories WHERE (?1 IS NULL OR repository_id=?1) ORDER BY updated_at DESC,id").map_err(|e| e.to_string())?;
        let rows = statement
            .query_map([repository_id], |r| {
                Ok((summary_row(r)?, r.get::<_, String>(8)?))
            })
            .map_err(|e| e.to_string())?;
        let query = KeywordQuery::new(query);
        let mut hits = Vec::new();
        for row in rows {
            let (summary, markdown) = row.map_err(|e| e.to_string())?;
            let visible = match scope {
                None => true,
                Some(MemoryScope::Current) => !summary.state.forgotten() && summary.state.current(),
                Some(MemoryScope::Historical) => !summary.state.forgotten(),
                Some(MemoryScope::Forgotten) => summary.state.forgotten(),
            };
            if !visible {
                continue;
            }
            let title = summary.title.to_lowercase();
            let text = format!(
                "{} {} {} {}",
                summary.id,
                summary.summary,
                summary.tags.join(" "),
                markdown
            )
            .to_lowercase();
            let score = query.score(&title, &text);
            if score > 0 {
                hits.push((score, summary));
            }
        }
        hits.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| b.1.updated_at.cmp(&a.1.updated_at))
                .then_with(|| a.1.id.cmp(&b.1.id))
        });
        Ok(hits.into_iter().map(|(_, summary)| summary).collect())
    }

    pub fn graph(&self) -> Result<MemoryGraph, String> {
        let mut graph = self.complete_memory_graph()?;
        graph.nodes.retain(|memory| !memory.state.forgotten());
        let ids: BTreeSet<_> = graph.nodes.iter().map(|node| node.id.as_str()).collect();
        graph.edges.retain(|edge| {
            ids.contains(edge.source.as_str()) && ids.contains(edge.target.as_str())
        });
        if ids.is_empty() {
            return Ok(graph);
        }
        for file in self.list_files()? {
            let mut attached = false;
            for memory in file
                .memories
                .into_iter()
                .filter(|memory| ids.contains(memory.id.as_str()))
            {
                graph.edges.push(MemoryGraphEdge {
                    source: memory.id,
                    target: file.manifest.id.clone(),
                    attachment: Some(AttachmentEdge {
                        version_id: memory.version_id,
                    }),
                });
                attached = true;
            }
            if attached {
                graph.files.push(file.manifest);
            }
        }
        Ok(graph)
    }

    fn complete_memory_graph(&self) -> Result<MemoryGraph, String> {
        let mut statement = self.db.prepare("SELECT id,repository_id,title,summary,kind,tags,updated_at,path,memory_state FROM memories ORDER BY id").map_err(|e| e.to_string())?;
        let nodes = statement
            .query_map([], summary_row)
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        let mut statement = self
            .db
            .prepare(
                "SELECT DISTINCT min(r.from_id,r.to_id) AS source,max(r.from_id,r.to_id) AS target
            FROM relations r
            JOIN memories a ON a.id=r.from_id
            JOIN memories b ON b.id=r.to_id
            WHERE r.from_id<>r.to_id
            ORDER BY source,target",
            )
            .map_err(|e| e.to_string())?;
        let edges = statement
            .query_map([], |row| {
                Ok(MemoryGraphEdge {
                    source: row.get(0)?,
                    target: row.get(1)?,
                    attachment: None,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        Ok(MemoryGraph {
            nodes,
            edges,
            files: Vec::new(),
        })
    }

    pub fn memories_for_session(&self, session: &str) -> Result<Vec<MemorySummary>, String> {
        self.db.prepare("SELECT DISTINCT m.id,m.repository_id,m.title,m.summary,m.kind,m.tags,m.updated_at,m.path,m.memory_state FROM memories m JOIN memory_sources s ON s.memory_id=m.id WHERE s.session_id=?1 ORDER BY m.updated_at DESC")
            .map_err(|e|e.to_string())?.query_map([session], summary_row).map_err(|e|e.to_string())?
            .collect::<Result<Vec<_>,_>>().map_err(|e|e.to_string())
    }

    pub fn read(&self, id: &str) -> Result<MemoryRecord, String> {
        let path: String = self
            .db
            .query_row("SELECT path FROM memories WHERE id=?1", [id], |r| r.get(0))
            .optional()
            .map_err(|e| e.to_string())?
            .ok_or("未找到这条记忆，请刷新记忆库")?;
        let document = parse_document(&PathBuf::from(&path))?;
        let mut record = self.db.query_row("SELECT id,repository_id,title,summary,kind,tags,updated_at,path,memory_state FROM memories WHERE id=?1", [id], summary_row).map_err(|e| e.to_string())?;
        record.title = field(&document.meta, "title")
            .unwrap_or_else(|| title_from_markdown(&document.markdown, &PathBuf::from(&path)));
        record.summary = excerpt(&document.markdown);
        let file_links = files::links(&document.meta)?;
        record.state = MemoryState::from_meta(&document.meta)?;
        record.state.attachment_count = files::attachment_count(&file_links);
        let mut statement = self.db.prepare("SELECT to_id FROM relations WHERE from_id=?1 UNION SELECT from_id FROM relations WHERE to_id=?1").map_err(|e| e.to_string())?;
        let related = statement
            .query_map([id], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        let outgoing = strings(&document.meta, "related_ids")?;
        let conclusion_owner = conclusion_owner(&document);
        let suggestions = memory_markdown::suggestions(&document.markdown);
        let evidence_sources = memory_markdown::evidence_sources(
            &document.markdown,
            &archive_sources(&document.meta)?,
        );
        Ok(MemoryRecord {
            current_conclusion: conclusion(&document.markdown)
                .map(str::to_owned)
                .unwrap_or_else(|| record.summary.clone()),
            conclusion_owner,
            suggestions,
            evidence_sources,
            summary: record,
            attachments: file_links
                .iter()
                .filter(|link| link.current)
                .cloned()
                .map(|link| self.attachment_view(link))
                .collect(),
            file_links,
            markdown: document.markdown,
            source: field(&document.meta, "source"),
            related_ids: related,
            outgoing_related_ids: outgoing,
            code_paths: strings(&document.meta, "code_paths")?,
            revision: document.revision,
        })
    }

    pub fn save(&mut self, input: MemoryInput) -> Result<MemoryRecord, String> {
        self.save_document(input, None, None, None, None)
    }

    pub fn change_state(
        &mut self,
        id: &str,
        revision: &str,
        change: MemoryStateChange,
    ) -> Result<MemoryRecord, String> {
        let record = self.read(id)?;
        if record.revision != revision {
            return Err("记忆已更新，请重新读取后操作".into());
        }
        let path = Path::new(&record.summary.path);
        let mut document = parse_document(path)?;
        let now = Utc::now().to_rfc3339();
        let event = match change {
            MemoryStateChange::SetPriority { priority } => {
                if record.summary.state.priority == priority
                    && record.summary.state.priority_owner == Owner::Manual
                {
                    return Ok(record);
                }
                set_manual_priority(&mut document.meta, priority)?;
                "人工设定优先级"
            }
            MemoryStateChange::Forget | MemoryStateChange::Restore { .. } => {
                let forget = matches!(change, MemoryStateChange::Forget);
                if record.summary.state.forgotten() == forget {
                    return Ok(record);
                }
                let (state, event) = match change {
                    MemoryStateChange::Forget => (RetentionState::Forgotten, "人工遗忘"),
                    MemoryStateChange::Restore { priority: Some(priority) }
                        if priority != record.summary.state.priority =>
                    {
                        set_manual_priority(&mut document.meta, priority)?;
                        (RetentionState::Active, "人工恢复并设定优先级")
                    }
                    _ => (RetentionState::Active, "人工恢复"),
                };
                set(&mut document.meta, "retention_state", &state)?;
                set(&mut document.meta, "retention_owner", &Owner::Manual)?;
                set(&mut document.meta, "retention_reason", &event)?;
                set(&mut document.meta, "retention_changed_at", &now)?;
                event
            }
        };
        set(&mut document.meta, "updated_at", &now)?;
        self.persist_document(
            id,
            path,
            &document.meta,
            &document.markdown,
            Some(revision),
            event,
        )
    }

    pub fn adopt_suggestion(
        &mut self,
        id: &str,
        source_id: &str,
        revision: &str,
    ) -> Result<MemoryRecord, String> {
        let record = self.read(id)?;
        if record.revision != revision {
            return Err("正文已更新，请读取最新结论和建议后再采用".into());
        }
        let suggestion = record
            .suggestions
            .iter()
            .find(|s| s.source_id == source_id)
            .ok_or("未找到这条建议，请刷新记忆")?;
        let path = Path::new(&record.summary.path);
        let mut document = parse_document(path)?;
        let body = memory_markdown::remove_suggestion(&document.markdown, source_id);
        let body = memory_markdown::replace_conclusion(&body, &suggestion.summary);
        let body = memory_markdown::record_change(
            &body,
            conclusion(&document.markdown).unwrap_or(&record.summary.summary),
            &format!(
                "人工确认采用建议；建议来源：{source_id}；此前归属：{}",
                record.conclusion_owner
            ),
        );
        set(&mut document.meta, "conclusion_owner", &"manual")?;
        set(
            &mut document.meta,
            "conclusion_as_of",
            &Utc::now().to_rfc3339(),
        )?;
        let mut statuses: BTreeMap<String, ConclusionState> =
            meta_map(&document.meta, "suggested_conclusion_states")?;
        let state = statuses.remove(source_id).unwrap_or_default();
        if statuses.is_empty() {
            document.meta.remove("suggested_conclusion_states");
        } else {
            set(&mut document.meta, "suggested_conclusion_states", &statuses)?;
        }
        set(&mut document.meta, "conclusion_state", &state)?;
        document.meta.remove("superseded_by");
        set(&mut document.meta, "updated_at", &Utc::now().to_rfc3339())?;
        self.persist_document(
            id,
            path,
            &document.meta,
            &body,
            Some(revision),
            &format!("采用建议 · 来源 {source_id}，由人工确认当前结论"),
        )
    }

    pub fn save_archive(
        &mut self,
        id: &str,
        input: MemoryInput,
        source: &ArchiveSource,
        code_paths: &[String],
        extraction: Option<&ExtractedMemory>,
    ) -> Result<MemoryRecord, String> {
        let exists = self
            .db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM memories WHERE id=?1)",
                [id],
                |r| r.get::<_, bool>(0),
            )
            .map_err(|e| e.to_string())?;
        if exists {
            return self.read(id);
        }
        self.save_document(input, Some(id), Some(source), Some(code_paths), extraction)
    }

    pub fn memories_for_code(
        &self,
        repository_id: &str,
        paths: &[String],
    ) -> Result<Vec<String>, String> {
        let mut statement = self.db.prepare("SELECT DISTINCT m.id FROM memories m JOIN memory_code_paths p ON p.memory_id=m.id WHERE m.repository_id=?1 AND p.path IN (SELECT value FROM json_each(?2)) ORDER BY m.id").map_err(|e| e.to_string())?;
        let rows = statement
            .query_map(
                params![
                    repository_id,
                    serde_json::to_string(paths).map_err(|e| e.to_string())?
                ],
                |row| row.get(0),
            )
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    pub fn extend_archive(
        &mut self,
        id: &str,
        repository_id: &str,
        memory: &crate::model_api::ExtractedMemory,
        source: &ArchiveSource,
        previous_auto_summary: Option<&str>,
    ) -> Result<MemoryRecord, String> {
        let path: String = self
            .db
            .query_row(
                "SELECT path FROM memories WHERE id=?1 AND repository_id=?2",
                params![id, repository_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?
            .ok_or("未找到本仓库中的归档事项")?;
        let path = Path::new(&path);
        let mut document = parse_document(path)?;
        let sources = archive_sources(&document.meta)?;
        if sources.iter().any(|s| s.source_id == source.source_id) {
            return self.read(id);
        }
        let has_initial_archive = field(&document.meta, "codex_source_id").is_some();
        if has_initial_archive && field(&document.meta, "archive_summary_hash").is_none() {
            if let Some(baseline) = previous_auto_summary
                .filter(|baseline| Some(baseline.trim()) == conclusion(&document.markdown))
            {
                set(
                    &mut document.meta,
                    "archive_summary_hash",
                    &blake3::hash(baseline.trim().as_bytes())
                        .to_hex()
                        .to_string(),
                )?;
            }
        }
        let state = MemoryState::from_meta(&document.meta)?;
        if state.forgotten() {
            return self.read(id);
        }
        let priority_changed = apply_auto_priority(&mut document.meta, memory)?;
        let files_changed = self.capture_archive_files(
            repository_id,
            &mut document.meta,
            source,
            &memory.file_paths,
        )?;
        let owner = conclusion_owner(&document);
        let previous = conclusion(&document.markdown).unwrap_or("");
        let mut markdown = document.markdown.clone();
        let mut event = "补充依据";
        let transition = match memory.conclusion_change {
            Some(ConclusionChange::Current) => Some(ConclusionState::Current),
            Some(ConclusionChange::Withdrawn) => Some(ConclusionState::Withdrawn),
            _ => None,
        };
        let state_changed = transition.is_some_and(|new_state| state.conclusion_state != new_state);
        let older_source = state
            .conclusion_as_of
            .as_deref()
            .zip(source.completed_at.as_deref())
            .and_then(|(current, source)| {
                Some((
                    DateTime::parse_from_rfc3339(current).ok()?,
                    DateTime::parse_from_rfc3339(source).ok()?,
                ))
            })
            .is_some_and(|(current, source)| source < current);
        let needs_review =
            memory.conclusion_change == Some(ConclusionChange::NeedsReview) || older_source;
        let replacement = previous != memory.summary.trim()
            && memory.conclusion_change != Some(ConclusionChange::Unchanged);
        if !memory.file_paths.is_empty()
            && sources.iter().any(|previous| previous.client() == source.client())
            && !files_changed
            && !priority_changed
            && !replacement
            && !state_changed
            && !needs_review
            && memory.details.trim().is_empty()
            && document.markdown.contains(&memory.evidence)
            && includes_all(&strings(&document.meta, "tags")?, &memory.tags)
            && includes_all(&strings(&document.meta, "code_paths")?, &memory.code_paths)
            && includes_all(
                &strings(&document.meta, "related_ids")?,
                &memory.related_ids,
            )
        {
            return self.read(id);
        }
        if replacement
            || state_changed
            || memory.conclusion_change == Some(ConclusionChange::NeedsReview)
        {
            if owner == "auto" && !needs_review {
                event = "更新结论与依据";
                markdown = memory_markdown::replace_conclusion(&markdown, &memory.summary);
                set(
                    &mut document.meta,
                    "conclusion_state",
                    &transition.unwrap_or(ConclusionState::Current),
                )?;
                set(&mut document.meta, "conclusion_as_of", &source.completed_at)?;
                document.meta.remove("superseded_by");
                markdown = memory_markdown::record_change(
                    &markdown,
                    previous,
                    &format!(
                        "自动结论；来源：{}",
                        sources
                            .iter()
                            .map(|s| s.source_id.as_str())
                            .collect::<Vec<_>>()
                            .join("、")
                    ),
                );
                set(
                    &mut document.meta,
                    "archive_summary_hash",
                    &blake3::hash(memory.summary.trim().as_bytes())
                        .to_hex()
                        .to_string(),
                )?;
            } else {
                event = "补充依据与待采用建议";
                if let Some(ConclusionState::Withdrawn) = transition {
                    let mut statuses: BTreeMap<String, ConclusionState> =
                        meta_map(&document.meta, "suggested_conclusion_states")?;
                    statuses.insert(source.source_id.clone(), ConclusionState::Withdrawn);
                    set(&mut document.meta, "suggested_conclusion_states", &statuses)?;
                }
                markdown = memory_markdown::append_section(
                    &markdown,
                    "待采用建议",
                    &format!(
                        "### 建议 · {}\n\n<!-- suggestion:{} -->\n\n{}",
                        source.turn_id,
                        source.source_id,
                        memory.summary.trim()
                    ),
                );
            }
        }
        if !memory.details.trim().is_empty() {
            markdown =
                memory_markdown::append_section(&markdown, "详细说明", memory.details.trim());
        }
        markdown = memory_markdown::append_section(
            &markdown,
            "原文依据",
            &source_evidence(source, &memory.evidence),
        );
        let mut tags = strings(&document.meta, "tags")?;
        for tag in &memory.tags {
            if !tags.contains(tag) {
                tags.push(tag.clone());
            }
        }
        let mut followups: Vec<_> = sources.into_iter().skip(usize::from(has_initial_archive)).collect();
        followups.push(source.clone());
        let mut code_paths = strings(&document.meta, "code_paths")?;
        code_paths.extend(memory.code_paths.iter().cloned());
        code_paths.sort();
        code_paths.dedup();
        let mut related = strings(&document.meta, "related_ids")?;
        related.extend(memory.related_ids.iter().cloned());
        related.sort();
        related.dedup();
        set(&mut document.meta, "code_paths", &code_paths)?;
        set(&mut document.meta, "related_ids", &related)?;
        set(&mut document.meta, "codex_followups", &followups)?;
        set(&mut document.meta, "tags", &tags)?;
        set(&mut document.meta, "conclusion_owner", &owner)?;
        set(
            &mut document.meta,
            "updated_at",
            &Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        )?;
        self.persist_document(
            id,
            path,
            &document.meta,
            &markdown,
            Some(&document.revision),
            &format!(
                "自动续写 · {} · {} · {event}",
                crate::external_sessions::label_for_client(source.client()),
                source.source_id,
            ),
        )
    }

    fn save_document(
        &mut self,
        input: MemoryInput,
        archive_id: Option<&str>,
        source: Option<&ArchiveSource>,
        code_paths: Option<&[String]>,
        extraction: Option<&ExtractedMemory>,
    ) -> Result<MemoryRecord, String> {
        validate_memory(&input)?;
        let mut body = input.markdown.clone();
        let mut update = if let Some(source) = source {
            format!("自动归档 · {}", crate::external_sessions::label_for_client(source.client()))
        } else {
            "人工创建记忆".to_string()
        };
        let repository = self
            .repositories
            .get(&input.repository_id)
            .cloned()
            .ok_or("请选择有效仓库")?;
        let (id, path, mut meta, previous_revision) = match input.id {
            Some(id) => {
                let existing = self.read(&id)?;
                if input.revision.as_deref() != Some(existing.revision.as_str()) {
                    return Err(
                        "正文已被其他编辑器修改，请重新读取后再编辑。当前输入仍保留。".into(),
                    );
                }
                if existing.summary.repository_id != input.repository_id {
                    return Err("编辑记忆时请保留原仓库".into());
                }
                let mut fields = Vec::new();
                if input.title.trim() != existing.summary.title {
                    fields.push("标题");
                }
                if input.kind.trim() != existing.summary.kind {
                    fields.push("类型");
                }
                if input.tags != existing.summary.tags {
                    fields.push("标签");
                }
                if input.markdown != existing.markdown {
                    fields.push("正文");
                }
                if input.related_ids != existing.outgoing_related_ids {
                    fields.push("关联");
                }
                if input.source != existing.source {
                    fields.push("来源说明");
                }
                if fields.is_empty() {
                    return Ok(existing);
                }
                update = format!("人工编辑 · {}", fields.join("、"));
                let path = PathBuf::from(existing.summary.path);
                let mut document = parse_document(&path)?;
                let owner = if conclusion(&body) != conclusion(&document.markdown) {
                    set(
                        &mut document.meta,
                        "conclusion_as_of",
                        &Utc::now().to_rfc3339(),
                    )?;
                    set(
                        &mut document.meta,
                        "conclusion_state",
                        &ConclusionState::Current,
                    )?;
                    document.meta.remove("superseded_by");
                    if let Some(old) = conclusion(&document.markdown) {
                        body = memory_markdown::record_change(
                            &body,
                            old,
                            &format!(
                                "人工编辑；此前来源：{}",
                                existing.source.as_deref().unwrap_or("人工内容")
                            ),
                        );
                    }
                    "manual".to_string()
                } else {
                    conclusion_owner(&document)
                };
                set(&mut document.meta, "conclusion_owner", &owner)?;
                (id, path, document.meta, Some(existing.revision))
            }
            None => {
                let id = archive_id
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("MEM-{}", uuid::Uuid::new_v4().simple()));
                let path = self.root.join(&repository.id).join(format!("{id}.md"));
                (id, path, Mapping::new(), None)
            }
        };
        let now = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        if !meta.contains_key(Value::String("created_at".into())) {
            set(&mut meta, "created_at", &now)?;
            if source.is_none() {
                set(&mut meta, "conclusion_as_of", &now)?;
            }
        }
        set(&mut meta, "id", &id)?;
        set(&mut meta, "repository_id", &repository.id)?;
        set(&mut meta, "repository_name", &repository.name)?;
        set(&mut meta, "repository_remote", &repository.remote)?;
        set(&mut meta, "title", &input.title.trim())?;
        set(&mut meta, "kind", &input.kind.trim())?;
        set(&mut meta, "tags", &input.tags)?;
        set(&mut meta, "related_ids", &input.related_ids)?;
        set(&mut meta, "source", &input.source)?;
        set(&mut meta, "updated_at", &now)?;
        if let Some(code_paths) = code_paths {
            set(&mut meta, "code_paths", &code_paths)?;
        }
        if let Some(source) = source {
            set(&mut meta, "codex_source_id", &source.source_id)?;
            set(&mut meta, "archive_client", &source.client())?;
            if let Some(time) = &source.completed_at {
                set(&mut meta, "codex_completed_at", time)?;
                set(&mut meta, "conclusion_as_of", time)?;
            }
            if let Some(memory) = extraction {
                apply_auto_priority(&mut meta, memory)?;
                self.capture_archive_files(&repository.id, &mut meta, source, &memory.file_paths)?;
                if memory.conclusion_change == Some(ConclusionChange::Withdrawn) {
                    set(&mut meta, "conclusion_state", &ConclusionState::Withdrawn)?;
                }
            }
            set(&mut meta, "codex_session_id", &source.session_id)?;
            set(&mut meta, "codex_turn_id", &source.turn_id)?;
            set(&mut meta, "codex_message_role", &source.message_role)?;
            set(&mut meta, "conclusion_owner", &"auto")?;
            set(
                &mut meta,
                "archive_summary_hash",
                &blake3::hash(conclusion(&body).unwrap_or("").as_bytes())
                    .to_hex()
                    .to_string(),
            )?;
            if let Some(section) = memory_markdown::section_ranges(&body)
                .into_iter()
                .find(|s| s.info.title == "原文依据")
            {
                body.insert_str(
                    section.body_start,
                    &format!("\n{}\n", source_evidence_heading(source)),
                );
            }
            set(
                &mut meta,
                "archive_input_truncated",
                &source.input_truncated,
            )?;
        }
        self.persist_document(
            &id,
            &path,
            &meta,
            &body,
            previous_revision.as_deref(),
            &update,
        )
    }

    fn persist_document(
        &mut self,
        id: &str,
        path: &Path,
        meta: &Mapping,
        body: &str,
        previous_revision: Option<&str>,
        update: &str,
    ) -> Result<MemoryRecord, String> {
        let markdown = format!(
            "---\n{}---\n{}",
            serde_yaml_ng::to_string(meta).map_err(|e| e.to_string())?,
            memory_markdown::record_update(body, update)
        );
        // Recheck immediately before replacement because Markdown is also editable outside the app.
        if let Some(revision) = previous_revision {
            if parse_document(path)?.revision != revision {
                return Err("正文已在外部更新，请重新读取后再保存".into());
            }
        }
        write_atomic(path, markdown.as_bytes())?;
        let (record, related) = self.load_document(path, parse_document_text(&markdown)?)?;
        let transaction = self.db.transaction().map_err(|e| e.to_string())?;
        transaction
            .execute("DELETE FROM memories WHERE id=?1", [id])
            .map_err(|e| e.to_string())?;
        transaction
            .execute("DELETE FROM relations WHERE from_id=?1", [id])
            .map_err(|e| e.to_string())?;
        index_record(&transaction, &record, &related)?;
        transaction.commit().map_err(|e| e.to_string())?;
        self.read(id)
    }

    fn load_document(
        &mut self,
        path: &Path,
        document: Document,
    ) -> Result<(MemoryRecord, Vec<String>), String> {
        let relative = path.strip_prefix(&self.root).map_err(|e| e.to_string())?;
        let remote = field(&document.meta, "repository_remote").filter(|s| !s.trim().is_empty());
        let declared_id = field(&document.meta, "repository_id");
        if declared_id
            .as_ref()
            .is_some_and(|id| id.is_empty() || id == "." || id == ".." || id.contains(['/', '\\']))
        {
            return Err("repository_id 必须是单个目录名称".into());
        }
        let folder = relative
            .parent()
            .and_then(Path::file_name)
            .and_then(|n| n.to_str())
            .unwrap_or("本地记忆");
        let repository_id = if let Some(remote) = &remote {
            repository_id(&normalize_remote(remote)?)
        } else {
            declared_id.clone().unwrap_or_else(|| folder.to_string())
        };
        let repository = self
            .repositories
            .entry(repository_id.clone())
            .or_insert_with(|| Repository {
                id: repository_id.clone(),
                name: field(&document.meta, "repository_name")
                    .unwrap_or_else(|| folder.to_string()),
                remote: remote.unwrap_or_default(),
                basis: git_basis(), root: None,
                memory_count: 0,
            });
        let id = field(&document.meta, "id").unwrap_or_else(|| {
            format!(
                "MD-{}",
                &blake3::hash(relative.to_string_lossy().as_bytes()).to_hex()[..16]
            )
        });
        let updated_at = field(&document.meta, "updated_at").unwrap_or_else(|| {
            fs::metadata(path)
                .and_then(|m| m.modified())
                .map(|t| DateTime::<Utc>::from(t).to_rfc3339())
                .unwrap_or_default()
        });
        let related = strings(&document.meta, "related_ids")?;
        let file_links = files::links(&document.meta)?;
        let mut state = MemoryState::from_meta(&document.meta)?;
        state.attachment_count = files::attachment_count(&file_links);
        let record = MemoryRecord {
            current_conclusion: conclusion(&document.markdown)
                .map(str::to_owned)
                .unwrap_or_else(|| excerpt(&document.markdown)),
            conclusion_owner: conclusion_owner(&document),
            suggestions: memory_markdown::suggestions(&document.markdown),
            evidence_sources: memory_markdown::evidence_sources(
                &document.markdown,
                &archive_sources(&document.meta)?,
            ),
            summary: MemorySummary {
                id,
                repository_id: repository.id.clone(),
                title: field(&document.meta, "title")
                    .unwrap_or_else(|| title_from_markdown(&document.markdown, path)),
                summary: excerpt(&document.markdown),
                kind: field(&document.meta, "kind").unwrap_or_else(|| "手动记忆".into()),
                tags: strings(&document.meta, "tags")?,
                updated_at,
                path: path.display().to_string(),
                embedding_status: "unconfigured".into(),
                embedding_error: None,
                state,
            },
            attachments: Vec::new(),
            file_links,
            markdown: document.markdown,
            related_ids: related.clone(),
            outgoing_related_ids: related.clone(),
            code_paths: strings(&document.meta, "code_paths")?,
            source: field(&document.meta, "source"),
            revision: document.revision,
        };
        Ok((record, related))
    }

    fn persist_repositories(&self) -> Result<(), String> {
        let json = serde_json::to_vec_pretty(&self.repositories.values().collect::<Vec<_>>())
            .map_err(|e| e.to_string())?;
        write_atomic(&self.root.join(".aimemory/repositories.json"), &json)
    }
}

fn repository_name(name: &str) -> Result<&str, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("请输入仓库名称".into());
    }
    Ok(name)
}

pub(crate) struct KeywordQuery {
    query: String,
    terms: BTreeSet<String>,
    literals: Vec<String>,
    versions: BTreeSet<String>,
}

impl KeywordQuery {
    pub(crate) fn new(query: &str) -> Self {
        let identifiers = query
            .split(|c: char| {
                !c.is_ascii_alphanumeric() && !matches!(c, '/' | '\\' | '.' | '_' | '-' | ':')
            })
            .map(|s| s.trim_matches(['.', ':']))
            .filter(|s| s.len() > 1)
            .collect::<Vec<_>>();
        let literals = identifiers
            .iter()
            .filter(|s| {
                s.contains(['/', '\\', '.', '_', '-', ':'])
                    || s.len() >= 3
                        && (s.chars().any(|c| c.is_ascii_digit())
                            || s.chars().all(|c| c.is_ascii_uppercase())
                            || s.chars().skip(1).any(|c| c.is_ascii_uppercase()))
            })
            .map(|s| s.to_lowercase())
            .collect();
        let versions: BTreeSet<String> = identifiers
            .iter()
            .filter_map(|token| version_token(token))
            .collect();
        let query = query.trim().to_lowercase();
        let mut terms: BTreeSet<String> = query.split_whitespace().map(str::to_string).collect();
        terms.extend(identifiers.iter().map(|s| s.to_lowercase()));
        terms.extend(versions.iter().cloned());
        let chars: Vec<_> = query.chars().collect();
        for pair in chars.windows(2) {
            if pair.iter().all(|c| ('\u{4e00}'..='\u{9fff}').contains(c)) {
                terms.insert(pair.iter().collect());
            }
        }
        Self {
            query,
            terms,
            literals,
            versions,
        }
    }

    pub(crate) fn score(&self, title: &str, text: &str) -> usize {
        if self.query.is_empty() {
            return 1;
        }
        usize::from(title.contains(&self.query)) * 100
            + usize::from(text.contains(&self.query)) * 30
            + self
                .terms
                .iter()
                .map(|term| {
                    usize::from(title.contains(term)) * 6 + usize::from(text.contains(term))
                })
                .sum::<usize>()
    }

    pub(crate) fn literal_match(&self, text: &str) -> bool {
        self.literals.iter().any(|token| text.contains(token))
    }

    pub(crate) fn has_versions(&self) -> bool {
        !self.versions.is_empty()
    }

    pub(crate) fn version_matches(&self, text: &str) -> bool {
        self.versions.is_empty()
            || text
                .split(|c: char| !(c.is_ascii_alphanumeric() || c == '.'))
                .filter_map(version_token)
                .any(|version| self.versions.contains(&version))
    }

    pub(crate) fn exact_basis(&self, text: &str) -> Option<&'static str> {
        if self.versions.len() > 1 {
            return None;
        }
        if let Some(version) = version_token(&self.query) {
            return text
                .split(|c: char| !(c.is_ascii_alphanumeric() || c == '.'))
                .filter_map(version_token)
                .any(|token| token == version)
                .then_some("version");
        }
        if let [literal] = self.literals.as_slice() {
            if literal == &self.query
                && (literal.contains(['/', '\\', '.', '_', '-', ':'])
                    || literal.chars().any(|c| c.is_ascii_digit())
                    || literal.chars().any(|c| c.is_ascii_lowercase())
                        && self.query.chars().count() >= 8)
            {
                return exact_identifier(text, literal).then_some("identifier");
            }
        }
        (self.query.chars().count() >= 4 && text.contains(&self.query)).then_some("phrase")
    }

    pub(crate) fn has_literals(&self) -> bool {
        !self.literals.is_empty()
    }
}

fn version_token(token: &str) -> Option<String> {
    let token = token.trim_matches('.');
    let token = token.strip_prefix(['v', 'V']).unwrap_or(token);
    let mut parts = token.split('.');
    let is_number = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    (parts
        .by_ref()
        .take(3)
        .filter(|part| is_number(part))
        .count()
        == 3
        && parts.next().is_none())
    .then(|| token.to_owned())
}

fn exact_identifier(text: &str, token: &str) -> bool {
    let part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
    text.match_indices(token).any(|(start, _)| {
        !text[..start].chars().next_back().is_some_and(part)
            && !text[start + token.len()..].chars().next().is_some_and(part)
    })
}

fn index_record(
    transaction: &rusqlite::Transaction<'_>,
    record: &MemoryRecord,
    related: &[String],
) -> Result<(), String> {
    let s = &record.summary;
    files::index_links(transaction, &s.id, &record.file_links)?;
    transaction
        .execute(
            "INSERT INTO memories VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
            params![
                s.id,
                s.repository_id,
                s.path,
                s.title,
                s.summary,
                s.kind,
                serde_json::to_string(&s.tags).unwrap(),
                s.updated_at,
                record.markdown,
                record.source,
                record.revision,
                serde_json::to_string(&s.state).map_err(|e| e.to_string())?,
            ],
        )
        .map_err(|e| e.to_string())?;
    transaction.execute("INSERT INTO memory_inputs VALUES(?1,?2) ON CONFLICT(memory_id) DO UPDATE SET content=excluded.content", params![s.id, memory_markdown::retrieval_text(&s.title, &record.markdown, &s.tags)]).map_err(|e| e.to_string())?;
    transaction
        .execute("DELETE FROM memory_sources WHERE memory_id=?1", [&s.id])
        .map_err(|e| e.to_string())?;
    for source in &record.evidence_sources {
        transaction
            .execute(
                "INSERT INTO memory_sources VALUES(?1,?2,?3)",
                params![s.id, source.source_id, source.session_id],
            )
            .map_err(|e| e.to_string())?;
    }
    for target in related {
        transaction
            .execute(
                "INSERT OR IGNORE INTO relations VALUES(?1,?2)",
                params![s.id, target],
            )
            .map_err(|e| e.to_string())?;
    }
    transaction
        .execute("DELETE FROM memory_code_paths WHERE memory_id=?1", [&s.id])
        .map_err(|e| e.to_string())?;
    for path in &record.code_paths {
        transaction
            .execute(
                "INSERT OR IGNORE INTO memory_code_paths VALUES(?1,?2)",
                params![s.id, path],
            )
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn conclusion_owner(document: &Document) -> String {
    let hash = blake3::hash(conclusion(&document.markdown).unwrap_or("").as_bytes()).to_hex();
    if field(&document.meta, "conclusion_owner").as_deref() != Some("manual")
        && field(&document.meta, "archive_summary_hash").as_deref() == Some(hash.as_str())
    {
        "auto".into()
    } else {
        "manual".into()
    }
}

fn meta_map<T: serde::de::DeserializeOwned + Default>(
    meta: &Mapping,
    key: &str,
) -> Result<T, String> {
    meta.get(key)
        .cloned()
        .map(serde_yaml_ng::from_value)
        .transpose()
        .map(|value| value.unwrap_or_default())
        .map_err(|e| e.to_string())
}

fn includes_all(existing: &[String], requested: &[String]) -> bool {
    requested.iter().all(|item| existing.contains(item))
}

fn set_manual_priority(meta: &mut Mapping, priority: Priority) -> Result<(), String> {
    set(meta, "priority", &priority)?;
    set(meta, "priority_owner", &Owner::Manual)?;
    meta.remove("priority_reason");
    Ok(())
}

fn apply_auto_priority(meta: &mut Mapping, memory: &ExtractedMemory) -> Result<bool, String> {
    let Some(priority) = memory.priority else {
        return Ok(false);
    };
    let before = MemoryState::from_meta(meta)?;
    if before.priority_owner == Owner::Manual {
        return Ok(false);
    }
    let priority = match priority {
        ArchivePriority::Reference => Priority::Reference,
        ArchivePriority::Normal => Priority::Normal,
        ArchivePriority::Important => Priority::Important,
    };
    if priority == before.priority && memory.priority_reason == before.priority_reason {
        return Ok(false);
    }
    set(meta, "priority", &priority)?;
    set(meta, "priority_reason", &memory.priority_reason)?;
    Ok(true)
}

fn archive_sources(meta: &Mapping) -> Result<Vec<ArchiveSource>, String> {
    let mut sources = Vec::new();
    if let Some(source_id) = field(meta, "codex_source_id") {
        sources.push(ArchiveSource {
            completed_at: field(meta, "codex_completed_at"),
            client: field(meta, "archive_client"),
            source_id,
            session_id: field(meta, "codex_session_id").unwrap_or_default(),
            turn_id: field(meta, "codex_turn_id").unwrap_or_default(),
            input_truncated: meta
                .get("archive_input_truncated")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            message_role: field(meta, "codex_message_role"),
        });
    }
    if let Some(value) = meta.get("codex_followups") {
        sources.extend(
            serde_yaml_ng::from_value::<Vec<ArchiveSource>>(value.clone())
                .map_err(|e| format!("归档来源格式错误：{e}"))?,
        );
    }
    Ok(sources)
}

fn source_evidence_heading(source: &ArchiveSource) -> String {
    format!(
        "<!-- source:{} -->\n\n**{} · 会话 {} · 轮次 {}**",
        source.source_id,
        crate::external_sessions::label_for_client(source.client()),
        source.session_id,
        source.turn_id,
    )
}

fn source_evidence(source: &ArchiveSource, evidence: &str) -> String {
    let quote = evidence
        .split('\n')
        .map(|line| format!("> {line}"))
        .collect::<Vec<_>>()
        .join("\n");
    format!("{}\n\n{quote}", source_evidence_heading(source))
}

fn summary_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<MemorySummary> {
    let tags: String = row.get(5)?;
    Ok(MemorySummary {
        id: row.get(0)?,
        repository_id: row.get(1)?,
        title: row.get(2)?,
        summary: row.get(3)?,
        kind: row.get(4)?,
        tags: serde_json::from_str(&tags).unwrap_or_default(),
        updated_at: row.get(6)?,
        path: row.get(7)?,
        embedding_status: "unconfigured".into(),
        embedding_error: None,
        state: state_row(row)?,
    })
}

pub(crate) fn state_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<MemoryState> {
    let index = row.as_ref().column_index("memory_state")?;
    let raw: String = row.get(index)?;
    serde_json::from_str(&raw).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(index, rusqlite::types::Type::Text, Box::new(e))
    })
}

fn validate_memory(input: &MemoryInput) -> Result<(), String> {
    if input.title.trim().is_empty() {
        return Err("请输入记忆标题".into());
    }
    if input.markdown.trim().is_empty() {
        return Err("请输入 Markdown 正文".into());
    }
    if input.kind.trim().is_empty() {
        return Err("请选择记忆类型".into());
    }
    Ok(())
}

pub fn normalize_remote(remote: &str) -> Result<String, String> {
    let remote = remote.trim().trim_end_matches('/').trim_end_matches(".git");
    let normalized = if !remote.contains("://") {
        let (host, path) = remote
            .split_once(':')
            .ok_or("请输入 Git HTTPS 或 SSH 远程地址")?;
        let host = host.rsplit('@').next().unwrap_or(host);
        format!("https://{host}/{path}")
    } else {
        remote.to_string()
    };
    let parsed = url::Url::parse(&normalized).map_err(|_| "Git 远程地址格式不正确")?;
    if !matches!(parsed.scheme(), "https" | "http" | "ssh" | "git")
        || parsed.host_str().is_none()
        || parsed.path().trim_matches('/').is_empty()
    {
        return Err("请输入包含仓库路径的 Git HTTPS 或 SSH 远程地址".into());
    }
    let host = parsed.host_str().unwrap().to_lowercase();
    let port = parsed
        .port()
        .filter(|p| !(parsed.scheme() == "ssh" && *p == 22))
        .map(|p| format!(":{p}"))
        .unwrap_or_default();
    Ok(format!(
        "https://{host}{port}{}",
        parsed.path().trim_end_matches('/').trim_end_matches(".git")
    ))
}

pub(crate) fn repository_id(remote: &str) -> String {
    let name: String = remote
        .rsplit('/')
        .next()
        .unwrap_or("repository")
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    format!(
        "{}-{}",
        name,
        &blake3::hash(remote.as_bytes()).to_hex()[..8]
    )
}

fn parse_document(path: &Path) -> Result<Document, String> {
    let raw = fs::read_to_string(path).map_err(|e| e.to_string())?;
    parse_document_text(&raw)
}

fn parse_document_text(raw: &str) -> Result<Document, String> {
    let revision = blake3::hash(raw.as_bytes()).to_hex().to_string();
    let text = raw.trim_start_matches('\u{feff}');
    let mut lines = text.split_inclusive('\n');
    let first = lines.next().unwrap_or("");
    if first.trim_end() != "---" {
        return Ok(Document {
            meta: Mapping::new(),
            markdown: text.to_string(),
            revision,
        });
    }
    let mut offset = first.len();
    let header_start = offset;
    for line in lines {
        if matches!(line.trim_end(), "---" | "...") {
            let header = &text[header_start..offset];
            let meta = if header.trim().is_empty() {
                Mapping::new()
            } else {
                serde_yaml_ng::from_str::<Mapping>(header)
                    .map_err(|e| format!("Markdown 元数据格式错误：{e}"))?
            };
            return Ok(Document {
                meta,
                markdown: text[offset + line.len()..].to_string(),
                revision,
            });
        }
        offset += line.len();
    }
    Err("Markdown 元数据缺少结束分隔线".into())
}

mod files;
mod reconcile;
pub use reconcile::{ReconcileCandidate, ReconcileSelection};
pub mod transfer;

fn markdown_files(directory: &Path, paths: &mut Vec<PathBuf>) -> Result<(), String> {
    for entry in fs::read_dir(directory).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        if kind.is_dir() {
            markdown_files(&entry.path(), paths)?;
        } else if kind.is_file()
            && entry
                .path()
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("md"))
        {
            paths.push(entry.path());
        }
    }
    Ok(())
}

fn field(meta: &Mapping, name: &str) -> Option<String> {
    meta.get(Value::String(name.into()))
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn strings(meta: &Mapping, name: &str) -> Result<Vec<String>, String> {
    match meta.get(Value::String(name.into())) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(value) => {
            serde_yaml_ng::from_value(value.clone()).map_err(|_| format!("{name} 必须是文字列表"))
        }
    }
}

fn set(meta: &mut Mapping, name: &str, value: &impl Serialize) -> Result<(), String> {
    meta.insert(
        Value::String(name.into()),
        serde_yaml_ng::to_value(value).map_err(|e| e.to_string())?,
    );
    Ok(())
}

fn title_from_markdown(markdown: &str, path: &Path) -> String {
    markdown
        .lines()
        .find_map(|line| line.strip_prefix("# "))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            path.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string()
        })
}

pub fn write_atomic(path: &Path, contents: &[u8]) -> Result<(), String> {
    let parent = path.parent().ok_or("保存路径无效")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let mut file = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    file.write_all(contents)
        .and_then(|_| file.as_file().sync_all())
        .map_err(|e| e.to_string())?;
    file.persist(path)
        .map_err(|e| format!("无法保存文件：{e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests;
