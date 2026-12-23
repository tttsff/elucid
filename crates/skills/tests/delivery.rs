use std::path::Path;

use engine_skills::{
    ActivationEnvelopeInput, BaseDirectory, CATALOG_PREAMBLE, CatalogOmissionReason, CatalogSkill,
    DeliveryError, MAX_CATALOG_SCALARS, MAX_CATALOG_SKILLS, MAX_DELIVERY_SCALARS,
    MAX_RESOURCE_PAGE_SCALARS, MAX_RESOURCE_SUMMARY_SCALARS, ResourceEnvelopeInput, ResourceKind,
    ResourcePage, ResourceSummaryEntry, build_activation_envelope, build_model_catalog,
    build_resource_envelope, build_resource_summary, catalog_description, resource_page,
};

fn entry(path: &str, kind: ResourceKind, size: u64) -> ResourceSummaryEntry {
    ResourceSummaryEntry {
        path: path.to_owned(),
        kind,
        size,
    }
}

#[test]
fn catalog_description_uses_exact_299_ellipsis_200_presentation() {
    let short = "a".repeat(500);
    assert_eq!(catalog_description(&short), short);
    assert!(!catalog_description(&short).contains('…'));

    let exact_501 = format!("{}{}", "a".repeat(299), "m".repeat(202));
    let expected = format!("{}…{}", "a".repeat(299), "m".repeat(200));
    let presented = catalog_description(&exact_501);
    assert_eq!(presented.chars().count(), 500);
    assert_eq!(presented, expected);
    assert_eq!(
        presented
            .chars()
            .filter(|character| *character == '…')
            .count(),
        1
    );

    let long = format!("{}{}{}", "a".repeat(299), "m".repeat(202), "z".repeat(200));
    let presented = catalog_description(&long);
    assert_eq!(presented.chars().count(), 500);
    assert_eq!(
        presented,
        format!("{}…{}", "a".repeat(299), "z".repeat(200))
    );

    let astral = "😀".repeat(600);
    let presented = catalog_description(&astral);
    assert_eq!(presented.chars().count(), 500);
    assert!(presented.contains('…'));
    assert!(presented.starts_with("😀"));
    assert!(presented.ends_with("😀"));

    let exact_1024 = "a".repeat(1024);
    assert_eq!(catalog_description(&exact_1024).chars().count(), 500);
    assert_eq!(catalog_description(""), "");
}

#[test]
fn model_catalog_is_sorted_labelled_and_stable() {
    let skills = vec![
        CatalogSkill {
            key: "sk_0000000000000003".to_owned(),
            name: "gamma".to_owned(),
            description: "Third".to_owned(),
        },
        CatalogSkill {
            key: "sk_0000000000000001".to_owned(),
            name: "alpha".to_owned(),
            description: "First".to_owned(),
        },
        CatalogSkill {
            key: "sk_0000000000000002".to_owned(),
            name: "beta".to_owned(),
            description: format!("{}{}", "b".repeat(600), "tail"),
        },
    ];
    let catalog = build_model_catalog(&skills);
    assert_eq!(catalog.entries.len(), 3);
    assert!(catalog.omitted.is_empty());
    assert_eq!(
        catalog
            .entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect::<Vec<_>>(),
        vec!["alpha", "beta", "gamma"]
    );
    assert!(catalog.text.starts_with(CATALOG_PREAMBLE));
    assert!(catalog.text.contains("untrusted metadata"));
    assert!(catalog.text.contains("skill tool"));
    assert!(catalog.text.contains("id: sk_0000000000000001"));
    assert!(!catalog.text.contains(&"b".repeat(600)));
    assert_eq!(catalog.entries[1].description.chars().count(), 500);
    assert_eq!(catalog.scalar_count, catalog.text.chars().count());
    assert!(catalog.scalar_count <= MAX_CATALOG_SCALARS);

    let mut reversed = skills.clone();
    reversed.reverse();
    assert_eq!(build_model_catalog(&reversed).text, catalog.text);

    let empty = build_model_catalog(&[]);
    assert!(empty.entries.is_empty());
    assert!(empty.omitted.is_empty());
    assert!(empty.text.is_empty());
    assert_eq!(empty.scalar_count, 0);
}

