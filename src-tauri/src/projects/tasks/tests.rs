use super::*;
use crate::storage::{ProjectInput, Vault};
use std::fs;

fn register(vault: &mut Vault, path: &Path) -> String {
    fs::create_dir_all(path).unwrap();
    vault
        .save_project(ProjectInput {
            root: path.to_string_lossy().into_owned(),
            git: false,
            folder: true,
            default_basis: "folder".into(),
        })
        .unwrap()
        .id
}

fn draft(stages: Vec<StageDraft>, review: bool) -> TaskDraft {
    TaskDraft {
        title: "登录".into(),
        description: "实现账号登录".into(),
        stages,
        needs_review: review,
    }
}
fn stages() -> Vec<StageDraft> {
    [
        ("需求确认", 20.),
        ("登录接口", 30.),
        ("登录页面", 30.),
        ("联调测试", 20.),
    ]
    .into_iter()
    .map(|(name, w)| StageDraft {
        id: None,
        name: name.into(),
        weight: Some(w),
    })
    .collect()
}
fn plan(task: &ProjectTask) -> Vec<StageDraft> {
    task.stages
        .iter()
        .map(|s| StageDraft {
            id: Some(s.id.clone()),
            name: s.name.clone(),
            weight: s.weight,
        })
        .collect()
}
fn claim(id: &str, agent: &str, takeover: bool) -> TaskChange {
    TaskChange::Claim {
        stage_id: Some(id.into()),
        agent: agent.into(),
        initial: vec![],
        edit_token: None,
        takeover,
    }
}
fn report(id: &str, key: &str, p: u8, message: &str) -> TaskChange {
    TaskChange::Report {
        stage_id: id.into(),
        receipt: key.into(),
        progress: p,
        message: message.into(),
    }
}

