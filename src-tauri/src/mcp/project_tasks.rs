use super::*;
use crate::projects::{Conditions, ProjectStore, StageDraft, TaskAccess, TaskChange, TaskDraft};

pub(crate) const NAMES: [&str; 7] = [
    "list_project_tasks",
    "get_project_task",
    "create_project_task",
    "claim_project_task",
    "update_task_stages",
    "take_over_task_stage",
    "report_stage_progress",
];

pub(super) fn tools() -> Vec<Tool> {
    let fields = json!({
        "cwd":{"type":"string","description":"Working directory of a registered project."},
        "expectedTaskRevision":{"type":"integer"},"expectedPlanRevision":{"type":"integer"},"expectedAssignmentId":{"type":"integer"},"requestId":{"type":"string"},"taskId":{"type":"string"}, "stageId":{"type":"string"},
        "agent":{"type":"string","description":"Assistant name, e.g. Codex, Gemini, DeepSeek. May include a session label."},
        "title":{"type":"string"},"description":{"type":"string"},"needsReview":{"type":"boolean","default":false},
        "stages":{"type":"array","items":{"type":"object","properties":{
            "id":{"type":"string","description":"Keep the ID when editing an existing stage. Omit for new stages."},
            "name":{"type":"string"},"weight":{"type":["number","null"],"exclusiveMinimum":0,"maximum":100}
        },"required":["name"],"additionalProperties":false}},
        "claimReceipt":{"type":"string"},"editToken":{"type":"string"},
        "progress":{"type":"integer","minimum":0,"maximum":100},"message":{"type":"string"}
    });
    let specs:[(&str,&[&str],&[&str]);7]=[
        ("List tasks for this project without claiming. Reuse matching tasks for continued work.",&[],&[]),
        ("Read one project task with stages and all reports, newest first. Does not change assignments.",&["taskId"],&[]),
        ("Create and plan a new task only for explicitly requested work with no matching task. Keep the returned editToken private. Leave weights blank to split the remainder equally.",&["agent","title","stages"],&["description","needsReview"]),
        ("Claim one unassigned stage by stageId. Pass your editToken when claiming your own plan. For an empty task send stages instead to plan and claim the first atomically. Keep claimReceipt private.",&["taskId","agent"],&["stageId","stages","editToken"]),
        ("Send the complete ordered list of stages. Change only stages you planned or inherited, retaining existing IDs. Use both revisions from get_project_task. Scope or weight changes require desktop approval.",&["taskId","editToken","stages"],&["expectedTaskRevision","expectedPlanRevision","requestId"]),
        ("Only when the user explicitly asks in this conversation to take over this stage. Read assignmentId first and supply expectedAssignmentId plus a unique requestId. Reuse both values on retries and keep the new claimReceipt and any inherited editToken private.",&["taskId","stageId","agent","expectedAssignmentId","requestId"],&[]),
        ("Report the assigned stage's integer percentage and progress note. Each report is kept. The server calculates total progress and task status.",&["taskId","stageId","claimReceipt","progress","message"],&[])
    ];
    NAMES.into_iter().zip(specs).map(|(name,(description,required,optional))|{
        let required=std::iter::once("cwd").chain(required.iter().copied()).collect::<Vec<_>>();
        let properties=required.iter().chain(optional).map(|k|((*k).to_string(),fields[*k].clone())).collect::<serde_json::Map<_,_>>();
        let schema=json!({"type":"object","properties":properties,"required":required,"additionalProperties":false});
        let readonly=matches!(name,"list_project_tasks"|"get_project_task");
        Tool::new(name,description,schema.as_object().unwrap().clone()).with_annotations(
            ToolAnnotations::new().read_only(readonly).destructive(matches!(name,"take_over_task_stage"|"update_task_stages")).idempotent(readonly).open_world(false))
    }).collect()
}