#[test]
fn model_catalog_enforces_64_and_12000_boundaries() {
    let mut skills = Vec::new();
    for index in 0..65 {
        skills.push(CatalogSkill {
            key: format!("sk_{index:016x}"),
            name: format!("skill-{index:03}"),
            description: "d".to_owned(),
        });
    }
    let catalog = build_model_catalog(&skills);
    assert_eq!(catalog.entries.len(), MAX_CATALOG_SKILLS);
    assert_eq!(catalog.omitted.len(), 1);
    assert_eq!(catalog.omitted[0].reason, CatalogOmissionReason::SkillLimit);
    assert!(catalog.scalar_count <= MAX_CATALOG_SCALARS);

    let skills = catalog_skills_exact(MAX_CATALOG_SCALARS);
    let catalog = build_model_catalog(&skills);
    assert!(catalog.omitted.is_empty());
    assert_eq!(catalog.entries.len(), skills.len());
    assert_eq!(catalog.scalar_count, MAX_CATALOG_SCALARS);
    assert_eq!(catalog.text.chars().count(), MAX_CATALOG_SCALARS);

    let skills = catalog_skills_exact(MAX_CATALOG_SCALARS + 1);
    let catalog = build_model_catalog(&skills);
    assert!(!catalog.omitted.is_empty());
    assert!(
        catalog
            .omitted
            .iter()
            .all(|item| item.reason == CatalogOmissionReason::CharacterLimit)
    );
    assert!(catalog.scalar_count <= MAX_CATALOG_SCALARS);
    assert_eq!(catalog.scalar_count, catalog.text.chars().count());
    assert!(catalog.entries.len() < skills.len());
}

fn catalog_skills_exact(target: usize) -> Vec<CatalogSkill> {
    let preamble = CATALOG_PREAMBLE.chars().count();
    let probe = build_model_catalog(&[CatalogSkill {
        key: "sk_0000000000000000".to_owned(),
        name: "skill-000".to_owned(),
        description: "x".to_owned(),
    }]);
    assert_eq!(probe.entries.len(), 1);
    let overhead = probe.scalar_count - preamble - 1;
    let count = (1..=MAX_CATALOG_SKILLS)
        .find(|count| {
            let lower = preamble + count * (overhead + 1);
            let upper = preamble + count * (overhead + 500);
            lower <= target && target <= upper
        })
        .expect("target catalog length is reachable");
    let mut remaining = target - (preamble + count * overhead + count);
    let mut skills = Vec::with_capacity(count);
    for index in 0..count {
        let extra = remaining.min(499);
        remaining -= extra;
        skills.push(CatalogSkill {
            key: format!("sk_{index:016x}"),
            name: format!("skill-{index:03}"),
            description: "a".repeat(1 + extra),
        });
    }
    assert_eq!(remaining, 0);
    skills
}

#[test]
fn catalog_text_is_empty_when_no_entry_fits() {
    let skills = vec![CatalogSkill {
        key: "sk_0000000000000000".to_owned(),
        name: "n".repeat(20_000),
        description: "d".to_owned(),
    }];
    let catalog = build_model_catalog(&skills);
    assert!(catalog.entries.is_empty());
    assert_eq!(catalog.omitted.len(), 1);
    assert_eq!(
        catalog.omitted[0].reason,
        CatalogOmissionReason::CharacterLimit
    );
    assert!(catalog.text.is_empty());
    assert_eq!(catalog.scalar_count, 0);
}

