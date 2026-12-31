use crate::projects::TaskAccess;
use super::*;
use crate::{
    model_api::{ApiUsage, ChatExtraction, ExtractedMemory},
    storage::Vault,
};
use serde_json::{json, Value};
use std::io::Write;

const BASE: i64 = 1_795_230_000_000;
const ENABLED: &str = "2026-11-21T03:00:00.000Z";
const SESSION: &str = "same-session";
const REMOTE: &str = "https://github.com/fixture/archive.git";
const USER: &str = "归档必须保留来源隔离。";
const ASSISTANT: &str = "已保留两个来源的独立游标。";

struct Fixture {
    directory: tempfile::TempDir,
    config: AppConfig,
    codex: PathBuf,
    harness: PathBuf,
}

impl Fixture {
    fn new(sources: &[&str]) -> Self {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../dev-data/test-runs");
        fs::create_dir_all(&root).unwrap();
        let directory = tempfile::tempdir_in(root.canonicalize().unwrap()).unwrap();
        let project = directory.path().join("project");
        fs::create_dir_all(&project).unwrap();
        for arguments in [
            &["init", "--quiet"][..],
            &["remote", "add", "origin", REMOTE][..],
        ] {
            let output = crate::git::command()
                .arg("-C")
                .arg(&project)
                .args(arguments)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        let service = ServiceConfig {
            provider: None,
            base_url: "https://fixture.invalid/v1".into(),
            model: "fixture".into(),
            has_api_key: false,
        };
        let config = AppConfig {
            chat: service.clone(),
            embedding: service,
            codex_directory: directory.path().join("codex").display().to_string(),
            harness_directory: directory.path().join("harness").display().to_string(),
            chat_backend: "api".into(), codex_cli_path: String::new(), codex_cli_model: String::new(), minimax_cli: Default::default(), gemini_cli: Default::default(), antigravity_cli: Default::default(), repository_mode: "git".into(), repository_roots: Vec::new(),
            archive_sources: sources.iter().map(|source| (*source).into()).collect(),
            archive_enabled: true,
            archive_started_at: None,
            run_in_background: false,
        };
        let codex = Path::new(&config.codex_directory).join("sessions/rollout-fixture.jsonl");
        let harness = Path::new(&config.harness_directory)
            .join("sessions/project/same-session/session.v4.jsonl.zstd");
        fs::create_dir_all(codex.parent().unwrap()).unwrap();
        fs::create_dir_all(harness.parent().unwrap()).unwrap();
        append_rows(
            &codex,
            &[json!({
                "timestamp": time(-60_000), "type": "session_meta",
                "payload": {"id": SESSION, "thread_source": "user", "cwd": project,
                    "timestamp": time(-60_000), "git": {"repository_url": REMOTE}}
            })],
            false,
        );
        append_rows(
            &harness,
            &[json!({
                "type": "session", "version": 4, "id": SESSION, "createdAt": BASE - 60_000,
                "cwd": project, "isSeeded": false, "delegationDepth": 0
            })],
            true,
        );
        Self {
            directory,
            config,
            codex,
            harness,
        }
    }

    fn workspace(&self) -> (Vault, Pipeline) {
        let vault = Vault::open(self.directory.path()).unwrap();
        let pipeline = Pipeline::open(self.directory.path()).unwrap();
        (vault, pipeline)
    }

    fn append_codex_turn(&self, turn: u64) {
        let id = turn.to_string();
        let start = turn as i64 * 1_000;
        append_rows(
            &self.codex,
            &[
                json!({"timestamp": time(start), "type": "event_msg",
                "payload": {"type": "task_started", "turn_id": id}}),
                json!({"timestamp": time(start + 100), "type": "event_msg",
                "payload": {"type": "user_message", "message": USER}}),
                json!({"timestamp": time(start + 300), "type": "event_msg",
                "payload": {"type": "task_complete", "turn_id": id,
                    "last_agent_message": ASSISTANT}}),
            ],
            false,
        );
    }

    fn append_harness_turn(&self, turn: u64) {
        let start = BASE + turn as i64 * 1_000;
        let seq = (turn - 1) * 4;
        append_rows(
            &self.harness,
            &[
                json!({"type": "turn/start", "seq": seq, "time": start, "data": {"turn": turn}}),
                json!({"type": "user/message", "seq": seq + 1, "time": start + 100,
                "data": {"source": {"kind": "user"}, "content": [{"type": "text", "text": USER}]}}),
                json!({"type": "assistant/message", "seq": seq + 2, "time": start + 200,
                "data": {"turn": turn, "message": {"content": [{"type": "text", "text": ASSISTANT}]}}}),
                json!({"type": "turn/end", "seq": seq + 3, "time": start + 300,
                "data": {"turn": turn, "reason": {"kind": "completed"}}}),
            ],
            true,
        );
    }

    fn completed_turns(&self) -> (codex::RolloutBatch, harness::Batch) {
        self.append_codex_turn(1);
        self.append_harness_turn(1);
        let codex = codex::read_rollout(&self.codex, &RolloutCursor::default(), ENABLED).unwrap();
        let harness =
            harness::read_turns(&self.harness, &harness::Cursor::default(), ENABLED).unwrap();
        assert!(codex.warnings.is_empty());
        assert!(harness.warnings.is_empty());
        assert_eq!(codex.turns.len(), 1);
        assert_eq!(harness.turns.len(), 1);
        (codex, harness)
    }
}

fn time(offset: i64) -> String {
    chrono::DateTime::from_timestamp_millis(BASE + offset)
        .unwrap()
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn append_rows(path: &Path, rows: &[Value], compressed: bool) {
    let mut bytes = Vec::new();
    for row in rows {
        serde_json::to_writer(&mut bytes, row).unwrap();
        bytes.push(b'\n');
    }
    if compressed {
        bytes = zstd::stream::encode_all(bytes.as_slice(), 1).unwrap();
    }
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap()
        .write_all(&bytes)
        .unwrap();
}

#[test]
fn activating_harness_keeps_codex_cursor_epoch_and_unread_turns() {
    let fixture = Fixture::new(&["codex"]);
    let (_vault, mut pipeline) = fixture.workspace();
    fixture.append_codex_turn(1);
    let mut disabled = fixture.config.clone();
    disabled.archive_enabled = false;
    let baselines = collect_activations(&disabled, &fixture.config).unwrap();
    assert!(matches!(
        baselines.as_slice(),
        [SourceBaseline::Codex(_, _)]
    ));
    baselines[0].apply(&mut pipeline, ENABLED).unwrap();
    let codex_before = serde_json::to_value(pipeline.cursors().unwrap()).unwrap();
    fixture.append_codex_turn(2);
    fixture.append_harness_turn(1);

    let mut both = fixture.config.clone();
    both.archive_sources.push("harness".into());
    let baselines = collect_activations(&fixture.config, &both).unwrap();
    assert!(matches!(
        baselines.as_slice(),
        [SourceBaseline::Harness(_, _)]
    ));
    let harness_epoch = time(2_500);
    baselines[0].apply(&mut pipeline, &harness_epoch).unwrap();
    drop(pipeline);
    let pipeline = Pipeline::open(fixture.directory.path()).unwrap();

    assert_eq!(
        serde_json::to_value(pipeline.cursors().unwrap()).unwrap(),
        codex_before
    );
    assert_eq!(
        pipeline.meta("enabled_at").unwrap().as_deref(),
        Some(ENABLED)
    );
    assert_eq!(
        pipeline.meta("codex_directory").unwrap().as_deref(),
        Some(fixture.config.codex_directory.as_str())
    );
    assert_eq!(
        pipeline.meta("harness_enabled_at").unwrap().as_deref(),
        Some(harness_epoch.as_str())
    );
    let cursors = pipeline.harness_cursors().unwrap();
    assert_eq!(cursors.len(), 1);
    assert_eq!(
        cursors[&fixture.harness].offset,
        fs::metadata(&fixture.harness).unwrap().len()
    );
    assert!(!cursors[&fixture.harness].revision.is_empty());
    let batch = codex::read_rollout(
        &fixture.codex,
        &pipeline.cursors().unwrap()[&fixture.codex],
        ENABLED,
    )
    .unwrap();
    assert_eq!(batch.turns.len(), 1);
    assert_eq!(batch.turns[0].turn_id, "2");
    assert!(collect_activations(&both, &both).unwrap().is_empty());
}

#[test]
fn reenabling_sources_replaces_only_the_newly_enabled_baseline() {
    let fixture = Fixture::new(&["codex", "harness"]);
    let (_vault, mut pipeline) = fixture.workspace();
    fixture.completed_turns();
    let mut disabled = fixture.config.clone();
    disabled.archive_enabled = false;
    let baselines = collect_activations(&disabled, &fixture.config).unwrap();
    assert_eq!(baselines.len(), 2);
    for baseline in baselines {
        baseline.apply(&mut pipeline, ENABLED).unwrap();
    }
    let codex_before = serde_json::to_value(pipeline.cursors().unwrap()).unwrap();
    let harness_before = pipeline.harness_cursors().unwrap()[&fixture.harness].offset;

    let mut codex_only = fixture.config.clone();
    codex_only.archive_sources = vec!["codex".into()];
    assert!(collect_activations(&fixture.config, &codex_only)
        .unwrap()
        .is_empty());
    fixture.append_codex_turn(2);
    fixture.append_harness_turn(2);
    let baselines = collect_activations(&codex_only, &fixture.config).unwrap();
    assert!(matches!(
        baselines.as_slice(),
        [SourceBaseline::Harness(_, _)]
    ));
    let harness_epoch = time(2_500);
    baselines[0].apply(&mut pipeline, &harness_epoch).unwrap();
    assert_eq!(
        serde_json::to_value(pipeline.cursors().unwrap()).unwrap(),
        codex_before
    );
    assert_eq!(
        pipeline.meta("enabled_at").unwrap().as_deref(),
        Some(ENABLED)
    );
    assert!(pipeline.harness_cursors().unwrap()[&fixture.harness].offset > harness_before);
    let harness_before = serde_json::to_value(pipeline.harness_cursors().unwrap()).unwrap();

    assert!(collect_activations(&fixture.config, &disabled)
        .unwrap()
        .is_empty());
    fixture.append_codex_turn(3);
    fixture.append_harness_turn(3);
    let baselines = collect_activations(&disabled, &codex_only).unwrap();
    assert!(matches!(
        baselines.as_slice(),
        [SourceBaseline::Codex(_, _)]
    ));
    let codex_epoch = time(3_500);
    baselines[0].apply(&mut pipeline, &codex_epoch).unwrap();
    assert_eq!(
        pipeline.meta("enabled_at").unwrap().as_deref(),
        Some(codex_epoch.as_str())
    );
    assert_ne!(
        serde_json::to_value(pipeline.cursors().unwrap()).unwrap(),
        codex_before
    );
    assert_eq!(
        serde_json::to_value(pipeline.harness_cursors().unwrap()).unwrap(),
        harness_before
    );
    assert_eq!(
        pipeline.meta("harness_enabled_at").unwrap().as_deref(),
        Some(harness_epoch.as_str())
    );
}

#[test]
fn matching_session_and_turn_ids_stay_namespaced_and_reingestion_is_idempotent() {
    let fixture = Fixture::new(&["codex", "harness"]);
    let (_vault, mut pipeline) = fixture.workspace();
    let (codex, harness) = fixture.completed_turns();
    let codex_turn = &codex.turns[0];
    let harness_turn = &harness.turns[0];
    assert_eq!(codex_turn.source_id, format!("codex:{SESSION}:1"));
    assert_eq!(harness_turn.source_id, format!("harness:{SESSION}:1"));
    assert_eq!(codex_turn.session_id, SESSION);
    assert_eq!(harness_turn.session_id, format!("harness:{SESSION}"));
    assert_eq!(codex_turn.turn_id, harness_turn.turn_id);
    for _ in 0..2 {
        pipeline
            .ingest(&fixture.codex, &codex.cursor, &codex.turns)
            .unwrap();
        pipeline
            .ingest_harness(&fixture.harness, &harness.cursor, &harness.turns)
            .unwrap();
    }
    pipeline.mark_extracting(&codex_turn.source_id).unwrap();
    pipeline
        .turn_failed(&harness_turn.source_id, "fixture failure")
        .unwrap();
    pipeline
        .ingest(&fixture.codex, &codex.cursor, &codex.turns)
        .unwrap();
    pipeline
        .ingest_harness(&fixture.harness, &harness.cursor, &harness.turns)
        .unwrap();
    drop(pipeline);
    let pipeline = Pipeline::open(fixture.directory.path()).unwrap();
    let status = pipeline.status(true, None, false, None).unwrap();
    assert_eq!(status.recent_turns.len(), 2);
    let codex_status = status
        .recent_turns
        .iter()
        .find(|turn| turn.source_id == codex_turn.source_id)
        .unwrap();
    assert_eq!(codex_status.client, "codex");
    assert_eq!(codex_status.session_id, SESSION);
    assert_eq!(codex_status.status, "extracting");
    let harness_status = status
        .recent_turns
        .iter()
        .find(|turn| turn.source_id == harness_turn.source_id)
        .unwrap();
    assert_eq!(harness_status.client, "harness");
    assert_eq!(harness_status.session_id, format!("harness:{SESSION}"));
    assert_eq!(harness_status.status, "failed");
    assert_eq!(harness_status.error.as_deref(), Some("fixture failure"));
    assert_eq!(pipeline.cursors().unwrap().len(), 1);
    assert_eq!(pipeline.harness_cursors().unwrap().len(), 1);
}

#[test]
fn next_turn_for_sources_never_dispatches_a_disabled_source() {
    for enabled in ["codex", "harness"] {
        let fixture = Fixture::new(&[enabled]);
        let (_vault, mut pipeline) = fixture.workspace();
        let (codex, harness) = fixture.completed_turns();
        pipeline
            .ingest(&fixture.codex, &codex.cursor, &codex.turns)
            .unwrap();
        pipeline
            .ingest_harness(&fixture.harness, &harness.cursor, &harness.turns)
            .unwrap();
        assert!(pipeline.next_turn_for_sources(&[]).unwrap().is_none());
        let selected = pipeline
            .next_turn_for_sources(&fixture.config.archive_sources)
            .unwrap()
            .unwrap();
        let expected = if enabled == "codex" {
            &codex.turns[0]
        } else {
            &harness.turns[0]
        };
        assert_eq!(selected.source_id, expected.source_id);
        pipeline.mark_extracting(&selected.source_id).unwrap();
        assert!(pipeline
            .next_turn_for_sources(&fixture.config.archive_sources)
            .unwrap()
            .is_none());
        assert!(pipeline.next_turn().unwrap().is_some());
    }
}

#[test]
fn codex_cli_and_desktop_archive_selections_are_independent() {
    let fixture = Fixture::new(&["codex-cli"]);
    let (_vault, mut pipeline) = fixture.workspace();
    let (batch, _) = fixture.completed_turns();
    let mut cli = batch.turns[0].clone();
    cli.codex_surface = Some(codex::CodexSurface::Cli);
    let mut desktop = cli.clone();
    desktop.source_id = "codex:desktop:turn".into();
    desktop.codex_surface = Some(codex::CodexSurface::App);
    pipeline.ingest(&fixture.codex, &batch.cursor, &[cli.clone(), desktop.clone()]).unwrap();
    for (source, turn) in [("codex-cli", cli), ("codex-app", desktop)] {
        let pending = pipeline.next_turn_for_sources(&[source.into()]).unwrap().unwrap();
        assert_eq!(pending.source_id, turn.source_id);
    }
    let mut both = fixture.config.clone();
    both.archive_sources.push("codex-app".into());
    assert!(matches!(collect_activations(&fixture.config, &both).unwrap().as_slice(), [SourceBaseline::External("codex-app")]));
}

#[test]
fn harness_only_started_at_does_not_depend_on_a_codex_epoch() {
    let fixture = Fixture::new(&["harness"]);
    let (_vault, mut pipeline) = fixture.workspace();
    assert_eq!(started_at(&pipeline, &fixture.config).unwrap(), None);
    let harness_epoch = time(500);
    pipeline
        .baseline_harness(&fixture.config.harness_directory, &harness_epoch, &[])
        .unwrap();
    assert_eq!(pipeline.meta("enabled_at").unwrap(), None);
    assert_eq!(
        started_at(&pipeline, &fixture.config).unwrap().as_deref(),
        Some(harness_epoch.as_str())
    );
    pipeline
        .baseline(&fixture.config.codex_directory, ENABLED, &[])
        .unwrap();
    assert_eq!(
        started_at(&pipeline, &fixture.config).unwrap().as_deref(),
        Some(harness_epoch.as_str())
    );
    let mut both = fixture.config.clone();
    both.archive_sources.push("codex".into());
    assert_eq!(
        started_at(&pipeline, &both).unwrap().as_deref(),
        Some(ENABLED)
    );
}

#[test]
fn materialized_harness_memory_keeps_its_label_evidence_and_session_link() {
    let fixture = Fixture::new(&["harness"]);
    let (mut vault, mut pipeline) = fixture.workspace();
    fixture.append_harness_turn(1);
    let batch =
        harness::read_turns(&fixture.harness, &harness::Cursor::default(), ENABLED).unwrap();
    let turn = &batch.turns[0];
    pipeline
        .ingest_harness(&fixture.harness, &batch.cursor, &batch.turns)
        .unwrap();
    pipeline.mark_extracting(&turn.source_id).unwrap();
    let extraction = ChatExtraction {
        memories: vec![ExtractedMemory {
            title: "归档来源隔离".into(),
            kind: "实现约束".into(),
            summary: USER.into(),
            details: ASSISTANT.into(),
            evidence: USER.into(),
            ..Default::default()
        }],
        usage: ApiUsage {
            input_tokens: 3,
            output_tokens: 2,
            reported: true,
        },
        latency_ms: 1,
        input_truncated: false,
    };
    pipeline
        .extraction_complete(&turn.source_id, &extraction)
        .unwrap();
    assert!(pipeline.materialize(&mut vault).unwrap());
    drop(vault);
    let mut vault = Vault::open(fixture.directory.path()).unwrap();
    let memories = vault
        .memories_for_session(&format!("harness:{SESSION}"))
        .unwrap();
    assert_eq!(memories.len(), 1);
    assert!(vault.memories_for_session(SESSION).unwrap().is_empty());
    let memory = vault.read(&memories[0].id).unwrap();
    assert_eq!(
        memory.source.as_deref(),
        Some(format!("DeepSeek Harness · 会话 {SESSION} · 轮次 1").as_str())
    );
    assert_eq!(memory.evidence_sources.len(), 1);
    let evidence = &memory.evidence_sources[0];
    assert_eq!(evidence.source_id, turn.source_id);
    assert_eq!(evidence.session_id, turn.session_id);
    assert_eq!(evidence.turn_id, "1");
    assert_eq!(evidence.message_role.as_deref(), Some("user"));
    assert_eq!(evidence.status, "located");
    assert_eq!(evidence.quote.as_deref(), Some(USER));
    assert!(evidence.start_line.is_some());
    assert!(evidence.end_line >= evidence.start_line);

    pipeline
        .ingest_harness(&fixture.harness, &batch.cursor, &batch.turns)
        .unwrap();
    assert!(!pipeline.materialize(&mut vault).unwrap());
    let status = pipeline.status(true, None, false, None).unwrap();
    assert_eq!(status.written_memories, 1);
    assert_eq!(status.memory_writes, 1);
    assert_eq!(status.recent_turns[0].client, "harness");
    assert_eq!(status.recent_turns[0].status, "saved");
}

#[test]
fn disabled_archive_releases_claim_without_scheduling_or_replaying_turn() {
    use crate::storage::{MemoryInput, RepositoryInput, TopicInput};
    let mut fixture = Fixture::new(&["codex"]); fixture.config.archive_enabled = false;
    let (mut vault, mut pipeline) = fixture.workspace();
    let repository = vault.add_repository(RepositoryInput { name:"project".into(), remote:REMOTE.into() }).unwrap();
    let memory = vault.save(MemoryInput { id:None, repository_id:repository.id.clone(), title:"原事项".into(), kind:"决策".into(), tags:vec![], markdown:"## 结论\n原结论".into(), related_ids:vec![], revision:None, source:None }).unwrap();
    let topic = vault.save_topic(TopicInput { id:None, repository_id:repository.id, title:"主题".into(), content:"结论".into(), memory_ids:vec![memory.summary.id], revision:None }).unwrap();
    let task = vault.prepare_topic_task(&topic.id).unwrap();
    vault.claim_topic_task(&task.id, "test", false).unwrap();
    let receipt = vault.issue_topic_claim_receipt(&task.id).unwrap();
    append_rows(&fixture.codex, &[
        json!({"timestamp":time(1000),"type":"event_msg","payload":{"type":"task_started","turn_id":"claim-turn"}}),
        json!({"timestamp":time(1100),"type":"event_msg","payload":{"type":"user_message","message":USER}}),
        json!({"timestamp":time(1200),"type":"event_msg","payload":{"type":"item_completed","item":{"type":"McpToolCall","server":"knowtrace","tool":"claim_memory_task","status":"completed","result":{"claimReceipt":receipt}}}}),
        json!({"timestamp":time(1300),"type":"event_msg","payload":{"type":"task_complete","turn_id":"claim-turn","last_agent_message":ASSISTANT}}),
    ], false);
    assert!(vault.has_active_topic_claims().unwrap());
    scan_claims(&mut vault, &pipeline, &fixture.config).unwrap();
    assert!(!vault.has_active_topic_claims().unwrap());
    assert!(pipeline.next_turn().unwrap().is_none());
    assert_eq!(pipeline.status(false, None, false, None).unwrap().api_requests, 0);
    let cursors = collect_baseline(&fixture.config.codex_directory).unwrap();
    pipeline.baseline(&fixture.config.codex_directory, &time(2000), &cursors).unwrap();
    let after = codex::read_rollout(&fixture.codex, &pipeline.cursors().unwrap()[&fixture.codex], &time(2000)).unwrap();
    assert!(after.turns.is_empty());
    pipeline.ingest(&fixture.codex, &after.cursor, &after.turns).unwrap();
    assert!(pipeline.next_turn().unwrap().is_none());
}

struct DirectWorkspace;

impl WorkspaceAccess for DirectWorkspace {
    fn with_workspace<T>(
        &self,
        root: &Path,
        work: impl FnOnce(&mut Vault, &mut Pipeline) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut vault = Vault::open(root)?;
        let mut pipeline = Pipeline::open(root)?;
        work(&mut vault, &mut pipeline)
    }
}

#[cfg(unix)]
fn failing_cli_script(root: &Path, script: &str) -> String {
    use std::os::unix::fs::PermissionsExt;
    let bin = root.join("node_modules/@openai/codex/bin/codex.js");
    fs::create_dir_all(bin.parent().unwrap()).unwrap();
    fs::write(&bin, script).unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    bin.display().to_string()
}

#[cfg(unix)]
#[tokio::test]
async fn cli_failure_falls_back_to_counted_http_once_and_replay_makes_zero_calls() {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    let mut fixture = Fixture::new(&["codex"]);
    let extraction = json!({"memories":[{
        "op":"create","title":"保留来源隔离","kind":"实现约束",
        "summary":USER,"details":ASSISTANT,"evidence":USER,"tags":["归档"]
    }]});
    let api = crate::integration_tests::CountedApi::start(vec![(
        200,
        json!({
            "choices":[{"finish_reason":"stop","message":{"content":extraction.to_string()}}],
            "usage":{"prompt_tokens":45,"completion_tokens":15}
        }),
    )]);
    let cli_path = failing_cli_script(
        fixture.directory.path(),
        r##"#!/usr/bin/env python3
import sys,json
print(json.dumps({'type':'turn.completed','usage':{'input_tokens':19,'output_tokens':6}}))
print('cli execution failed',file=sys.stderr)
sys.exit(1)
"##,
    );
    fixture.config.chat_backend = "codexCli".into();
    fixture.config.codex_cli_path = cli_path;
    fixture.config.chat = ServiceConfig {
        provider: None,
        base_url: api.service.base_url.clone(),
        model: api.service.model.clone(),
        has_api_key: false,
    };

    fixture.append_codex_turn(1);
    let batch = codex::read_rollout(&fixture.codex, &RolloutCursor::default(), ENABLED).unwrap();
    assert_eq!(batch.turns.len(), 1);

    let (mut vault, mut pipeline) = fixture.workspace();
    pipeline.ingest(&fixture.codex, &batch.cursor, &batch.turns).unwrap();
    let job = prepare_chat_from(
        fixture.directory.path(),
        &fixture.config,
        Ok(api.service.clone()),
        &mut vault,
        &mut pipeline,
    )
    .unwrap()
    .expect("expected cli chat job");
    assert_eq!(
        pipeline.status(true, None, false, None).unwrap().recent_turns[0].status,
        "cli_extracting"
    );
    drop(pipeline);
    drop(vault);

    let cli_calls = Arc::new(AtomicUsize::new(0));
    let cli_counter = cli_calls.clone();
    execute_chat_job_with(&DirectWorkspace, job, move |path, model, prompt| {
        cli_counter.fetch_add(1, Ordering::SeqCst);
        crate::codex_cli::extract_process(Path::new(path), model, prompt)
    })
    .await
    .unwrap();

    assert_eq!(cli_calls.load(Ordering::SeqCst), 1);
    assert_eq!(api.requests(), vec!["/v1/chat/completions"]);

    let vault = Vault::open(fixture.directory.path()).unwrap();
    let memories = vault.search(None, "").unwrap();
    assert_eq!(memories.len(), 1);
    assert!(fs::read_to_string(&memories[0].path).unwrap().contains(USER));

    let pipeline = Pipeline::open(fixture.directory.path()).unwrap();
    let status = pipeline.status(true, None, false, None).unwrap();
    assert_eq!(status.cli_requests, 1);
    assert_eq!(status.cli_input_tokens, 19);
    assert_eq!(status.cli_output_tokens, 6);
    assert!(!status.cli_usage_incomplete);
    assert_eq!(status.api_requests, 1);
    assert_eq!(status.api_turns, 1);
    assert_eq!(status.cli_turns, 0);
    assert_eq!(status.chat_input_tokens, 45);
    assert_eq!(status.chat_output_tokens, 15);
    assert!(!status.usage_incomplete);
    assert_eq!(status.recent_turns[0].status, "saved");
    assert_eq!(status.recent_turns[0].archive_source.as_deref(), Some("api"));
    assert!(status.recent_turns[0].cli_fallback);
    assert_eq!(
        status.recent_turns[0].fallback_reason.as_deref(),
        Some("missing_submission")
    );
    drop(pipeline);
    drop(vault);

    // Reopen, recover, replay from offset 0, and re-run prepare_chat_from: 0 CLI/HTTP calls.
    let mut vault = Vault::open(fixture.directory.path()).unwrap();
    let mut pipeline = Pipeline::open(fixture.directory.path()).unwrap();
    pipeline.recover_interrupted().unwrap();
    let replay = codex::read_rollout(&fixture.codex, &RolloutCursor::default(), ENABLED).unwrap();
    pipeline.ingest(&fixture.codex, &replay.cursor, &replay.turns).unwrap();
    assert!(prepare_chat_from(
        fixture.directory.path(),
        &fixture.config,
        Ok(api.service.clone()),
        &mut vault,
        &mut pipeline,
    )
    .unwrap()
    .is_none());
    assert_eq!(cli_calls.load(Ordering::SeqCst), 1);
    assert_eq!(api.requests().len(), 1);
    assert_eq!(vault.search(None, "").unwrap().len(), 1);
}

#[tokio::test]
async fn real_unavailable_cli_falls_back_to_counted_http_once_and_replay_makes_zero_calls() {
    let mut fixture = Fixture::new(&["codex"]);
    let extraction = json!({"memories":[{
        "op":"create","title":"CLI 不可用兜底","kind":"实现约束",
        "summary":USER,"details":ASSISTANT,"evidence":USER,"tags":["兜底"]
    }]});
    let api = crate::integration_tests::CountedApi::start(vec![(
        200,
        json!({
            "choices":[{"finish_reason":"stop","message":{"content":extraction.to_string()}}],
            "usage":{"prompt_tokens":31,"completion_tokens":11}
        }),
    )]);
    fixture.config.chat_backend = "codexCli".into();
    fixture.config.codex_cli_path = fixture.directory.path().join("missing-codex").display().to_string();
    fixture.config.chat = ServiceConfig {
        provider: None,
        base_url: api.service.base_url.clone(),
        model: api.service.model.clone(),
        has_api_key: false,
    };

    fixture.append_codex_turn(1);
    let batch = codex::read_rollout(&fixture.codex, &RolloutCursor::default(), ENABLED).unwrap();
    let (mut vault, mut pipeline) = fixture.workspace();
    pipeline.ingest(&fixture.codex, &batch.cursor, &batch.turns).unwrap();
    let job = prepare_chat_from(
        fixture.directory.path(),
        &fixture.config,
        Ok(api.service.clone()),
        &mut vault,
        &mut pipeline,
    )
    .unwrap()
    .unwrap();
    drop(pipeline);
    drop(vault);

    execute_chat_job_with(&DirectWorkspace, job, |path, model, prompt| {
        crate::codex_cli::extract(path, model, prompt)
    })
    .await
    .unwrap();

    assert_eq!(api.requests(), vec!["/v1/chat/completions"]);
    let mut vault = Vault::open(fixture.directory.path()).unwrap();
    let mut pipeline = Pipeline::open(fixture.directory.path()).unwrap();
    let status = pipeline.status(true, None, false, None).unwrap();
    assert_eq!(status.cli_requests, 1);
    assert!(status.cli_usage_incomplete);
    assert_eq!(status.api_requests, 1);
    assert_eq!(status.api_turns, 1);
    assert!(status.recent_turns[0].cli_fallback);

    let replay = codex::read_rollout(&fixture.codex, &RolloutCursor::default(), ENABLED).unwrap();
    pipeline.ingest(&fixture.codex, &replay.cursor, &replay.turns).unwrap();
    assert!(prepare_chat_from(
        fixture.directory.path(),
        &fixture.config,
        Ok(api.service.clone()),
        &mut vault,
        &mut pipeline,
    )
    .unwrap()
    .is_none());
    assert_eq!(api.requests().len(), 1);
    assert_eq!(vault.search(None, "").unwrap().len(), 1);
}

#[tokio::test]
async fn missing_api_credentials_and_cli_retry_success_keep_usage_and_fallback_flags_accurate() {
    let mut fixture = Fixture::new(&["codex"]);
    fixture.config.chat_backend = "codexCli".into();
    fixture.config.codex_cli_path = fixture.directory.path().join("missing-codex").display().to_string();
    fixture.config.chat.has_api_key = true;
    fixture.append_codex_turn(1);
    let batch = codex::read_rollout(&fixture.codex, &RolloutCursor::default(), ENABLED).unwrap();
    let source_id = batch.turns[0].source_id.clone();

    let (mut vault, mut pipeline) = fixture.workspace();
    pipeline.ingest(&fixture.codex, &batch.cursor, &batch.turns).unwrap();
    let job = prepare_chat_from(
        fixture.directory.path(),
        &fixture.config,
        Err("内部存储中没有 API 密钥，请重新填写".into()),
        &mut vault,
        &mut pipeline,
    )
    .unwrap()
    .unwrap();
    drop(pipeline);
    drop(vault);

    execute_chat_job_with(&DirectWorkspace, job, |path, model, prompt| {
        crate::codex_cli::extract(path, model, prompt)
    })
    .await
    .unwrap();

    let mut vault = Vault::open(fixture.directory.path()).unwrap();
    let mut pipeline = Pipeline::open(fixture.directory.path()).unwrap();
    let status = pipeline.status(true, None, false, None).unwrap();
    assert_eq!(status.api_requests, 0);
    assert!(!status.usage_incomplete);
    assert_eq!(status.recent_turns[0].status, "failed");
    assert!(!status.recent_turns[0].usage_incomplete);
    assert!(pipeline.meta(&format!("unknown_usage:{source_id}")).unwrap().is_none());

    pipeline.retry_failed().unwrap();
    let job = prepare_chat_from(
        fixture.directory.path(),
        &fixture.config,
        Err("内部存储中没有 API 密钥，请重新填写".into()),
        &mut vault,
        &mut pipeline,
    )
    .unwrap()
    .unwrap();
    drop(pipeline);
    drop(vault);

    let cli_output = json!({"memories":[{
        "op":"create","title":"重试后 CLI 成功","kind":"实现约束",
        "summary":USER,"details":ASSISTANT,"evidence":USER,"tags":[]
    }]})
    .to_string();
    execute_chat_job_with(&DirectWorkspace, job, move |_, _, _| {
        Ok(crate::codex_cli::CliExtraction {
            content: cli_output,
            usage: Some(crate::model_api::ApiUsage {
                input_tokens: 21,
                output_tokens: 8,
                reported: true,
            }),
            usage_event: None,
        })
    })
    .await
    .unwrap();

    let pipeline = Pipeline::open(fixture.directory.path()).unwrap();
    let status = pipeline.status(true, None, false, None).unwrap();
    assert_eq!(status.api_requests, 0);
    assert_eq!(status.cli_turns, 1);
    assert_eq!(status.recent_turns[0].status, "saved");
    assert_eq!(status.recent_turns[0].archive_source.as_deref(), Some("cli"));
    assert!(!status.recent_turns[0].cli_fallback);
    assert!(!status.usage_incomplete);
}

#[test]
fn unmatched_folder_turns_survive_restart_and_are_assigned_once_when_root_is_added() {
    use crate::config::FolderRoot;
    let mut fixture = Fixture::new(&["codex", "harness"]);
    fixture.config.repository_mode = "folder".into();
    fixture.config.repository_roots.clear();
    let (codex, harness) = fixture.completed_turns();
    let codex_originals = codex.turns.clone();
    let harness_originals = harness.turns.clone();
    let mut codex_turns = codex_originals.clone();
    let mut harness_turns = harness_originals.clone();
    apply_repository_mode(&mut codex_turns, &fixture.config);
    apply_repository_mode(&mut harness_turns, &fixture.config);
    let (vault, mut pipeline) = fixture.workspace();
    pipeline.ingest_folder(false, &fixture.codex, &codex.cursor, &codex_turns, &codex_originals).unwrap();
    pipeline.ingest_folder(true, &fixture.harness, &harness.cursor, &harness_turns, &harness_originals).unwrap();
    assert!(pipeline.next_turn().unwrap().is_none());
    let status = pipeline.status(true, None, false, None).unwrap();
    assert_eq!(status.recent_turns.iter().filter(|turn| turn.status == "unassigned").count(), 2);
    assert!(status.recent_turns.iter().all(|turn| turn.error.as_deref().unwrap().contains("项目文件夹")));
    assert_eq!(status.api_requests, 0);
    drop(pipeline); drop(vault);
    let (mut vault, mut pipeline) = fixture.workspace();
    assert_eq!(pipeline.unassigned_turns().unwrap().len(), 2);
    fixture.config.repository_mode = "git".into();
    assign_waiting_folders(&mut pipeline, &fixture.config).unwrap();
    assert_eq!(pipeline.unassigned_turns().unwrap().len(), 2);
    fixture.config.repository_mode = "folder".into();
    let project = fixture.directory.path().join("project");
    fixture.config.repository_roots = vec![FolderRoot { id:"folder-stable".into(), path:project.display().to_string() }];
    assign_waiting_folders(&mut pipeline, &fixture.config).unwrap();
    assert!(pipeline.unassigned_turns().unwrap().is_empty());
    let first = pipeline.next_turn().unwrap().unwrap();
    assert_eq!(first.user_text, USER);
    assert_eq!(first.assistant_text, ASSISTANT);
    assert_eq!(first.repositories()[0].id, "folder-stable");
    assert!(first.repository_remote.is_none());
    let extraction = ChatExtraction { memories:vec![], usage:ApiUsage { input_tokens:1, output_tokens:1, reported:true }, latency_ms:0, input_truncated:false };
    pipeline.extraction_complete(&first.source_id, &extraction).unwrap();
    pipeline.materialize(&mut vault).unwrap();
    let second = pipeline.next_turn().unwrap().unwrap();
    assert_ne!(first.source_id, second.source_id);
    pipeline.extraction_complete(&second.source_id, &extraction).unwrap();
    pipeline.materialize(&mut vault).unwrap();
    pipeline.ingest_folder(false, &fixture.codex, &codex.cursor, &codex_turns, &codex_originals).unwrap();
    pipeline.ingest_folder(true, &fixture.harness, &harness.cursor, &harness_turns, &harness_originals).unwrap();
    assign_waiting_folders(&mut pipeline, &fixture.config).unwrap();
    assert!(pipeline.next_turn().unwrap().is_none());
    assert_eq!(pipeline.status(true, None, false, None).unwrap().processed_turns, 2);
}

#[tokio::test]
async fn failed_cli_without_available_api_does_not_claim_a_fallback_request() {
    let mut fixture = Fixture::new(&["codex"]);
    fixture.config.chat_backend = "codexCli".into(); fixture.config.codex_cli_path = "cli-fixture".into();
    fixture.config.chat.has_api_key = true;
    fixture.append_codex_turn(1);
    let batch = codex::read_rollout(&fixture.codex, &RolloutCursor::default(), ENABLED).unwrap();
    let (mut vault, mut pipeline) = fixture.workspace();
    pipeline.ingest(&fixture.codex, &batch.cursor, &batch.turns).unwrap();
    let job = prepare_chat_from(fixture.directory.path(), &fixture.config, Err("密钥不可用".into()), &mut vault, &mut pipeline).unwrap().unwrap();
    drop(pipeline); drop(vault);
    execute_chat_job_with(&DirectWorkspace, job, |_, _, _| Err(crate::codex_cli::CliError { message:"CLI 失败样本".into(), usage:Some(ApiUsage {input_tokens:19,output_tokens:6,reported:true}) })).await.unwrap();
    let pipeline = Pipeline::open(fixture.directory.path()).unwrap();
    let status = pipeline.status(true, None, false, None).unwrap();
    assert_eq!(status.api_requests, 0);
    assert_eq!((status.cli_requests, status.cli_input_tokens, status.cli_output_tokens), (1,19,6));
    assert!(!status.recent_turns[0].cli_fallback);
    assert!(status.recent_turns[0].error.as_deref().unwrap().contains("CLI 失败样本"));
    assert!(status.recent_turns[0].error.as_deref().unwrap().contains("密钥不可用"));
}

#[test]
fn unassigned_folder_keeps_submission_receipt_until_repository_is_known() {
    use crate::{storage::ProjectInput, model_api::ArchiveOp};
    let mut fixture = Fixture::new(&["codex"]);
    fixture.config.repository_mode = "folder".into(); fixture.config.repository_roots.clear();
    let (vault, mut pipeline) = fixture.workspace();
    let project = fixture.directory.path().join("project");
    let receipt = pipeline.submit_memory(&project.display().to_string(), &[ExtractedMemory {
        op:Some(ArchiveOp::Create), title:"归档约束".into(), kind:"决策".into(), summary:USER.into(), details:ASSISTANT.into(), evidence:USER.into(), ..Default::default()
    }]).unwrap();
    append_rows(&fixture.codex, &[
        json!({"timestamp":time(1000),"type":"event_msg","payload":{"type":"task_started","turn_id":"submission"}}),
        json!({"timestamp":time(1100),"type":"event_msg","payload":{"type":"user_message","message":USER}}),
        json!({"timestamp":time(1200),"type":"event_msg","payload":{"type":"item_completed","item":{"type":"McpToolCall","server":"knowtrace","tool":"submit_memory","status":"completed","result":{"receipt":receipt}}}}),
        json!({"timestamp":time(1300),"type":"event_msg","payload":{"type":"task_complete","turn_id":"submission","last_agent_message":ASSISTANT}}),
    ], false);
    let batch = codex::read_rollout(&fixture.codex, &RolloutCursor::default(), ENABLED).unwrap();
    let originals = batch.turns.clone(); let mut turns = originals.clone();
    apply_repository_mode(&mut turns, &fixture.config);
    pipeline.ingest_folder(false, &fixture.codex, &batch.cursor, &turns, &originals).unwrap();
    assert_eq!(pipeline.status(true, None, false, None).unwrap().recent_turns[0].status, "unassigned");
    drop(pipeline); drop(vault);
    let (mut vault, mut pipeline) = fixture.workspace();
    let saved = vault.save_project(ProjectInput {
        root: project.display().to_string(), git: false, folder: true, default_basis: "folder".into(),
    }).unwrap();
    assign_waiting_projects(&vault, &mut pipeline, &fixture.config).unwrap();
    assert!(pipeline.next_turn().unwrap().is_none());
    pipeline.materialize(&mut vault).unwrap();
    let status = pipeline.status(true, None, false, None).unwrap();
    assert_eq!(status.assistant_turns, 1); assert_eq!(status.api_requests, 0);
    assert_eq!(vault.search(None, "").unwrap().len(), 1);
    assert!(fs::read_to_string(&vault.search(None, "").unwrap()[0].path).unwrap().contains(USER));
    drop(vault);
    drop(pipeline);
    let (mut vault, mut pipeline) = fixture.workspace();
    assert_eq!(vault.search(saved.folder_id.as_deref(), "").unwrap().len(), 1);
    pipeline.ingest_folder(false, &fixture.codex, &batch.cursor, &turns, &originals).unwrap();
    assign_waiting_projects(&vault, &mut pipeline, &fixture.config).unwrap();
    pipeline.materialize(&mut vault).unwrap();
    assert_eq!(vault.search(None, "").unwrap().len(), 1);
}

#[tokio::test]
async fn failed_or_unconfigured_cli_without_api_key_never_marks_api_fallback() {
    for configured in [true, false] {
        let mut fixture = Fixture::new(&["codex"]);
        fixture.config.chat_backend = "codexCli".into();
        fixture.config.codex_cli_path = if configured { "cli-fixture".into() } else { String::new() };
        fixture.config.chat.base_url = "https://api.openai.com/v1".into();
        fixture.config.chat.has_api_key = false;
        fixture.append_codex_turn(1);
        let batch = codex::read_rollout(&fixture.codex, &RolloutCursor::default(), ENABLED).unwrap();
        let (mut vault, mut pipeline) = fixture.workspace();
        pipeline.ingest(&fixture.codex, &batch.cursor, &batch.turns).unwrap();
        let job = prepare_chat_from(fixture.directory.path(), &fixture.config, Err("无密钥".into()), &mut vault, &mut pipeline).unwrap();
        drop(pipeline); drop(vault);
        if let Some(job) = job {
            execute_chat_job_with(&DirectWorkspace, job, |_, _, _| Err(crate::codex_cli::CliError { message:"CLI 失败样本".into(), usage:Some(ApiUsage {input_tokens:9,output_tokens:4,reported:true}) })).await.unwrap();
        }
        let pipeline = Pipeline::open(fixture.directory.path()).unwrap();
        let status = pipeline.status(true, None, false, None).unwrap();
        assert_eq!(status.api_requests, 0); assert!(!status.recent_turns[0].cli_fallback);
        assert_eq!(status.recent_turns[0].status, "failed");
        assert_eq!(status.cli_requests, usize::from(configured));
        if configured { assert!(status.recent_turns[0].error.as_deref().unwrap().contains("CLI 失败样本")); }
    }
}

#[tokio::test]
async fn builtin_services_wait_for_key_and_custom_keyless_remains_usable() {
    use crate::{config::ServiceProvider, storage::{MemoryInput, RepositoryInput}};
    for provider in [ServiceProvider::Openai, ServiceProvider::Deepseek, ServiceProvider::Aihubmix, ServiceProvider::Custom] {
        let mut fixture = Fixture::new(&["codex"]);
        let api = crate::integration_tests::CountedApi::start(vec![
            (200, json!({"choices":[{"finish_reason":"stop","message":{"content":"{\"memories\":[]}"}}],"usage":{"prompt_tokens":3,"completion_tokens":1}})),
            (200, json!({"data":[{"embedding":[0.1,0.2,0.3]}],"usage":{"prompt_tokens":5}})),
        ]);
        let builtin = !matches!(provider, ServiceProvider::Custom);
        let mut credentials = api.service.clone();
        let service = ServiceConfig { provider:Some(provider), base_url:api.service.base_url.clone(), model:api.service.model.clone(), has_api_key:false };
        fixture.config.chat = service.clone(); fixture.config.embedding = service;
        fixture.append_codex_turn(1);
        let batch = codex::read_rollout(&fixture.codex, &RolloutCursor::default(), ENABLED).unwrap();
        let (mut vault, mut pipeline) = fixture.workspace();
        let repository = vault.add_repository(RepositoryInput { name:"fixture".into(), remote:REMOTE.into() }).unwrap();
        vault.save(MemoryInput { id:None, repository_id:repository.id, title:"向量测试".into(), kind:"记录".into(), tags:vec![], markdown:"## 结论\n本地样本".into(), related_ids:vec![], revision:None, source:None }).unwrap();
        pipeline.ingest(&fixture.codex, &batch.cursor, &batch.turns).unwrap();
        pipeline.sync_embeddings(&vault, &embedding_key(&fixture.config.embedding), embedding_ready(&fixture.config.embedding)).unwrap();
        if builtin {
            assert!(!chat_ready(&fixture.config.chat)); assert!(!embedding_ready(&fixture.config.embedding));
            assert!(pipeline.next_embedding().unwrap().is_none());
            assert!(prepare_chat_from(fixture.directory.path(), &fixture.config, Ok(api.service.clone()), &mut vault, &mut pipeline).unwrap().is_none());
            assert!(api.requests().is_empty());
            fixture.config.chat.has_api_key = true; fixture.config.embedding.has_api_key = true;
            credentials.api_key = "local-test-key".into();
            pipeline.retry_failed().unwrap();
            pipeline.sync_embeddings(&vault, &embedding_key(&fixture.config.embedding), embedding_ready(&fixture.config.embedding)).unwrap();
        } else {
            assert!(chat_ready(&fixture.config.chat)); assert!(embedding_ready(&fixture.config.embedding));
        }
        let job = prepare_chat_from(fixture.directory.path(), &fixture.config, Ok(credentials.clone()), &mut vault, &mut pipeline).unwrap().unwrap();
        drop(pipeline); drop(vault);
        execute_chat_job_with(&DirectWorkspace, job, |_,_,_| unreachable!()).await.unwrap();
        let mut pipeline = Pipeline::open(fixture.directory.path()).unwrap();
        let embedding = pipeline.next_embedding().unwrap().unwrap();
        let result = model_api::embed(&credentials, &embedding.content).await;
        pipeline.embedding_complete(&embedding, result).unwrap();
        assert_eq!(api.requests(), vec!["/v1/chat/completions", "/v1/embeddings"]);
    }
}

#[test]
fn legacy_builtin_endpoints_require_keys() {
    for url in ["https://api.openai.com/v1", "https://api.deepseek.com/v1", "https://aihubmix.com/v1"] {
        let service = ServiceConfig { provider:None, base_url:url.into(), model:"fixture".into(), has_api_key:false };
        assert!(!chat_ready(&service)); assert!(!embedding_ready(&service));
    }
}

#[tokio::test]
async fn missing_key_recovers_existing_failed_and_pending_vectors_without_erasing_usage() {
    use crate::{config::ServiceProvider, storage::{MemoryInput, RepositoryInput}};
    let fixture = Fixture::new(&["codex"]);
    let api = crate::integration_tests::CountedApi::start(vec![
        (401, json!({"error":{"message":"no key provided"}})),
        (200, json!({"data":[{"embedding":[0.1,0.2,0.3]}],"usage":{"prompt_tokens":5}})),
        (200, json!({"data":[{"embedding":[0.1,0.2,0.3]}],"usage":{"prompt_tokens":5}})),
    ]);
    let mut service = ServiceConfig { provider:Some(ServiceProvider::Aihubmix), base_url:api.service.base_url.clone(), model:api.service.model.clone(), has_api_key:true };
    let (mut vault, mut pipeline) = fixture.workspace();
    let repository = vault.add_repository(RepositoryInput {name:"fixture".into(),remote:REMOTE.into()}).unwrap();
    for title in ["曾失败", "等待中"] {
        vault.save(MemoryInput {id:None,repository_id:repository.id.clone(),title:title.into(),kind:"记录".into(),tags:vec![],markdown:"## 结论\n向量样本".into(),related_ids:vec![],revision:None,source:None}).unwrap();
    }
    pipeline.sync_embeddings(&vault, &embedding_key(&service), embedding_ready(&service)).unwrap();
    let failed = pipeline.next_embedding().unwrap().unwrap();
    let result = model_api::embed(&api.service, &failed.content).await;
    assert!(result.is_err()); pipeline.embedding_complete(&failed, result).unwrap();
    assert_eq!(api.requests().len(), 1);
    service.has_api_key = false;
    pipeline.sync_embeddings(&vault, &embedding_key(&service), embedding_ready(&service)).unwrap();
    assert!(pipeline.next_embedding().unwrap().is_none());
    let status = pipeline.status(true, None, false, None).unwrap();
    assert_eq!(status.failed_embeddings, 0); assert_eq!(status.pending_embeddings, 2);
    assert_eq!(status.memory_embedding_requests, 1); assert!(status.memory_embedding_usage_incomplete);
    assert_eq!(api.requests().len(), 1);
    service.has_api_key = true;
    pipeline.sync_embeddings(&vault, &embedding_key(&service), embedding_ready(&service)).unwrap();
    while let Some(job) = pipeline.next_embedding().unwrap() {
        let result = model_api::embed(&api.service, &job.content).await;
        pipeline.embedding_complete(&job, result).unwrap();
    }
    let status = pipeline.status(true, None, false, None).unwrap();
    assert_eq!(status.pending_embeddings, 0); assert_eq!(status.failed_embeddings, 0);
    assert_eq!(status.memory_embedding_requests, 3); assert_eq!(status.memory_embedding_input_tokens, 10);
    assert!(status.memory_embedding_usage_incomplete);
    assert_eq!(api.requests().len(), 3);
}

#[test]
fn project_scope_archive_adopts_one_target_and_preserves_updates() {
    use crate::model_api::ArchiveOp;
    use crate::storage::ProjectInput;
    let fixture = Fixture::new(&["codex"]);
    let (mut vault, mut pipeline) = fixture.workspace();
    let project = fixture.directory.path().join("project");
    fs::create_dir_all(&project).unwrap();
    assert!(crate::git::command()
        .current_dir(&project)
        .args(["init", "-q"])
        .status()
        .unwrap()
        .success());
    assert!(crate::git::command()
        .current_dir(&project)
        .args([
            "config",
            "remote.origin.url",
            "https://example.org/org/project.git"
        ])
        .status()
        .unwrap()
        .success());
    let mut target = None;
    let mut folder = None;
    for (n, basis) in ["folder", "git", "git"].into_iter().enumerate() {
        let p = vault
            .save_project(ProjectInput {
                root: project.display().to_string(),
                git: true,
                folder: true,
                default_basis: basis.into(),
            })
            .unwrap();
        let update = n == 2;
        let receipt = pipeline
            .submit_memory(
                &project.display().to_string(),
                &[ExtractedMemory {
                    op: Some(if update {
                        ArchiveOp::Update
                    } else {
                        ArchiveOp::Create
                    }),
                    target_id: if update { target.clone() } else { None },
                    title: format!("项目约束 {n}"),
                    kind: "决策".into(),
                    summary: USER.into(),
                    details: ASSISTANT.into(),
                    evidence: USER.into(),
                    ..Default::default()
                }],
            )
            .unwrap();
        let t = 1000 + n as i64 * 2000;
        append_rows(
            &fixture.codex,
            &[
                json!({"timestamp":time(t),"type":"event_msg","payload":{"type":"task_started","turn_id":format!("project-{n}")}}),
                json!({"timestamp":time(t+10),"type":"event_msg","payload":{"type":"user_message","message":USER}}),
                json!({"timestamp":time(t+20),"type":"event_msg","payload":{"type":"item_completed","item":{"type":"McpToolCall","server":"knowtrace","tool":"submit_memory","status":"completed","result":{"receipt":receipt}}}}),
                json!({"timestamp":time(t+30),"type":"event_msg","payload":{"type":"task_complete","turn_id":format!("project-{n}"),"last_agent_message":ASSISTANT}}),
            ],
            false,
        );
        let cursor = pipeline
            .cursors()
            .unwrap()
            .get(&fixture.codex)
            .cloned()
            .unwrap_or_default();
        let mut batch = codex::read_rollout(&fixture.codex, &cursor, ENABLED).unwrap();
        let originals = batch.turns.clone();
        route_turns(&vault, &mut batch.turns, &fixture.config).unwrap();
        pipeline
            .ingest_folder(
                false,
                &fixture.codex,
                &batch.cursor,
                &batch.turns,
                &originals,
            )
            .unwrap();
        assert!(pipeline.materialize(&mut vault).unwrap());
        if n == 0 {
            folder = p.folder_id.clone();
            target = Some(vault.search(folder.as_deref(), "").unwrap()[0].id.clone());
        }
        assert_eq!(vault.search(folder.as_deref(), "").unwrap().len(), 1);
        assert_eq!(
            vault.search(p.git_id.as_deref(), "").unwrap().len(),
            usize::from(n > 0)
        );
    }
    assert_eq!(
        pipeline
            .status(true, None, false, None)
            .unwrap()
            .assistant_turns,
        3
    );
}

#[test]
fn project_scope_new_memories_follow_each_checkout_and_allow_one_explicit_target() {
    use crate::{model_api::ArchiveOp, storage::ProjectInput};
    let fixture = Fixture::new(&["codex"]);
    let (mut vault, mut pipeline) = fixture.workspace();
    fixture.append_codex_turn(1);
    let batch = codex::read_rollout(&fixture.codex, &RolloutCursor::default(), ENABLED).unwrap();
    let mut projects = Vec::new();
    for name in ["a", "b", "plain"] {
        let path = fixture.directory.path().join(name);
        fs::create_dir_all(&path).unwrap();
        let git = name != "plain";
        if git {
            for args in [
                vec!["init", "-q"],
                vec![
                    "remote",
                    "add",
                    "origin",
                    "https://example.org/team/shared.git",
                ],
            ] {
                assert!(crate::git::command()
                    .current_dir(&path)
                    .args(args)
                    .status()
                    .unwrap()
                    .success());
            }
        }
        projects.push(
            vault
                .save_project(ProjectInput {
                    root: path.display().to_string(),
                    git,
                    folder: true,
                    default_basis: if name == "a" { "git" } else { "folder" }.into(),
                })
                .unwrap(),
        );
    }
    let tasks: Vec<_> = projects
        .iter()
        .map(|p| {
            let draft = serde_json::from_value(json!({"title":"登录"})).unwrap();
            vault
                .create_project_task(&p.id, draft, None)
                .unwrap()
                .task
                .id
        })
        .collect();
    for n in 0..5 {
        if n == 4 {
            projects[0] = vault
                .save_project(ProjectInput {
                    root: projects[0].root.clone(),
                    git: true,
                    folder: true,
                    default_basis: "folder".into(),
                })
                .unwrap();
        }
        let p = &projects[if n < 3 { n } else { 0 }];
        let mut turn = batch.turns[0].clone();
        turn.cwd = p.root.clone();
        turn.source_id = format!("project-scope-{n}");
        turn.turn_id = n.to_string();
        turn.user_text = USER.into();
        turn.assistant_text = ASSISTANT.into();
        let mut input = ExtractedMemory {
            op: Some(ArchiveOp::Create),
            title: format!("范围 {n}"),
            kind: "决策".into(),
            summary: USER.into(),
            details: ASSISTANT.into(),
            evidence: USER.into(),
            ..Default::default()
        };
        if n == 3 {
            input.repository_id = p.folder_id.clone();
        }
        turn.submission_receipt = Some(pipeline.submit_memory(&turn.cwd, &[input]).unwrap());
        let original = turn.clone();
        route_turns(&vault, std::slice::from_mut(&mut turn), &fixture.config).unwrap();
        pipeline
            .ingest_external(&[turn], Some(&[original]))
            .unwrap();
        assert!(pipeline.materialize(&mut vault).unwrap());
    }
    let stored = vault.projects().unwrap();
    for (i, p) in projects.iter().enumerate() {
        assert!(stored.contains(p));
        assert_eq!(vault.project_tasks(&p.id, false).unwrap()[0].id, tasks[i]);
    }
    for (id, expected) in [
        (&projects[0].git_id, vec!["范围 0"]),
        (&projects[1].folder_id, vec!["范围 1"]),
        (&projects[2].folder_id, vec!["范围 2"]),
        (&projects[0].folder_id, vec!["范围 3", "范围 4"]),
    ] {
        let mut saved = vault
            .search(id.as_deref(), "")
            .unwrap()
            .into_iter()
            .map(|m| m.title)
            .collect::<Vec<_>>();
        saved.sort();
        assert_eq!(saved, expected);
    }
    assert_eq!(
        pipeline
            .status(true, None, false, None)
            .unwrap()
            .assistant_turns,
        5
    );
}
