use super::*;

#[test]
fn deleting_a_repository_discards_its_queued_writes_and_allows_future_work() {
    use crate::{
        code_context::CodeRepository,
        storage::{normalize_remote, repository_id},
    };
    let root = fixture();
    let mut vault = Vault::open(root.path()).unwrap();
    let mut pipeline = Pipeline::open(root.path()).unwrap();
    let mut source = turn("queued");
    let frontend =
        repository_id(&normalize_remote(source.repository_remote.as_deref().unwrap()).unwrap());
    let backend = vault
        .add_repository(RepositoryInput {
            name: "backend".into(),
            remote: "https://github.com/example/backend".into(),
        })
        .unwrap();
    source.code_repositories = vec![CodeRepository {
        id: backend.id.clone(),
        name: backend.name.clone(),
        remote: backend.remote.clone(),
        root: "/project/backend".into(),
        files: vec!["src/api.rs".into()],
    }];
    let mut result = extraction();
    result.memories[0].repository_id = Some(frontend.clone());
    result.memories[0].related_indices = vec![1];
    result.memories[1].repository_id = Some(backend.id.clone());
    result.memories[1].code_paths = vec!["src/api.rs".into()];
    ingest(&mut pipeline, &source);
    pipeline
        .extraction_complete(&source.source_id, &result)
        .unwrap();
    vault.delete_repository(&backend.id).unwrap();
    pipeline.remove_deleted_memories(&backend.id).unwrap();
    pipeline.materialize(&mut vault).unwrap();
    assert_eq!(vault.workspace().unwrap().repositories.len(), 1);
    assert_eq!(vault.search(Some(&frontend), "").unwrap().len(), 1);
    assert!(vault.graph().unwrap().edges.is_empty());
    pipeline.sync_embeddings(&vault, "fixture", true).unwrap();
    assert_eq!(
        pipeline
            .status(false, None, false, None)
            .unwrap()
            .written_memories,
        1
    );
    source.source_id = "new-work".into();
    source.turn_id = "new-work".into();
    result.memories.remove(0);
    ingest(&mut pipeline, &source);
    pipeline
        .extraction_complete(&source.source_id, &result)
        .unwrap();
    pipeline.materialize(&mut vault).unwrap();
    assert_eq!(vault.search(Some(&backend.id), "").unwrap().len(), 1);
    assert_eq!(vault.workspace().unwrap().repositories.len(), 2);
}