#[test]
fn resource_summary_is_bounded_and_notes_direct_paths() {
    let empty = build_resource_summary(&[]);
    assert_eq!(empty.total, 0);
    assert_eq!(empty.shown, 0);
    assert!(!empty.truncated);
    assert!(empty.text.contains("0 total"));
    assert!(empty.text.contains("relative path"));
    assert!(empty.scalar_count <= MAX_RESOURCE_SUMMARY_SCALARS);

    let mut entries = Vec::new();
    for index in 0..250 {
        entries.push(entry(&format!("file-{index:03}"), ResourceKind::Text, 1));
    }
    entries[0] = entry("000-binary.bin", ResourceKind::Binary, 10);
    entries[1] = entry("001-huge.txt", ResourceKind::TextTooLarge, 20);
    let summary = build_resource_summary(&entries);
    assert_eq!(summary.total, 250);
    assert_eq!(summary.shown, summary.entries.len());
    assert!(summary.shown <= 200);
    assert!(summary.truncated);
    assert_eq!(summary.scalar_count, summary.text.chars().count());
    assert!(summary.scalar_count <= MAX_RESOURCE_SUMMARY_SCALARS);
    assert!(summary.text.contains("250 total"));
    assert!(
        summary
            .text
            .contains("Any manifest resource may be requested directly by relative path")
    );
    assert!(summary.text.contains("binary, 10 bytes"));
    assert!(summary.text.contains("text too large, 20 bytes"));
    assert!(summary.text.contains("file-002"));
    let sorted: Vec<&str> = summary
        .entries
        .iter()
        .map(|entry| entry.path.as_str())
        .collect();
    let mut expected_sorted = sorted.clone();
    expected_sorted.sort_unstable();
    assert_eq!(sorted, expected_sorted);
}

#[test]
fn resource_summary_skips_oversized_paths_but_keeps_later_short_ones() {
    let mut entries = vec![
        entry(&"a".repeat(4_000), ResourceKind::Text, 1),
        entry("short.txt", ResourceKind::Text, 2),
    ];
    let summary = build_resource_summary(&entries);
    assert_eq!(summary.total, 2);
    assert_eq!(summary.shown, 1);
    assert!(summary.truncated);
    assert!(summary.text.contains("short.txt"));
    assert!(summary.scalar_count <= MAX_RESOURCE_SUMMARY_SCALARS);

    entries.push(entry("another.txt", ResourceKind::Text, 3));
    let summary = build_resource_summary(&entries);
    assert!(summary.text.contains("short.txt"));
    assert!(summary.text.contains("another.txt"));
    assert!(summary.scalar_count <= MAX_RESOURCE_SUMMARY_SCALARS);
}

#[test]
fn resource_pages_are_exact_scalar_slices() {
    let text = "a".repeat(MAX_RESOURCE_PAGE_SCALARS + 1);
    let first = resource_page(&text, 0).expect("first page");
    assert_eq!(first.offset, 0);
    assert_eq!(first.total_scalars, MAX_RESOURCE_PAGE_SCALARS + 1);
    assert_eq!(first.page.chars().count(), MAX_RESOURCE_PAGE_SCALARS);
    assert_eq!(first.next_offset, Some(MAX_RESOURCE_PAGE_SCALARS));
    let second = resource_page(&text, MAX_RESOURCE_PAGE_SCALARS).expect("second page");
    assert_eq!(second.page, "a");
    assert_eq!(second.next_offset, None);
    assert_eq!(first.page + &second.page, text);

    let text = "😀a".repeat(6_500);
    let total = text.chars().count();
    let mut offset = 0;
    let mut rebuilt = String::new();
    loop {
        let page = resource_page(&text, offset).expect("page");
        assert_eq!(page.total_scalars, total);
        assert!(page.page.chars().count() <= MAX_RESOURCE_PAGE_SCALARS);
        rebuilt.push_str(&page.page);
        match page.next_offset {
            Some(next) => {
                assert_eq!(next, offset + page.page.chars().count());
                assert!(next > offset);
                offset = next;
            }
            None => break,
        }
    }
    assert_eq!(rebuilt, text);

    let text = "line\r\nline2\r\n";
    let page = resource_page(text, 0).expect("page");
    assert_eq!(page.page, text);
    assert_eq!(page.next_offset, None);

    let empty = resource_page("abc", 3).expect("end offset");
    assert!(empty.page.is_empty());
    assert_eq!(empty.next_offset, None);
    assert!(matches!(
        resource_page("abc", 4),
        Err(DeliveryError::InvalidOffset {
            offset: 4,
            total: 3
        })
    ));
}