#[derive(Deserialize)]
#[serde(
    tag = "tool",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Request {
    ListProjectTasks {},
    GetProjectTask {
        task_id: String,
    },
    CreateProjectTask {
        agent: String,
        title: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        needs_review: bool,
        stages: Vec<StageDraft>,
    },
    ClaimProjectTask {
        task_id: String,
        stage_id: Option<String>,
        agent: String,
        #[serde(default)]
        stages: Vec<StageDraft>,
        edit_token: Option<String>,
    },
    UpdateTaskStages {
        expected_task_revision: Option<i64>,
        expected_plan_revision: Option<i64>,
        request_id: Option<String>,
        task_id: String,
        edit_token: String,
        stages: Vec<StageDraft>,
    },
    TakeOverTaskStage {
        expected_assignment_id: Option<i64>,
        request_id: Option<String>,
        task_id: String,
        stage_id: String,
        agent: String,
    },
    ReportStageProgress {
        task_id: String,
        stage_id: String,
        claim_receipt: String,
        progress: u8,
        message: String,
    },
}

pub(super) fn call(
    server: &MemoryServer,
    name: &str,
    mut arguments: Value,
) -> Result<Value, Value> {
    let cwd = arguments["cwd"]
        .take()
        .as_str()
        .map(PathBuf::from)
        .ok_or_else(|| tool_error("请传入当前项目目录 cwd"))?;
    arguments.as_object_mut().unwrap().remove("cwd");
    arguments["tool"] = json!(name);
    let request: Request =
        serde_json::from_value(arguments).map_err(|e| tool_error(e.to_string()))?;
    if !cwd.is_absolute() || !cwd.is_dir() {
        return Err(tool_error("请传入可访问的绝对目录 cwd"));
    }
    let directory = &server.state.options.data_dir;
    if matches!(request, Request::ListProjectTasks {})
        && !directory.join("projects.sqlite").is_file()
    {
        return Ok(json!({"projectId":null,"tasks":[]}));
    }
    (|| -> Result<Value, String> {
        let mut store = ProjectStore::open(directory)?;
        let found = store.resolve(&cwd)?;
        let project = found
            .as_ref()
            .map(|p| p.id.as_str())
            .ok_or("当前目录未接入项目");
        let result = match request {
            Request::ListProjectTasks {} => {
                let Ok(project) = project else {
                    return Ok(json!({"projectId":null,"tasks":[]}));
                };
                return Ok(
                    json!({"projectId":project,"tasks":store.project_tasks(project,false)?}),
                );
            }
            Request::GetProjectTask { task_id } => {
                return Ok(json!({"task":store.project_task(project?,&task_id)?}))
            }
            Request::CreateProjectTask {
                agent,
                title,
                description,
                needs_review,
                stages,
            } => {
                let draft = TaskDraft {
                    title,
                    description,
                    needs_review,
                    stages,
                };
                if let Ok(project) = project {
                    store.create_project_task(project, draft, Some(&agent))?
                } else {
                    let path = store.checkout(&cwd)?;
                    store.create_git_project_task(&path, draft, &agent)?
                }
            }
            Request::ClaimProjectTask {
                task_id,
                stage_id,
                agent,
                stages,
                edit_token,
            } => store.change_task(
                project?,
                &task_id,
                TaskChange::Claim {
                    stage_id,
                    agent,
                    initial: stages,
                    edit_token,
                    takeover: false,
                },
            )?,
            Request::UpdateTaskStages {
                expected_task_revision,
                expected_plan_revision,
                request_id,
                task_id,
                edit_token,
                stages,
            } => store.apply_task(
                project?,
                &task_id,
                TaskChange::Adjust {
                    token: edit_token,
                    stages,
                },
                Conditions {
                    expected_task_revision,
                    expected_plan_revision,
                    request_id,
                    ..Default::default()
                },
            )?,
            Request::TakeOverTaskStage {
                expected_assignment_id,
                request_id,
                task_id,
                stage_id,
                agent,
            } => store.apply_task(
                project?,
                &task_id,
                TaskChange::Claim {
                    stage_id: Some(stage_id),
                    agent,
                    initial: vec![],
                    edit_token: None,
                    takeover: true,
                },
                Conditions {
                    expected_assignment_id,
                    request_id,
                    ..Default::default()
                },
            )?,
            Request::ReportStageProgress {
                task_id,
                stage_id,
                claim_receipt,
                progress,
                message,
            } => store.change_task(
                project?,
                &task_id,
                TaskChange::Report {
                    stage_id,
                    receipt: claim_receipt,
                    progress,
                    message,
                },
            )?,
        };
        serde_json::to_value(result).map_err(|e| e.to_string())
    })()
    .map_err(tool_error)
}
