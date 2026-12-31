use crate::{
    config::{ServiceInput, SettingsStore, UpdateSettings},
    model_api::{ApiUsage, EmbeddingResult},
    pipeline::Pipeline,
    storage::{MemoryInput, RepositoryInput, Vault},
};
use rmcp::{
    model::CallToolRequestParams, service::RunningService,
    transport::StreamableHttpClientTransport, RoleClient, ServiceExt,
};
use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
};

mod acceptance;
mod project_scope;
mod project_tasks;

struct Client {
    _server: super::LocalHttpServer,
    service: RunningService<RoleClient, ()>,
}

impl Client {
    async fn start(data_dir: &Path, vault: &Path, cwd: &Path) -> Self {
        fs::create_dir_all(data_dir).unwrap();
        fs::write(
            data_dir.join("workspace.json"),
            json!({"root":vault}).to_string(),
        )
        .unwrap();
        let mut server = super::LocalHttpServer::default();
        let status = server
            .start_at(
                "127.0.0.1:0",
                crate::mcp::Options {
                    data_dir: data_dir.into(),
                    cwd: cwd.into(),
                },
            )
            .await
            .unwrap();
        let service = ().serve(StreamableHttpClientTransport::from_uri(status.url)).await.unwrap();
        assert_eq!(
            service
                .peer_info()
                .unwrap()
                .server_info
                .as_ref()
                .unwrap()
                .name,
            "knowtrace"
        );
        Self {
            _server: server,
            service,
        }
    }

    async fn call(&self, name: &str, arguments: Value) -> Value {
        let result = self
            .service
            .call_tool(
                CallToolRequestParams::new(name.to_string())
                    .with_arguments(arguments.as_object().unwrap().clone()),
            )
            .await
            .unwrap();
        serde_json::to_value(result).unwrap()
    }
}

fn fixture() -> tempfile::TempDir {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../dev-data/test-runs");
    fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

fn embedding_service() -> (String, Arc<AtomicUsize>, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let count = Arc::new(AtomicUsize::new(0));
    let requests = count.clone();
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut first = String::new();
        reader.read_line(&mut first).unwrap();
        assert!(first.starts_with("POST /v1/embeddings "));
        let mut length = 0;
        loop {
            let mut header = String::new();
            reader.read_line(&mut header).unwrap();
            if header == "\r\n" {
                break;
            }
            if let Some(value) = header.to_lowercase().strip_prefix("content-length:") {
                length = value.trim().parse::<usize>().unwrap();
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&body).unwrap()["input"],
            "为什么改成轮询"
        );
        requests.fetch_add(1, Ordering::SeqCst);
        let response=json!({"data":[{"index":0,"embedding":[1.0,0.0,0.0]}],"usage":{"prompt_tokens":11,"total_tokens":11}}).to_string();
        write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",response.len()).unwrap();
    });
    (url, count, handle)
}