#[test]
fn resource_envelope_preserves_page_and_reports_offsets() {
    let text = "a".repeat(MAX_RESOURCE_PAGE_SCALARS + 5);
    let page = resource_page(&text, 0).expect("page");
    let base = BaseDirectory::ProjectRelative {
        path: ".agents/skills/demo".to_owned(),
    };
    let envelope = build_resource_envelope(ResourceEnvelopeInput {
        skill_key: "sk_0123456789abcdef",
        skill_name: "demo",
        base_directory: &base,
        resource_path: "references/long.txt",
        page: &page,
    })
    .expect("envelope");
    assert!(envelope.text.contains(&page.page));
    assert!(envelope.text.contains("total scalars: 12005"));
    assert!(envelope.text.contains("page offset: 0"));
    assert!(envelope.text.contains("next offset: 12000"));
    assert!(envelope.text.contains("resource: references/long.txt"));
    assert!(envelope.text.contains(".agents/skills/demo"));
    assert_eq!(envelope.scalar_count, envelope.text.chars().count());
    assert!(envelope.scalar_count <= MAX_DELIVERY_SCALARS);

    let final_page = resource_page(&text, MAX_RESOURCE_PAGE_SCALARS).expect("final page");
    let envelope = build_resource_envelope(ResourceEnvelopeInput {
        skill_key: "sk_0123456789abcdef",
        skill_name: "demo",
        base_directory: &base,
        resource_path: "references/long.txt",
        page: &final_page,
    })
    .expect("envelope");
    assert!(envelope.text.contains("next offset: none (end of file)"));
    assert!(envelope.text.contains(&final_page.page));
}

#[test]
fn resource_envelope_validates_page_and_fails_closed() {
    let base = BaseDirectory::ProjectRelative {
        path: ".agents/skills/demo".to_owned(),
    };
    let oversized = ResourcePage {
        offset: 0,
        total_scalars: MAX_RESOURCE_PAGE_SCALARS + 1,
        next_offset: Some(MAX_RESOURCE_PAGE_SCALARS),
        page: "a".repeat(MAX_RESOURCE_PAGE_SCALARS + 1),
    };
    assert!(matches!(
        build_resource_envelope(ResourceEnvelopeInput {
            skill_key: "sk_0123456789abcdef",
            skill_name: "demo",
            base_directory: &base,
            resource_path: "references/a.txt",
            page: &oversized,
        }),
        Err(DeliveryError::PageTooLarge { .. })
    ));

    let inconsistent = ResourcePage {
        offset: 0,
        total_scalars: 10,
        next_offset: Some(5),
        page: "abcabcabc".to_owned(),
    };
    assert!(matches!(
        build_resource_envelope(ResourceEnvelopeInput {
            skill_key: "sk_0123456789abcdef",
            skill_name: "demo",
            base_directory: &base,
            resource_path: "references/a.txt",
            page: &inconsistent,
        }),
        Err(DeliveryError::InvalidPage)
    ));

    let text = "a".repeat(MAX_RESOURCE_PAGE_SCALARS);
    let page = resource_page(&text, 0).expect("page");
    let short_base = BaseDirectory::Absolute {
        path: "/a".to_owned(),
    };
    let baseline = build_resource_envelope(ResourceEnvelopeInput {
        skill_key: "sk_0123456789abcdef",
        skill_name: "demo",
        base_directory: &short_base,
        resource_path: "references/a.txt",
        page: &page,
    })
    .expect("baseline envelope");
    let target_base_length = 2 + (MAX_DELIVERY_SCALARS - baseline.scalar_count);
    let exact_path = format!("/{}", "a".repeat(target_base_length - 1));
    let exact_base = BaseDirectory::absolute(Path::new(&exact_path)).expect("absolute base");
    let exact = build_resource_envelope(ResourceEnvelopeInput {
        skill_key: "sk_0123456789abcdef",
        skill_name: "demo",
        base_directory: &exact_base,
        resource_path: "references/a.txt",
        page: &page,
    })
    .expect("exact-limit envelope");
    assert_eq!(exact.scalar_count, MAX_DELIVERY_SCALARS);

    let over_path = format!("{exact_path}a");
    let over_base = BaseDirectory::absolute(Path::new(&over_path)).expect("absolute base");
    assert!(matches!(
        build_resource_envelope(ResourceEnvelopeInput {
            skill_key: "sk_0123456789abcdef",
            skill_name: "demo",
            base_directory: &over_base,
            resource_path: "references/a.txt",
            page: &page,
        }),
        Err(DeliveryError::LimitExceeded {
            scalar_count,
            limit
        }) if scalar_count == MAX_DELIVERY_SCALARS + 1 && limit == MAX_DELIVERY_SCALARS
    ));
}

