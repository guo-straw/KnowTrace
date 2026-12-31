use super::*;
use rusqlite::{params_from_iter, OpenFlags};
use serde_json::{json, Value};
use std::{collections::BTreeMap, fs};

fn digest(v: &Value) -> String {
    blake3::hash(v.to_string().as_bytes()).to_hex().to_string()
}

fn rows(db: &Connection, sql: &str, id: &str) -> Result<Vec<Value>, String> {
    let mut stmt = db.prepare(sql).map_err(err)?;
    let rs = stmt
        .query_map([id], |r| r.get::<_, String>(0))
        .map_err(err)?;
    rs.map(|v| serde_json::from_str(&v.map_err(err)?).map_err(|e| e.to_string()))
        .collect()
}

pub(crate) fn discover(directory: &Path, root: &Path) -> Result<(), String> {
    let index = root.join(".aimemory/index.sqlite");
    if !index.is_file() {
        return Ok(());
    }
    let old = Connection::open_with_flags(index, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(err)?;
    let store = ProjectStore::open(directory)?;
    if let Ok(data) = fs::read(root.join(".aimemory/repositories.json")) {
        if let Ok(items) = serde_json::from_slice::<Vec<crate::storage::Repository>>(&data) {
            for repo in items.iter().filter(|r| !r.remote.is_empty()) {
                store.remember_origin(&repo.remote)?
            }
        }
    }
    if !old.table_exists(None, "project_tasks").map_err(err)? {
        return Ok(());
    }
    let mut stmt = old
        .prepare("SELECT DISTINCT p.root FROM projects p JOIN project_tasks t ON t.project_id=p.id")
        .map_err(err)?;
    for path in stmt.query_map([], |r| r.get::<_, String>(0)).map_err(err)? {
        store.db.execute("INSERT OR IGNORE INTO legacy_roots SELECT ?1,?2 WHERE NOT EXISTS(SELECT 1 FROM projects WHERE root=?1)",params![path.map_err(err)?,root.display().to_string()]).map_err(err)?;
    }
    Ok(())
}

pub(crate) fn transfer(
    directory: &Path,
    root: &Path,
    expected: Option<&str>,
    keep_current: bool,
    trusted: bool,
) -> Result<Value, String> {
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let old = Connection::open_with_flags(
        root.join(".aimemory/index.sqlite"),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(err)?;
    let src = old.unchecked_transaction().map_err(err)?;
    if !src.table_exists(None, "project_tasks").map_err(err)? {
        return Err("此目录没有旧版任务表".into());
    }
    let mut store = ProjectStore::open(directory)?;
    let tx = store
        .db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let source = root.display().to_string();
    let mut groups = vec![];
    let mut public = vec![];
    let mut count = [0usize; 5];
    let mut conflicts = 0;
    let mut repeated = 0;
    let projects = rows(
        &src,
        "SELECT json_array(id,root) FROM projects WHERE ?1='' ORDER BY id",
        "",
    )?;
    for p in projects {
        let id = p[0].as_str().ok_or("项目编号缺失")?;
        let path = p[1].as_str().ok_or("目录缺失")?;
        let tasks=rows(&src,"SELECT json_array(id,title,description,created_by,needs_review,accepted,updated_at) FROM project_tasks WHERE project_id=?1 ORDER BY id",id)?;
        let stages=rows(&src,"SELECT json_array(task_id,position,id,name,weight,progress,created_by,owner,receipt,editor,owner_edits,user_weight,assignment_id) FROM project_stages WHERE task_id IN (SELECT id FROM project_tasks WHERE project_id=?1) ORDER BY task_id,position",id)?;
        let reports=rows(&src,"SELECT json_array(task_id,stage_id,stage_name,agent,progress,message,reported_at,assignment_id,seq) FROM project_reports WHERE task_id IN (SELECT id FROM project_tasks WHERE project_id=?1) ORDER BY seq",id)?;
        let handoffs=rows(&src,"SELECT json_array(task_id,stage_id,previous_owner,new_owner,changed_at,id) FROM project_handoffs WHERE task_id IN (SELECT id FROM project_tasks WHERE project_id=?1) ORDER BY id",id)?;
        let sizes = [1, tasks.len(), stages.len(), reports.len(), handoffs.len()];
        for (i, n) in sizes.iter().enumerate() {
            count[i] += n
        }
        let snap = digest(&json!([p, tasks, stages, reports, handoffs]));
        let target=tx.query_row("SELECT id,revision,archived,coalesce((SELECT max(seq) FROM task_events WHERE project_id=projects.id),0) FROM projects WHERE root=?1",[path],|r|Ok(json!([r.get::<_,String>(0)?,r.get::<_,i64>(1)?,r.get::<_,bool>(2)?,r.get::<_,i64>(3)?]))).optional().map_err(err)?;
        let done=tx.query_row("SELECT EXISTS(SELECT 1 FROM imports WHERE source=?1 AND original=?2 AND snapshot=?3)",params![source,id,snap],|r|r.get::<_,bool>(0)).map_err(err)?;
        let mut collisions = BTreeSet::new();
        for task in &tasks {
            if tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM project_tasks WHERE id=?1)",
                    [task[0].as_str().unwrap()],
                    |r| r.get::<_, bool>(0),
                )
                .map_err(err)?
            {
                collisions.insert(task[0].as_str().unwrap().to_owned());
            }
        }
        if done {
            repeated += 1
        } else {
            conflicts += collisions.len()
        }
        let review=tasks.iter().map(|t|{
           let timeline=reports.iter().filter(|r|r[0]==t[0]).map(|r|json!({"seq":r[8],"stage":r[2],"agent":r[3],"progress":r[4],"at":r[6],"message":r[5]})).collect::<Vec<_>>();
           let members=stages.iter().filter(|s|s[0]==t[0]).map(|s|json!({"name":s[3],"weight":s[4],"progress":s[5],"owner":s[7]})).collect::<Vec<_>>();
           let current=rows(&tx,"SELECT json_array(seq,stage_name,agent,progress,reported_at,message) FROM project_reports WHERE task_id=?1 ORDER BY seq",t[0].as_str().ok_or("任务编号缺失")?)?;
           Ok::<_,String>(json!({"title":t[1],"id":t[0],"updatedAt":t[6],"stages":members,"reports":timeline,"current":current}))
        }).collect::<Result<Vec<_>,_>>()?;
        public.push(json!({"root":path,"sourceId":id,"counts":sizes,"snapshot":snap,"destination":target,"alreadyApplied":done,"conflicts":if done{0}else{collisions.len()},"tasks":review}));
        groups.push((p, tasks, stages, reports, handoffs, snap, done, collisions));
    }
    for (i, table) in [
        "projects",
        "project_tasks",
        "project_stages",
        "project_reports",
        "project_handoffs",
    ]
    .iter()
    .enumerate()
    {
        let total = src
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| {
                r.get::<_, i64>(0)
            })
            .map_err(err)? as usize;
        if total != count[i] {
            return Err(format!(
                "旧库 {table} 有 {} 行未能定位，请先核对来源",
                total - count[i]
            ));
        }
    }
    let version = digest(&json!([source, public]));
    let mut summary = json!({"source":source,"version":version,"counts":count,"projects":public,"conflicts":conflicts,"reused":repeated});
    let Some(token) = expected else {
        return Ok(summary);
    };
    if repeated == groups.len() {
        summary["applied"] = json!(true);
        return Ok(summary);
    }
    if version != token {
        return Err("迁移预览已过期，源库或目标项目已有变化，请重新核对".into());
    }
    if conflicts > 0 && !keep_current {
        return Err("存在同源分支，请指定当前分支为主后再保留另一份历史".into());
    }
    let mut imported = 0;
    for (p, tasks, stages, reports, handoffs, snap, done, collisions) in groups {
        if done {
            continue;
        }
        let oldid = p[0].as_str().unwrap();
        let path = p[1].as_str().unwrap();
        let target = register_root(&tx, path)?;
        let mut assigned = BTreeMap::new();
        let retain = |entity: &str, v: &Value, dest: &str| -> Result<(), String> {
            let original = match entity {
                "report" => v[8].to_string(),
                "handoff" => v[5].to_string(),
                "stage" => v[2].to_string(),
                _ => v[0].to_string(),
            };
            let mut clean = v.clone();
            if entity == "stage" {
                clean[8] = Value::Null;
                clean[9] = Value::Null;
            }
            tx.execute(
                "INSERT OR IGNORE INTO legacy_history VALUES(?1,?2,?3,?4,?5,?6)",
                params![source, entity, original, snap, dest, clean.to_string()],
            )
            .map_err(err)?;
            Ok(())
        };
        retain("project", &p, &target)?;
        for h in &handoffs {
            if !collisions.contains(h[0].as_str().unwrap()) {
                insert(&tx,"INSERT INTO project_handoffs(task_id,stage_id,previous_owner,new_owner,changed_at) VALUES(?,?,?,?,?)",h,5)?;
                assigned.insert(h[5].as_i64().unwrap(), tx.last_insert_rowid());
            }
            retain("handoff", h, &target)?;
        }
        for s in &stages {
            retain("stage", s, &target)?;
            if collisions.contains(s[0].as_str().unwrap()) {
                continue;
            }
            let mut row = s.clone();
            if !trusted {
                row[8] = Value::Null;
                row[9] = Value::Null;
                row[10] = json!(0);
            }
            if let Some(old) = s[12].as_i64() {
                row[12] = json!(assigned.get(&old).ok_or("阶段缺失交接记录")?);
            }
            insert(
                &tx,
                "INSERT INTO project_stages VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?)",
                &row,
                13,
            )?;
        }
        for r in &reports {
            retain("report", r, &target)?;
            if collisions.contains(r[0].as_str().unwrap()) {
                continue;
            }
            let mut row = r.clone();
            row[7] = json!(assigned
                .get(&r[7].as_i64().unwrap())
                .ok_or("报告缺失交接记录")?);
            insert(&tx,"INSERT INTO project_reports(task_id,stage_id,stage_name,agent,progress,message,reported_at,assignment_id) VALUES(?,?,?,?,?,?,?,?)",&row,8)?;
        }
        for t in &tasks {
            retain("task", t, &target)?;
            let id = t[0].as_str().unwrap();
            if collisions.contains(id) {
                continue;
            }
            let mut row = t.clone();
            row.as_array_mut().unwrap().push(json!(target));
            insert(&tx,"INSERT INTO project_tasks(id,title,description,created_by,needs_review,accepted,updated_at,project_id) VALUES(?,?,?,?,?,?,?,?)",&row,8)?;
            let mut task = ProjectTask::read(&tx, &target, id, true)?;
            if task.status == "completed" {
                tx.execute(
                    "UPDATE project_stages SET receipt=NULL WHERE task_id=?1",
                    [id],
                )
                .map_err(err)?;
                tx.execute("INSERT INTO stage_locks SELECT task_id,id,1 FROM project_stages WHERE task_id=?1",[id]).map_err(err)?;
                for s in &mut task.stages {
                    s.locked = true
                }
            }
            task.task_revision = 1;
            task.event(
                &tx,
                "migrated",
                json!({"sourceProject":oldid,"snapshot":snap}),
            )?;
            imported += 1;
        }
        tx.execute(
            "INSERT INTO imports VALUES(?1,?2,?3,?4,?5)",
            params![
                source,
                oldid,
                snap,
                target,
                json!([1, tasks.len(), stages.len(), reports.len(), handoffs.len()]).to_string()
            ],
        )
        .map_err(err)?;
        tx.execute("DELETE FROM legacy_roots WHERE root=?1", [path])
            .map_err(err)?;
    }
    tx.commit().map_err(err)?;
    summary["applied"] = json!(true);
    summary["imported"] = json!(imported);
    summary["preservedAccess"] = json!(trusted);
    Ok(summary)
}
fn insert(db: &Connection, sql: &str, v: &Value, n: usize) -> Result<(), String> {
    let values = v
        .as_array()
        .unwrap()
        .iter()
        .take(n)
        .map(|field| match field {
            Value::String(t) => rusqlite::types::Value::Text(t.clone()),
            Value::Number(x) => x.as_i64().map_or_else(
                || rusqlite::types::Value::Real(x.as_f64().unwrap()),
                rusqlite::types::Value::Integer,
            ),
            _ => rusqlite::types::Value::Null,
        });
    db.execute(sql, params_from_iter(values)).map_err(err)?;
    Ok(())
}