#[test]
fn login_history_progress_and_editing() {
    let tmp = tempfile::tempdir().unwrap();
    let mut v = Vault::open(&tmp.path().join("vault")).unwrap();
    let a = register(&mut v, &tmp.path().join("a"));
    let b = register(&mut v, &tmp.path().join("b"));
    let t = v
        .create_project_task(&a, draft(stages(), false), None)
        .unwrap()
        .task;
    let id = &t.id;
    let other = v
        .create_project_task(&b, draft(vec![], false), None)
        .unwrap()
        .task;
    assert_eq!((other.status.as_str(), other.progress), ("pending", 0.));
    assert_eq!(v.project_tasks(&a, true).unwrap().len(), 1);
    assert!(v.project_task(&b, id).is_err());
    assert!(v.change_task(&b, &other.id, TaskChange::Accept).is_err());
    let s = t.stages.iter().map(|s| s.id.as_str()).collect::<Vec<_>>();
    let mut keys = vec![];
    for (i, name) in ["DeepSeek", "DeepSeek", "Gemini"].iter().enumerate() {
        let r = v.change_task(&a, id, claim(s[i], name, false)).unwrap();
        assert!(r.edit_token.is_none());
        assert_eq!(r.task.stages[i].name, t.stages[i].name);
        keys.push(r.claim_receipt.unwrap());
    }
    for (i, p) in [(0, 100), (2, 25), (1, 40), (2, 60)] {
        v.change_task(&a, id, report(s[i], &keys[i], p, "进度"))
            .unwrap();
    }
    let original = v.project_task(&a, id).unwrap().stages[1].assignment_id;
    let handoff = v
        .apply_task(
            &a,
            id,
            claim(s[1], "Codex", true),
            Conditions {
                expected_assignment_id: original,
                request_id: Some("owner-change".into()),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(handoff.edit_token.is_none());
    assert_eq!(handoff.task.stages[1].progress, 40);
    assert!(v
        .change_task(&a, id, report(s[1], &keys[1], 70, "旧凭证"))
        .is_err());
    keys[1] = handoff.claim_receipt.unwrap();
    let result = v
        .change_task(&a, id, report(s[1], &keys[1], 80, "已接手"))
        .unwrap();
    let saved = v.project_task(&a, id).unwrap();
    assert_eq!(saved.progress, 62.);
    assert_eq!(saved.history.len(), 5);
    assert_eq!(saved.history[0].seq, result.report_id.unwrap());
    assert_eq!(saved.history[0].agent, "Codex");
    assert_eq!(saved.history[2].agent, "DeepSeek");
    assert_eq!(
        saved.stages.iter().map(|s| s.progress).collect::<Vec<_>>(),
        [100, 80, 60, 0]
    );
    let mut updated = plan(&t);
    for s in &mut updated {
        s.weight = None;
    }
    let edit = |list| TaskChange::UserEdit(draft(list, false));
    assert_eq!(
        v.change_task(&a, id, edit(updated.clone()))
            .unwrap()
            .task
            .progress,
        60.
    );
    updated[0].weight = Some(40.);
    updated[1].name = "新版接口".into();
    updated.swap(1, 2);
    assert_eq!(
        v.change_task(&a, id, edit(updated)).unwrap().task.progress,
        68.
    );
    v.change_task(&a, id, report(s[1], &keys[1], 80, "补充详情"))
        .unwrap();
    let saved = v.project_task(&a, id).unwrap();
    assert_eq!(saved.history.len(), 6);
    assert_eq!(saved.history[0].stage_name, "新版接口");
    assert_eq!(saved.history[1].stage_name, "登录接口");
    assert_eq!(saved.history[0].stage_id, saved.history[1].stage_id);
    assert_eq!(saved.progress, 68.);
    let mut bad = plan(&t);
    bad[0].weight = Some(1.);
    assert!(v.change_task(&a, id, edit(bad)).is_err());
    v.change_task(&a, id, edit(plan(&t))).unwrap();
    for i in [1, 2] {
        v.change_task(&a, id, report(s[i], &keys[i], 100, "完工"))
            .unwrap();
    }
    let key = v
        .change_task(&a, id, claim(s[3], "Gemini", false))
        .unwrap()
        .claim_receipt
        .unwrap();
    let near = v
        .change_task(&a, id, report(s[3], &key, 99, "测试中"))
        .unwrap()
        .task;
    assert_eq!((near.progress, near.status.as_str()), (99.8, "running"));
    let done = v
        .change_task(&a, id, report(s[3], &key, 100, "测试通过"))
        .unwrap()
        .task;
    assert_eq!((done.progress, done.status.as_str()), (100., "completed"));
}

#[test]
fn simultaneous_initial_claim_and_review_after_reopen() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("vault");
    let mut v = Vault::open(&root).unwrap();
    let project = register(&mut v, &tmp.path().join("a"));
    let id = v
        .create_project_task(&project, draft(vec![], true), None)
        .unwrap()
        .task
        .id;
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let claims: Vec<_> = (0..2)
        .map(|_| {
            let (project, id, barrier, root) =
                (project.clone(), id.clone(), barrier.clone(), root.clone());
            std::thread::spawn(move || {
                let mut db = Vault::open(&root).unwrap();
                barrier.wait();
                db.change_task(
                    &project,
                    &id,
                    TaskChange::Claim {
                        stage_id: None,
                        agent: "Codex".into(),
                        initial: vec![StageDraft {
                            id: None,
                            name: "测试".into(),
                            weight: None,
                        }],
                        edit_token: None,
                        takeover: false,
                    },
                )
            })
        })
        .collect();
    let mut results = claims
        .into_iter()
        .filter_map(|h| h.join().unwrap().ok())
        .collect::<Vec<_>>();
    assert_eq!(results.len(), 1);
    let claim = results.pop().unwrap();
    let stage = &claim.task.stages[0].id;
    let mut adjusted = plan(&claim.task);
    adjusted[0].name = "完成测试".into();
    v.change_task(
        &project,
        &id,
        TaskChange::Adjust {
            token: claim.edit_token.unwrap(),
            stages: adjusted,
        },
    )
    .unwrap();
    let done = v
        .change_task(
            &project,
            &id,
            report(stage, &claim.claim_receipt.unwrap(), 100, "通过"),
        )
        .unwrap()
        .task;
    assert_eq!(done.status, "review");
    drop(v);
    let mut v = Vault::open(&root).unwrap();
    assert_eq!(v.project_task(&project, &id).unwrap().status, "review");
    assert_eq!(
        v.change_task(&project, &id, TaskChange::Accept)
            .unwrap()
            .task
            .status,
        "completed"
    );
    assert_eq!(v.project_task(&project, &id).unwrap().history.len(), 1);
}

#[test]
fn user_weight_overrides_ai_weight() {
    let temp = tempfile::tempdir().unwrap();
    let mut vault = Vault::open(&temp.path().join("vault")).unwrap();
    let p = register(&mut vault, &temp.path().join("app"));
    let r = vault
        .create_project_task(&p, draft(stages(), false), Some("Codex"))
        .unwrap();
    let id = &r.task.id;
    let mut changed = plan(&r.task);
    changed[0].weight = Some(15.);
    changed[1].weight = Some(35.);
    vault
        .change_task(&p, id, TaskChange::UserEdit(draft(changed, false)))
        .unwrap();
    let retry = TaskChange::Adjust {
        token: r.edit_token.unwrap(),
        stages: plan(&r.task),
    };
    assert!(vault
        .change_task(&p, id, retry)
        .unwrap_err()
        .contains("plan_conflict"));
    assert_eq!(vault.project_task(&p, id).unwrap().stages[0].share, 15.);
}

fn single() -> TaskDraft {
    draft(
        vec![StageDraft {
            id: None,
            name: "A".into(),
            weight: Some(100.),
        }],
        true,
    )
}
#[test]
fn takeover_replay_and_superseded_receipt_across_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let mut store = ProjectStore::open(tmp.path()).unwrap();
    let p = store.register(tmp.path().to_str().unwrap()).unwrap().id;
    let task = store.create_project_task(&p, single(), None).unwrap().task;
    let (id, stage) = (&task.id, &task.stages[0].id);
    let a = store.change_task(&p, id, claim(stage, "A", false)).unwrap();
    let cond = |assignment, req: &str| Conditions {
        expected_assignment_id: assignment,
        request_id: Some(req.into()),
        ..Default::default()
    };
    let b_req = || cond(a.task.stages[0].assignment_id, "req_b");
    let b = store
        .apply_task(&p, id, claim(stage, "B", true), b_req())
        .unwrap();
    drop(store);
    let mut store = ProjectStore::open(tmp.path()).unwrap();
    let replay = store
        .apply_task(&p, id, claim(stage, "B", true), b_req())
        .unwrap();
    assert_eq!(replay.operation.as_deref(), Some("already_applied"));
    assert!(replay.claim_receipt.is_none() && replay.edit_token.is_none());
    assert!(store
        .change_task(&p, id, report(stage, &a.claim_receipt.unwrap(), 50, "无效"))
        .is_err());
    store
        .apply_task(
            &p,
            id,
            claim(stage, "C", true),
            cond(b.task.stages[0].assignment_id, "req_c"),
        )
        .unwrap();
    let replay = store
        .apply_task(&p, id, claim(stage, "B", true), b_req())
        .unwrap();
    assert_eq!(replay.operation.as_deref(), Some("superseded"));
    assert_eq!(replay.task.stages[0].owner.as_deref(), Some("C"));
    assert!(store
        .change_task(&p, id, report(stage, &b.claim_receipt.unwrap(), 50, "无效"))
        .is_err());
}
#[test]
fn review_start_locked_carryover_and_stale_plan() {
    let tmp = tempfile::tempdir().unwrap();
    let mut store = ProjectStore::open(tmp.path()).unwrap();
    let p = store.register(tmp.path().to_str().unwrap()).unwrap().id;
    let created = store.create_project_task(&p, single(), Some("A")).unwrap();
    let (id, stage) = (&created.task.id, &created.task.stages[0].id);
    let a = store.change_task(&p, id, claim(stage, "A", false)).unwrap();
    let receipt = a.claim_receipt.unwrap();
    store
        .change_task(&p, id, report(stage, &receipt, 100, "first"))
        .unwrap();
    assert!(store
        .change_task(&p, id, report(stage, &receipt, 80, "old"))
        .is_err());
    store
        .change_task(&p, id, report(stage, &receipt, 100, "supplement"))
        .unwrap();
    let task = store.project_task(&p, id).unwrap();
    assert_eq!(
        task.events
            .iter()
            .filter(|e| e.kind == "review_requested")
            .count(),
        1
    );
    let accepted = store.change_task(&p, id, TaskChange::Accept).unwrap().task;
    let mut next = plan(&accepted);
    next.push(StageDraft {
        id: None,
        name: "B".into(),
        weight: None,
    });
    assert!(store
        .change_task(&p, id, TaskChange::UserEdit(draft(next.clone(), true)))
        .is_err());
    assert_eq!(
        store.project_task(&p, id).unwrap().task_revision,
        accepted.task_revision
    );
    next[0].weight = Some(80.);
    next[1].weight = Some(20.);
    let t = store
        .change_task(&p, id, TaskChange::UserEdit(draft(next, true)))
        .unwrap()
        .task;
    assert_eq!(t.progress, 80.);
    assert!(t.stages[0].locked);
    for n in [40, 100] {
        assert!(store
            .change_task(&p, id, report(stage, &receipt, n, "old"))
            .is_err());
    }
    assert!(store
        .change_task(
            &p,
            id,
            TaskChange::Adjust {
                token: created.edit_token.unwrap(),
                stages: plan(&accepted)
            }
        )
        .unwrap_err()
        .contains("plan_conflict"));
    assert_eq!(
        store.project_task(&p, id).unwrap().task_revision,
        t.task_revision
    );
}
#[test]
fn migration_reads_live_wal_detects_both_sides_and_reuses_completed_import() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("vault");
    let mut old = Vault::open(&root).unwrap();
    let p = register(&mut old, &tmp.path().join("work"));
    let task = old.create_project_task(&p, single(), None).unwrap().task;
    let (id, stage) = (&task.id, &task.stages[0].id);
    let receipt = old
        .change_task(&p, id, claim(stage, "A", false))
        .unwrap()
        .claim_receipt
        .unwrap();
    let preview = || migration::transfer(tmp.path(), &root, None, false, true).unwrap();
    let confirm =
        |v: &Value| migration::transfer(tmp.path(), &root, v["version"].as_str(), false, true);
    let initial = preview();
    assert!(!initial.to_string().contains(&receipt));
    old.change_task(&p, id, report(stage, &receipt, 30, "report"))
        .unwrap();
    assert!(confirm(&initial).is_err());
    let fresh = preview();
    let mut store = ProjectStore::open(tmp.path()).unwrap();
    let target = store
        .register(tmp.path().join("work").to_str().unwrap())
        .unwrap()
        .id;
    assert!(confirm(&fresh).is_err());
    let ready = preview();
    assert_eq!(ready["counts"], json!([1, 1, 1, 1, 1]));
    assert_eq!(confirm(&ready).unwrap()["imported"], 1);
    let saved = migration::backup(tmp.path(), "create", None).unwrap();
    let saved_id = saved["id"].as_str();
    assert_eq!(saved["reports"], 1);
    store
        .change_task(&target, id, report(stage, &receipt, 65, "new"))
        .unwrap();
    assert_eq!(confirm(&ready).unwrap()["reused"], 1);
    assert_eq!(store.project_task(&target, id).unwrap().history.len(), 2);
    assert_eq!(old.project_task(&p, id).unwrap().history.len(), 1);
    old.change_task(&p, id, report(stage, &receipt, 45, "late"))
        .unwrap();
    let fork = preview();
    assert_eq!(fork["conflicts"], 1);
    assert!(confirm(&fork).is_err());
    migration::transfer(tmp.path(), &root, fork["version"].as_str(), true, false).unwrap();
    assert_eq!(store.project_task(&target, id).unwrap().progress, 65.);
    let original = migration::backup(tmp.path(), "restore", saved_id).unwrap();
    assert_eq!(original["reports"], 1);
    let restored = migration::backup(tmp.path(), "recover", saved_id).unwrap();
    assert_eq!(restored["reports"], 2);
    assert_eq!(restored["history"], 2);
    let mut copy = ProjectStore::open(Path::new(restored["path"].as_str().unwrap())).unwrap();
    assert!(copy
        .change_task(&target, id, report(stage, &receipt, 75, "invalid"))
        .is_err());
    assert_eq!(copy.project_task(&target, id).unwrap().progress, 65.);
}