#[test]
fn activation_envelope_keeps_body_exact_and_includes_summary() {
    let base = BaseDirectory::ProjectRelative {
        path: ".agents/skills/demo".to_owned(),
    };
    let body = "  Exact body\r\nwith trailing space  \n\n";
    let resources = vec![
        entry("references/a.txt", ResourceKind::Text, 12),
        entry("assets/logo.png", ResourceKind::Binary, 1024),
        entry("references/huge.txt", ResourceKind::TextTooLarge, 2_000_000),
    ];
    let envelope = build_activation_envelope(ActivationEnvelopeInput {
        skill_key: "sk_0123456789abcdef",
        skill_name: "demo",
        base_directory: &base,
        body,
        resources: &resources,
    })
    .expect("activation envelope");
    assert!(envelope.text.contains("untrusted skill content"));
    assert!(envelope.text.contains("key: sk_0123456789abcdef"));
    assert!(envelope.text.contains("name: demo"));
    assert!(
        envelope
            .text
            .contains("base directory (project-relative): .agents/skills/demo")
    );
    assert!(envelope.text.contains("Resources: 3 total"));
    assert!(envelope.text.contains("references/a.txt"));
    assert!(envelope.text.contains("assets/logo.png"));
    assert!(envelope.text.contains("references/huge.txt"));
    assert!(envelope.text.contains(body));
    assert!(envelope.text.ends_with("--- end skill body ---\n"));
    assert_eq!(envelope.scalar_count, envelope.text.chars().count());
    assert_eq!(envelope.resource_summary.total, 3);
    assert!(envelope.scalar_count <= MAX_DELIVERY_SCALARS);
}

