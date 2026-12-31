use super::*;
use crate::storage::ProjectInput;

#[tokio::test]
async fn project_scope_uses_both_bases_and_one_page_budget() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("vault");
    let mut vault = Vault::open(&root).unwrap();
    let mut projects = Vec::new();
    for name in ["dev", "review", "plain"] {
        let path = temp.path().join(name);
        fs::create_dir_all(path.join("src")).unwrap();
        let git = name != "plain";
        if git {
            for args in [
                vec!["init", "-q"],
                vec!["remote", "add", "origin", "https://example.org/org/app.git"],
            ] {
                assert!(Command::new("git")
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
                    default_basis: if name == "dev" { "git" } else { "folder" }.into(),
                })
                .unwrap(),
        );
    }
    for (id, marker) in [
        (projects[0].git_id.as_ref().unwrap(), "shared"),
        (projects[0].folder_id.as_ref().unwrap(), "dev"),
        (projects[1].folder_id.as_ref().unwrap(), "review"),
        (projects[2].folder_id.as_ref().unwrap(), "plain"),
    ] {
        for i in 0..4 {
            vault.save(MemoryInput {id:None,repository_id:id.clone(),title:format!("集成验收 {marker} {i}"),kind:"决策".into(),tags:vec![],
            markdown:format!("## 结论\n\n集成验收 {marker} {i}。\n\n## 详细说明\n\n{marker} {i}\n\n## 原文依据\n\n> 来源 {i}。\n"),related_ids:vec![],revision:None,source:None}).unwrap();
        }
        let ids = vault
            .search(Some(id), "")
            .unwrap()
            .into_iter()
            .map(|m| m.id)
            .collect();
        vault
            .save_topic(crate::storage::TopicInput {
                id: None,
                repository_id: id.clone(),
                title: format!("集成验收 {marker}"),
                content: "验收".into(),
                memory_ids: ids,
                revision: None,
            })
            .unwrap();
    }
    let legacy = vault
        .add_repository(RepositoryInput {
            name: "legacy".into(),
            remote: "https://example.org/old/legacy.git".into(),
        })
        .unwrap();
    let legacy_memory = vault
        .save(MemoryInput {
            id: None,
            repository_id: legacy.id.clone(),
            title: "旧库专用".into(),
            kind: "决策".into(),
            tags: vec![],
            markdown: "## 结论\n\n旧库专用".into(),
            related_ids: vec![],
            revision: None,
            source: None,
        })
        .unwrap();
    let client = Client::start(&temp.path().join("app"), &root, temp.path()).await;
    let query = client
        .call(
            "search_memories",
            json!({"cwd":temp.path(),"query":"旧库专用","mode":"keyword","repository":legacy.id}),
        )
        .await;
    assert_eq!(
        query["structuredContent"]["results"][0]["id"],
        legacy_memory.summary.id
    );
    let tasks = client
        .call("list_project_tasks", json!({"cwd":temp.path()}))
        .await;
    assert_eq!(tasks["isError"], false);
    assert_eq!(tasks["structuredContent"]["tasks"],json!([]));
    for (p, name) in projects.iter().zip(["dev", "review", "plain"]) {
        let cwd = Path::new(&p.root).join("src");
        let search = client
            .call(
                "search_memories",
                json!({"cwd":cwd,"query":"集成验收","mode":"keyword","compactContext":true}),
            )
            .await;
        let out = &search["structuredContent"];
        assert_eq!(out["projectId"], p.id, "{search}");
        assert_eq!(out["total"], if name == "plain" { 4 } else { 8 });
        assert_eq!(out["hasMore"], name != "plain");
        assert_eq!(
            out["results"].as_array().unwrap().len(),
            if name == "plain" { 4 } else { 5 }
        );
        assert!(!out["context"]["text"]
            .as_str()
            .unwrap()
            .contains(if name == "dev" { "review" } else { "dev" }));
        let topics = out["topics"].as_array().unwrap();
        assert_eq!(topics.len(), if name == "plain" { 1 } else { 2 });
        assert!(topics
            .iter()
            .all(|t| p.contains(t["repositoryId"].as_str().unwrap())));
        for item in out["results"].as_array().unwrap() {
            let original = client
                .call("read_memory", json!({"id":item["id"],"mode":"evidence"}))
                .await;
            assert_eq!(original["isError"], false, "{original}");
            let saved = vault.read(item["id"].as_str().unwrap()).unwrap();
            assert!(p.contains(&saved.summary.repository_id));
        }
        let mut ids = std::collections::BTreeSet::new();
        let mut sources = std::collections::BTreeSet::new();
        for offset in (0..8).step_by(2) {
            let page=client.call("search_memories",json!({"cwd":cwd,"query":"集成验收","mode":"keyword","offset":offset,"limit":2})).await;
            for hit in page["structuredContent"]["results"].as_array().unwrap() {
                assert!(ids.insert(hit["id"].as_str().unwrap().to_string()));
                let id = hit["repositoryId"].as_str().unwrap();
                assert!(p.contains(id));
                sources.insert(id.to_string());
            }
        }
        assert_eq!(ids.len(), if name == "plain" { 4 } else { 8 });
        assert_eq!(sources.len(), if name == "plain" { 1 } else { 2 });
        let only = client
            .call(
                "search_memories",
                json!({"cwd":cwd,"query":"集成验收","mode":"keyword","repository":p.folder_id}),
            )
            .await;
        assert_eq!(
            only["structuredContent"]["results"]
                .as_array()
                .unwrap()
                .len(),
            4
        );
    }
}
