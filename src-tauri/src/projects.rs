mod evaluation;
pub(crate) mod migration;
pub(crate) mod review;
mod tasks;
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, path::Path};
pub(crate) use tasks::*;
use uuid::Uuid;

pub(crate) struct ProjectStore {
    pub(crate) db: Connection,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkProject {
    pub id: String,
    pub root: String,
    pub revision: i64,
    pub archived: bool,
}

pub(crate) fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

impl ProjectStore {
    pub(crate) fn open(directory: &Path) -> Result<Self, String> {
        let db = Connection::open(directory.join("projects.sqlite")).map_err(err)?;
        db.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(err)?;
        if db
            .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .map_err(err)?
            == 1
        {
            return Ok(Self { db });
        }
        db.execute_batch("PRAGMA journal_mode=WAL;
      CREATE TABLE IF NOT EXISTS projects(id TEXT PRIMARY KEY,root TEXT UNIQUE NOT NULL,revision INTEGER NOT NULL DEFAULT 1,archived INTEGER NOT NULL DEFAULT 0);
      CREATE TABLE IF NOT EXISTS roots(project_id TEXT,root TEXT,start TEXT,finish TEXT);
      CREATE TABLE IF NOT EXISTS registered_origins(remote TEXT PRIMARY KEY);
      CREATE TABLE IF NOT EXISTS legacy_roots(root TEXT PRIMARY KEY,source TEXT NOT NULL);
      CREATE TABLE IF NOT EXISTS imports(source TEXT,original TEXT,snapshot TEXT,target TEXT,summary TEXT,PRIMARY KEY(source,original,snapshot));
      CREATE TABLE IF NOT EXISTS legacy_history(source TEXT,entity TEXT,original TEXT,snapshot TEXT,target TEXT,payload TEXT,PRIMARY KEY(source,entity,original,snapshot));").map_err(err)?;
        tasks::initialize(&db)?;
        db.execute_batch("PRAGMA user_version=1;").map_err(err)?;
        Ok(Self { db })
    }
    pub fn projects(&self) -> Result<Vec<WorkProject>, String> {
        let mut q = self
            .db
            .prepare("SELECT id,root,revision,archived FROM projects ORDER BY rowid")
            .map_err(err)?;
        let r = q
            .query_map([], |r| {
                Ok(WorkProject {
                    id: r.get(0)?,
                    root: r.get(1)?,
                    revision: r.get(2)?,
                    archived: r.get(3)?,
                })
            })
            .map_err(err)?;
        r.collect::<Result<_, _>>().map_err(err)
    }
    pub fn resolve(&self, cwd: &Path) -> Result<Option<WorkProject>, String> {
        let cwd = cwd
            .canonicalize()
            .map_err(|e| format!("无法访问项目目录：{e}"))?;
        let found = self
            .projects()?
            .into_iter()
            .filter(|p| cwd.starts_with(&p.root))
            .max_by_key(|p| Path::new(&p.root).components().count());
        let mut q = self
            .db
            .prepare("SELECT root FROM legacy_roots")
            .map_err(err)?;
        let roots = q.query_map([], |r| r.get::<_, String>(0)).map_err(err)?;
        for old in roots {
            let old = old.map_err(err)?;
            if cwd.starts_with(&old) && found.as_ref().is_none_or(|p| p.root.len() < old.len()) {
                return Err("该目录有旧任务，请先在项目中心核对迁移".into());
            }
        }
        Ok(found)
    }
    pub fn register(&mut self, path: &str) -> Result<WorkProject, String> {
        let root = canonical(path)?;
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        if tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM legacy_roots WHERE root=?1)",
                [&root],
                |r| r.get::<_, bool>(0),
            )
            .map_err(err)?
        {
            return Err("该目录有旧任务，请先核对迁移".into());
        }
        let id = register_root(&tx, &root)?;
        tx.commit().map_err(err)?;
        self.projects()?
            .into_iter()
            .find(|p| p.id == id)
            .ok_or("项目不存在".into())
    }
    pub fn revise(
        &mut self,
        id: &str,
        revision: i64,
        path: Option<String>,
        archived: bool,
    ) -> Result<(), String> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        let root = match path {
            Some(path) => canonical(&path)?,
            None => tx
                .query_row("SELECT root FROM projects WHERE id=?1", [id], |r| r.get(0))
                .map_err(err)?,
        };
        if tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM legacy_roots WHERE root=?1)",
                [&root],
                |r| r.get::<_, bool>(0),
            )
            .map_err(err)?
        {
            return Err("该目录有旧任务，请先核对迁移".into());
        }
        if tx.execute("UPDATE projects SET revision=revision+1,root=?3,archived=?4 WHERE id=?1 AND revision=?2",params![id,revision,root,archived]).map_err(err)?!=1{return Err("项目已变化，请刷新".into())}
        let now = Utc::now().to_rfc3339();
        tx.execute(
            "UPDATE roots SET finish=?2 WHERE project_id=?1 AND finish IS NULL",
            params![id, now],
        )
        .map_err(err)?;
        if !archived {
            tx.execute(
                "INSERT INTO roots VALUES(?1,?2,?3,NULL)",
                params![id, root, now],
            )
            .map_err(err)?;
        }
        tx.commit().map_err(err)
    }
    pub fn checkout(&self, cwd: &Path) -> Result<String, String> {
        let repo = crate::code_context::resolve_repositories(&BTreeSet::from([cwd
            .canonicalize()
            .map_err(|e| e.to_string())?]))
        .into_iter()
        .next()
        .ok_or("请先在项目中心登记当前目录")?;
        let normalized = crate::storage::normalize_remote(&repo.remote)?;
        self.db
            .query_row(
                "SELECT remote FROM registered_origins WHERE remote=?1",
                [normalized],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .map_err(err)?
            .ok_or("请先在项目中心登记当前目录")?;
        Ok(repo.root)
    }
    pub fn remember_origin(&self, remote: &str) -> Result<(), String> {
        self.db
            .execute(
                "INSERT OR IGNORE INTO registered_origins VALUES(?1)",
                [crate::storage::normalize_remote(remote)?],
            )
            .map_err(err)?;
        Ok(())
    }
}

fn canonical(path: &str) -> Result<String, String> {
    let p = Path::new(path);
    if !p.is_absolute() || !p.is_dir() {
        return Err("请选择可访问的项目目录".into());
    }
    Ok(p.canonicalize()
        .map_err(|e| e.to_string())?
        .display()
        .to_string())
}

fn register_root(db: &Connection, root: &str) -> Result<String, String> {
    let id = Uuid::new_v4().to_string();
    if db
        .execute(
            "INSERT OR IGNORE INTO projects(id,root) VALUES(?1,?2)",
            params![id, root],
        )
        .map_err(err)?
        == 1
    {
        db.execute(
            "INSERT INTO roots VALUES(?1,?2,?3,NULL)",
            params![id, root, Utc::now().to_rfc3339()],
        )
        .map_err(err)?;
        Ok(id)
    } else {
        db.query_row("SELECT id FROM projects WHERE root=?1", [root], |r| {
            r.get(0)
        })
        .map_err(err)
    }
}
