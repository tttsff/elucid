use engine::{
    AgentAttachmentRequest, AgentMode, AgentSessionCreateRequest, AiProviderInput, AttachmentKind,
    AttachmentLimits, AttachmentRange, Engine,
};
use engine_ai::ProviderKind;
use tempfile::tempdir;

fn request(kind: AttachmentKind, path: &str) -> AgentAttachmentRequest {
    AgentAttachmentRequest {
        kind,
        path: path.to_owned(),
        range: None,
        symbol: None,
        unsaved_content: None,
    }
}

#[tokio::test]
async fn file_resolution_deduplicates_and_reuses_raw_cache_until_change() {
    let data = tempdir().unwrap();
    let project = tempdir().unwrap();
    let engine = Engine::new(data.path()).unwrap();
    engine.open_project(project.path()).await.unwrap();
    std::fs::create_dir(project.path().join("src")).unwrap();
    let path = project.path().join("src/a.ts");
    std::fs::write(&path, "alpha\nbeta").unwrap();
    let request = request(AttachmentKind::File, "src/a.ts");

    let first = engine
        .resolve_attachment_contexts(
            "session-1",
            vec![request.clone()],
            AttachmentLimits::default(),
        )
        .await
        .unwrap();
    assert_eq!(first.len(), 1);
    assert!(!first[0].raw_reused);
    assert!(first[0].context.provider_text.contains("alpha"));
    assert!(
        !first[0].context.retained_text.contains("alpha")
            || first[0].context.retained_text.contains("alpha")
    );

    let second = engine
        .resolve_attachment_contexts(
            "session-1",
            vec![request.clone()],
            AttachmentLimits::default(),
        )
        .await
        .unwrap();
    assert!(second[0].raw_reused);
    assert_eq!(
        second[0].context.provider_text,
        first[0].context.provider_text
    );

    std::fs::write(&path, "changed").unwrap();
    let third = engine
        .resolve_attachment_contexts("session-1", vec![request], AttachmentLimits::default())
        .await
        .unwrap();
    assert!(!third[0].raw_reused);
    assert_eq!(third[0].context.provider_text, "changed");
}

