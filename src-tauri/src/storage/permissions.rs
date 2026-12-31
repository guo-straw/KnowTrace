use super::*;
use crate::projects::err;

pub(super) fn initialize(db: &Connection) -> Result<(), String> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS binding_periods(project_id TEXT,root TEXT,target TEXT,can_read INTEGER,can_archive INTEGER,can_review INTEGER,generation INTEGER PRIMARY KEY,start TEXT,finish TEXT);
 CREATE UNIQUE INDEX IF NOT EXISTS binding_current ON binding_periods(root,target) WHERE finish IS NULL;").map_err(err)
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Permission {
    pub target: String,
    pub can_read: bool,
    pub can_archive: bool,
    pub can_review: bool,
    #[serde(default)]
    pub generation: i64,
    pub start: Option<String>,
}
impl Vault {
    pub(crate) fn permissions(&self, id: &str, root: &str) -> Result<Vec<Permission>, String> {
        let mut stmt=self.db.prepare("SELECT target,can_read,can_archive,can_review,generation,start FROM binding_periods WHERE project_id=?1 AND root=?2 AND finish IS NULL ORDER BY target").map_err(err)?;
        let rows = stmt
            .query_map(params![id, root], |r| {
                Ok(Permission {
                    target: r.get(0)?,
                    can_read: r.get(1)?,
                    can_archive: r.get(2)?,
                    can_review: r.get(3)?,
                    generation: r.get(4)?,
                    start: r.get(5)?,
                })
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }
    pub(crate) fn set_permissions(
        &mut self,
        id: &str,
        root: &str,
        items: Vec<Permission>,
        unlink: bool,
    ) -> Result<(), String> {
        let project = self
            .projects()?
            .into_iter()
            .find(|p| p.root == root)
            .ok_or("尚未关联记忆资源")?;
        if !unlink
            && (items.len() != project.repositories().count()
                || !project
                    .repositories()
                    .all(|r| items.iter().any(|item| item.target == *r))
                || items.iter().any(|i| i.can_review && !i.can_read))
        {
            return Err("绑定已变化，复盘需要读取权限，请刷新后重试".into());
        }
        let tx = self.db.transaction().map_err(err)?;
        let now = Utc::now().to_rfc3339();
        tx.execute(
            "UPDATE binding_periods SET finish=?2 WHERE root=?1 AND finish IS NULL",
            params![root, now],
        )
        .map_err(err)?;
        if unlink {
            tx.execute("DELETE FROM projects WHERE root=?1", [root])
                .map_err(err)?;
        } else {
            for p in &items {
                tx.execute("INSERT INTO binding_periods(project_id,root,target,can_read,can_archive,can_review,start) VALUES(?1,?2,?3,?4,?5,?6,?7)",params![id,root,p.target,p.can_read,p.can_archive,p.can_review,now]).map_err(err)?;
            }
            let default = project
                .default_id
                .filter(|d| items.iter().any(|i| i.target == *d && i.can_archive))
                .or_else(|| {
                    items
                        .iter()
                        .find(|i| i.can_archive)
                        .map(|i| i.target.clone())
                });
            tx.execute(
                "UPDATE projects SET default_id=?1 WHERE root=?2",
                params![default, root],
            )
            .map_err(err)?;
        }
        tx.commit().map_err(err)
    }
    pub(crate) fn allowed(
        &self,
        p: &crate::projects::WorkProject,
        write: bool,
    ) -> Result<Option<Project>, String> {
        if p.archived {
            return Ok(None);
        }
        let Some(mut bound) = self.projects()?.into_iter().find(|b| b.root == p.root) else {
            return Ok(None);
        };
        let items = self.permissions(&p.id, &p.root)?;
        let valid = |id: &String| {
            items
                .iter()
                .any(|i| &i.target == id && if write { i.can_archive } else { i.can_read })
        };
        bound.git_id = bound.git_id.filter(valid);
        bound.folder_id = bound.folder_id.filter(valid);
        bound.default_id = bound.default_id.filter(valid);
        bound.id = p.id.clone();
        Ok((bound.git_id.is_some() || bound.folder_id.is_some()).then_some(bound))
    }
}
impl Vault {
    pub(crate) fn archive_project(
        &self,
        turn: &crate::codex::CodexTurn,
        pipeline: &crate::pipeline::Pipeline,
    ) -> Result<Option<Project>, String> {
        let Some(dir) = &self.project_directory else {
            return Ok(None);
        };
        let parse = |s: &str| s.parse::<chrono::DateTime<Utc>>().ok();
        let Some(start) = turn.started_at.as_deref().and_then(parse) else {
            return Ok(None);
        };
        let Some(end) = parse(&turn.completed_at) else {
            return Ok(None);
        };
        if start > end || end > Utc::now() {
            return Ok(None);
        }
        if pipeline
            .meta("active_since")?
            .as_deref()
            .and_then(parse)
            .is_none_or(|since| start < since)
        {
            return Ok(None);
        }
        let cwd = Path::new(&turn.cwd);
        if !cwd.is_dir() {
            return Ok(None);
        }
        let store = crate::projects::ProjectStore::open(dir)?;
        let Some(work) = store.resolve(cwd)? else {
            return Ok(None);
        };
        let Some(bound) = self.allowed(&work, true)? else {
            return Ok(None);
        };
        let current = store
            .db
            .query_row(
                "SELECT start FROM roots WHERE project_id=?1 AND finish IS NULL",
                [&work.id],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .map_err(err)?;
        if current
            .as_deref()
            .and_then(parse)
            .is_none_or(|date| start < date)
        {
            return Ok(None);
        }
        let mut stmt = store
            .db
            .prepare("SELECT root,finish FROM roots WHERE finish IS NOT NULL AND project_id<>?1")
            .map_err(err)?;
        let rows = stmt
            .query_map([&work.id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(err)?;
        for row in rows {
            let (old, finish) = row.map_err(err)?;
            if cwd.starts_with(&old)
                && Path::new(&old).starts_with(&work.root)
                && parse(&finish).is_some_and(|t| t >= start)
            {
                return Ok(None);
            }
        }
        if self.permissions(&work.id, &work.root)?.iter().any(|p| {
            p.can_archive
                && p.start
                    .as_deref()
                    .and_then(parse)
                    .is_none_or(|date| start < date)
        }) {
            return Ok(None);
        }
        Ok(Some(bound))
    }
    pub(crate) fn still_allowed(
        &self,
        turn: &crate::codex::CodexTurn,
        pipeline: &crate::pipeline::Pipeline,
    ) -> Result<bool, String> {
        if self.project_directory.is_none() {
            return Ok(true);
        }
        let Some(bound) = self.archive_project(turn, pipeline)? else {
            return Ok(false);
        };
        let routed = turn.repositories();
        Ok(!routed.is_empty()
            && routed
                .iter()
                .all(|r| bound.repositories().any(|id| *id == r.id)))
    }
}

impl Vault {
    pub(crate) fn review_evidence(
        dir: &Path,
        project: &str,
        root: &str,
        id: &str,
    ) -> Result<serde_json::Value, String> {
        let config = fs::read(dir.join("workspace.json")).map_err(|_| "请先打开记忆库")?;
        let library = serde_json::from_slice::<crate::SavedWorkspace>(&config)
            .map_err(|e| e.to_string())?
            .root;
        let db = Connection::open_with_flags(
            library.join(".aimemory/index.sqlite"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .map_err(err)?;
        let (path,revision,generation):(String,String,i64)=db.query_row("SELECT m.path,m.revision,b.generation FROM memories m JOIN binding_periods b ON m.repository_id=b.target WHERE m.id=?1 AND b.project_id=?2 AND b.root=?3 AND b.finish IS NULL AND b.can_read=1 AND b.can_review=1",params![id,project,root],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).map_err(|_|"资料不可访问，请核对记忆编号、当前库和复盘权限")?;
        let doc = parse_document(Path::new(&path))?;
        let state = MemoryState::from_meta(&doc.meta)?;
        if !state.current() || state.forgotten() || doc.revision != revision {
            return Err("记忆已变化或失效，请重新核对".into());
        }
        Ok(serde_json::json!({"library":library,"generation":generation,"revision":revision}))
    }
}
