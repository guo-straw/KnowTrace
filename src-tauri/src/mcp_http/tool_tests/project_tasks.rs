use super::*;
use crate::projects::{ProjectStore, TaskAccess};
fn local_store(dir: &Path) -> ProjectStore {
    fs::create_dir_all(dir).unwrap();
    ProjectStore::open(dir).unwrap()
}
use crate::storage::{ProjectInput, TaskDraft};

fn project(vault: &mut Vault, cwd: &Path) -> String {
    fs::create_dir_all(cwd).unwrap();
    vault
        .save_project(ProjectInput {
            root: cwd.display().to_string(),
            folder: true,
            git: false,
            default_basis: "folder".into(),
        })
        .unwrap()
        .id
}
async fn ok(client: &Client, name: &str, args: Value) -> Value {
    let mut result = client.call(name, args).await;
    assert_eq!(result["isError"], false, "{result}");
    result["structuredContent"].take()
}

#[tokio::test]
async fn project_tasks_recognize_legacy_git_by_origin_and_keep_checkouts_separate() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("vault");
    let mut vault = Vault::open(&root).unwrap();
    let repo = vault
        .add_repository(RepositoryInput {
            name: "app".into(),
            remote: "https://example.org/org/app.git".into(),
        })
        .unwrap();
    assert!(repo.root.is_none());
    vault.migrate_projects("git", &[]).unwrap();
    let dev = dir.path().join("dev");
    let review = dir.path().join("review");
    let other = dir.path().join("other");
    for (path, remote) in [
        (&dev, "git@example.org:org/app.git"),
        (&review, "https://example.org/org/app"),
        (&other, "https://example.org/org/another.git"),
    ] {
        fs::create_dir_all(path.join("src")).unwrap();
        for args in [vec!["init", "-q"], vec!["remote", "add", "origin", remote]] {
            assert!(Command::new("git")
                .current_dir(path)
                .args(args)
                .status()
                .unwrap()
                .success());
        }
    }
    let client = Client::start(&dir.path().join("data"), &root, &dev).await;
    let reopened = local_store(&dir.path().join("data"));
    reopened.remember_origin(&repo.remote).unwrap();
    let create = |cwd: &Path, title: &str| {
        json!({
            "cwd":cwd, "agent":"Codex", "title":title, "stages":[{"name":"实现"}]
        })
    };
    let src = dev.join("src");
    let list = ok(&client, "list_project_tasks", json!({"cwd":src})).await;
    assert_eq!(list["tasks"], json!([]));
    assert_eq!(
        client
            .call("create_project_task", create(&other, "未接入"))
            .await["isError"],
        true
    );
    assert_eq!(
        client.call("create_project_task", create(&src, "")).await["isError"],
        true
    );
    assert!(vault.projects().unwrap().is_empty());

    let first = ok(&client, "create_project_task", create(&src, "开发")).await;
    let task = &first["task"];
    let list = ok(&client, "list_project_tasks", json!({"cwd":dev})).await;
    assert_eq!(list["tasks"][0]["id"], task["id"]);
    assert_eq!(list["projectId"], task["projectId"]);
    let claimed = ok(
        &client,
        "claim_project_task",
        json!({
            "cwd":dev,"taskId":task["id"],"stageId":task["stages"][0]["id"],
            "agent":"Codex","editToken":first["editToken"]
        }),
    )
    .await;
    ok(
        &client,
        "report_stage_progress",
        json!({
            "cwd":src,"taskId":task["id"],"stageId":task["stages"][0]["id"],
            "claimReceipt":claimed["claimReceipt"],"progress":60,"message":"已完成接口"
        }),
    )
    .await;

    let list = ok(&client, "list_project_tasks", json!({"cwd":review})).await;
    assert_eq!(list["tasks"], json!([]));
    assert!(vault.projects().unwrap().is_empty());
    let second = ok(&client, "create_project_task", create(&review, "评审")).await;
    assert_ne!(second["task"]["projectId"], task["projectId"]);
    let cross = json!({"cwd":review,"taskId":task["id"]});
    assert_eq!(
        client.call("get_project_task", cross).await["isError"],
        true
    );
    assert_eq!(reopened.projects().unwrap().len(), 2);
    assert!(vault.projects().unwrap().is_empty());
    let tasks = reopened
        .project_tasks(task["projectId"].as_str().unwrap(), true)
        .unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].progress, 60.);
}

