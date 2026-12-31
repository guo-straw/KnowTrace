use super::*;
use rusqlite::TransactionBehavior;
use uuid::Uuid;

#[cfg(test)]
mod tests;

pub(crate) fn initialize(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS project_tasks(
            id TEXT PRIMARY KEY, project_id TEXT NOT NULL, title TEXT NOT NULL,
            description TEXT NOT NULL, created_by TEXT, needs_review INTEGER NOT NULL,
            accepted INTEGER NOT NULL, updated_at TEXT NOT NULL);
        CREATE INDEX IF NOT EXISTS project_tasks_by_project ON project_tasks(project_id,updated_at);
        CREATE TABLE IF NOT EXISTS project_stages(
            task_id TEXT NOT NULL, position INTEGER NOT NULL, id TEXT PRIMARY KEY,
            name TEXT NOT NULL, weight REAL, progress INTEGER NOT NULL, created_by TEXT,
            owner TEXT, receipt TEXT, editor TEXT, owner_edits INTEGER NOT NULL, user_weight INTEGER NOT NULL, assignment_id INTEGER,
            UNIQUE(task_id,position));
        CREATE TABLE IF NOT EXISTS project_reports(
            seq INTEGER PRIMARY KEY AUTOINCREMENT, task_id TEXT NOT NULL, stage_id TEXT NOT NULL,
            stage_name TEXT NOT NULL, agent TEXT NOT NULL, progress INTEGER NOT NULL,
            message TEXT NOT NULL, reported_at TEXT NOT NULL, assignment_id INTEGER NOT NULL);
        CREATE INDEX IF NOT EXISTS project_report_history ON project_reports(task_id,seq);
        CREATE TABLE IF NOT EXISTS project_handoffs(
            task_id TEXT NOT NULL, stage_id TEXT NOT NULL, previous_owner TEXT,
            new_owner TEXT NOT NULL, changed_at TEXT NOT NULL, id INTEGER PRIMARY KEY);
        CREATE TABLE IF NOT EXISTS task_events(project_id TEXT,seq INTEGER,task_id TEXT,task_revision INTEGER,plan_revision INTEGER,kind TEXT,occurred_at TEXT,snapshot TEXT,PRIMARY KEY(project_id,seq));
        CREATE INDEX IF NOT EXISTS by_task_events ON task_events(task_id,seq);
        CREATE TABLE IF NOT EXISTS desktop_claims(assignment INTEGER PRIMARY KEY);
        CREATE TABLE IF NOT EXISTS stage_locks(task_id TEXT,stage_id TEXT,revision INTEGER,PRIMARY KEY(task_id,stage_id));
        CREATE TABLE IF NOT EXISTS edit_grants(task_id TEXT,grant_key TEXT,rev INTEGER,plan INTEGER,PRIMARY KEY(task_id,grant_key));
        CREATE TABLE IF NOT EXISTS task_requests(task_id TEXT,request TEXT,fingerprint TEXT,stage TEXT,assignment INTEGER,PRIMARY KEY(task_id,request));",
    )
    .map_err(|e| e.to_string())
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StageDraft {
    pub id: Option<String>,
    pub name: String,
    pub weight: Option<f64>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskDraft {
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub needs_review: bool,
    #[serde(default)]
    pub stages: Vec<StageDraft>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskStage {
    pub id: String,
    pub name: String,
    pub weight: Option<f64>,
    pub share: f64,
    pub progress: u8,
    pub created_by: Option<String>,
    pub owner: Option<String>,
    pub assignment_id: Option<i64>,
    pub locked: bool,
    pub local_owner: bool,
    #[serde(skip)]
    receipt: Option<String>,
    #[serde(skip)]
    editor: Option<String>,
    #[serde(skip)]
    owner_edits: bool,
    user_weight: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StageReport {
    pub seq: i64,
    pub stage_id: String,
    pub stage_name: String,
    pub agent: String,
    pub assignment_id: i64,
    pub progress: u8,
    pub message: String,
    pub reported_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectTask {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub description: String,
    pub created_by: Option<String>,
    pub needs_review: bool,
    pub status: String,
    pub progress: f64,
    pub stages: Vec<TaskStage>,
    pub history: Vec<StageReport>,
    pub task_revision: i64,
    pub plan_revision: i64,
    pub events: Vec<TaskEvent>,
    pub updated_at: String,
    #[serde(skip)]
    accepted: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskResult {
    pub task: ProjectTask,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claim_receipt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edit_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub report_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub operation: Option<String>,
}

#[derive(Serialize)]
pub enum TaskChange {
    Desktop {
        stage_id: String,
        progress: Option<u8>,
        message: String,
    },
    Rework {
        reason: String,
        same_cause: bool,
        issue: Option<String>,
    },
    Feedback {
        message: String,
    },
    UserEdit(TaskDraft),
    Accept,
    Adjust {
        token: String,
        stages: Vec<StageDraft>,
    },
    Claim {
        stage_id: Option<String>,
        agent: String,
        initial: Vec<StageDraft>,
        edit_token: Option<String>,
        takeover: bool,
    },
    Report {
        stage_id: String,
        receipt: String,
        progress: u8,
        message: String,
    },
}

fn uid() -> String {
    Uuid::new_v4().to_string()
}

fn required(input: &str, label: &str) -> Result<String, String> {
    let text = input.trim();
    if text.is_empty() {
        return Err(format!("请填写{label}"));
    }
    Ok(text.to_owned())
}

impl ProjectTask {
    fn recalculate(&mut self) -> Result<(), String> {
        let assigned: f64 = self.stages.iter().filter_map(|s| s.weight).sum();
        let free = self.stages.iter().filter(|s| s.weight.is_none()).count();
        if !self.stages.is_empty()
            && ((free == 0 && (assigned - 100.).abs() > 1e-6) || (free > 0 && assigned >= 100.))
        {
            return Err("权重合计应为 100%，有留空阶段时须保留可分配的权重".into());
        }
        let mut total = 0.;
        for stage in &mut self.stages {
            stage.share = stage
                .weight
                .unwrap_or_else(|| (100. - assigned) / free as f64);
            total += stage.progress as f64 * stage.share / 100.;
        }
        let complete = !self.stages.is_empty() && self.stages.iter().all(|s| s.progress == 100);
        self.progress = if complete {
            100.
        } else {
            ((total * 100.).round() / 100.).min(99.99)
        };
        self.status = if complete {
            if self.needs_review && !self.accepted {
                "review"
            } else {
                "completed"
            }
        } else if self.stages.iter().any(|s| s.owner.is_some()) {
            "running"
        } else {
            "pending"
        }
        .into();
        Ok(())
    }

    fn plan(
        &mut self,
        drafts: Vec<StageDraft>,
        creator: Option<&str>,
        key: Option<&str>,
    ) -> Result<(), String> {
        let mut next = Vec::new();
        let mut seen = BTreeSet::new();
        for input in drafts {
            let name = required(&input.name, "阶段名称")?;
            if input.weight.is_some_and(|w| !(w > 0. && w <= 100.)) {
                return Err("阶段权重须大于 0 且不超过 100%".into());
            }
            let stage = if let Some(id) = input.id {
                let existing = self
                    .stages
                    .iter()
                    .find(|s| s.id == id)
                    .ok_or("阶段不存在")?;
                if !seen.insert(id) {
                    return Err("同一阶段不能重复出现".into());
                }
                TaskStage {
                    name,
                    weight: input.weight,
                    user_weight: if key.is_none() && existing.weight != input.weight {
                        input.weight.is_some()
                    } else {
                        existing.user_weight
                    },
                    ..existing.clone()
                }
            } else {
                TaskStage {
                    id: uid(),
                    name,
                    weight: input.weight,
                    share: 0.,
                    progress: 0,
                    created_by: creator.map(str::to_owned),
                    owner: None,
                    assignment_id: None,
                    locked: false,
                    local_owner: false,
                    receipt: None,
                    editor: key.map(str::to_owned),
                    owner_edits: false,
                    user_weight: key.is_none() && input.weight.is_some(),
                }
            };
            next.push(stage);
        }
        if let Some(key) = key {
            for (pos, old) in self.stages.iter().enumerate() {
                if old.user_weight
                    && !next
                        .iter()
                        .any(|s| s.id == old.id && s.weight == old.weight)
                {
                    return Err("不能移除或改写用户设置的权重".into());
                }
                if old.editor.as_deref() != Some(key)
                    && !next.get(pos).is_some_and(|s| {
                        s.id == old.id && s.name == old.name && s.weight == old.weight
                    })
                {
                    return Err("只能调整自己划分或接手后继承的阶段和权重".into());
                }
            }
        }
        self.stages = next;
        Ok(())
    }

    fn persist(&mut self, db: &Connection) -> Result<(), String> {
        self.recalculate()?;
        self.updated_at = Utc::now().to_rfc3339();
        db.execute("INSERT INTO project_tasks(id,project_id,title,description,created_by,needs_review,accepted,updated_at)
            VALUES(?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(id) DO UPDATE SET title=excluded.title,
            description=excluded.description,needs_review=excluded.needs_review,accepted=excluded.accepted,updated_at=excluded.updated_at",
            params![self.id,self.project_id,self.title,self.description,self.created_by,self.needs_review,self.accepted,self.updated_at]).map_err(|e|e.to_string())?;
        db.execute("DELETE FROM project_stages WHERE task_id=?1", [&self.id])
            .map_err(|e| e.to_string())?;
        let mut insert=db.prepare("INSERT INTO project_stages(task_id,position,id,name,weight,progress,created_by,owner,receipt,editor,owner_edits,user_weight,assignment_id) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)").map_err(|e|e.to_string())?;
        for (i, s) in self.stages.iter().enumerate() {
            insert
                .execute(params![
                    self.id,
                    i as i64,
                    s.id,
                    s.name,
                    s.weight,
                    s.progress,
                    s.created_by,
                    s.owner,
                    s.receipt,
                    s.editor,
                    s.owner_edits,
                    s.user_weight,
                    s.assignment_id
                ])
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub(super) fn read(
        db: &Connection,
        project: &str,
        id: &str,
        history: bool,
    ) -> Result<Self, String> {
        let mut task=db.query_row("SELECT title,description,created_by,needs_review,accepted,updated_at FROM project_tasks WHERE project_id=?1 AND id=?2", params![project,id],|r|Ok(Self{
            id:id.into(),project_id:project.into(),title:r.get(0)?,description:r.get(1)?,created_by:r.get(2)?,
            needs_review:r.get(3)?,accepted:r.get(4)?,updated_at:r.get(5)?,status:String::new(),progress:0.,stages:vec![],history:vec![],task_revision:0,plan_revision:1,events:vec![]
        })).optional().map_err(|e|e.to_string())?.ok_or("当前项目中没有该任务")?;
        if let Some((rev,plan))=db.query_row("SELECT task_revision,plan_revision FROM task_events WHERE task_id=?1 ORDER BY seq DESC LIMIT 1",[id],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(err)?{task.task_revision=rev;task.plan_revision=plan}
        let mut stmt=db.prepare("SELECT id,name,weight,progress,created_by,owner,receipt,editor,owner_edits,user_weight,assignment_id,EXISTS(SELECT 1 FROM stage_locks l WHERE l.task_id=?1 AND l.stage_id=project_stages.id),EXISTS(SELECT 1 FROM desktop_claims c WHERE c.assignment=project_stages.assignment_id) FROM project_stages WHERE task_id=?1 ORDER BY position").map_err(|e|e.to_string())?;
        let rows = stmt
            .query_map([id], |r| {
                Ok(TaskStage {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    weight: r.get(2)?,
                    progress: r.get(3)?,
                    created_by: r.get(4)?,
                    owner: r.get(5)?,
                    receipt: r.get(6)?,
                    editor: r.get(7)?,
                    owner_edits: r.get(8)?,
                    user_weight: r.get(9)?,
                    assignment_id: r.get(10)?,
                    locked: r.get(11)?,
                    local_owner: r.get(12)?,
                    share: 0.,
                })
            })
            .map_err(|e| e.to_string())?;
        task.stages = rows.collect::<Result<_, _>>().map_err(|e| e.to_string())?;
        if history {
            let mut events=db.prepare("SELECT seq,task_revision,plan_revision,kind,occurred_at,snapshot FROM task_events WHERE task_id=?1 ORDER BY seq DESC").map_err(err)?;
            let rows = events
                .query_map([id], |r| {
                    Ok(TaskEvent {
                        seq: r.get(0)?,
                        task_revision: r.get(1)?,
                        plan_revision: r.get(2)?,
                        kind: r.get(3)?,
                        occurred_at: r.get(4)?,
                        snapshot: serde_json::from_str(&r.get::<_, String>(5)?)
                            .unwrap_or(Value::Null),
                    })
                })
                .map_err(err)?;
            task.events = rows.collect::<Result<_, _>>().map_err(err)?;
            let mut stmt=db.prepare("SELECT seq,stage_id,stage_name,agent,progress,message,reported_at,assignment_id FROM project_reports WHERE task_id=?1 ORDER BY seq DESC").map_err(|e|e.to_string())?;
            let rows = stmt
                .query_map([id], |r| {
                    Ok(StageReport {
                        seq: r.get(0)?,
                        stage_id: r.get(1)?,
                        stage_name: r.get(2)?,
                        agent: r.get(3)?,
                        progress: r.get(4)?,
                        message: r.get(5)?,
                        reported_at: r.get(6)?,
                        assignment_id: r.get(7)?,
                    })
                })
                .map_err(|e| e.to_string())?;
            task.history = rows.collect::<Result<_, _>>().map_err(|e| e.to_string())?;
        }
        task.recalculate()?;
        Ok(task)
    }
}

use serde_json::{json, Value};

#[derive(Clone, Default, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Conditions {
    pub expected_task_revision: Option<i64>,
    pub expected_plan_revision: Option<i64>,
    pub request_id: Option<String>,
    pub expected_assignment_id: Option<i64>,
}

impl Conditions {
    pub fn desktop(&self) -> Result<(), String> {
        if self.expected_task_revision.is_none()
            || self.expected_plan_revision.is_none()
            || self.request_id.is_none()
        {
            return Err("任务信息已过期，请刷新后再操作".into());
        }
        Ok(())
    }
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskEvent {
    pub seq: i64,
    pub task_revision: i64,
    pub plan_revision: i64,
    pub kind: String,
    pub occurred_at: String,
    pub snapshot: Value,
}
impl ProjectTask {
    pub(super) fn event(
        &mut self,
        db: &Connection,
        kind: &str,
        detail: Value,
    ) -> Result<(), String> {
        let next: i64 = db
            .query_row(
                "SELECT coalesce(max(seq),0)+1 FROM task_events WHERE project_id=?1",
                [&self.project_id],
                |r| r.get(0),
            )
            .map_err(err)?;
        let now = Utc::now().to_rfc3339();
        let snapshot = json!({"title":self.title,"description":self.description,"needsReview":self.needs_review,"progress":self.progress,"status":self.status,"stages":self.stages,"detail":detail});
        db.execute("INSERT INTO task_events(project_id,seq,task_id,task_revision,plan_revision,kind,occurred_at,snapshot) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",params![self.project_id,next,self.id,self.task_revision,self.plan_revision,kind,now,snapshot.to_string()]).map_err(err)?;
        Ok(())
    }
    pub(super) fn record(
        &mut self,
        db: &Connection,
        kind: &str,
        detail: Value,
        key: Option<&str>,
    ) -> Result<(), String> {
        self.task_revision += 1;
        self.recalculate()?;
        if self.status == "completed" {
            for stage in &mut self.stages {
                stage.locked = true;
                stage.receipt = None;
                db.execute(
                    "INSERT OR IGNORE INTO stage_locks VALUES(?1,?2,?3)",
                    params![self.id, stage.id, self.task_revision],
                )
                .map_err(err)?;
            }
        }
        self.persist(db)?;
        if let Some(key) = key {
            db.execute(
                "INSERT INTO edit_grants VALUES(?1,?2,?3,?4)",
                params![self.id, key, self.task_revision, self.plan_revision],
            )
            .map_err(err)?;
        }
        self.event(db, kind, detail)?;
        let next = if self.status == "review" {
            "review_requested"
        } else if self.status == "completed" && !self.needs_review {
            "auto_completed"
        } else {
            return Ok(());
        };
        if !db.query_row("SELECT EXISTS(SELECT 1 FROM task_events WHERE task_id=?1 AND plan_revision=?2 AND kind=?3)",params![self.id,self.plan_revision,next],|r|r.get::<_,bool>(0)).map_err(err)?{
        self.event(db,next,Value::Null)?;
    }
        Ok(())
    }
    fn same_scope(&self, stages: &[StageDraft]) -> bool {
        self.stages.len() == stages.len()
            && self
                .stages
                .iter()
                .zip(stages)
                .all(|(old, new)| Some(&old.id) == new.id.as_ref() && old.weight == new.weight)
    }
}

pub(crate) trait TaskAccess: Sized {
    fn task_db(&self) -> &Connection;
    fn writable(&self, db: &Connection, project: &str) -> Result<(), String> {
        if db
            .query_row(
                "SELECT archived FROM projects WHERE id=?1",
                [project],
                |r| r.get::<_, bool>(0),
            )
            .optional()
            .map_err(err)?
            != Some(false)
        {
            return Err("项目不存在或已经归档".into());
        }
        Ok(())
    }

    fn project_tasks(&self, project: &str, history: bool) -> Result<Vec<ProjectTask>, String> {
        let tx = self
            .task_db()
            .unchecked_transaction()
            .map_err(|e| e.to_string())?;
        let mut stmt = tx
            .prepare("SELECT id FROM project_tasks WHERE project_id=?1 ORDER BY updated_at DESC,id")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([project], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        rows.map(|id| ProjectTask::read(&tx, project, &id.map_err(|e| e.to_string())?, history))
            .collect()
    }

    fn project_task(&self, project: &str, id: &str) -> Result<ProjectTask, String> {
        let tx = self
            .task_db()
            .unchecked_transaction()
            .map_err(|e| e.to_string())?;
        ProjectTask::read(&tx, project, id, true)
    }

    fn create_project_task(
        &mut self,
        project: &str,
        draft: TaskDraft,
        creator: Option<&str>,
    ) -> Result<TaskResult, String> {
        let tx =
            rusqlite::Transaction::new_unchecked(self.task_db(), TransactionBehavior::Immediate)
                .map_err(err)?;
        self.writable(&tx, project)?;
        Self::insert_project_task(tx, project, draft, creator)
    }

    fn create_git_project_task(
        &mut self,
        root: &str,
        draft: TaskDraft,
        agent: &str,
    ) -> Result<TaskResult, String> {
        let tx =
            rusqlite::Transaction::new_unchecked(self.task_db(), TransactionBehavior::Immediate)
                .map_err(err)?;
        if tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM legacy_roots WHERE root=?1)",
                [root],
                |r| r.get::<_, bool>(0),
            )
            .map_err(err)?
        {
            return Err("请先完成项目迁移".into());
        }
        let id = register_root(&tx, root)?;
        self.writable(&tx, &id)?;
        Self::insert_project_task(tx, &id, draft, Some(agent))
    }

    fn insert_project_task(
        tx: rusqlite::Transaction<'_>,
        project: &str,
        draft: TaskDraft,
        creator: Option<&str>,
    ) -> Result<TaskResult, String> {
        let created_by = creator.map(|name| required(name, "执行者")).transpose()?;
        if created_by.is_some() && draft.stages.is_empty() {
            return Err("AI 创建任务时请同时划分阶段".into());
        }
        let key = creator.map(|_| uid());
        let mut task = ProjectTask {
            id: uid(),
            project_id: project.to_owned(),
            title: required(&draft.title, "任务标题")?,
            description: draft.description,
            created_by,
            needs_review: draft.needs_review,
            accepted: false,
            updated_at: String::new(),
            stages: vec![],
            status: String::new(),
            progress: 0.,
            history: vec![],
            task_revision: 0,
            plan_revision: 1,
            events: vec![],
        };
        task.plan(draft.stages, creator, key.as_deref())?;
        task.record(&tx, "created", json!({"actor":creator}), key.as_deref())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(TaskResult {
            task,
            edit_token: key,
            claim_receipt: None,
            report_id: None,
            operation: None,
        })
    }

    fn change_task(
        &mut self,
        project: &str,
        id: &str,
        change: TaskChange,
    ) -> Result<TaskResult, String> {
        self.apply_task(project, id, change, Conditions::default())
    }
    fn apply_task(
        &mut self,
        project: &str,
        id: &str,
        change: TaskChange,
        cond: Conditions,
    ) -> Result<TaskResult, String> {
        let tx =
            rusqlite::Transaction::new_unchecked(self.task_db(), TransactionBehavior::Immediate)
                .map_err(err)?;
        self.writable(&tx, project)?;
        let mut task = ProjectTask::read(&tx, project, id, false)?;
        let request = cond
            .request_id
            .as_deref()
            .map(|s| required(s, "请求编号"))
            .transpose()?;
        let mut fingerprint = String::new();
        if let Some(ref req) = request {
            fingerprint =
                blake3::hash(&serde_json::to_vec(&(&cond, &change)).map_err(|e| e.to_string())?)
                    .to_hex()
                    .to_string();
            let prior=tx.query_row("SELECT fingerprint,stage,assignment FROM task_requests WHERE task_id=?1 AND request=?2",params![id,req],|r|Ok((r.get::<_,String>(0)?,r.get::<_,Option<String>>(1)?,r.get::<_,Option<i64>>(2)?))).optional().map_err(err)?;
            if let Some((old, stage, assignment)) = prior {
                if old != fingerprint {
                    return Err("request_conflict · 同一请求编号的参数不一致".into());
                }
                let superseded = stage.is_some_and(|s| {
                    !task
                        .stages
                        .iter()
                        .any(|v| v.id == s && v.assignment_id == assignment && !v.locked)
                });
                return Ok(TaskResult {
                    task,
                    edit_token: None,
                    claim_receipt: None,
                    report_id: None,
                    operation: Some(
                        if superseded {
                            "superseded"
                        } else {
                            "already_applied"
                        }
                        .into(),
                    ),
                });
            }
        }
        let conflict = || {
            format!(
                "plan_conflict · 任务已变化，当前修订 {} / 计划 {}。请刷新或在桌面确认",
                task.task_revision, task.plan_revision
            )
        };
        let mut basis = cond.expected_task_revision.zip(cond.expected_plan_revision);
        if cond.expected_task_revision.is_some() != cond.expected_plan_revision.is_some() {
            return Err(conflict());
        }
        if let TaskChange::Adjust { token, .. } = &change {
            if basis.is_none() {
                basis = tx
                    .query_row(
                        "SELECT rev,plan FROM edit_grants WHERE task_id=?1 AND grant_key=?2",
                        params![id, token],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()
                    .map_err(err)?;
                if basis.is_none() {
                    return Err(conflict());
                }
            }
        }
        if basis.is_some_and(|b| b != (task.task_revision, task.plan_revision)) {
            return Err(conflict());
        }
        let local = matches!(change, TaskChange::Desktop { .. });
        let change = if let TaskChange::Desktop {
            stage_id,
            progress,
            message,
        } = change
        {
            let s = task
                .stages
                .iter()
                .find(|s| s.id == stage_id)
                .ok_or("阶段不存在")?;
            if let Some(progress) = progress {
                if !s.local_owner {
                    return Err("请先领取此阶段".into());
                }
                TaskChange::Report {
                    stage_id,
                    progress,
                    message,
                    receipt: s.receipt.clone().ok_or("该阶段已锁定")?,
                }
            } else {
                TaskChange::Claim {
                    stage_id: Some(stage_id),
                    agent: "本机用户".into(),
                    initial: vec![],
                    edit_token: None,
                    takeover: s.owner.is_some(),
                }
            }
        } else {
            change
        };
        let mut receipt_stage = None;
        let mut assigned = None;
        let mut detail = Value::Null;
        let kind;

        let mut claim_receipt = None;
        let mut edit_token = None;
        let mut report_id = None;
        if task.status == "completed"
            && !matches!(
                &change,
                TaskChange::UserEdit(_) | TaskChange::Rework { .. } | TaskChange::Feedback { .. }
            )
        {
            return Err("任务已完成".into());
        }
        match change {
            TaskChange::Desktop { .. } => unreachable!(),
            TaskChange::Accept => {
                if task.status != "review" {
                    return Err("任务尚未达到验收条件".into());
                }
                task.accepted = true;
                kind = "accepted";
            }
            TaskChange::Feedback { message } => {
                kind = "feedback";
                detail = json!({"message":required(&message,"反馈")?});
            }
            TaskChange::Rework {
                reason,
                same_cause,
                issue,
            } => {
                kind = match task.status.as_str() {
                    "review" => "returned",
                    "completed" => "reopened",
                    _ => return Err("只能退回待验收任务或重开已完成任务".into()),
                };
                let reason = required(&reason, "整改原因")?;
                if same_cause && issue.as_deref().unwrap_or("").trim().is_empty() {
                    return Err("请注明原遗漏或报告编号".into());
                }
                detail = json!({"reason":reason,"sameCause":same_cause,"issue":issue,"previousPlan":task.plan_revision});
                for s in &task.stages {
                    tx.execute(
                        "INSERT OR IGNORE INTO stage_locks VALUES(?1,?2,?3)",
                        params![id, s.id, task.task_revision + 1],
                    )
                    .map_err(err)?;
                }
                task.plan_revision += 1;
                task.accepted = false;
                task.plan(
                    vec![StageDraft {
                        id: None,
                        name: format!("整改 · {}", reason),
                        weight: None,
                    }],
                    None,
                    None,
                )?;
            }
            TaskChange::UserEdit(draft) => {
                let scope = !task.same_scope(&draft.stages)
                    || task.needs_review != draft.needs_review
                    || task.description != draft.description;
                kind = if scope { "scope_changed" } else { "renamed" };
                if scope {
                    task.plan_revision += 1;
                    task.accepted = false;
                }
                task.title = required(&draft.title, "任务标题")?;
                task.description = draft.description;
                task.needs_review = draft.needs_review;
                task.plan(draft.stages, None, None)?;
            }
            TaskChange::Adjust { token, stages } => {
                let scope = !task.same_scope(&stages);
                if scope {
                    return Err(
                        "scope_confirmation_required · 范围或权重变更请在桌面预览确认".into(),
                    );
                }
                kind = "renamed";
                let creator = task
                    .stages
                    .iter()
                    .find(|s| s.editor.as_ref() == Some(&token))
                    .ok_or("无权调整该阶段")?;
                let actor = if creator.owner_edits {
                    creator.owner.clone()
                } else {
                    creator.created_by.clone()
                };
                task.plan(stages, actor.as_deref(), Some(&token))?;
            }
            TaskChange::Claim {
                stage_id,
                agent,
                initial,
                edit_token: author,
                takeover,
            } => {
                let name = required(&agent, "执行者")?;
                kind = if takeover { "handoff" } else { "claimed" };
                let target = if task.stages.is_empty() && !takeover {
                    if initial.is_empty() {
                        return Err("请先为任务划分阶段".into());
                    }
                    let key = uid();
                    task.plan_revision += 1;
                    task.plan(initial, Some(&name), Some(&key))?;
                    edit_token = Some(key);
                    task.stages[0].id.clone()
                } else {
                    if !initial.is_empty() {
                        return Err("任务已有阶段，请按阶段 ID 领取".into());
                    }
                    stage_id.ok_or("请指定阶段 ID")?
                };
                let stage = task
                    .stages
                    .iter_mut()
                    .find(|s| s.id == target)
                    .ok_or("阶段不存在")?;
                if takeover {
                    if cond.expected_assignment_id.is_none() || request.is_none() {
                        return Err("handoff_context_required · 请升级助手或在桌面确认接手".into());
                    }
                    if stage.assignment_id != cond.expected_assignment_id {
                        return Err("assignment_conflict · 负责人已变化，请重新查看并确认".into());
                    }
                }
                if stage.progress == 100 {
                    return Err("该阶段已完成".into());
                }
                if takeover && stage.owner.is_none() {
                    return Err("该阶段尚未领取".into());
                }
                if !takeover && stage.owner.is_some() {
                    return Err("该阶段已有负责人".into());
                }
                tx.execute(
                    "INSERT INTO project_handoffs(task_id,stage_id,previous_owner,new_owner,changed_at) VALUES(?1,?2,?3,?4,?5)",
                    params![id, stage.id, stage.owner, name, Utc::now().to_rfc3339()],
                )
                .map_err(|e| e.to_string())?;
                stage.assignment_id = Some(tx.last_insert_rowid());
                stage.local_owner = local;
                if local {
                    tx.execute(
                        "INSERT INTO desktop_claims VALUES(?1)",
                        [stage.assignment_id],
                    )
                    .map_err(err)?;
                }
                receipt_stage = Some(stage.id.clone());
                assigned = stage.assignment_id;
                detail = json!({"stageId":stage.id,"from":stage.owner,"to":name,"assignmentId":assigned});
                if takeover && stage.owner_edits {
                    let key = uid();
                    stage.editor = Some(key.clone());
                    edit_token = Some(key);
                } else if !takeover {
                    stage.owner_edits = stage.editor.is_some()
                        && stage.editor.as_ref() == edit_token.as_ref().or(author.as_ref());
                }
                stage.owner = Some(name);
                stage.receipt = Some(uid());
                claim_receipt = stage.receipt.clone();
            }
            TaskChange::Report {
                stage_id,
                receipt,
                progress,
                message,
            } => {
                if progress > 100 {
                    return Err("阶段进度应为 0 到 100".into());
                }
                let stage = task
                    .stages
                    .iter_mut()
                    .find(|s| s.id == stage_id)
                    .ok_or("阶段不存在")?;
                if stage.locked {
                    return Err("stage_locked · 已验收成果只读，重做请另建阶段".into());
                }
                if stage.receipt.as_ref() != Some(&receipt) {
                    return Err("领取凭证无效或阶段已交接".into());
                }
                if task.status == "review" && progress != 100 {
                    return Err("review_pending · 待验收期间不能下调进度".into());
                }
                let message = required(&message, "进度说明")?;
                kind = "reported";
                stage.progress = progress;
                tx.execute("INSERT INTO project_reports(task_id,stage_id,stage_name,agent,progress,message,reported_at,assignment_id) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
                    params![id,stage.id,stage.name,stage.owner,progress,message,Utc::now().to_rfc3339(),stage.assignment_id]).map_err(|e|e.to_string())?;
                report_id = Some(tx.last_insert_rowid());
                detail = json!({"stageId":stage_id,"reportId":report_id,"assignmentId":stage.assignment_id});
            }
        }
        task.record(&tx, kind, detail, edit_token.as_deref())?;
        if let Some(req) = request {
            tx.execute(
                "INSERT INTO task_requests VALUES(?1,?2,?3,?4,?5)",
                params![id, req, fingerprint, receipt_stage, assigned],
            )
            .map_err(err)?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(TaskResult {
            task,
            claim_receipt,
            edit_token,
            report_id,
            operation: None,
        })
    }
}

impl TaskAccess for ProjectStore {
    fn task_db(&self) -> &Connection {
        &self.db
    }
}