#[test]
fn review_trial_rechecks_frozen_tasks_observes_only_in_scope_and_stops() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = ProjectStore::open(dir.path()).unwrap();
    let root = dir.path().to_str().unwrap();
    let p = store.register(root).unwrap().id;
    let source = store.create_project_task(&p, single(), None).unwrap().task;
    let feedback = store
        .change_task(
            &p,
            &source.id,
            TaskChange::Feedback {
                message: "核对登录".into(),
            },
        )
        .unwrap();
    let run = |args: Value| review::command(dir.path(), &p, args);
    let input = json!({"action":"draft","draft":{"task":source.id,"event":feedback.task.task_revision,"issue":"case-1","cause":"遗漏","trigger":"登录","advice":"核对返回值","activity":"test"}});
    let result = run(input.clone()).unwrap();
    assert_eq!(run(input).unwrap().as_array().unwrap().len(), 1);
    let rule = &result[0]["id"];
    let samples = (0..40)
        .map(|i| {
            json!({"id":format!("test-{i}"),"text":if i<20{"登录"}else{"登出"},"expected":i<20,
 "activity":"test","blind":i<18,"checks":["X"],"evidence":"本地评分","missA":["X"],"missC":[]})
        })
        .collect::<Vec<_>>();
    let eval = run(json!({"action":"evaluate","id":rule,"samples":samples})).unwrap();
    assert_eq!(eval[0]["evaluation"]["passed"], true);
    let mut tasks = vec![];
    for _ in 0..21 {
        tasks.push(
            store
                .create_project_task(&p, single(), None)
                .unwrap()
                .task
                .id,
        )
    }
    let limits = json!({"benefit":5,"cents":15,"ms":100,"pricing":"人民币 v1"});
    let frozen =
        run(json!({"action":"prepare","limits":limits,"ids":&tasks[..20],"id":rule})).unwrap();
    let task = store.project_task(&p, &tasks[0]).unwrap();
    let receipt = store
        .change_task(&p, &task.id, claim(&task.stages[0].id, "A", false))
        .unwrap()
        .claim_receipt
        .unwrap();
    store
        .change_task(
            &p,
            &task.id,
            report(&task.stages[0].id, &receipt, 100, "提验"),
        )
        .unwrap();
    assert!(run(json!({"action":"start","id":rule,"token":frozen[0]["trial"]["token"]})).is_err());
    run(json!({"action":"reset","id":rule})).unwrap();
    let frozen =
        run(json!({"action":"prepare","limits":limits,"ids":&tasks[1..],"id":rule})).unwrap();
    let result =
        run(json!({"action":"start","id":rule,"token":frozen[0]["trial"]["token"]})).unwrap();
    assert_eq!(result[0]["outcomes"]["passed"], false);
    assert_eq!(result[0]["outcomes"]["unsubmitted"], 20);
    let rows = result[0]["trial"]["roster"].as_array().unwrap();
    let query = |t: &Value| {
        review::hints(dir.path(), json!({"taskId":t,"cwd":root,"activity":"test"})).unwrap()
    };
    assert_eq!(query(&rows[0]["id"])["items"], json!([]));
    let saved = migration::backup(dir.path(), "create", None).unwrap();
    assert!(Path::new(saved["path"].as_str().unwrap())
        .join("improvement.sqlite")
        .is_file());
    let offered = query(&rows[1]["id"]);
    assert_eq!(offered["items"][0]["checkpoint"], "核对返回值");
    run(json!({"action":"feedback","id":rule,"observation":offered["observationId"],"feedback":{"rating":"有帮助","used":"未知"}})).unwrap();
    run(json!({"action":"pause","id":rule})).unwrap();
    assert_eq!(query(&rows[1]["id"])["items"], json!([]));
}