#[tokio::test]
async fn project_tasks_inherit_edits_and_preserve_parallel_reports() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("vault");
    let cwd = dir.path().join("app");
    let mut vault = local_store(&dir.path().join("one"));
    fs::create_dir_all(&cwd).unwrap();
    let project_id = vault.register(cwd.to_str().unwrap()).unwrap().id;
    let a = Client::start(&dir.path().join("one"), &root, &cwd).await;
    let b = Client::start(&dir.path().join("one"), &root, &cwd).await;
    let planned=ok(&a,"create_project_task",json!({"cwd":cwd,"agent":"DeepSeek","title":"登录","stages":[{"name":"接口"},{"name":"页面"}]})).await;
    let task = &planned["task"]["id"];
    let s = &planned["task"]["stages"][0]["id"];
    let t = &planned["task"]["stages"][1]["id"];
    let token = &planned["editToken"];
    let first = ok(
        &a,
        "claim_project_task",
        json!({"cwd":cwd,"taskId":task,"stageId":s,"agent":"DeepSeek","editToken":token}),
    )
    .await;
    let second = ok(
        &b,
        "claim_project_task",
        json!({"cwd":cwd,"taskId":task,"stageId":t,"agent":"Gemini"}),
    )
    .await;
    let report = |stage: &Value, receipt: &Value, p: u8| json!({"cwd":cwd,"taskId":task,"stageId":stage,"claimReceipt":receipt,"progress":p,"message":"推进开发"});
    let (one, two) = tokio::join!(
        ok(
            &a,
            "report_stage_progress",
            report(s, &first["claimReceipt"], 40)
        ),
        ok(
            &b,
            "report_stage_progress",
            report(t, &second["claimReceipt"], 60)
        )
    );
    assert_ne!(one["reportId"], two["reportId"]);
    let read = json!({"cwd":cwd,"taskId":task});
    let snapshot = ok(&b, "get_project_task", read.clone()).await;
    assert_eq!(snapshot["task"]["progress"], 50.);
    assert_eq!(snapshot["task"]["history"].as_array().unwrap().len(), 2);
    assert_eq!(
        vault
            .project_task(&project_id, task.as_str().unwrap())
            .unwrap()
            .progress,
        50.
    );
    for secret in [token, &first["claimReceipt"], &second["claimReceipt"]] {
        assert!(!snapshot.to_string().contains(secret.as_str().unwrap()));
    }
    let takeover = json!({"cwd":cwd,"taskId":task,"stageId":s,"agent":"Codex"});
    assert_eq!(
        b.call("claim_project_task", takeover.clone()).await["isError"],
        true
    );
    assert_eq!(ok(&b, "get_project_task", read.clone()).await, snapshot);
    assert_eq!(
        b.call("take_over_task_stage", takeover.clone()).await["isError"],
        true
    );
    let mut takeover = takeover;
    takeover["requestId"] = json!("new-owner");
    takeover["expectedAssignmentId"] = snapshot["task"]["stages"][0]["assignmentId"].clone();
    let inherited = ok(&b, "take_over_task_stage", takeover).await;
    assert_eq!(inherited["task"]["progress"], 50.);
    assert_ne!(inherited["editToken"], *token);
    let edit = |key: &Value| json!({"cwd":cwd,"taskId":task,"editToken":key,"stages":[{"id":s,"name":"登录接口"},{"id":t,"name":"页面"}]});
    assert_eq!(
        a.call("update_task_stages", edit(token)).await["isError"],
        true
    );
    assert_eq!(
        a.call(
            "report_stage_progress",
            report(s, &first["claimReceipt"], 90)
        )
        .await["isError"],
        true
    );
    let update = ok(&b, "update_task_stages", edit(&inherited["editToken"])).await;
    assert_eq!(update["task"]["progress"], 50.);
    ok(
        &b,
        "report_stage_progress",
        report(s, &inherited["claimReceipt"], 80),
    )
    .await;
    let latest = ok(
        &b,
        "report_stage_progress",
        report(t, &second["claimReceipt"], 70),
    )
    .await;
    assert_eq!(latest["task"]["progress"], 75.);
    let saved = ok(&a, "get_project_task", read).await;
    let history = saved["task"]["history"].as_array().unwrap();
    assert_eq!(history.len(), 4);
    assert_eq!(history[1]["agent"], "Codex");
    assert_eq!(history[1]["stageName"], "登录接口");
    assert_eq!(
        ok(&a, "list_project_tasks", json!({"cwd":cwd})).await["tasks"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn project_tasks_only_one_claim_per_stage_across_vaults() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("vault");
    let cwd = dir.path().join("app");
    let data_dir = dir.path().join("one");
    let mut vault = local_store(&dir.path().join("one"));
    fs::create_dir_all(&cwd).unwrap();
    let project_id = vault.register(cwd.to_str().unwrap()).unwrap().id;
    let draft: TaskDraft = serde_json::from_value(
        json!({"title":"用户需求","stages":[{"name":"用户预设","weight":100}]}),
    )
    .unwrap();
    let task = vault
        .create_project_task(&project_id, draft, None)
        .unwrap()
        .task;
    let a = Client::start(&data_dir, &root, &cwd).await;
    let b = Client::start(&dir.path().join("one"), &root, &cwd).await;
    let list = json!({"cwd":cwd});
    let pending = ok(&a, "list_project_tasks", list.clone()).await;
    assert_eq!(pending["tasks"][0]["id"], task.id);
    assert!(pending["tasks"][0]["stages"][0]["owner"].is_null());
    let claim = json!({"cwd":cwd,"taskId":task.id,"stageId":task.stages[0].id,"agent":"Codex"});
    let (left, right) = tokio::join!(
        a.call("claim_project_task", claim.clone()),
        b.call("claim_project_task", claim.clone())
    );
    assert_ne!(left["isError"], right["isError"]);
    let success = if left["isError"] == false {
        left
    } else {
        right
    };
    let mut report = json!({"cwd":cwd,"taskId":task.id,"stageId":task.stages[0].id,"claimReceipt":"Codex","progress":10,"message":"开始"});
    assert_eq!(
        b.call("report_stage_progress", report.clone()).await["isError"],
        true
    );
    report["claimReceipt"] = success["structuredContent"]["claimReceipt"].clone();
    ok(&a, "report_stage_progress", report.clone()).await;
    let mut claim = claim;
    claim["requestId"] = json!("take1");
    claim["expectedAssignmentId"] =
        success["structuredContent"]["task"]["stages"][0]["assignmentId"].clone();
    let next = ok(&b, "take_over_task_stage", claim).await;
    assert!(next.get("editToken").is_none());
    assert_eq!(
        a.call("report_stage_progress", report.clone()).await["isError"],
        true
    );
    report["claimReceipt"] = next["claimReceipt"].clone();
    let other = dir.path().join("other");
    let mut second = Vault::open(&other).unwrap();
    project(&mut second, &cwd);
    fs::write(
        data_dir.join("workspace.json"),
        json!({"root":other}).to_string(),
    )
    .unwrap();
    assert_eq!(
        ok(&a, "list_project_tasks", list.clone()).await["tasks"][0]["id"],
        task.id
    );
    ok(&a, "report_stage_progress", report.clone()).await;
    fs::write(
        data_dir.join("workspace.json"),
        json!({"root":root}).to_string(),
    )
    .unwrap();
    ok(&a, "report_stage_progress", report).await;
    let saved = vault.project_task(&project_id, &task.id).unwrap();
    assert_eq!(saved.history.len(), 3);
    assert_ne!(
        saved.history[0].assignment_id,
        saved.history[2].assignment_id
    );
    assert_eq!(saved.history[0].agent, saved.history[1].agent);
    assert_eq!(saved.stages[0].share, 100.);
}

#[tokio::test]
async fn fresh_store_never_opens_a_default_library_or_blocks_tasks_on_corrupt_settings() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("data");
    let root = temp.path().join("missing");
    let cwd = temp.path().join("work");
    fs::create_dir_all(&cwd).unwrap();
    let client = Client::start(&dir, &root, &cwd).await;
    fs::remove_file(dir.join("workspace.json")).unwrap();
    let mut store = local_store(&dir);
    let project = store.register(cwd.to_str().unwrap()).unwrap();
    let query = ok(&client, "search_memories", json!({"cwd":cwd,"limit":5})).await;
    assert_eq!(query["reason"], "no_workspace");
    let skipped = ok(&client, "submit_memory", json!({"cwd":cwd,"memories":[]})).await;
    assert_eq!(skipped["status"], "skipped");
    assert!(skipped.get("receipt").is_none());
    let declined=client.call("submit_memory",json!({"cwd":cwd,"memories":[{"op":"create","title":"test","kind":"记录","summary":"x","details":"x","evidence":"x"}]})).await;
    assert_eq!(declined["isError"], true);
    fs::write(dir.join("workspace.json"), "{bad").unwrap();
    let task = ok(
        &client,
        "create_project_task",
        json!({"cwd":cwd,"agent":"test","title":"独立使用","stages":[{"name":"开发"}]}),
    )
    .await;
    assert_eq!(task["task"]["projectId"], project.id);
    assert_eq!(
        ok(&client, "list_project_tasks", json!({"cwd":cwd})).await["tasks"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        fs::read_to_string(dir.join("workspace.json")).unwrap(),
        "{bad"
    );
    assert!(!root.exists() && !dir.join("memories").exists());
}
