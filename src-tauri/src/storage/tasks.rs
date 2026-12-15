use super::*;
use rusqlite::TransactionBehavior;
use uuid::Uuid;

#[cfg(test)]
mod tests;

pub(super) fn initialize(db: &Connection) -> Result<(), String> {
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
            new_owner TEXT NOT NULL, changed_at TEXT NOT NULL, id INTEGER PRIMARY KEY);",
    )
    .map_err(|e| e.to_string())
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StageDraft {
    pub id: Option<String>,
    pub name: String,
    pub weight: Option<f64>,
}

#[derive(Debug, Deserialize)]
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
    #[serde(skip)]
    receipt: Option<String>,
    #[serde(skip)]
    editor: Option<String>,
    #[serde(skip)]
    owner_edits: bool,
    #[serde(skip)]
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
}

pub enum TaskChange {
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
        self.accepted = false;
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

    fn read(db: &Connection, project: &str, id: &str, history: bool) -> Result<Self, String> {
        let mut task=db.query_row("SELECT title,description,created_by,needs_review,accepted,updated_at FROM project_tasks WHERE project_id=?1 AND id=?2", params![project,id],|r|Ok(Self{
            id:id.into(),project_id:project.into(),title:r.get(0)?,description:r.get(1)?,created_by:r.get(2)?,
            needs_review:r.get(3)?,accepted:r.get(4)?,updated_at:r.get(5)?,status:String::new(),progress:0.,stages:vec![],history:vec![]
        })).optional().map_err(|e|e.to_string())?.ok_or("当前项目中没有该任务")?;
        let mut stmt=db.prepare("SELECT id,name,weight,progress,created_by,owner,receipt,editor,owner_edits,user_weight,assignment_id FROM project_stages WHERE task_id=?1 ORDER BY position").map_err(|e|e.to_string())?;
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
                    share: 0.,
                })
            })
            .map_err(|e| e.to_string())?;
        task.stages = rows.collect::<Result<_, _>>().map_err(|e| e.to_string())?;
        if history {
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

impl Vault {
    pub fn project_tasks(&self, project: &str, history: bool) -> Result<Vec<ProjectTask>, String> {
        let tx = self.db.unchecked_transaction().map_err(|e| e.to_string())?;
        let mut stmt = tx
            .prepare("SELECT id FROM project_tasks WHERE project_id=?1 ORDER BY updated_at DESC,id")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([project], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        rows.map(|id| ProjectTask::read(&tx, project, &id.map_err(|e| e.to_string())?, history))
            .collect()
    }

    pub fn project_task(&self, project: &str, id: &str) -> Result<ProjectTask, String> {
        let tx = self.db.unchecked_transaction().map_err(|e| e.to_string())?;
        ProjectTask::read(&tx, project, id, true)
    }

    pub fn create_project_task(
        &mut self,
        project: &str,
        draft: TaskDraft,
        creator: Option<&str>,
    ) -> Result<TaskResult, String> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| e.to_string())?;
        let exists: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM projects WHERE id=?1)",
                [project],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        if !exists {
            return Err("请先接入项目".into());
        }
        Self::insert_project_task(tx, project, draft, creator)
    }

    pub(crate) fn create_git_project_task(
        &mut self,
        root: &str,
        git_id: &str,
        draft: TaskDraft,
        agent: &str,
    ) -> Result<TaskResult, String> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| e.to_string())?;
        // 旧 Git 仓库只有远程地址，首个任务与本地项目一起提交。
        tx.execute(
            "INSERT INTO projects (id,root,git_id,default_id) VALUES (?1,?2,?3,?3)
             ON CONFLICT(root) DO NOTHING",
            params![Uuid::new_v4().to_string(), root, git_id],
        )
        .map_err(|e| e.to_string())?;
        let project: String = tx
            .query_row("SELECT id FROM projects WHERE root=?1", [root], |row| {
                row.get(0)
            })
            .map_err(|e| e.to_string())?;
        Self::insert_project_task(tx, &project, draft, Some(agent))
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
        };
        task.plan(draft.stages, creator, key.as_deref())?;
        task.persist(&tx)?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(TaskResult {
            task,
            edit_token: key,
            claim_receipt: None,
            report_id: None,
        })
    }

    pub fn change_task(
        &mut self,
        project: &str,
        id: &str,
        change: TaskChange,
    ) -> Result<TaskResult, String> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| e.to_string())?;
        let mut task = ProjectTask::read(&tx, project, id, false)?;
        let mut claim_receipt = None;
        let mut edit_token = None;
        let mut report_id = None;
        if task.status == "completed" && !matches!(&change, TaskChange::UserEdit(_)) {
            return Err("任务已完成".into());
        }
        match change {
            TaskChange::Accept => {
                if task.status != "review" {
                    return Err("任务尚未达到验收条件".into());
                }
                task.accepted = true;
            }
            TaskChange::UserEdit(draft) => {
                task.title = required(&draft.title, "任务标题")?;
                task.description = draft.description;
                task.needs_review = draft.needs_review;
                task.plan(draft.stages, None, None)?;
            }
            TaskChange::Adjust { token, stages } => {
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
                let target = if task.stages.is_empty() && !takeover {
                    if initial.is_empty() {
                        return Err("请先为任务划分阶段".into());
                    }
                    let key = uid();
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
                if stage.receipt.as_ref() != Some(&receipt) {
                    return Err("领取凭证无效或阶段已交接".into());
                }
                let message = required(&message, "进度说明")?;
                stage.progress = progress;
                tx.execute("INSERT INTO project_reports(task_id,stage_id,stage_name,agent,progress,message,reported_at,assignment_id) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
                    params![id,stage.id,stage.name,stage.owner,progress,message,Utc::now().to_rfc3339(),stage.assignment_id]).map_err(|e|e.to_string())?;
                report_id = Some(tx.last_insert_rowid());
            }
        }
        task.persist(&tx)?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(TaskResult {
            task,
            claim_receipt,
            edit_token,
            report_id,
        })
    }
}