#[tokio::test]
async fn http_search_defaults_to_current_repository_five_summaries_and_reads_on_demand() {
    let root = fixture();
    let data_dir = root.path().join("app config");
    let vault_root = root.path().join("memory vault");
    let cwd = root.path().join("frontend repository");
    fs::create_dir_all(&cwd).unwrap();
    assert!(Command::new("git")
        .arg("init")
        .arg(&cwd)
        .output()
        .unwrap()
        .status
        .success());
    assert!(Command::new("git")
        .arg("-C")
        .arg(&cwd)
        .args([
            "remote",
            "add",
            "origin",
            "git@github.com:aimemory-test/frontend.git"
        ])
        .output()
        .unwrap()
        .status
        .success());
    let (base_url, requests, http) = embedding_service();
    let mut settings = SettingsStore::load(&data_dir, root.path().join("codex")).unwrap();
    settings
        .update(UpdateSettings {
            chat: ServiceInput {
                provider: None,
                base_url: base_url.clone(),
                model: "unused-chat".into(),
                api_key: None,
            },
            embedding: ServiceInput {
                provider: None,
                base_url: base_url.clone(),
                model: "embedding-fixture".into(),
                api_key: None,
            },
            codex_directory: root.path().join("codex").display().to_string(),
            harness_directory: root.path().join("harness").display().to_string(),
            chat_backend: "api".into(), codex_cli_path: String::new(), codex_cli_model: String::new(), minimax_cli: Default::default(), gemini_cli: Default::default(), antigravity_cli: Default::default(), repository_mode: "git".into(), repository_roots: Vec::new(),
            archive_sources: vec!["codex".into()],
            archive_enabled: false,
            run_in_background: false,
        })
        .unwrap();
    let mut vault = Vault::open(&vault_root).unwrap();
    let frontend = vault
        .add_repository(RepositoryInput {
            name: "frontend".into(),
            remote: "git@github.com:aimemory-test/frontend.git".into(),
        })
        .unwrap();
    let backend = vault
        .add_repository(RepositoryInput {
            name: "backend".into(),
            remote: "git@github.com:aimemory-test/backend.git".into(),
        })
        .unwrap();
    for (repository, count) in [(&frontend, 6), (&backend, 3)] {
        for index in 0..count {
            vault.save(MemoryInput {
                id:None,repository_id:repository.id.clone(),title:format!("{} 轮询决定 {index}",repository.name),kind:"技术决策".into(),tags:Vec::new(),
                markdown:format!("## 结论\n\n采用两秒轮询 {index}。\n\n## 详细说明\n\nPRIVATE_DETAIL_{index}\n\n## 原文依据\n\n> 旧代理会缓冲 SSE。\n"),
                related_ids:Vec::new(),revision:None,source:Some("Codex · 会话 fixture · 轮次 1".into()),
            }).unwrap();
        }
    }
    let mut pipeline = Pipeline::open(&vault_root).unwrap();
    pipeline
        .sync_embeddings(&vault, &format!("{base_url}\nembedding-fixture"), true)
        .unwrap();
    while let Some(job) = pipeline.next_embedding().unwrap() {
        pipeline
            .embedding_complete(
                &job,
                Ok(EmbeddingResult {
                    vector: vec![1.0, 0.1, 0.0],
                    usage: ApiUsage {
                        input_tokens: 1,
                        output_tokens: 0,
                        reported: true,
                    },
                    latency_ms: 1,
                }),
            )
            .unwrap();
    }
    let client = Client::start(&data_dir, &vault_root, &cwd).await;
    let listed = client.service.list_all_tools().await.unwrap();
    let names = listed
        .iter()
        .map(|tool| tool.name.as_ref())
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        vec!["submit_memory", "propose_topic", "claim_memory_task", "submit_memory_task", "search_memories", "list_memory_sections", "read_memory",
            "list_project_tasks", "get_project_task", "create_project_task", "claim_project_task",
            "update_task_stages", "take_over_task_stage", "report_stage_progress", "get_review_hints"]
    );
    let first = client
        .call("search_memories", json!({"query":"为什么改成轮询"}))
        .await;
    assert_eq!(first["isError"], false);
    let result = &first["structuredContent"];
    assert_eq!(result["results"].as_array().unwrap().len(), 5);
    assert_eq!(result["queryVectorCached"], false);
    assert_eq!(result["embeddingInputTokens"], 11);
    assert!(result["results"]
        .as_array()
        .unwrap()
        .iter()
        .all(|hit| hit["repository"] == "frontend"));
    assert!(!result.to_string().contains("PRIVATE_DETAIL"));
    assert!(!result.to_string().contains("旧代理"));
    let id = result["results"][0]["id"].as_str().unwrap();
    let chapters = client.call("list_memory_sections", json!({"id":id})).await;
    assert_eq!(
        chapters["structuredContent"]["sections"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    let conclusion = client.call("read_memory", json!({"id":id})).await;
    assert!(conclusion["structuredContent"]["markdown"]
        .as_str()
        .unwrap()
        .starts_with("## 结论"));
    assert!(!conclusion.to_string().contains("PRIVATE_DETAIL"));
    let evidence = client
        .call("read_memory", json!({"id":id,"mode":"evidence"}))
        .await;
    assert_eq!(
        evidence["structuredContent"]["markdown"]
            .as_str()
            .unwrap()
            .trim_end(),
        "## 原文依据\n\n> 旧代理会缓冲 SSE。"
    );
    let full = client
        .call("read_memory", json!({"id":id,"mode":"full"}))
        .await;
    assert!(full["structuredContent"]["markdown"]
        .as_str()
        .unwrap()
        .contains("PRIVATE_DETAIL"));
    let cached = client
        .call(
            "search_memories",
            json!({"query":"为什么改成轮询","repository":"backend"}),
        )
        .await;
    assert_eq!(
        cached["structuredContent"]["results"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert_eq!(cached["structuredContent"]["queryVectorCached"], true);
    assert_eq!(cached["structuredContent"]["embeddingInputTokens"], 0);
    let missing = client
        .call("read_memory", json!({"id":"not-found","mode":"full"}))
        .await;
    assert_eq!(missing["isError"], true);
    let unresolved = client
        .call(
            "search_memories",
            json!({"query":"为什么改成轮询","cwd":root.path().display().to_string()}),
        )
        .await;
    assert_eq!(unresolved["isError"], true);
    assert_eq!(
        unresolved["structuredContent"]["repositories"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(requests.load(Ordering::SeqCst), 1);
    http.join().unwrap();
}

#[tokio::test]
async fn http_handshake_returns_server_and_tool_metadata() {
    let root = fixture();
    let client = Client::start(root.path(), root.path(), root.path()).await;
    let info = client.service.peer_info().unwrap();
    assert_eq!(info.server_info.as_ref().unwrap().name, "knowtrace");
    assert_eq!(
        info.server_info.as_ref().unwrap().version,
        env!("CARGO_PKG_VERSION")
    );
    let listed = client.service.list_all_tools().await.unwrap();
    assert_eq!(listed.len(), 15);
    for tool in listed {
        let tool = serde_json::to_value(tool).unwrap();
        let name = tool["name"].as_str().unwrap();
        assert_eq!(tool["annotations"]["readOnlyHint"], matches!(name, "search_memories" | "list_memory_sections" | "read_memory" | "list_project_tasks" | "get_project_task" | "get_review_hints"));
        assert_eq!(tool["annotations"]["destructiveHint"], matches!(name, "update_task_stages" | "take_over_task_stage"));
        assert!(tool["description"].as_str().unwrap().len() > 0);
    }
}

#[tokio::test]
async fn http_offline_groups_manual_conclusions_and_paged_source_evidence_share_the_real_vault() {
    use crate::{
        model_api::{ArchiveOp, ExtractedMemory},
        storage::ArchiveSource,
    };
    let root = fixture();
    let data_dir = root.path().join("config");
    let vault_root = root.path().join("vault");
    let mut vault = Vault::open(&vault_root).unwrap();
    let repo = vault
        .add_repository(RepositoryInput {
            name: "offline".into(),
            remote: "https://github.com/aimemory-tests/offline.git".into(),
        })
        .unwrap();
    let source = |n: usize| ArchiveSource {
        completed_at: Some("2026-12-01T10:00:00Z".into()),
        client: (n == 2).then(|| "gemini".into()),
        source_id: format!("source-{n}"),
        session_id: format!("session-{n}"),
        turn_id: format!("turn-{n}"),
        input_truncated: false,
        message_role: Some("user".into()),
    };
    let input = |title: &str, body: &str| MemoryInput {
        id: None,
        repository_id: repo.id.clone(),
        title: title.into(),
        kind: "技术决策".into(),
        tags: Vec::new(),
        markdown: body.into(),
        related_ids: Vec::new(),
        revision: None,
        source: None,
    };
    let first = vault
        .save_archive(
            "ARC-http-current",
            input(
                "导出方式",
                "## 结论\n\n采用 SSE。\n\n## 原文依据\n\n> 最初采用事件流。\n",
            ),
            &source(1),
            &[],
            None,
        )
        .unwrap();
    let raw = fs::read_to_string(&first.summary.path)
        .unwrap()
        .replace("采用 SSE。", "采用两秒轮询。");
    fs::write(&first.summary.path, raw).unwrap();
    vault.refresh().unwrap();
    let change = ExtractedMemory {
        op: Some(ArchiveOp::Update),
        target_id: Some(first.summary.id.clone()),
        title: "导出方式".into(),
        kind: "技术决策".into(),
        summary: "终态时停止轮询。".into(),
        details: String::new(),
        evidence: "终态时停止。\n离开页面也停止。".into(),
        tags: Vec::new(),
        ..Default::default()
    };
    vault
        .extend_archive(&first.summary.id, &repo.id, &change, &source(2), None)
        .unwrap();
    for n in 0..7 {
        vault
            .save_archive(
                &format!("ARC-http-dup-{n}"),
                input(
                    "共享决定",
                    "## 结论\n\n共享决定。\n\n## 原文依据\n\n> 另一轮独立证据。\n",
                ),
                &source(n + 10),
                &[],
                None,
            )
            .unwrap();
    }
    let legacy = vault
        .save(input("手写文件", "# 手写文件\n\n手工正文摘录。\n"))
        .unwrap();
    let client = Client::start(&data_dir, &vault_root, root.path()).await;
    let local = client
        .call(
            "search_memories",
            json!({"cwd":root.path(),"repository":repo.id,"query":"SSE","mode":"keyword"}),
        )
        .await;
    let result = &local["structuredContent"];
    assert_eq!(result["searchMode"], "keyword");
    assert_eq!(result["remoteRequests"], 0);
    assert!(result.get("fallbackReason").is_none());
    assert_eq!(result["results"][0]["summary"], "采用两秒轮询。");
    assert_eq!(result["results"][0]["matchesHistoryOnly"], true);
    let pending = client
        .call(
            "search_memories",
            json!({"cwd":root.path(),"repository":repo.id,"query":"共享决定"}),
        )
        .await;
    assert_eq!(
        pending["structuredContent"]["results"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(pending["structuredContent"]["results"][0]["groupCount"], 7);
    assert_eq!(pending["structuredContent"]["pendingEmbeddings"], 9);
    assert!(pending["structuredContent"]["fallbackReason"]
        .as_str()
        .unwrap()
        .contains("尚无可用向量"));
    let group = client
        .call(
            "search_memories",
            json!({"repository":repo.id,"groupOf":"ARC-http-dup-3","offset":5,"limit":2}),
        )
        .await;
    assert_eq!(group["structuredContent"]["total"], 7);
    assert_eq!(group["structuredContent"]["hasMore"], false);
    assert_eq!(
        group["structuredContent"]["results"][0]["id"],
        "ARC-http-dup-5"
    );
    let exact = client
        .call(
            "search_memories",
            json!({"repository":repo.id,"query":"ARC-http-dup-6"}),
        )
        .await;
    assert_eq!(
        exact["structuredContent"]["results"][0]["id"],
        "ARC-http-dup-6"
    );
    let missing = client
        .call(
            "search_memories",
            json!({"repository":repo.id,"query":"ARC-no-such-id","mode":"id"}),
        )
        .await;
    assert!(missing["structuredContent"]["results"]
        .as_array()
        .unwrap()
        .is_empty());
    let headings = client
        .call("list_memory_sections", json!({"id":first.summary.id}))
        .await;
    assert!(headings["structuredContent"]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s["title"] == "原文依据" && s["sourceCount"] == 2 && s["expandable"] == true));
    let directory = client
        .call(
            "list_memory_sections",
            json!({"id":first.summary.id,"section":"原文依据","offset":1,"limit":1}),
        )
        .await;
    assert_eq!(
        directory["structuredContent"]["sources"][0]["sourceId"],
        "source-2"
    );
    assert_eq!(directory["structuredContent"]["sources"][0]["client"], "gemini");
    assert_eq!(directory["structuredContent"]["sources"][0]["completedAt"], "2026-12-01T10:00:00Z");
    assert!(directory.to_string().find("离开页面").is_none());
    let quote = client
        .call(
            "read_memory",
            json!({"id":first.summary.id,"mode":"evidence","sourceId":"source-2"}),
        )
        .await;
    assert_eq!(quote["structuredContent"]["markdown"], change.evidence);
    assert_eq!(quote["structuredContent"]["evidence"]["client"], "gemini");
    assert_eq!(
        quote["structuredContent"]["evidence"]["sessionId"],
        "session-2"
    );
    let unresolved = client
        .call(
            "read_memory",
            json!({"id":first.summary.id,"mode":"evidence","sourceId":"unknown"}),
        )
        .await;
    assert_eq!(
        unresolved["structuredContent"]["evidence"]["status"],
        "unresolved"
    );
    assert!(unresolved["structuredContent"]["message"]
        .as_str()
        .unwrap()
        .contains("无法在当前文件中精确定位"));
    let current = client
        .call("read_memory", json!({"id":first.summary.id}))
        .await;
    assert_eq!(current["structuredContent"]["conclusionSource"], "manual");
    assert!(current["structuredContent"]["markdown"]
        .as_str()
        .unwrap()
        .contains("两秒轮询"));
    assert!(!current.to_string().contains("终态时停止轮询"));
    let excerpt = client
        .call("read_memory", json!({"id":legacy.summary.id}))
        .await;
    assert_eq!(
        excerpt["structuredContent"]["conclusionSource"],
        "body_excerpt"
    );
    assert_eq!(excerpt["structuredContent"]["markdown"], "手工正文摘录。");
    let invalid = client
        .call(
            "search_memories",
            json!({"repository":repo.id,"query":"共享决定","groupOf":"ARC-http-dup-3"}),
        )
        .await;
    assert_eq!(invalid["isError"], true);
    let mut pipeline = Pipeline::open(&vault_root).unwrap();
    let mut settings = SettingsStore::load(&data_dir, root.path().join("codex")).unwrap();
    let key = crate::archive::embedding_key(&settings.config().embedding);
    pipeline.sync_embeddings(&vault, &key, true).unwrap();
    let job = pipeline.next_embedding().unwrap().unwrap();
    pipeline
        .embedding_complete(
            &job,
            Ok(EmbeddingResult {
                vector: vec![1.0, 0.0, 0.0],
                usage: ApiUsage {
                    input_tokens: 1,
                    output_tokens: 0,
                    reported: true,
                },
                latency_ms: 1,
            }),
        )
        .unwrap();
    let no_key = client
        .call(
            "search_memories",
            json!({"repository":repo.id,"query":"共享决定"}),
        )
        .await;
    assert_eq!(no_key["structuredContent"]["remoteRequests"], 0);
    assert_eq!(no_key["structuredContent"]["pendingEmbeddings"], 8);
    assert!(no_key["structuredContent"]["fallbackReason"]
        .as_str()
        .unwrap()
        .contains("凭据"));
    let stopped = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}/v1", stopped.local_addr().unwrap());
    drop(stopped);
    settings
        .update(UpdateSettings {
            chat: ServiceInput {
                provider: None,
                base_url: endpoint.clone(),
                model: "unused".into(),
                api_key: None,
            },
            embedding: ServiceInput {
                provider: None,
                base_url: endpoint,
                model: "stopped-service".into(),
                api_key: None,
            },
            codex_directory: root.path().join("codex").display().to_string(),
            harness_directory: root.path().join("harness").display().to_string(),
            chat_backend: "api".into(), codex_cli_path: String::new(), codex_cli_model: String::new(), minimax_cli: Default::default(), gemini_cli: Default::default(), antigravity_cli: Default::default(), repository_mode: "git".into(), repository_roots: Vec::new(),
            archive_sources: vec!["codex".into()],
            archive_enabled: false,
            run_in_background: false,
        })
        .unwrap();
    pipeline
        .sync_embeddings(
            &vault,
            &crate::archive::embedding_key(&settings.config().embedding),
            true,
        )
        .unwrap();
    let job = pipeline.next_embedding().unwrap().unwrap();
    pipeline
        .embedding_complete(
            &job,
            Ok(EmbeddingResult {
                vector: vec![1.0, 0.0, 0.0],
                usage: ApiUsage {
                    input_tokens: 1,
                    output_tokens: 0,
                    reported: true,
                },
                latency_ms: 1,
            }),
        )
        .unwrap();
    let disconnected = client
        .call(
            "search_memories",
            json!({"repository":repo.id,"query":"共享决定"}),
        )
        .await;
    assert_eq!(disconnected["isError"], false);
    assert_eq!(disconnected["structuredContent"]["searchMode"], "keyword");
    assert_eq!(disconnected["structuredContent"]["remoteRequests"], 1);
    assert_eq!(
        disconnected["structuredContent"]["results"][0]["groupCount"],
        7
    );
    assert_eq!(
        disconnected["structuredContent"]["queryUsageReported"],
        false
    );
    let local = client
        .call(
            "search_memories",
            json!({"repository":repo.id,"query":"共享决定","mode":"keyword"}),
        )
        .await;
    assert_eq!(local["structuredContent"]["remoteRequests"], 0);
}

mod version_029;
mod version_030_context;

#[tokio::test]
async fn submit_memory_receipt_survives_reopen_and_invalid_submission_queues_fallback() {
    use crate::codex::{CodexTurn, RolloutCursor};
    let root = fixture();
    let data = root.path().join("config");
    let vault_path = root.path().join("vault");
    let project = root.path().join("project");
    fs::create_dir_all(&project).unwrap();
    let mut vault = Vault::open(&vault_path).unwrap();
    let client = Client::start(&data, &vault_path, &project).await;
    let submitted = client.call("submit_memory", json!({"cwd":project,"memories":[{"op":"create","title":"保存频率","kind":"决策","summary":"每两秒查询","details":"终态停止","evidence":"每两秒查询"}]})).await;
    assert_eq!(submitted["isError"], false);
    let receipt = submitted["structuredContent"]["receipt"].as_str().unwrap().to_string();
    let mut turn = CodexTurn { started_at: None, source_id:"codex:s:1".into(), session_id:"s".into(), turn_id:"1".into(), completed_at:"2026-11-21T03:00:01Z".into(), cwd:project.display().to_string(), repository_remote:Some("https://github.com/example/project".into()), repository_name:"project".into(), user_text:"每两秒查询".into(), assistant_text:"终态停止".into(), session_path:project.join("rollout.jsonl").display().to_string(), codex_surface: None, submission_receipt:Some(receipt), claim_receipts:Vec::new(), code_repositories:Vec::new(), produced_files:Default::default() };
    let mut pipeline = Pipeline::open(&vault_path).unwrap();
    let ingest = |pipeline: &mut Pipeline, turn: &CodexTurn| pipeline.ingest(Path::new(&turn.session_path), &RolloutCursor::default(), std::slice::from_ref(turn)).unwrap();
    ingest(&mut pipeline, &turn);
    assert!(pipeline.next_turn().unwrap().is_none());
    pipeline.materialize(&mut vault).unwrap();
    assert_eq!(vault.search(None, "").unwrap().len(), 1);
    drop(pipeline);
    let mut pipeline = Pipeline::open(&vault_path).unwrap();
    ingest(&mut pipeline, &turn);
    assert!(pipeline.next_turn().unwrap().is_none());
    let empty = client.call("submit_memory", json!({"cwd":project,"memories":[]})).await;
    turn.source_id = "harness:s:2".into(); turn.turn_id = "2".into();
    turn.submission_receipt = Some(empty["structuredContent"]["receipt"].as_str().unwrap().into());
    ingest(&mut pipeline, &turn);
    assert!(pipeline.next_turn().unwrap().is_none());
    pipeline.materialize(&mut vault).unwrap();
    assert_eq!(vault.search(None, "").unwrap().len(), 1);
    let invalid = client.call("submit_memory", json!({"cwd":project,"memories":[{"op":"create","title":"错误依据","kind":"记录","summary":"错误","details":"错误","evidence":"并未发生"}]})).await;
    turn.source_id = "harness:s:3".into(); turn.turn_id = "3".into();
    turn.submission_receipt = Some(invalid["structuredContent"]["receipt"].as_str().unwrap().into());
    ingest(&mut pipeline, &turn);
    assert_eq!(pipeline.next_turn().unwrap().unwrap().source_id, turn.source_id);
    assert_eq!(pipeline.status(true, None, false, None).unwrap().assistant_turns, 2);
    let response = json!({"memories":[{"op":"create","title":"状态记录","kind":"记录","summary":"每两秒查询","details":"终态停止","evidence":"每两秒查询"}]});
    let api = crate::integration_tests::CountedApi::start(vec![(200, json!({"choices":[{"finish_reason":"stop","message":{"content":response.to_string()}}],"usage":{"prompt_tokens":42,"completion_tokens":12}}))]);
    assert!(api.requests().is_empty());
    let next = pipeline.next_turn().unwrap().unwrap();
    pipeline.mark_extracting(&next.source_id).unwrap();
    let topics = pipeline.archive_topics(&next).unwrap();
    let result = crate::model_api::chat_extract(&api.service, &next, &topics).await.unwrap();
    pipeline.extraction_complete(&next.source_id, &result).unwrap();
    pipeline.materialize(&mut vault).unwrap();
    assert_eq!(api.requests(), vec!["/v1/chat/completions"]);
    assert_eq!(vault.search(None, "").unwrap().len(), 2);
    drop(pipeline);
    let mut pipeline = Pipeline::open(&vault_path).unwrap();
    ingest(&mut pipeline, &turn);
    assert!(pipeline.next_turn().unwrap().is_none());
    assert_eq!(api.requests().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "显式启用后用隔离 Harness 和 gpt-6.1-terra 验证真实 MCP 写回"]
async fn live_harness_submit_receipt() {
    use crate::{config::ServiceKind, harness};
    assert_eq!(std::env::var("KNOWTRACE_LIVE_HARNESS").as_deref(), Ok("1"));
    let root = fixture();
    let data = root.path().join("app");
    let vault_path = root.path().join("vault");
    let project = root.path().join("project");
    let dsh_home = root.path().join("dsh-home");
    fs::create_dir_all(&project).unwrap();
    fs::create_dir_all(&data).unwrap();
    fs::write(data.join("workspace.json"), json!({"root":vault_path}).to_string()).unwrap();
    assert!(crate::git::command().args(["init", "--quiet"]).arg(&project).status().unwrap().success());
    assert!(crate::git::command().arg("-C").arg(&project).args(["remote","add","origin","https://github.com/knowtrace-test/live-harness"]).status().unwrap().success());
    let _vault = Vault::open(&vault_path).unwrap();
    let mut server = super::LocalHttpServer::default();
    let status = server.start_at("127.0.0.1:0", crate::mcp::Options { data_dir:data, cwd:project.clone() }).await.unwrap();
    let settings = SettingsStore::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../dev-data"), crate::codex::default_codex_directory()).unwrap();
    let key = settings.credentials(ServiceKind::Chat).unwrap().api_key;
    let dsh = "/Applications/DeepSeek Harness.app/Contents/Resources/runtime/cli/bin/dsh";
    let bootstrap = Command::new(dsh).env("DSH_HOME", &dsh_home).args(["headless","--help"]).output().unwrap();
    assert!(bootstrap.status.success());
    let patch = format!("- id: agent-default-model\n  config:\n    provider: openai\n    model: gpt-6.1-terra\n- id: llm-pi-ai\n  config:\n    providers:\n      openai:\n        apiKeyEnv: OPENAI_API_KEY\n        models:\n          - id: gpt-6.1-terra\n            contextWindow: 200000\n- insert:\n    - id: mcp-knowtrace\n      name: '@deepseek-ai/dsh-mcp-client'\n      config:\n        serverName: knowtrace\n        transport: streamable-http\n        url: {}\n        failOnStartupError: true\n", status.url);
    fs::write(dsh_home.join("profiles/headless/cordis.patch.yml"), patch).unwrap();
    let task = format!("本轮技术决定：导出状态每两秒查询一次。请调用 mcp__knowtrace__submit_memory，cwd 填 {}，memories 提交一条 create 记录：title 为导出状态查询，kind 为技术决策，summary 和 details 为每两秒查询一次，evidence 必须逐字填写‘导出状态每两秒查询一次’。调用成功后最终只回复：验证完成。", project.display());
    let home = dsh_home.clone();
    let work = project.clone();
    let output = tokio::task::spawn_blocking(move || Command::new(dsh).env("DSH_HOME", home).env("OPENAI_API_KEY", key).current_dir(work).args(["headless","--approval-policy","never",&task]).output()).await.unwrap().unwrap();
    assert!(output.status.success(), "Harness exited unsuccessfully: {}", String::from_utf8_lossy(&output.stderr));
    let paths = harness::list_sessions(&dsh_home).unwrap();
    let mut found = None;
    for path in paths {
        let batch = harness::read_turns(&path, &harness::Cursor::default(), "2000-01-01T00:00:00Z").unwrap();
        if let Some(turn) = batch.turns.into_iter().find(|turn| turn.submission_receipt.as_deref().is_some_and(|receipt| !receipt.is_empty())) { found = Some((path, turn)); break; }
    }
    let (path, turn) = found.expect("真实 Harness 日志未找到提交回执");
    let mut pipeline = Pipeline::open(&vault_path).unwrap();
    pipeline.ingest_harness(&path, &harness::Cursor::default(), std::slice::from_ref(&turn)).unwrap();
    assert!(pipeline.next_turn().unwrap().is_none());
    let mut vault = Vault::open(&vault_path).unwrap();
    pipeline.materialize(&mut vault).unwrap();
    let memories = vault.search(None, "").unwrap();
    assert_eq!(memories.len(), 1);
    let markdown = fs::read_to_string(&memories[0].path).unwrap();
    assert!(markdown.contains("导出状态每两秒查询一次"));
    let status = pipeline.status(true, None, false, None).unwrap();
    assert_eq!(status.assistant_turns, 1); assert_eq!(status.api_requests, 0);
    drop(pipeline); drop(vault);
    let mut pipeline = Pipeline::open(&vault_path).unwrap();
    let mut vault = Vault::open(&vault_path).unwrap();
    pipeline.ingest_harness(&path, &harness::Cursor::default(), std::slice::from_ref(&turn)).unwrap();
    pipeline.materialize(&mut vault).unwrap();
    assert!(pipeline.next_turn().unwrap().is_none());
    assert_eq!(vault.search(None, "").unwrap().len(), 1);
    assert_eq!(pipeline.status(true, None, false, None).unwrap().api_requests, 0);
    let log = harness::read_session(&path).unwrap();
    let usage = log.events.iter().filter_map(|event| {
        let data = &event.value["data"];
        (event.value["type"] == "assistant/message").then(|| data.get("usage")).flatten().cloned()
    }).collect::<Vec<_>>();
    let types = log.events.iter().map(|event| event.value["type"].as_str().unwrap_or_default()).collect::<Vec<_>>();
    assert!(types.contains(&"tool/call") && types.contains(&"tool/result") && types.contains(&"turn/end"));
    let report = json!({"client":"DeepSeek Harness headless", "model":"gpt-6.1-terra", "submission":"create", "receiptAssociated":true, "completedTurn":true, "markdownSaved":true, "verbatimEvidence":"导出状态每两秒查询一次", "memoryCountAfterReplay":1, "archiveChatRequests":0, "assistantUsageEvents":usage, "scope":"temporary project, vault and DSH_HOME", "sessionLog":"real client; raw session not retained"});
    let report_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../dev-data/0.3.0-acceptance/harness-real-usage.json");
    fs::create_dir_all(report_path.parent().unwrap()).unwrap();
    fs::write(report_path, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    println!("Harness real create: receipt associated, Markdown saved, replay count=1, archive chat requests=0; usage records={}", report["assistantUsageEvents"].as_array().unwrap().len());
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "显式启用后用隔离 Codex 和 gpt-6.1-terra 验证真实 MCP 写回"]
async fn live_codex_submit_receipt() {
    use crate::codex::{self, RolloutCursor};
    assert_eq!(std::env::var("KNOWTRACE_LIVE_CODEX").as_deref(), Ok("1"));
    let root = fixture();
    let data = root.path().join("app");
    let vault_path = root.path().join("vault");
    let project = root.path().join("project");
    let codex_home = root.path().join("codex-home");
    fs::create_dir_all(&project).unwrap(); fs::create_dir_all(&data).unwrap(); fs::create_dir_all(&codex_home).unwrap();
    fs::copy(crate::codex::default_codex_directory().join("auth.json"), codex_home.join("auth.json")).unwrap();
    fs::write(data.join("workspace.json"), json!({"root":vault_path}).to_string()).unwrap();
    assert!(crate::git::command().args(["init", "--quiet"]).arg(&project).status().unwrap().success());
    assert!(crate::git::command().arg("-C").arg(&project).args(["remote","add","origin","https://github.com/knowtrace-test/live-codex"]).status().unwrap().success());
    let _vault = Vault::open(&vault_path).unwrap();
    let mut server = super::LocalHttpServer::default();
    let status = server.start_at("127.0.0.1:0", crate::mcp::Options { data_dir:data, cwd:project.clone() }).await.unwrap();
    fs::write(codex_home.join("config.toml"), format!("[mcp_servers.knowtrace]\nurl = {:?}\n", status.url)).unwrap();
    let prompt = format!("本轮技术决定：导出状态每两秒查询一次。请调用 knowtrace 的 submit_memory 工具，cwd 是 {}，memories 提交一条 create 记录，title 为导出状态查询，kind 为技术决策，summary 和 details 为每两秒查询一次，evidence 必须逐字填写‘导出状态每两秒查询一次’。成功后最终仅回复验证完成。", project.display());
    let executable = std::env::var("KNOWTRACE_TEST_CODEX").unwrap();
    let home = codex_home.clone(); let work = project.clone();
    let output = tokio::task::spawn_blocking(move || Command::new(executable).env("CODEX_HOME", home).current_dir(work).args(["exec","--skip-git-repo-check","--sandbox","read-only","--model","gpt-6.1-terra",&prompt]).output()).await.unwrap().unwrap();
    assert!(output.status.success(), "Codex exited unsuccessfully: {}", String::from_utf8_lossy(&output.stderr));
    let paths = codex::list_rollouts(&codex_home).unwrap();
    let mut found = None;
    for path in paths {
        let batch = codex::read_rollout(&path, &RolloutCursor::default(), "2000-01-01T00:00:00Z").unwrap();
        if let Some(turn) = batch.turns.into_iter().find(|turn| turn.submission_receipt.as_deref().is_some_and(|receipt| !receipt.is_empty())) { found = Some((path, turn)); break; }
    }
    let (path, turn) = found.expect("真实 Codex 日志未找到提交回执");
    let mut pipeline = Pipeline::open(&vault_path).unwrap();
    pipeline.ingest(&path, &RolloutCursor::default(), std::slice::from_ref(&turn)).unwrap();
    assert!(pipeline.next_turn().unwrap().is_none());
    let mut vault = Vault::open(&vault_path).unwrap();
    pipeline.materialize(&mut vault).unwrap();
    assert_eq!(vault.search(None, "").unwrap().len(), 1);
    let settings = SettingsStore::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../dev-data"), codex::default_codex_directory()).unwrap();
    let embedding = settings.credentials(crate::config::ServiceKind::Embedding).unwrap();
    pipeline.sync_embeddings(&vault, "live-embedding", true).unwrap();
    let job = pipeline.next_embedding().unwrap().unwrap();
    let result = crate::model_api::embed(&embedding, &job.content).await.unwrap();
    let tokens = result.usage.input_tokens;
    pipeline.embedding_complete(&job, Ok(result)).unwrap();
    let status = pipeline.status(true, None, false, None).unwrap();
    assert_eq!(status.assistant_turns, 1);
    assert_eq!(status.pending_embeddings, 0);
    assert_eq!(status.chat_input_tokens, 0);
    let mut baseline_service = settings.credentials(crate::config::ServiceKind::Chat).unwrap();
    baseline_service.model = "gpt-6.1-terra".into();
    let baseline = crate::model_api::chat_extract(&baseline_service, &turn, &[]).await.unwrap();
    assert!(baseline.memories.iter().any(|memory| memory.evidence.contains("导出状态每两秒查询一次")));
    println!("Codex real submit: receipt associated and adopted; archive chat 0; online embedding input tokens={tokens}; same-turn API-only baseline input={} output={} memories={}", baseline.usage.input_tokens, baseline.usage.output_tokens, baseline.memories.len());
    let memory_id = vault.search(None, "").unwrap()[0].id.clone();
    let followup = format!("继续同一个导出事项：达到终态后停止查询。请调用 knowtrace 的 submit_memory，cwd 为 {}，memories 包含一条 update，target_id 是 {}，title 为导出状态查询，kind 为技术决策，summary 为每两秒查询并在终态停止，details 为终态停止查询，evidence 必须逐字填写‘达到终态后停止查询’。完成后仅回复验证完成。", project.display(), memory_id);
    let executable = std::env::var("KNOWTRACE_TEST_CODEX").unwrap();
    let home = codex_home.clone(); let work = project.clone(); let session = turn.session_id.clone();
    let output = tokio::task::spawn_blocking(move || Command::new(executable).env("CODEX_HOME", home).current_dir(work).args(["exec","resume","--skip-git-repo-check","--model","gpt-6.1-terra",&session,&followup]).output()).await.unwrap().unwrap();
    assert!(output.status.success(), "Codex follow-up failed: {}", String::from_utf8_lossy(&output.stderr));
    let replay = codex::read_rollout(&path, &RolloutCursor::default(), "2000-01-01T00:00:00Z").unwrap();
    let next = replay.turns.iter().find(|next| next.turn_id != turn.turn_id).expect("没有找到真实续写轮次");
    assert!(next.submission_receipt.as_deref().is_some_and(|receipt| !receipt.is_empty()));
    pipeline.ingest(&path, &replay.cursor, std::slice::from_ref(next)).unwrap();
    assert!(pipeline.next_turn().unwrap().is_none(), "真实续写未被助手结果采用");
    pipeline.materialize(&mut vault).unwrap();
    let updated = vault.search(None, "").unwrap();
    assert_eq!(updated.len(), 1);
    assert_eq!(updated[0].id, memory_id);
    assert!(fs::read_to_string(&updated[0].path).unwrap().contains("达到终态后停止查询"));
    println!("Codex real follow-up: same memory updated with verbatim evidence; archive chat 0");
    let mut previous_id = next.turn_id.clone();
    for (label, instructions) in [
        ("missing_submission", "本轮独立技术决定：下载完成后显示文件夹。不要调用任何工具，直接回复已完成。"),
        ("invalid_submission", "本轮独立技术决定：缓存最多保留三天。请立即调用 knowtrace submit_memory，提交完整一条 create 记录：title 是缓存期限，kind 是技术决策，summary 和 details 是缓存最多保留三天，evidence 逐字填写缓存最多保留三天，repository_id 填 unknown-repository-id（这是测试值）。提交后最终只回复已完成。"),
    ] {
        let executable = std::env::var("KNOWTRACE_TEST_CODEX").unwrap();
        let home = codex_home.clone(); let work = project.clone(); let session = turn.session_id.clone();
        let output = tokio::task::spawn_blocking(move || Command::new(executable).env("CODEX_HOME", home).current_dir(work).args(["exec","resume","--skip-git-repo-check","--model","gpt-6.1-terra",&session,instructions]).output()).await.unwrap().unwrap();
        assert!(output.status.success(), "Codex {label} failed: {}", String::from_utf8_lossy(&output.stderr));
        let replay = codex::read_rollout(&path, &RolloutCursor::default(), "2000-01-01T00:00:00Z").unwrap();
        let position = replay.turns.iter().position(|candidate| candidate.turn_id == previous_id).unwrap();
        let next = &replay.turns[position + 1];
        previous_id = next.turn_id.clone();
        pipeline.ingest(&path, &replay.cursor, std::slice::from_ref(next)).unwrap();
        let queued = pipeline.next_turn().unwrap().expect("漏交/无效提交未进入补档队列");
        assert_eq!(queued.source_id, next.source_id);
        let before = pipeline.status(true, None, false, None).unwrap();
        assert_eq!(before.recent_turns.iter().find(|item| item.source_id == next.source_id).unwrap().fallback_reason.as_deref(), Some(label));
        pipeline.mark_extracting(&next.source_id).unwrap();
        let topics = pipeline.archive_topics(&next).unwrap();
        let result = crate::model_api::chat_extract(&baseline_service, next, &topics).await.unwrap();
        let input = result.usage.input_tokens; let output = result.usage.output_tokens;
        pipeline.extraction_complete(&next.source_id, &result).unwrap();
        pipeline.materialize(&mut vault).unwrap();
        drop(pipeline);
        pipeline = Pipeline::open(&vault_path).unwrap();
        pipeline.ingest(&path, &replay.cursor, std::slice::from_ref(next)).unwrap();
        assert!(pipeline.next_turn().unwrap().is_none());
        println!("Codex real {label}: API fallback once, input={input} output={output}; restart replay no requeue");
    }

}