#[test]
fn publication_uses_contiguous_events_and_rechecks_the_observation_window() {
    use chrono::Duration;
    let dir = tempfile::tempdir().unwrap();
    let mut store = ProjectStore::open(dir.path()).unwrap();
    let p = store.register(dir.path().to_str().unwrap()).unwrap().id;
    let now = Utc::now();
    let start = now - Duration::days(22);
    let first = start + Duration::days(2);
    let mut roster = vec![];
    let mut records = json!({});
    let mut late = String::new();
    for i in 0..20 {
        let task = store.create_project_task(&p, single(), None).unwrap().task;
        let t = &task.id;
        let stage = &task.stages[0].id;
        let receipt = store
            .change_task(&p, t, claim(stage, "A", false))
            .unwrap()
            .claim_receipt
            .unwrap();
        store
            .change_task(&p, t, report(stage, &receipt, 100, "提交"))
            .unwrap();
        if i == 11 {
            late = t.clone()
        }
        let rework = matches!(i, 0 | 1 | 10);
        if rework {
            store
                .change_task(
                    &p,
                    t,
                    TaskChange::Rework {
                        reason: "遗漏".into(),
                        same_cause: true,
                        issue: Some("issue".into()),
                    },
                )
                .unwrap();
        }
        store
            .db
            .execute(
                "UPDATE task_events SET occurred_at=?2 WHERE task_id=?1",
                params![t, first.to_rfc3339()],
            )
            .unwrap();
        let head: i64 = store
            .db
            .query_row("SELECT max(seq) FROM task_events", [], |r| r.get(0))
            .unwrap();
        records[t] = json!({"through":head,"rework":rework,"cents":100,"ms":50});
        roster.push(json!({"id":t,"arm":if i<10{"A"}else{"C"}}));
    }
    let trial = json!({"start":start,"roster":roster,"records":records,"limits":{"cents":15,"ms":500,"benefit":10}});
    let stats = |db: &Connection, at| evaluation::outcomes(db, &p, &trial, at).unwrap();
    let report = stats(&store.db, now);
    assert_eq!(report["passed"], true);
    assert_eq!(report["lower"], 1000);
    assert_eq!(
        stats(&store.db, first + Duration::hours(167))["pending"],
        20
    );
    store
        .change_task(
            &p,
            &late,
            TaskChange::Rework {
                reason: "迟到".into(),
                same_cause: true,
                issue: Some("issue".into()),
            },
        )
        .unwrap();
    let change_time = |hours| {
        store
            .db
            .execute(
                "UPDATE task_events SET occurred_at=?2 WHERE task_id=?1 AND kind='returned'",
                params![late, (first + Duration::hours(hours)).to_rfc3339()],
            )
            .unwrap();
    };
    change_time(168);
    assert_eq!(stats(&store.db, now)["passed"], true);
    change_time(167);
    let recalculated = stats(&store.db, now);
    assert_ne!(report["head"], recalculated["head"]);
    assert_eq!(recalculated["passed"], false);
    assert_eq!(recalculated["c"]["u"], 1);
    store
        .db
        .execute("DELETE FROM task_events WHERE seq=1", [])
        .unwrap();
    assert_eq!(stats(&store.db, now)["continuous"], false);
}