fn copy_tasks(dest: &Path, source: &Path, recover: bool) -> Result<Value, String> {
    let mut target = ProjectStore::open(dest)?;
    let db = &mut target.db;
    db.execute(
        "ATTACH DATABASE ?1 AS original",
        [source.join("projects.sqlite").display().to_string()],
    )
    .map_err(err)?;
    let tx = db.transaction().map_err(err)?;
    let previous: i64 = tx
        .query_row("SELECT count(*) FROM main.task_events", [], |r| r.get(0))
        .map_err(err)?;
    if recover {
        for name in ["task_events", "project_reports", "project_handoffs"] {
            let mismatch=tx.query_row(&format!("SELECT EXISTS(SELECT * FROM main.{name} EXCEPT SELECT * FROM original.{name})"),[],|r|r.get::<_,bool>(0)).map_err(err)?;
            if mismatch {
                return Err("当前项目与备份发生分叉，已保留独立副本，未覆盖历史".into());
            }
        }
    }
    // The destination is always a new, private directory. Never copy live credentials.
    for name in [
        "projects",
        "roots",
        "registered_origins",
        "legacy_roots",
        "imports",
        "legacy_history",
        "project_tasks",
        "project_stages",
        "project_reports",
        "project_handoffs",
        "task_events",
        "stage_locks",
    ] {
        if recover {
            tx.execute(&format!("DELETE FROM main.{name}"), [])
                .map_err(err)?;
        }
        let columns = if name == "project_stages" {
            "task_id,position,id,name,weight,progress,created_by,owner,NULL,NULL,0,user_weight,assignment_id"
        } else {
            "*"
        };
        tx.execute(
            &format!("INSERT INTO main.{name} SELECT {columns} FROM original.{name}"),
            [],
        )
        .map_err(err)?;
    }
    let events: i64 = tx
        .query_row("SELECT count(*) FROM main.task_events", [], |r| r.get(0))
        .map_err(err)?;
    let reports: i64 = tx
        .query_row("SELECT count(*) FROM main.project_reports", [], |r| {
            r.get(0)
        })
        .map_err(err)?;
    let history: i64 = tx
        .query_row(
            "SELECT count(DISTINCT payload) FROM main.legacy_history WHERE entity='report'",
            [],
            |r| r.get(0),
        )
        .map_err(err)?;
    tx.commit().map_err(err)?;
    let integrity: String = db
        .query_row("PRAGMA main.integrity_check", [], |r| r.get(0))
        .map_err(err)?;
    if integrity != "ok" {
        return Err("项目副本一致性检查未通过".into());
    }
    Ok(
        json!({"events":events,"delta":events-previous,"reports":reports,"history":history,"path":dest}),
    )
}
pub fn backup(dir: &Path, action: &str, id: Option<&str>) -> Result<Value, String> {
    let base = dir.join("project-backups");
    if action == "list" {
        if !base.exists() {
            return Ok(json!([]));
        }
        let mut items = vec![];
        for entry in fs::read_dir(&base).map_err(|e| e.to_string())? {
            let path = entry.map_err(|e| e.to_string())?.path();
            if let Ok(value) = fs::read(path.join("summary.json")) {
                items.push(serde_json::from_slice::<Value>(&value).map_err(|e| e.to_string())?);
            }
        }
        items.sort_by(|a, b| b["at"].as_str().cmp(&a["at"].as_str()));
        return Ok(json!(items));
    }
    let create = action == "create";
    if !create && !matches!(action, "restore" | "recover") {
        return Err("未知备份操作".into());
    }
    let folder = if create {
        base.clone()
    } else {
        dir.join("project-restores")
    };
    let name = Uuid::new_v4().to_string();
    let dest = folder.join(&name);
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    let source = if create {
        dir.to_owned()
    } else {
        let backup = Uuid::parse_str(id.ok_or("请选择备份")?)
            .map_err(|e| e.to_string())?
            .to_string();
        let source = base.join(backup);
        if !source.join("summary.json").is_file() || !source.join("projects.sqlite").is_file() {
            return Err("备份不完整".into());
        }
        source
    };
    builder
        .recursive(true)
        .create(&dest)
        .map_err(|e| e.to_string())?;
    let mut result = copy_tasks(&dest, &source, false)?;
    if action == "recover" {
        result = copy_tasks(&dest, dir, true)?;
    }
    let learning = if action == "recover" { dir } else { &source }.join("improvement.sqlite");
    if learning.is_file() {
        let db =
            Connection::open_with_flags(learning, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(err)?;
        let out = dest.join("improvement.sqlite");
        db.execute("VACUUM INTO ?1", [out.display().to_string()])
            .map_err(err)?;
        let replica = Connection::open(out).map_err(err)?;
        replica
            .execute(
                "UPDATE rules SET status='paused' WHERE status IN ('live','trial','prepared')",
                [],
            )
            .map_err(err)?;
    }
    result["id"] = json!(name);
    result["at"] = json!(Utc::now());
    result["action"] = json!(action);
    fs::write(dest.join("summary.json"), result.to_string()).map_err(|e| e.to_string())?;
    Ok(result)
}