#[test]
fn cross_repository_archives_link_siblings_and_same_code_without_merging_unrelated_topics() {
    use crate::code_context::CodeRepository;
    use crate::storage::{normalize_remote, repository_id};
    let root = fixture();
    let mut vault = Vault::open(root.path()).unwrap();
    let mut pipeline = Pipeline::open(root.path()).unwrap();
    let mut source = turn("full-stack");
    let frontend_remote = normalize_remote(source.repository_remote.as_deref().unwrap()).unwrap();
    let frontend_id = repository_id(&frontend_remote);
    let backend_remote = "https://github.com/example/backend";
    let backend_id = repository_id(backend_remote);
    source.code_repositories = vec![
        CodeRepository {
            id: frontend_id.clone(),
            name: "frontend-web".into(),
            remote: frontend_remote,
            root: "/project/frontend-web".into(),
            files: vec!["src/Status.vue".into(), "src/Other.vue".into()],
        },
        CodeRepository {
            id: backend_id.clone(),
            name: "backend".into(),
            remote: backend_remote.into(),
            root: "/project/backend".into(),
            files: vec!["src/status.rs".into()],
        },
    ];
    let mut result = extraction();
    result.memories[0].repository_id = Some(frontend_id.clone());
    result.memories[0].code_paths = vec!["src/Status.vue".into()];
    result.memories[0].related_indices = vec![1];
    result.memories[1].repository_id = Some(backend_id.clone());
    result.memories[1].code_paths = vec!["src/status.rs".into()];
    ingest(&mut pipeline, &source);
    pipeline
        .extraction_complete(&source.source_id, &result)
        .unwrap();
    pipeline.materialize(&mut vault).unwrap();
    let first = vault.search(Some(&frontend_id), "").unwrap().remove(0);
    let backend = vault.search(Some(&backend_id), "").unwrap().remove(0);
    assert_eq!(vault.graph().unwrap().edges.len(), 1);
    assert_eq!(
        vault.read(&backend.id).unwrap().related_ids,
        vec![first.id.clone()]
    );
    assert_eq!(
        vault.read(&first.id).unwrap().code_paths,
        vec!["src/Status.vue"]
    );
    let mut later = source.clone();
    later.source_id = "later-source".into();
    later.turn_id = "later".into();
    later.session_id = "later-session".into();
    later.code_repositories.truncate(1);
    later.user_text = "任务状态轮询继续复用已有后端接口。".into();
    let topics = pipeline.archive_topics(&later).unwrap();
    assert!(topics
        .iter()
        .any(|topic| topic.id == first.id && topic.can_update));
    assert!(topics
        .iter()
        .any(|topic| topic.id == backend.id && !topic.can_update));
    result.memories.truncate(1);
    result.memories[0].related_indices.clear();
    result.memories[0].related_ids = vec![backend.id.clone()];
    ingest(&mut pipeline, &later);
    pipeline
        .extraction_complete(&later.source_id, &result)
        .unwrap();
    pipeline.materialize(&mut vault).unwrap();
    assert_eq!(vault.search(Some(&frontend_id), "").unwrap().len(), 2);
    let latest = vault
        .search(Some(&frontend_id), "")
        .unwrap()
        .into_iter()
        .find(|m| m.id != first.id)
        .unwrap();
    assert_eq!(vault.read(&latest.id).unwrap().related_ids.len(), 2);
    later.source_id = "independent-source".into();
    later.turn_id = "independent".into();
    result.memories[0].code_paths = vec!["src/Other.vue".into()];
    result.memories[0].related_ids.clear();
    ingest(&mut pipeline, &later);
    pipeline
        .extraction_complete(&later.source_id, &result)
        .unwrap();
    pipeline.materialize(&mut vault).unwrap();
    let independent = vault
        .search(Some(&frontend_id), "")
        .unwrap()
        .into_iter()
        .find(|m| m.id != first.id && m.id != latest.id)
        .unwrap();
    assert!(vault.read(&independent.id).unwrap().related_ids.is_empty());
    drop(vault);
    let mut vault = Vault::open(root.path()).unwrap();
    vault.rebuild().unwrap();
    assert_eq!(vault.graph().unwrap().edges.len(), 3);
    assert_eq!(
        vault
            .memories_for_code(&frontend_id, &["src/Status.vue".into()])
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn lexical_archive_candidates_recover_an_old_topic_across_sessions() {
    let root = fixture();
    let mut vault = Vault::open(root.path()).unwrap();
    let mut pipeline = Pipeline::open(root.path()).unwrap();
    let first = turn("old-config");
    ingest(&mut pipeline, &first);
    let mut result = extraction();
    result.memories.truncate(1);
    result.memories[0].title = "网关规则".into();
    result.memories[0].summary = "配置 lamp.grayscale.fixed-versions 按服务固定版本。".into();
    result.memories[0].tags.clear();
    pipeline
        .extraction_complete(&first.source_id, &result)
        .unwrap();
    pipeline.materialize(&mut vault).unwrap();
    let id = vault.search(None, "").unwrap()[0].id.clone();
    for index in 0..20 {
        let mut recent = turn(&format!("recent-{index}"));
        recent.session_id = "recent-session".into();
        ingest(&mut pipeline, &recent);
        result.memories[0].title = format!("独立页面功能 {index}");
        result.memories[0].summary = format!("页面 {index} 的独立功能已经确定。");
        pipeline
            .extraction_complete(&recent.source_id, &result)
            .unwrap();
        pipeline.materialize(&mut vault).unwrap();
    }
    let mut query = turn("query");
    query.session_id = "recent-session".into();
    query.user_text = "为lamp.grayscale.fixed-versions补充说明".into();
    let topics = pipeline.archive_topics(&query).unwrap();
    assert!(topics.len() <= 16);
    assert!(topics.iter().any(|topic| topic.id == id));
}

#[test]
fn another_client_can_update_a_legacy_archive_and_replay_keeps_each_source_once() {
    let root = fixture();
    let mut vault = Vault::open(root.path()).unwrap();
    let mut pipeline = Pipeline::open(root.path()).unwrap();
    let mut first = turn("baseline");
    first.codex_surface = Some(crate::codex::CodexSurface::Cli);
    ingest(&mut pipeline, &first);
    let mut result = extraction();
    result.memories.truncate(1);
    pipeline
        .extraction_complete(&first.source_id, &result)
        .unwrap();
    pipeline.materialize(&mut vault).unwrap();
    let memory = vault.search(None, "").unwrap().remove(0);
    let raw = fs::read_to_string(&memory.path)
        .unwrap()
        .lines()
        .filter(|line| {
            !line.starts_with("archive_summary_hash:") && !line.starts_with("conclusion_owner:")
        })
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(&memory.path, raw).unwrap();
    vault.refresh().unwrap();
    let mut second = turn("followup");
    second.source_id = "gemini:followup:1".into();
    second.session_id = "gemini:followup".into();
    second.completed_at = "2026-11-22T03:00:01.000Z".into();
    second.user_text = "终态和卸载时停止轮询。".into();
    pipeline.ingest_external(std::slice::from_ref(&second), None).unwrap();
    result.memories[0].op = Some(crate::model_api::ArchiveOp::Update);
    result.memories[0].target_id = Some(memory.id.clone());
    result.memories[0].summary = second.user_text.clone();
    result.memories[0].evidence = second.user_text.clone();
    crate::model_api::validate_memories(&result.memories, &second, &pipeline.archive_topics(&second).unwrap()).unwrap();
    pipeline
        .extraction_complete(&second.source_id, &result)
        .unwrap();
    pipeline.materialize(&mut vault).unwrap();
    let changed = vault.read(&memory.id).unwrap();
    assert_eq!(changed.current_conclusion, result.memories[0].summary);
    assert_eq!(changed.conclusion_owner, "auto");
    assert!(changed
        .markdown
        .contains("每两秒查询任务状态，终态时停止。"));
    pipeline
        .db
        .execute(
            "UPDATE turns SET status='pending' WHERE source_id=?1",
            [&second.source_id],
        )
        .unwrap();
    pipeline.materialize(&mut vault).unwrap();
    assert_eq!(vault.read(&memory.id).unwrap().revision, changed.revision);
    vault.rebuild().unwrap();
    let record = vault.read(&memory.id).unwrap();
    let [original, update] = record.evidence_sources.as_slice() else { panic!("expected two sources"); };
    assert_eq!(original.client.as_deref(), Some("codex-cli"));
    assert_eq!(original.quote.as_deref(), Some(first.user_text.as_str()));
    assert_eq!(update.client.as_deref(), Some("gemini"));
    assert_eq!(update.quote.as_deref(), Some(second.user_text.as_str()));
    assert_eq!(update.completed_at.as_deref(), Some(second.completed_at.as_str()));
    assert_eq!(vault.memories_for_session(&first.session_id).unwrap()[0].id, memory.id);
    assert_eq!(vault.memories_for_session(&second.session_id).unwrap()[0].id, memory.id);
    assert_eq!(
        pipeline
            .status(false, None, false, None)
            .unwrap()
            .chat_input_tokens,
        34
    );
}

#[test]
fn mcp_update_can_reference_a_manual_item_outside_archive_candidates() {
    use crate::model_api::ArchiveOp;

    let root = fixture();
    let mut vault = Vault::open(root.path()).unwrap();
    let mut pipeline = Pipeline::open(root.path()).unwrap();
    let mut followup = turn("confirmed");
    followup.cwd = root.path().display().to_string();
    followup.source_id = "harness:thread:confirmed".into();
    followup.session_id = "harness:thread".into();
    followup.user_text = "同时清理计时器。".into();
    followup.assistant_text.clear();
    followup.completed_at = chrono::Utc::now().to_rfc3339();
    let repository = followup.repositories().remove(0);
    let repository = vault.add_repository(RepositoryInput {
        name: repository.name,
        remote: repository.remote,
    }).unwrap();
    let save = |vault: &mut Vault, title: &str| vault.save(MemoryInput {
        id: None, repository_id: repository.id.clone(), title: title.into(),
        kind: "技术决策".into(), tags: Vec::new(), markdown: "## 结论\n\n原本的人工结论。\n".into(),
        related_ids: Vec::new(), revision: None, source: Some("架构讨论".into()),
    }).unwrap();
    let manual = save(&mut vault, "进度轮询");
    for index in 0..9 {
        save(&mut vault, &format!("清理计时器示例 {index}"));
    }
    assert!(!pipeline.archive_topics(&followup).unwrap().iter().any(|topic| topic.id == manual.summary.id));
    let update = ExtractedMemory {
        op: Some(ArchiveOp::Update),
        target_id: Some(manual.summary.id.clone()),
        title: manual.summary.title.clone(),
        kind: manual.summary.kind.clone(),
        summary: "页面卸载时停止并清理计时器。".into(),
        details: followup.user_text.clone(),
        evidence: followup.user_text.clone(),
        ..Default::default()
    };
    followup.submission_receipt = Some(pipeline.submit_memory(&followup.cwd, &[update]).unwrap());
    pipeline.ingest_harness(Path::new(&followup.session_path), &HarnessCursor::default(), std::slice::from_ref(&followup)).unwrap();
    pipeline.materialize(&mut vault).unwrap();

    let record = vault.read(&manual.summary.id).unwrap();
    assert_eq!(record.current_conclusion, manual.current_conclusion);
    assert_eq!(record.conclusion_owner, "manual");
    assert_eq!(record.source, manual.source);
    assert_eq!(record.suggestions.len(), 1);
    assert_eq!(record.evidence_sources[0].client.as_deref(), Some("harness"));
    assert_eq!(record.evidence_sources[0].quote.as_deref(), Some(followup.user_text.as_str()));
    assert_eq!(vault.search(Some(&repository.id), "").unwrap().len(), 10);
}

#[tokio::test]
async fn rejected_model_action_records_reported_usage_without_creating_a_memory() {
    use crate::model_api::{chat_extract, tests::serve_responses};
    let root = fixture();
    let mut vault = Vault::open(root.path()).unwrap();
    let mut pipeline = Pipeline::open(root.path()).unwrap();
    let turn = turn("rejected");
    ingest(&mut pipeline, &turn);
    pipeline.mark_extracting(&turn.source_id).unwrap();
    let (service, _requests) = serve_responses(vec![(
        200,
        serde_json::json!({"choices":[{"message":{"content":"{\"memories\":[{\"op\":\"delete\"}]}"}}],"usage":{"prompt_tokens":19,"completion_tokens":7}}),
    )]);
    let error = chat_extract(&service, &turn, &[]).await.unwrap_err();
    pipeline
        .extraction_rejected(&turn.source_id, &error)
        .unwrap();
    assert!(!pipeline.materialize(&mut vault).unwrap());
    assert!(vault.search(None, "").unwrap().is_empty());
    let status = pipeline.status(false, None, false, None).unwrap();
    assert_eq!(status.chat_input_tokens, 19);
    assert_eq!(status.chat_output_tokens, 7);
    assert!(!status.usage_incomplete);
}
use crate::{
    model_api::{ApiUsage, ExtractedMemory},
    storage::MemoryRecord,
};
use std::fs;

fn fixture() -> tempfile::TempDir {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../dev-data/test-runs");
    fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

fn turn(id: &str) -> CodexTurn {
    CodexTurn {
        started_at: None,
        source_id: format!("session:{id}"),
        session_id: "session".into(),
        turn_id: id.into(),
        completed_at: "2026-11-21T03:00:01.000Z".into(),
        cwd: "/project/frontend-web".into(),
        repository_remote: Some("git@github.com:example/frontend-web.git".into()),
        repository_name: "frontend-web".into(),
        user_text: "任务完成或页面卸载时停止查询。".into(),
        assistant_text: "每两秒查询任务状态，失败时保留原因。".into(),
        submission_receipt: None,
        claim_receipts: Vec::new(),
        session_path: "/codex/sessions/rollout-test.jsonl".into(),
        codex_surface: None,
        code_repositories: Vec::new(),
        produced_files: Default::default(),
    }
}

fn extraction() -> ChatExtraction {
    ChatExtraction {
        memories: vec![
            ExtractedMemory {
                op: None,
                target_id: None,
                title: "轮询到终态时停止".into(),
                kind: "技术决策".into(),
                summary: "每两秒查询任务状态，终态时停止。".into(),
                details: "页面卸载时同时清理计时器。".into(),
                evidence: "任务完成或页面卸载时停止查询。".into(),
                tags: vec!["轮询".into()],
                ..Default::default()
            },
            ExtractedMemory {
                op: None,
                target_id: None,
                title: "失败时保留原因".into(),
                kind: "实现约束".into(),
                summary: "任务失败时返回可读原因。".into(),
                details: "停止查询后仍可阅读失败原因。".into(),
                evidence: "失败时保留原因。".into(),
                tags: vec!["失败原因".into()],
                ..Default::default()
            },
        ],
        usage: ApiUsage {
            input_tokens: 17,
            output_tokens: 9,
            reported: true,
        },
        latency_ms: 31,
        input_truncated: false,
    }
}

fn ingest(pipeline: &mut Pipeline, turn: &CodexTurn) {
    pipeline
        .ingest(
            Path::new(&turn.session_path),
            &RolloutCursor::default(),
            std::slice::from_ref(turn),
        )
        .unwrap();
}

fn cache_extraction(pipeline: &Pipeline, turn: &CodexTurn) {
    pipeline.mark_extracting(&turn.source_id).unwrap();
    pipeline
        .extraction_complete(&turn.source_id, &extraction())
        .unwrap();
}

fn archive_id(turn: &CodexTurn, index: usize) -> String {
    format!(
        "ARC-{}",
        &blake3::hash(format!("{}:{index}", turn.source_id).as_bytes()).to_hex()[..24]
    )
}

fn edit_input(memory: MemoryRecord) -> MemoryInput {
    MemoryInput {
        id: Some(memory.summary.id),
        repository_id: memory.summary.repository_id,
        title: memory.summary.title,
        kind: memory.summary.kind,
        tags: memory.summary.tags,
        markdown: memory.markdown,
        related_ids: memory.outgoing_related_ids,
        revision: Some(memory.revision),
        source: memory.source,
    }
}

fn embedding() -> EmbeddingResult {
    EmbeddingResult {
        vector: vec![0.25, -0.5, 1.0],
        usage: ApiUsage {
            input_tokens: 5,
            output_tokens: 0,
            reported: true,
        },
        latency_ms: 7,
    }
}

fn complete_next_embedding(pipeline: &mut Pipeline) -> EmbeddingJob {
    let job = pipeline.next_embedding().unwrap().unwrap();
    pipeline.embedding_complete(&job, Ok(embedding())).unwrap();
    job
}

#[test]
fn repeated_source_scan_never_reschedules_chat_after_cached_extraction_or_saved_restart() {
    let directory = fixture();
    let mut vault = Vault::open(directory.path()).unwrap();
    let mut pipeline = Pipeline::open(directory.path()).unwrap();
    let source = turn("deduplicated");
    ingest(&mut pipeline, &source);
    ingest(&mut pipeline, &source);
    assert_eq!(
        pipeline
            .db
            .query_row("SELECT COUNT(*) FROM turns", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        pipeline.next_turn().unwrap().unwrap().source_id,
        source.source_id
    );
    pipeline.mark_extracting(&source.source_id).unwrap();
    assert!(pipeline.next_turn().unwrap().is_none());
    pipeline
        .extraction_complete(&source.source_id, &extraction())
        .unwrap();
    ingest(&mut pipeline, &source);
    assert!(pipeline.next_turn().unwrap().is_none());
    drop(pipeline);
    let mut pipeline = Pipeline::open(directory.path()).unwrap();
    assert!(pipeline.next_turn().unwrap().is_none());
    pipeline.materialize(&mut vault).unwrap();
    ingest(&mut pipeline, &source);
    pipeline.materialize(&mut vault).unwrap();
    assert!(pipeline.next_turn().unwrap().is_none());
    assert_eq!(vault.search(None, "").unwrap().len(), 2);
    let status = pipeline
        .status(true, Some("2026-11-21T03:00:00Z".into()), false, None)
        .unwrap();
    assert_eq!(status.processed_turns, 1);
    assert_eq!(status.written_memories, 2);
    assert_eq!(status.chat_input_tokens, 17);
    assert_eq!(status.chat_output_tokens, 9);
    drop(pipeline);
    let mut reopened = Pipeline::open(directory.path()).unwrap();
    ingest(&mut reopened, &source);
    assert!(reopened.next_turn().unwrap().is_none());
    assert_eq!(reopened.cursors().unwrap().len(), 1);
}

#[test]
fn empty_extraction_is_remembered_without_rescheduling_a_model_call() {
    let directory = fixture();
    let mut vault = Vault::open(directory.path()).unwrap();
    let mut pipeline = Pipeline::open(directory.path()).unwrap();
    let source = turn("no-durable-memory");
    ingest(&mut pipeline, &source);
    let mut empty = extraction();
    empty.memories.clear();
    pipeline.mark_extracting(&source.source_id).unwrap();
    pipeline
        .extraction_complete(&source.source_id, &empty)
        .unwrap();
    pipeline.materialize(&mut vault).unwrap();
    pipeline.sync_embeddings(&vault, "service-a", true).unwrap();
    drop(pipeline);
    let mut pipeline = Pipeline::open(directory.path()).unwrap();
    ingest(&mut pipeline, &source);
    assert!(pipeline.next_turn().unwrap().is_none());
    assert!(pipeline.next_embedding().unwrap().is_none());
    assert!(vault.search(None, "").unwrap().is_empty());
    let status = pipeline.status(true, None, false, None).unwrap();
    assert_eq!(status.processed_turns, 1);
    assert_eq!(status.written_memories, 0);
    assert_eq!(status.chat_input_tokens, 17);
}

#[test]
fn all_markdown_is_readable_before_vectors_and_float_bytes_are_persisted() {
    let directory = fixture();
    let mut vault = Vault::open(directory.path()).unwrap();
    let mut pipeline = Pipeline::open(directory.path()).unwrap();
    let source = turn("multiple-memories");
    ingest(&mut pipeline, &source);
    cache_extraction(&pipeline, &source);
    pipeline.materialize(&mut vault).unwrap();
    let memories = vault.search(None, "").unwrap();
    assert_eq!(memories.len(), 2);
    for memory in &memories {
        let raw = fs::read_to_string(&memory.path).unwrap();
        assert!(raw.contains("## 结论"));
        assert!(raw.contains("## 原文依据"));
        assert!(raw.contains(&source.source_id));
        assert!(!vault.read(&memory.id).unwrap().markdown.is_empty());
    }
    pipeline.sync_embeddings(&vault, "service-a", true).unwrap();
    let pending = pipeline.status(true, None, false, None).unwrap();
    assert_eq!(pending.pending_embeddings, 2);
    assert_eq!(pending.embedding_input_tokens, 0);
    let first = complete_next_embedding(&mut pipeline);
    let second = complete_next_embedding(&mut pipeline);
    assert_ne!(first.memory_id, second.memory_id);
    assert!(pipeline.next_embedding().unwrap().is_none());
    let (vector, dimensions, status): (Vec<u8>, usize, String) = pipeline
        .db
        .query_row(
            "SELECT vector,dimensions,status FROM embeddings WHERE memory_id=?1",
            [&first.memory_id],
            |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as usize, r.get(2)?)),
        )
        .unwrap();
    let expected = embedding()
        .vector
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect::<Vec<_>>();
    assert_eq!(vector, expected);
    assert_eq!(dimensions, 3);
    assert_eq!(status, "ready");
    let status = pipeline.status(true, None, false, None).unwrap();
    assert_eq!(status.pending_embeddings, 0);
    assert_eq!(status.embedding_input_tokens, 10);
    assert_eq!(status.recent_turns[0].embedding_input_tokens, 10);
    assert_eq!(status.recent_turns[0].embedding_latency_ms, Some(14));
}

#[test]
fn partial_disk_failure_retries_cached_memories_and_preserves_the_users_saved_edit() {
    let directory = fixture();
    let mut vault = Vault::open(directory.path()).unwrap();
    let mut pipeline = Pipeline::open(directory.path()).unwrap();
    let source = turn("partial-save");
    let repo = vault
        .add_repository(RepositoryInput {
            name: source.repository_name.clone(),
            remote: source.repository_remote.clone().unwrap(),
        })
        .unwrap();
    let first_id = archive_id(&source, 0);
    let second_id = archive_id(&source, 1);
    let blocked_path = directory
        .path()
        .join(&repo.id)
        .join(format!("{second_id}.md"));
    fs::create_dir(&blocked_path).unwrap();
    ingest(&mut pipeline, &source);
    cache_extraction(&pipeline, &source);
    pipeline.materialize(&mut vault).unwrap();
    assert_eq!(vault.search(None, "").unwrap().len(), 1);
    assert!(pipeline.next_turn().unwrap().is_none());
    let failure = pipeline.status(true, None, false, None).unwrap();
    assert_eq!(failure.recent_turns[0].status, "failed");
    assert_eq!(failure.written_memories, 1);
    let mut edit = edit_input(vault.read(&first_id).unwrap());
    edit.title = "用户已经纠正的结论".into();
    edit.markdown = "## 结论\n\n保留用户编辑后的正文。\n".into();
    vault.save(edit).unwrap();
    fs::remove_dir(&blocked_path).unwrap();
    drop(pipeline);
    drop(vault);
    let mut vault = Vault::open(directory.path()).unwrap();
    let mut pipeline = Pipeline::open(directory.path()).unwrap();
    ingest(&mut pipeline, &source);
    pipeline.retry_failed().unwrap();
    assert!(pipeline.next_turn().unwrap().is_none());
    pipeline.materialize(&mut vault).unwrap();
    let preserved = vault.read(&first_id).unwrap();
    assert_eq!(preserved.summary.title, "用户已经纠正的结论");
    assert!(preserved.markdown.contains("保留用户编辑后的正文"));
    assert_eq!(
        vault.read(&second_id).unwrap().summary.title,
        "失败时保留原因"
    );
    assert_eq!(vault.search(None, "").unwrap().len(), 2);
    let status = pipeline.status(true, None, false, None).unwrap();
    assert_eq!(status.recent_turns[0].status, "saved");
    assert_eq!(status.chat_input_tokens, 17);
    assert_eq!(status.written_memories, 2);
}

#[test]
fn skipped_turns_do_not_schedule_indexes_or_count_as_failures() {
    let directory = fixture();
    let _vault = Vault::open(directory.path()).unwrap();
    let mut pipeline = Pipeline::open(directory.path()).unwrap();
    let mut source = turn("without-git-remote");
    source.repository_remote = None;
    ingest(&mut pipeline, &source);
    let status = pipeline.status(true, None, false, None).unwrap();
    assert_eq!(status.recent_turns[0].status, "skipped");
    assert_eq!(status.recent_turns[0].memory_count, 0);
    assert_eq!(status.failed_embeddings, 0);
    assert!(status.failed_embedding_details.is_empty());
    assert_eq!(status.pending_embeddings, 0);
    assert!(pipeline.next_turn().unwrap().is_none());
    assert!(pipeline.next_embedding().unwrap().is_none());
}

#[test]
fn embedding_failure_keeps_markdown_and_retry_does_not_repeat_extraction() {
    let directory = fixture();
    let mut vault = Vault::open(directory.path()).unwrap();
    let mut pipeline = Pipeline::open(directory.path()).unwrap();
    let source = turn("failed-vector");
    ingest(&mut pipeline, &source);
    cache_extraction(&pipeline, &source);
    pipeline.materialize(&mut vault).unwrap();
    pipeline.sync_embeddings(&vault, "service-a", true).unwrap();
    let job = pipeline.next_embedding().unwrap().unwrap();
    let before = vault.read(&job.memory_id).unwrap();
    let raw = fs::read_to_string(&before.summary.path).unwrap();
    pipeline
        .embedding_complete(&job, Err("向量服务返回 HTTP 503".into()))
        .unwrap();
    let mut summary = vault.read(&job.memory_id).unwrap().summary;
    pipeline.annotate(&mut summary).unwrap();
    assert_eq!(summary.embedding_status, "failed");
    assert_eq!(
        summary.embedding_error.as_deref(),
        Some("向量服务返回 HTTP 503")
    );
    assert_eq!(fs::read_to_string(&before.summary.path).unwrap(), raw);
    let mut skipped = turn("skipped-without-git");
    skipped.repository_remote = None;
    ingest(&mut pipeline, &skipped);
    let status = pipeline.status(true, None, false, None).unwrap();
    assert_eq!(status.failed_embeddings, 1);
    assert_eq!(status.failed_embedding_details.len(), 1);
    assert_eq!(status.failed_embedding_details[0].memory_id, job.memory_id);
    assert_eq!(
        status.failed_embedding_details[0].error.as_deref(),
        Some("向量服务返回 HTTP 503")
    );
    let skipped_turn = status
        .recent_turns
        .iter()
        .find(|turn| turn.source_id == skipped.source_id)
        .unwrap();
    assert_eq!(skipped_turn.status, "skipped");
    assert_eq!(skipped_turn.memory_count, 0);
    pipeline.retry_failed().unwrap();
    assert!(pipeline.next_turn().unwrap().is_none());
    let retried = pipeline.next_embedding().unwrap().unwrap();
    assert_eq!(retried.memory_id, job.memory_id);
    pipeline
        .embedding_complete(&retried, Ok(embedding()))
        .unwrap();
    assert!(pipeline
        .status(true, None, false, None)
        .unwrap()
        .failed_embedding_details
        .is_empty());
    assert_eq!(
        pipeline
            .status(true, None, false, None)
            .unwrap()
            .failed_embeddings,
        0
    );
    assert_eq!(
        pipeline
            .status(true, None, false, None)
            .unwrap()
            .chat_input_tokens,
        17
    );
    assert_eq!(fs::read_to_string(&before.summary.path).unwrap(), raw);
}

#[test]
fn evidence_details_and_source_edits_reuse_vectors_but_retrieval_fields_regenerate() {
    let directory = fixture();
    let mut vault = Vault::open(directory.path()).unwrap();
    let mut pipeline = Pipeline::open(directory.path()).unwrap();
    let source = turn("retrieval-fingerprint");
    ingest(&mut pipeline, &source);
    cache_extraction(&pipeline, &source);
    pipeline.materialize(&mut vault).unwrap();
    pipeline.sync_embeddings(&vault, "service-a", true).unwrap();
    complete_next_embedding(&mut pipeline);
    complete_next_embedding(&mut pipeline);
    let id = archive_id(&source, 0);
    let mut edit = edit_input(vault.read(&id).unwrap());
    edit.markdown = edit
        .markdown
        .replace("页面卸载时同时清理计时器。", "补充实现细节。")
        .replace("任务完成或页面卸载时停止查询。", "原文依据已核对。");
    edit.source = Some("补充的来源说明".into());
    vault.save(edit).unwrap();
    pipeline.sync_embeddings(&vault, "service-a", true).unwrap();
    assert!(pipeline.next_embedding().unwrap().is_none());

    let mut edit = edit_input(vault.read(&id).unwrap());
    edit.title = "更新后的轮询标题".into();
    vault.save(edit).unwrap();
    pipeline.sync_embeddings(&vault, "service-a", true).unwrap();
    let title_job = complete_next_embedding(&mut pipeline);
    assert_eq!(title_job.memory_id, id);
    assert!(title_job.content.contains("更新后的轮询标题"));

    let mut edit = edit_input(vault.read(&id).unwrap());
    edit.markdown = edit.markdown.replace(
        "每两秒查询任务状态，终态时停止。",
        "只在任务运行期间定时查询。",
    );
    vault.save(edit).unwrap();
    pipeline.sync_embeddings(&vault, "service-a", true).unwrap();
    let summary_job = complete_next_embedding(&mut pipeline);
    assert_ne!(summary_job.input_hash, title_job.input_hash);
    assert!(summary_job.content.contains("只在任务运行期间定时查询"));

    let mut edit = edit_input(vault.read(&id).unwrap());
    edit.tags = vec!["新的检索标签".into()];
    vault.save(edit).unwrap();
    pipeline.sync_embeddings(&vault, "service-a", true).unwrap();
    let tag_job = complete_next_embedding(&mut pipeline);
    assert_ne!(tag_job.input_hash, summary_job.input_hash);
    assert!(tag_job.content.contains("新的检索标签"));
    assert!(pipeline.next_turn().unwrap().is_none());
    assert!(pipeline.next_embedding().unwrap().is_none());
}

#[test]
fn model_change_and_restart_queue_vectors_without_any_new_chat_extraction() {
    let directory = fixture();
    let mut vault = Vault::open(directory.path()).unwrap();
    let mut pipeline = Pipeline::open(directory.path()).unwrap();
    let source = turn("model-change");
    ingest(&mut pipeline, &source);
    cache_extraction(&pipeline, &source);
    pipeline.materialize(&mut vault).unwrap();
    pipeline
        .sync_embeddings(&vault, "base-url:model-a", false)
        .unwrap();
    assert!(pipeline.next_embedding().unwrap().is_none());
    assert_eq!(
        pipeline
            .status(true, None, false, None)
            .unwrap()
            .pending_embeddings,
        2
    );
    pipeline
        .sync_embeddings(&vault, "base-url:model-a", true)
        .unwrap();
    complete_next_embedding(&mut pipeline);
    complete_next_embedding(&mut pipeline);
    assert!(pipeline.next_embedding().unwrap().is_none());
    pipeline
        .sync_embeddings(&vault, "base-url:model-b", true)
        .unwrap();
    let claimed = pipeline.next_embedding().unwrap().unwrap();
    assert_eq!(claimed.service_key, "base-url:model-b");
    assert!(pipeline.next_turn().unwrap().is_none());
    drop(pipeline);
    let mut pipeline = Pipeline::open(directory.path()).unwrap();
    pipeline.recover_interrupted().unwrap();
    assert_eq!(
        pipeline
            .status(true, None, false, None)
            .unwrap()
            .failed_embeddings,
        1
    );
    pipeline.retry_failed().unwrap();
    let reclaimed = pipeline.next_embedding().unwrap().unwrap();
    assert_eq!(reclaimed.memory_id, claimed.memory_id);
    assert_eq!(reclaimed.service_key, "base-url:model-b");
    pipeline
        .embedding_complete(&reclaimed, Ok(embedding()))
        .unwrap();
    complete_next_embedding(&mut pipeline);
    assert!(pipeline.next_turn().unwrap().is_none());
    assert!(pipeline.next_embedding().unwrap().is_none());
    assert_eq!(
        pipeline
            .status(true, None, false, None)
            .unwrap()
            .chat_input_tokens,
        17
    );
}

#[test]
fn stale_vector_response_cannot_overwrite_a_new_retrieval_input() {
    let directory = fixture();
    let mut vault = Vault::open(directory.path()).unwrap();
    let mut pipeline = Pipeline::open(directory.path()).unwrap();
    let source = turn("changed-while-embedding");
    ingest(&mut pipeline, &source);
    cache_extraction(&pipeline, &source);
    pipeline.materialize(&mut vault).unwrap();
    pipeline.sync_embeddings(&vault, "service-a", true).unwrap();
    let old = pipeline.next_embedding().unwrap().unwrap();
    let mut edit = edit_input(vault.read(&old.memory_id).unwrap());
    edit.title = "请求期间修改标题".into();
    vault.save(edit).unwrap();
    pipeline.sync_embeddings(&vault, "service-a", true).unwrap();
    pipeline.embedding_complete(&old, Ok(embedding())).unwrap();
    let (status, vector): (String, Option<Vec<u8>>) = pipeline
        .db
        .query_row(
            "SELECT status,vector FROM embeddings WHERE memory_id=?1",
            [&old.memory_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(status, "pending");
    assert!(vector.is_none());
    let current = pipeline.next_embedding().unwrap().unwrap();
    assert_eq!(current.memory_id, old.memory_id);
    assert_ne!(current.input_hash, old.input_hash);
    pipeline
        .embedding_complete(&current, Ok(embedding()))
        .unwrap();
    let usage = pipeline.status(true, None, false, None).unwrap();
    assert_eq!(usage.embedding_input_tokens, 10);
    assert_eq!(usage.recent_turns[0].embedding_input_tokens, 10);
    pipeline
        .embedding_complete(&current, Ok(embedding()))
        .unwrap();
    assert_eq!(
        pipeline
            .status(true, None, false, None)
            .unwrap()
            .embedding_input_tokens,
        10
    );
    let saved_hash: String = pipeline
        .db
        .query_row(
            "SELECT input_hash FROM embeddings WHERE memory_id=?1",
            [&old.memory_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(saved_hash, current.input_hash);
}

#[test]
fn submitted_results_are_adopted_once_and_invalid_evidence_falls_back() {
    let root = fixture();
    let mut vault = Vault::open(root.path()).unwrap();
    let mut pipeline = Pipeline::open(root.path()).unwrap();
    let mut source = turn("submitted");
    source.cwd = root.path().display().to_string();
    let mut memory = extraction().memories.remove(0);
    memory.op = Some(crate::model_api::ArchiveOp::Create);
    let receipt = pipeline.submit_memory(&source.cwd, &[memory.clone()]).unwrap();
    source.submission_receipt = Some(receipt.clone());
    ingest(&mut pipeline, &source);
    assert!(pipeline.next_turn().unwrap().is_none());
    pipeline.materialize(&mut vault).unwrap();
    assert_eq!(vault.search(None, "").unwrap().len(), 1);
    drop(pipeline);
    let mut pipeline = Pipeline::open(root.path()).unwrap();
    ingest(&mut pipeline, &source);
    pipeline.materialize(&mut vault).unwrap();
    assert_eq!(vault.search(None, "").unwrap().len(), 1);
    let mut replay = turn("different-turn");
    replay.cwd = source.cwd.clone();
    replay.submission_receipt = Some(receipt);
    ingest(&mut pipeline, &replay);
    assert_eq!(pipeline.next_turn().unwrap().unwrap().source_id, replay.source_id);
    let mut invalid = turn("invalid");
    invalid.cwd = source.cwd.clone();
    memory.evidence = "提交本身中的伪造证据".into();
    invalid.submission_receipt = Some(pipeline.submit_memory(&invalid.cwd, &[memory]).unwrap());
    ingest(&mut pipeline, &invalid);
    let status = pipeline.status(true, None, false, None).unwrap();
    assert_eq!(status.assistant_turns, 1);
    assert_eq!(status.recent_turns.iter().find(|turn| turn.turn_id == "invalid").unwrap().fallback_reason.as_deref(), Some("invalid_submission"));
    let mut empty = turn("empty");
    empty.cwd = source.cwd.clone();
    empty.submission_receipt = Some(pipeline.submit_memory(&empty.cwd, &[]).unwrap());
    ingest(&mut pipeline, &empty);
    pipeline.materialize(&mut vault).unwrap();
    assert_eq!(vault.search(None, "").unwrap().len(), 1);
    assert_eq!(pipeline.status(true, None, false, None).unwrap().assistant_turns, 2);
}

#[test]
fn extraction_complete_from_preserves_assistant_source_and_unknown_usage_flag() {
    let root = fixture();
    let _vault = Vault::open(root.path()).unwrap();
    let mut pipeline = Pipeline::open(root.path()).unwrap();
    let mut source = turn("adopted");
    source.cwd = root.path().display().to_string();
    let mut memory = extraction().memories.remove(0);
    memory.op = Some(crate::model_api::ArchiveOp::Create);
    source.submission_receipt = Some(pipeline.submit_memory(&source.cwd, &[memory]).unwrap());
    ingest(&mut pipeline, &source);

    pipeline
        .extraction_complete_from(&source.source_id, &extraction(), "api")
        .unwrap();
    let status = pipeline.status(true, None, false, None).unwrap();
    assert_eq!(status.assistant_turns, 1);
    assert_eq!(status.api_turns, 0);
    assert_eq!(status.recent_turns[0].archive_source.as_deref(), Some("assistant"));

    let fallback = turn("fallback-unknown-usage");
    ingest(&mut pipeline, &fallback);
    pipeline.mark_extracting(&fallback.source_id).unwrap();
    pipeline.extraction_failed(&fallback.source_id, "interrupted").unwrap();
    pipeline.retry_failed().unwrap();
    pipeline
        .extraction_complete_from(&fallback.source_id, &extraction(), "cli")
        .unwrap();
    let status = pipeline.status(true, None, false, None).unwrap();
    assert!(status.usage_incomplete);
    let turn_status = status
        .recent_turns
        .iter()
        .find(|t| t.source_id == fallback.source_id)
        .unwrap();
    assert_eq!(turn_status.archive_source.as_deref(), Some("cli"));
    assert!(turn_status.usage_incomplete);
}

#[test]
fn managed_archive_rejects_old_intervals_and_missing_receipts_before_dispatch(){
 use crate::{projects::ProjectStore,storage::{Permission,ProjectInput}};
 let tmp=tempfile::tempdir().unwrap();
 let root=tmp.path().join("vault");
 let mut vault=Vault::open(&root).unwrap();
 vault.project_directory=Some(tmp.path().to_owned());
 let mut pipeline=Pipeline::open(&root).unwrap();
 pipeline.set_meta("active_since",&chrono::Utc::now().to_rfc3339()).unwrap();
 let p=ProjectStore::open(tmp.path()).unwrap().register(tmp.path().to_str().unwrap()).unwrap();
 let project=vault.save_project(ProjectInput{root:p.root.clone(),git:false,folder:true,default_basis:"folder".into()}).unwrap();
 let permission=Permission{target:project.folder_id.unwrap(),can_read:true,can_archive:true,can_review:false,generation:0,start:None};
 vault.set_permissions(&p.id,&p.root,vec![permission.clone()],false).unwrap();
 let mut t=turn("secret");
 t.cwd=p.root.clone();
 t.completed_at=chrono::Utc::now().to_rfc3339();
 assert!(vault.archive_project(&t,&pipeline).unwrap().is_none());
 let at=vault.permissions(&p.id,&p.root).unwrap()[0].start.clone().unwrap().parse::<chrono::DateTime<chrono::Utc>>().unwrap();
 t.started_at=Some((at-chrono::Duration::nanoseconds(1)).to_rfc3339());
 assert!(vault.archive_project(&t,&pipeline).unwrap().is_none());
 t.started_at=Some(at.to_rfc3339());
 let project=vault.archive_project(&t,&pipeline).unwrap().unwrap();
 vault.route_project_turn(&project,&mut t);
 assert!(vault.still_allowed(&t,&pipeline).unwrap());
 let receipt=pipeline.submit_memory(&p.root,&extraction().memories).unwrap();
 let body:String=pipeline.db.query_row("SELECT memories FROM archive_submissions WHERE receipt=?1",[&receipt],|r|r.get(0)).unwrap();
 assert_eq!(body,"null");
 SUBMISSIONS.lock().unwrap().remove(&receipt);
 t.submission_receipt=Some(receipt);
 pipeline.ingest_external(&[t.clone()],None).unwrap();
 assert_eq!(pipeline.db.query_row("SELECT count(*) FROM turns",[],|r|r.get::<_,i64>(0)).unwrap(),0);
 t.submission_receipt=Some(pipeline.submit_memory(&p.root,&[]).unwrap());
 pipeline.ingest_external(&[t.clone()],None).unwrap();
 assert_eq!(pipeline.db.query_row("SELECT count(*) FROM archive_submission_adoptions",[],|r|r.get::<_,i64>(0)).unwrap(),1);
 vault.set_permissions(&p.id,&p.root,vec![permission.clone()],true).unwrap();
 assert!(!vault.still_allowed(&t,&pipeline).unwrap());
 assert!(!pipeline.materialize(&mut vault).unwrap());
 assert_eq!(pipeline.db.query_row("SELECT status FROM turns",[],|r|r.get::<_,String>(0)).unwrap(),"skipped");
}

#[test]
fn revoking_second_target_before_first_write_or_after_one_saved_never_requeues(){
 use crate::{projects::ProjectStore,storage::{Permission,ProjectInput}};
 for partial in [false,true]{
   let tmp=tempfile::tempdir().unwrap();
   let root=tmp.path().join("vault");
   let work=tmp.path().join("work");
   std::fs::create_dir(&work).unwrap();
   for args in [vec!["init","-q"],vec!["remote","add","origin","https://example.org/work.git"]]{
      assert!(crate::git::command().current_dir(&work).args(args).status().unwrap().success());
   }
   let mut vault=Vault::open(&root).unwrap();
   vault.project_directory=Some(tmp.path().to_owned());
   let mut pipeline=Pipeline::open(&root).unwrap();
   pipeline.set_meta("active_since",&chrono::Utc::now().to_rfc3339()).unwrap();
   let p=ProjectStore::open(tmp.path()).unwrap().register(work.to_str().unwrap()).unwrap();
   let b=vault.save_project(ProjectInput{root:p.root.clone(),git:true,folder:true,default_basis:"folder".into()}).unwrap();
   let mut permissions=b.repositories().map(|target|Permission{target:target.clone(),can_read:true,can_archive:true,can_review:false,generation:0,start:None}).collect::<Vec<_>>();
   vault.set_permissions(&p.id,&p.root,permissions.clone(),false).unwrap();
   let mut t=turn("dual");
   t.cwd=p.root.clone();
   t.started_at=Some(chrono::Utc::now().to_rfc3339());
   t.completed_at=chrono::Utc::now().to_rfc3339();
   vault.route_project_turn(&b,&mut t);
   assert_eq!(t.repositories().len(),2);
   let mut ex=extraction();
   ex.memories[0].repository_id=b.folder_id.clone();
   ex.memories[1].repository_id=b.git_id.clone();
   ex.memories[0].related_indices=vec![1];
   ingest(&mut pipeline,&t);
   pipeline.extraction_complete(&t.source_id,&ex).unwrap();
   if partial{
      let mut first=extraction();
      first.memories.truncate(1);
      first.memories[0].repository_id=b.folder_id.clone();
      assert_eq!(pipeline.write_memories(&mut vault,&t,&first).unwrap(),1);
   }
   permissions.iter_mut().find(|i|Some(&i.target)==b.git_id.as_ref()).unwrap().can_archive=false;
   vault.set_permissions(&p.id,&p.root,permissions,false).unwrap();
   drop(pipeline);
   let pipeline=Pipeline::open(&root).unwrap();
   assert!(!pipeline.materialize(&mut vault).unwrap());
   assert!(!pipeline.materialize(&mut vault).unwrap());
   assert_eq!(vault.search(b.folder_id.as_deref(),"").unwrap().len(),usize::from(partial));
   assert!(vault.search(b.git_id.as_deref(),"").unwrap().is_empty());
   let (state,count):(String,i64)=pipeline.db.query_row("SELECT status,memory_count FROM turns",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
   assert_eq!((state,count),("skipped".into(),i64::from(partial)));
 }
}