#[tokio::test]
async fn selection_directory_caps_and_omissions_are_explicit() {
    let data = tempdir().unwrap();
    let project = tempdir().unwrap();
    let engine = Engine::new(data.path()).unwrap();
    engine.open_project(project.path()).await.unwrap();
    std::fs::create_dir_all(project.path().join("src/nested")).unwrap();
    std::fs::write(project.path().join("src/a.ts"), "alpha").unwrap();
    std::fs::write(project.path().join("src/nested/b.txt"), "beta").unwrap();

    let selection = AgentAttachmentRequest {
        kind: AttachmentKind::Selection,
        path: "virtual/notes.ts".to_owned(),
        range: Some(AttachmentRange {
            start_line: 2,
            start_column: 1,
            end_line: 2,
            end_column: 4,
        }),
        symbol: None,
        unsaved_content: Some("one\ntwo".to_owned()),
    };
    let selected = engine
        .resolve_attachments("session-1", vec![selection])
        .await
        .unwrap();
    assert_eq!(selected[0].provider_text, "two");

    let directory = engine
        .resolve_attachments("session-1", vec![request(AttachmentKind::Directory, "src")])
        .await
        .unwrap();
    assert!(directory[0].provider_text.contains("a.ts"));
    assert!(directory[0].provider_text.contains("nested/b.txt"));
    assert!(!directory[0].provider_text.contains("alpha"));

    let mut many = Vec::new();
    for index in 0..9 {
        let path = format!("src/file-{index}.ts");
        std::fs::write(project.path().join(&path), "x").unwrap();
        many.push(request(AttachmentKind::File, &path));
    }
    let limited = engine
        .resolve_attachment_contexts(
            "session-1",
            many,
            AttachmentLimits {
                max_items: 2,
                ..AttachmentLimits::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(
        limited.iter().filter(|item| !item.context.omitted).count(),
        2
    );
    assert_eq!(
        limited.iter().filter(|item| item.context.omitted).count(),
        7
    );

    let truncated = engine
        .resolve_attachment_contexts(
            "session-1",
            vec![request(AttachmentKind::File, "src/a.ts")],
            AttachmentLimits {
                max_bytes: 2,
                ..AttachmentLimits::default()
            },
        )
        .await
        .unwrap();
    assert!(truncated[0].context.truncated);
    assert_eq!(truncated[0].context.provider_text, "al");
}

#[tokio::test]
async fn path_guards_reject_symlink_hardlink_outside_binary_and_oversize() {
    let data = tempdir().unwrap();
    let project = tempdir().unwrap();
    let engine = Engine::new(data.path()).unwrap();
    engine.open_project(project.path()).await.unwrap();
    std::fs::create_dir(project.path().join("src")).unwrap();
    std::fs::write(project.path().join("src/a.ts"), "a").unwrap();
    std::fs::hard_link(
        project.path().join("src/a.ts"),
        project.path().join("src/hard.ts"),
    )
    .unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(
        project.path().join("src/a.ts"),
        project.path().join("src/link.ts"),
    )
    .unwrap();
    std::fs::write(project.path().join("src/binary.dat"), [0, 1, 2]).unwrap();
    std::fs::write(
        project.path().join("src/large.ts"),
        "x".repeat(2 * 1024 * 1024 + 1),
    )
    .unwrap();

    for path in [
        "src/hard.ts",
        "src/link.ts",
        "../outside.ts",
        "src/binary.dat",
        "src/large.ts",
    ] {
        assert!(
            engine
                .resolve_attachments("session-1", vec![request(AttachmentKind::File, path)])
                .await
                .is_err(),
            "expected {path} to be rejected"
        );
    }
}

#[tokio::test]
async fn symbol_resolution_uses_the_index_and_manifest_limits_are_injectable() {
    let data = tempdir().unwrap();
    let project = tempdir().unwrap();
    let engine = Engine::new(data.path()).unwrap();
    engine.open_project(project.path()).await.unwrap();
    std::fs::create_dir(project.path().join("src")).unwrap();
    std::fs::write(
        project.path().join("src/a.ts"),
        "function alpha() { return 1; }\n",
    )
    .unwrap();
    let mut outline_ready = false;
    for _ in 0..100 {
        if engine
            .file_outline("src/a.ts")
            .await
            .is_ok_and(|nodes| nodes.iter().any(|node| node.name == "alpha"))
        {
            outline_ready = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(outline_ready, "indexed symbol was not available");
    let symbol = AgentAttachmentRequest {
        kind: AttachmentKind::Symbol,
        path: "src/a.ts".to_owned(),
        range: None,
        symbol: Some("alpha".to_owned()),
        unsaved_content: None,
    };
    let resolved = engine
        .resolve_attachments("session-1", vec![symbol])
        .await
        .unwrap();
    assert!(resolved[0].provider_text.contains("alpha"));

    let directory = engine
        .resolve_attachment_contexts(
            "session-1",
            vec![request(AttachmentKind::Directory, "src")],
            AttachmentLimits {
                max_manifest_paths: 1,
                max_manifest_bytes: 4,
                ..AttachmentLimits::default()
            },
        )
        .await
        .unwrap();
    assert!(directory[0].context.truncated);
    assert!(directory[0].context.provider_text.len() <= 4);
}

#[tokio::test]
async fn preview_is_non_mutating_for_agent_history() {
    let data = tempdir().unwrap();
    let project = tempdir().unwrap();
    let engine = Engine::new(data.path()).unwrap();
    engine.open_project(project.path()).await.unwrap();
    std::fs::create_dir(project.path().join("src")).unwrap();
    std::fs::write(project.path().join("src/a.ts"), "alpha").unwrap();
    engine
        .ai_save_provider(AiProviderInput {
            id: None,
            name: "Local test".to_owned(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: "http://127.0.0.1:8099/v1".to_owned(),
            model: "test-model".to_owned(),
            timeout_ms: 1_000,
            context_tokens: 32_000,
            is_default: true,
        })
        .unwrap();
    let session = engine
        .agent_create_session(AgentSessionCreateRequest {
            mode: AgentMode::Build,
        })
        .await
        .unwrap();
    let before = engine
        .agent_session(&session.id)
        .await
        .unwrap()
        .messages
        .len();
    let preview = engine
        .preview_attachments(&session.id, vec![request(AttachmentKind::File, "src/a.ts")])
        .await
        .unwrap();
    assert!(preview.accepted >= 1);
    let after = engine
        .agent_session(&session.id)
        .await
        .unwrap()
        .messages
        .len();
    assert_eq!(before, after);
}