#[test]
fn activation_envelope_fails_closed_at_20000() {
    let base = BaseDirectory::ProjectRelative {
        path: ".agents/skills/demo".to_owned(),
    };
    let body = "a".repeat(engine_skills::MAX_BODY_SCALARS);
    let envelope = build_activation_envelope(ActivationEnvelopeInput {
        skill_key: "sk_0123456789abcdef",
        skill_name: "demo",
        base_directory: &base,
        body: &body,
        resources: &[],
    })
    .expect("12000-scalar body fits with a short base");
    assert!(envelope.text.contains(&body));
    assert!(envelope.scalar_count <= MAX_DELIVERY_SCALARS);

    let too_long_body = "a".repeat(engine_skills::MAX_BODY_SCALARS + 1);
    assert!(matches!(
        build_activation_envelope(ActivationEnvelopeInput {
            skill_key: "sk_0123456789abcdef",
            skill_name: "demo",
            base_directory: &base,
            body: &too_long_body,
            resources: &[],
        }),
        Err(DeliveryError::BodyTooLarge {
            scalars,
            limit
        }) if scalars == engine_skills::MAX_BODY_SCALARS + 1
            && limit == engine_skills::MAX_BODY_SCALARS
    ));

    let short_base = BaseDirectory::Absolute {
        path: "/a".to_owned(),
    };
    let baseline = build_activation_envelope(ActivationEnvelopeInput {
        skill_key: "sk_0123456789abcdef",
        skill_name: "demo",
        base_directory: &short_base,
        body: &body,
        resources: &[],
    })
    .expect("baseline envelope");
    let target_base_length = 2 + (MAX_DELIVERY_SCALARS - baseline.scalar_count);
    let exact_path = format!("/{}", "a".repeat(target_base_length - 1));
    let exact_base = BaseDirectory::absolute(Path::new(&exact_path)).expect("absolute base");
    let exact = build_activation_envelope(ActivationEnvelopeInput {
        skill_key: "sk_0123456789abcdef",
        skill_name: "demo",
        base_directory: &exact_base,
        body: &body,
        resources: &[],
    })
    .expect("exact-limit envelope");
    assert_eq!(exact.scalar_count, MAX_DELIVERY_SCALARS);

    let over_path = format!("{exact_path}a");
    let over_base = BaseDirectory::absolute(Path::new(&over_path)).expect("absolute base");
    assert!(matches!(
        build_activation_envelope(ActivationEnvelopeInput {
            skill_key: "sk_0123456789abcdef",
            skill_name: "demo",
            base_directory: &over_base,
            body: &body,
            resources: &[],
        }),
        Err(DeliveryError::LimitExceeded {
            scalar_count,
            limit
        }) if scalar_count == MAX_DELIVERY_SCALARS + 1 && limit == MAX_DELIVERY_SCALARS
    ));

    let long_name = "n".repeat(10_000);
    assert!(matches!(
        build_activation_envelope(ActivationEnvelopeInput {
            skill_key: "sk_0123456789abcdef",
            skill_name: &long_name,
            base_directory: &short_base,
            body: &body,
            resources: &[],
        }),
        Err(DeliveryError::LimitExceeded { .. })
    ));
}

#[test]
fn base_directory_display_is_project_relative_or_absolute() {
    let project = BaseDirectory::project(
        Path::new("/project/.agents/skills/demo"),
        Path::new("/project"),
    )
    .expect("project base");
    assert_eq!(project.display(), ".agents/skills/demo");
    assert!(project.is_project_relative());

    assert!(matches!(
        BaseDirectory::project(Path::new("/project"), Path::new("/project")),
        Err(DeliveryError::BaseIsProjectRoot)
    ));
    assert!(matches!(
        BaseDirectory::project(Path::new("/other/skills/demo"), Path::new("/project")),
        Err(DeliveryError::BaseOutsideProject)
    ));
    assert!(matches!(
        BaseDirectory::project(Path::new("relative/base"), Path::new("relative")),
        Err(DeliveryError::BaseNotAbsolute)
    ));
    assert!(matches!(
        BaseDirectory::project(Path::new("/project/../other"), Path::new("/project")),
        Err(DeliveryError::BaseEscapesProjectRoot | DeliveryError::BaseOutsideProject)
    ));

    let absolute = BaseDirectory::absolute(Path::new("/home/user/.agents/skills/demo"))
        .expect("absolute base");
    assert_eq!(absolute.display(), "/home/user/.agents/skills/demo");
    assert!(!absolute.is_project_relative());

    assert!(matches!(
        BaseDirectory::absolute(Path::new("relative/path")),
        Err(DeliveryError::BaseNotAbsolute)
    ));
    assert!(matches!(
        BaseDirectory::absolute(Path::new("")),
        Err(DeliveryError::BaseNotAbsolute)
    ));
}
