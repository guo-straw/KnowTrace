use super::evaluation::{evaluate, matches, outcomes};
use super::*;
use chrono::Duration;
use serde_json::{json, Value};

fn text<'a>(v: &'a Value, key: &str) -> Result<&'a str, String> {
    v[key]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("请填写 {key}"))
}
fn open(dir: &Path) -> Result<ProjectStore, String> {
    let store = ProjectStore::open(dir)?;
    store
        .db
        .execute(
            "ATTACH DATABASE ?1 AS learning",
            [dir.join("improvement.sqlite").display().to_string()],
        )
        .map_err(err)?;
    store.db.execute_batch("CREATE TABLE IF NOT EXISTS learning.rules(id TEXT PRIMARY KEY,project TEXT,version INTEGER,draft TEXT UNIQUE,status TEXT,evaluation TEXT,trial TEXT,UNIQUE(project,version));
 CREATE TABLE IF NOT EXISTS learning.samples(project TEXT,item TEXT,rule TEXT,payload TEXT,PRIMARY KEY(project,item));
 CREATE TABLE IF NOT EXISTS learning.observations(id TEXT PRIMARY KEY,rule TEXT,task TEXT,result TEXT,at TEXT,feedback TEXT);
 CREATE TABLE IF NOT EXISTS learning.actions(rule TEXT,action TEXT,at TEXT,payload TEXT);
 CREATE UNIQUE INDEX IF NOT EXISTS learning.single_live ON rules(project) WHERE status IN ('live','trial');").map_err(err)?;
    Ok(store)
}
fn objects(db: &Connection, sql: &str, id: &str) -> Result<Vec<Value>, String> {
    let mut q = db.prepare(sql).map_err(err)?;
    let rows = q.query_map([id], |r| r.get::<_, String>(0)).map_err(err)?;
    rows.map(|v| serde_json::from_str(&v.map_err(err)?).map_err(|e| e.to_string()))
        .collect()
}
fn source(db: &Connection, p: &str, d: &Value) -> Result<Value, String> {
    let Some(id) = d["memory"]
        .as_str()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    else {
        return Ok(Value::Null);
    };
    let dir = std::path::PathBuf::from(db.path().ok_or("项目库不可用")?);
    let root: String = db
        .query_row(
            "SELECT root FROM projects WHERE id=?1 AND archived=0",
            [p],
            |r| r.get(0),
        )
        .map_err(err)?;
    crate::storage::Vault::review_evidence(dir.parent().ok_or("项目库目录不可用")?, p, &root, id)
}
fn proof(db: &Connection, p: &str, d: &Value) -> Result<(), String> {
    if source(db, p, d)? != d["source"] {
        return Err("来源已变化，需按新资料重新复盘".into());
    }
    let t = ProjectTask::read(db, p, text(d, "task")?, true)?;
    let report = d["report"].as_i64();
    let event = d["event"].as_i64();
    let report_ok = report.is_some() && t.history.iter().any(|r| Some(r.seq) == report);
    let event_ok = event.is_some()
        && t.events.iter().any(|e| {
            Some(e.seq) == event
                && matches!(
                    e.kind.as_str(),
                    "accepted" | "returned" | "feedback" | "reopened"
                )
        });
    if !report_ok && !event_ok {
        return Err("来源报告或验收决定无法定位".into());
    }
    Ok(())
}
fn roster(db: &Connection, p: &str, ids: &Value, seed: &str) -> Result<Value, String> {
    let mut seen = BTreeSet::new();
    let mut rows = vec![];
    for id in ids.as_array().ok_or("请选择候选任务")? {
        let id = id.as_str().ok_or("任务编号无效")?;
        if !seen.insert(id) {
            return Err("主任务重复".into());
        }
        let t = ProjectTask::read(db, p, id, true)?;
        if !t.needs_review
            || t.events.iter().any(|e| {
                matches!(
                    e.kind.as_str(),
                    "review_requested" | "accepted" | "migrated" | "auto_completed"
                )
            })
            || matches!(t.status.as_str(), "review" | "completed")
        {
            return Err(format!(
                "任务「{}」已提验、来源不完整或无需人工验收，请重新核对名单",
                t.title
            ));
        }
        rows.push(
            json!({"id":id,"revision":t.task_revision,"title":t.title,"plan":t.plan_revision}),
        );
    }
    if rows.len() < 20 {
        return Err("试用至少需要 20 个独立事项".into());
    }
    rows.sort_by_key(|v| *blake3::hash(format!("{}{}", seed, v["id"]).as_bytes()).as_bytes());
    for (i, row) in rows.iter_mut().enumerate() {
        row["arm"] = json!(if i % 2 == 0 { "A" } else { "C" })
    }
    Ok(json!(rows))
}
fn load(db: &Connection, p: &str) -> Result<Value, String> {
    let mut rules=objects(db,"SELECT json_object('id',id,'version',version,'draft',json(draft),'status',status,'evaluation',json(evaluation),'trial',json(trial)) FROM learning.rules WHERE project=?1 ORDER BY version DESC",p)?;
    for r in &mut rules {
        if r["status"] == "withdrawn" {
            r["draft"] = Value::Null;
            continue;
        }
        if proof(db, p, &r["draft"]).is_err() {
            r["status"] = json!("invalid");
            r["draft"] = Value::Null;
            continue;
        }
        if !r["trial"]["start"].is_null() {
            r["outcomes"] = outcomes(db, p, &r["trial"], Utc::now())?;
        }
        r["observations"]=json!(objects(db,"SELECT json_object('id',id,'task',task,'result',result,'at',at,'feedback',json(feedback)) FROM learning.observations WHERE rule=?1 ORDER BY at DESC",text(r,"id")?)?);
    }
    Ok(json!(rules))
}

pub fn command(dir: &Path, project: &str, input: Value) -> Result<Value, String> {
    let action = text(&input, "action")?;
    if action == "list" && !dir.join("improvement.sqlite").exists() {
        return Ok(json!([]));
    }
    let mut store = open(dir)?;
    let db = store
        .db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let revision: i64 = db
        .query_row(
            "SELECT revision FROM projects WHERE id=?1 AND archived=0",
            [project],
            |r| r.get(0),
        )
        .map_err(|_| "项目已归档或不存在")?;
    let now = Utc::now();
    if action == "list" {
        return load(&db, project);
    }
    let id;
    let mut audit = input.clone();
    if action == "draft" {
        audit = json!({"action":action});
        let mut d = input["draft"].clone();
        d["source"] = source(&db, project, &d)?;
        proof(&db, project, &d)?;
        for key in ["cause", "trigger", "activity", "advice", "issue"] {
            text(&d, key)?;
        }
        if text(&d, "advice")?.chars().count() + text(&d, "trigger")?.chars().count() > 350 {
            return Err("建议与匹配条件合计最多 350 字".into());
        }
        d["project"] = json!(project);
        d["revision"] = json!(revision);
        id = blake3::hash(d.to_string().as_bytes()).to_hex().to_string();
        let used=db.query_row("SELECT EXISTS(SELECT 1 FROM learning.samples WHERE project=?1 AND item IN (?2,?3))",params![project,d["task"].as_str(),d["issue"].as_str()],|r|r.get::<_,bool>(0)).map_err(err)?;
        if used {
            return Err("曾经用于封存验证的事项不能用于提炼".into());
        }
        let n=db.execute("INSERT OR IGNORE INTO learning.rules(id,project,version,draft,status) SELECT ?1,?2,coalesce(max(version),0)+1,?3,'draft' FROM learning.rules WHERE project=?2",params![id,project,d.to_string()]).map_err(err)?;
        if n == 0 {
            return load(&db, project);
        }
    } else {
        id = text(&input, "id")?.to_owned();
        let (draft,status,eval,trial):(String,String,Option<String>,Option<String>)=db.query_row("SELECT draft,status,evaluation,trial FROM learning.rules WHERE id=?1 AND project=?2",params![id,project],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).map_err(err)?;
        let d: Value = serde_json::from_str(&draft).map_err(|e| e.to_string())?;
        let mut trial: Value =
            serde_json::from_str(trial.as_deref().unwrap_or("null")).map_err(|e| e.to_string())?;
        let eval: Value =
            serde_json::from_str(eval.as_deref().unwrap_or("null")).map_err(|e| e.to_string())?;
        if !matches!(action, "withdraw" | "pause" | "feedback") {
            proof(&db, project, &d)?;
            if d["revision"] != revision {
                return Err("项目已重新定位或恢复，请重新核对来源".into());
            }
        }
        let next = match action {
            "evaluate" if status == "draft" => {
                let mut used = BTreeSet::new();
                for row in objects(
                    &db,
                    "SELECT draft FROM learning.rules WHERE project=?1",
                    project,
                )? {
                    for k in ["task", "issue"] {
                        used.insert(text(&row, k)?.to_owned());
                    }
                }
                let rows = &input["samples"];
                let result = evaluate(&d, rows, &mut used)?;
                for row in rows.as_array().unwrap() {
                    db.execute(
                        "INSERT INTO learning.samples VALUES(?1,?2,?3,?4)",
                        params![project, text(row, "id")?, id, row.to_string()],
                    )
                    .map_err(|_| "验证事项已使用，请换一组未开封案例")?;
                }
                db.execute(
                    "UPDATE learning.rules SET evaluation=?2 WHERE id=?1",
                    params![id, result.to_string()],
                )
                .map_err(err)?;
                audit = result;
                "evaluated"
            }
            "prepare" if status == "evaluated" && eval["passed"] == true => {
                let limits = &input["limits"];
                for key in ["benefit", "cents", "ms"] {
                    if !limits[key].as_i64().is_some_and(|v| {
                        v >= if key == "benefit" { 1 } else { 0 } && v <= 1_000_000
                    }) {
                        return Err("填写最小改善百分点、费用和等待上限".into());
                    }
                }
                text(limits, "pricing")?;
                let ids = &input["ids"];
                let rows = roster(&db, project, ids, &id)?;
                if ids.as_array().unwrap().iter().any(|v| v == &d["task"]) {
                    return Err("提炼事项不能加入试点".into());
                }
                let reused:i64=db.query_row("SELECT count(*) FROM learning.samples WHERE project=?1 AND item IN (SELECT value FROM json_each(?2))",params![project,ids.to_string()],|r|r.get(0)).map_err(err)?;
                if reused > 0 {
                    return Err("封存样本不得用于试点".into());
                }
                trial = json!({"ids":ids,"roster":rows,"limits":limits,"records":{},"token":Uuid::new_v4().to_string()});
                "prepared"
            }
            "reset" if status == "prepared" => {
                trial = Value::Null;
                "evaluated"
            }
            "start" if status == "prepared" => {
                if input["token"] != trial["token"]
                    || roster(&db, project, &trial["ids"], &id)? != trial["roster"]
                {
                    return Err("名单已变化，请重新核对".into());
                }
                trial["start"] = json!(now);
                trial["stop"] = json!(now + Duration::days(14));
                trial["deadline"] = json!(now + Duration::days(21));
                "trial"
            }
            "record" if status == "trial" => {
                let task = text(&input, "task")?;
                if !trial["ids"].as_array().unwrap().iter().any(|v| v == task) {
                    return Err("未入组".into());
                }
                if input["token"] != trial["token"] {
                    return Err("复核记录已变化，请刷新".into());
                }
                let mut record = input["record"].clone();
                text(&record, "proof")?;
                let stats = outcomes(&db, project, &trial, now)?;
                let at = stats["evidence"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|v| v["task"] == task)
                    .and_then(|v| v["submitted"].as_str())
                    .and_then(|v| v.parse::<chrono::DateTime<Utc>>().ok());
                if at.is_none_or(|t| now < t + Duration::hours(168)) {
                    return Err("首次提验后需观察满 168 小时".into());
                }
                record["through"] = stats["head"].clone();
                trial["records"][task] = record;
                trial["token"] = json!(Uuid::new_v4().to_string());
                "trial"
            }
            "publish" if status == "trial" => {
                let stats = outcomes(&db, project, &trial, now)?;
                if stats["passed"] != true
                    || stats["head"] != input["head"]
                    || trial["token"] != input["token"]
                {
                    return Err("事件或评估结果变化，请重新核对".into());
                }
                audit = stats;
                "live"
            }
            "resume" if status == "paused" => {
                let stats = outcomes(&db, project, &trial, now)?;
                if stats["passed"] != true
                    || stats["head"] != input["head"]
                    || trial["token"] != input["token"]
                {
                    return Err("不满足恢复条件，请重新核对".into());
                }
                let approved=db.query_row("SELECT EXISTS(SELECT 1 FROM learning.actions WHERE rule=?1 AND action='publish')",[&id],|r|r.get::<_,bool>(0)).map_err(err)?;
                if !approved {
                    return Err("此版本未曾发布".into());
                }
                "live"
            }
            "pause" if matches!(status.as_str(), "trial" | "live") => "paused",
            "withdraw" => "withdrawn",
            "feedback" => {
                if db.execute("UPDATE learning.observations SET feedback=?3 WHERE rule=?1 AND id=?2 AND result='offered'",params![id,text(&input,"observation")?,input["feedback"].to_string()]).map_err(err)?!=1{return Err("请核对建议编号".into())}
                &status
            }
            _ => return Err("状态已变化或未达到启用条件，请刷新核对".into()),
        };
        db.execute(
            "UPDATE learning.rules SET status=?2,trial=?3 WHERE id=?1",
            params![id, next, trial.to_string()],
        )
        .map_err(|e| format!("未能切换状态，请检查项目是否已有生效规则。{e}"))?;
    }
    db.execute(
        "INSERT INTO learning.actions VALUES(?1,?2,?3,?4)",
        params![id, action, now.to_rfc3339(), audit.to_string()],
    )
    .map_err(err)?;
    let result = load(&db, project)?;
    db.commit().map_err(err)?;
    Ok(result)
}
pub fn hints(dir: &Path, v: Value) -> Result<Value, String> {
    let cwd = Path::new(text(&v, "cwd")?);
    let project = ProjectStore::open(dir)?
        .resolve(cwd)?
        .filter(|p| !p.archived)
        .ok_or("项目未登记或已归档")?;
    let task = text(&v, "taskId")?;
    let activity = text(&v, "activity")?;
    if !matches!(activity, "implement" | "review" | "test" | "debug") {
        return Err("不支持的活动".into());
    }
    let empty = || json!({"items":[],"truncated":false,"observationId":null});
    if !dir.join("improvement.sqlite").exists() {
        ProjectStore::open(dir)?.project_task(&project.id, task)?;
        return Ok(empty());
    }
    let mut store = open(dir)?;
    let db = store
        .db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let t = ProjectTask::read(&db, &project.id, task, false)?;
    if let Some(stage) = v["stageId"].as_str() {
        if !t.stages.iter().any(|s| s.id == stage) {
            return Err("阶段不属于该任务".into());
        }
    }
    let rules=objects(&db,"SELECT json_object('id',r.id,'version',r.version,'draft',json(r.draft),'status',r.status,'trial',json(r.trial)) FROM learning.rules r JOIN projects p ON p.id=r.project WHERE r.project=?1 AND p.archived=0 AND json_extract(r.draft,'$.revision')=p.revision AND r.status IN ('live','trial')",&project.id)?;
    let Some(r) = rules.first() else {
        return Ok(empty());
    };
    let d = &r["draft"];
    if proof(&db, &project.id, d).is_err() {
        return Ok(empty());
    }
    let trial = &r["trial"];
    let mut control = false;
    if r["status"] == "trial" {
        let Some(row) = trial["roster"]
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["id"] == task))
        else {
            return Ok(empty());
        };
        if trial["stop"]
            .as_str()
            .and_then(|s| s.parse::<chrono::DateTime<Utc>>().ok())
            .is_none_or(|end| end <= Utc::now())
            || !t.needs_review
            || t.plan_revision != row["plan"].as_i64().unwrap_or(-1)
        {
            return Ok(empty());
        }
        control = row["arm"] == "A";
    }
    let id = Uuid::new_v4().to_string();
    let hit = matches(d, &format!("{}\n{}", t.title, t.description), activity);
    let rule = text(r, "id")?;
    let outcome = if control {
        "control"
    } else if !hit {
        "unmatched"
    } else {
        "offered"
    };
    let mut result = empty();
    result["observationId"] = json!(id);
    if outcome == "offered" {
        result["items"] = json!([{"itemId":rule,"version":r["version"],"reason":d["trigger"],"checkpoint":d["advice"],"evidence":d["report"].as_i64().or(d["event"].as_i64())}])
    }
    db.execute(
        "INSERT INTO learning.observations VALUES(?1,?2,?3,?4,?5,NULL)",
        params![id, rule, task, outcome, Utc::now().to_rfc3339()],
    )
    .map_err(err)?;
    db.commit().map_err(err)?;
    Ok(result)
}
