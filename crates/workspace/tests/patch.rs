use engine_workspace::patch::{PatchError, ProposedChangeSet};
use engine_workspace::text::{
    LineEnding, TextError, detect_text_format, encode_text, normalize_for_match,
};
use std::collections::BTreeSet;

fn format(line_ending: LineEnding, final_newline: bool) -> engine_workspace::text::TextFormat {
    engine_workspace::text::TextFormat {
        bom: false,
        line_ending,
        final_newline,
    }
}

#[test]
fn text_format_detects_bom_eol_and_final_newline() {
    let crlf = detect_text_format(b"\xef\xbb\xbfone\r\ntwo\r\n").unwrap();
    assert!(crlf.bom);
    assert_eq!(crlf.line_ending, LineEnding::Crlf);
    assert!(crlf.final_newline);
    assert_eq!(
        normalize_for_match(b"\xef\xbb\xbfone\r\ntwo\r\n").unwrap(),
        "one\ntwo\n"
    );
    assert_eq!(
        encode_text("one\ntwo\n", &crlf),
        b"\xef\xbb\xbfone\r\ntwo\r\n"
    );

    let cr = detect_text_format(b"one\rtwo\r").unwrap();
    assert_eq!(cr.line_ending, LineEnding::Cr);
    assert!(cr.final_newline);
    assert!(matches!(
        detect_text_format(b"one\r\ntwo\n"),
        Err(TextError::MixedLineEndings)
    ));
    assert!(matches!(
        detect_text_format(&[0xff]),
        Err(TextError::InvalidUtf8)
    ));
    assert!(matches!(
        detect_text_format(&vec![b'x'; 2 * 1024 * 1024 + 1]),
        Err(TextError::TooLarge)
    ));
}

#[test]
fn deterministic_hunks_apply_partial_and_all_rejected() {
    let document = "one two three";
    let change = ProposedChangeSet::new(
        "src/a.ts".to_owned(),
        "base".to_owned(),
        false,
        format(LineEnding::Lf, false),
        document,
        vec![
            ("two".to_owned(), "TWO".to_owned()),
            ("three".to_owned(), "THREE".to_owned()),
        ],
    )
    .unwrap();
    let same = ProposedChangeSet::new(
        "src/a.ts".to_owned(),
        "base".to_owned(),
        false,
        format(LineEnding::Lf, false),
        document,
        vec![
            ("two".to_owned(), "TWO".to_owned()),
            ("three".to_owned(), "THREE".to_owned()),
        ],
    )
    .unwrap();
    assert_eq!(change.edits, same.edits);
    let first = change.edits[0].id.clone();
    let second = change.edits[1].id.clone();
    assert_ne!(first, second);

    let partial = change
        .apply_selected(document, &BTreeSet::from([first.clone()]))
        .unwrap()
        .unwrap();
    assert_eq!(String::from_utf8(partial.bytes).unwrap(), "one TWO three");
    assert_eq!(partial.applied, 1);
    assert_eq!(partial.rejected, 1);
    let all = change
        .apply_selected(document, &BTreeSet::from([first, second]))
        .unwrap()
        .unwrap();
    assert_eq!(String::from_utf8(all.bytes).unwrap(), "one TWO THREE");
    assert!(
        change
            .apply_selected(document, &BTreeSet::new())
            .unwrap()
            .is_none()
    );
    assert!(matches!(
        change.apply_selected(document, &BTreeSet::from(["unknown".to_owned()])),
        Err(PatchError::UnknownHunk)
    ));
}

#[test]
fn uniqueness_overlap_create_and_limits_are_enforced() {
    let duplicate = ProposedChangeSet::new(
        "src/a.ts".to_owned(),
        "base".to_owned(),
        false,
        format(LineEnding::Lf, false),
        "a a",
        vec![("a".to_owned(), "b".to_owned())],
    );
    assert!(matches!(duplicate, Err(PatchError::NotUnique)));
    let overlap = ProposedChangeSet::new(
        "src/a.ts".to_owned(),
        "base".to_owned(),
        false,
        format(LineEnding::Lf, false),
        "one two three",
        vec![
            ("one two".to_owned(), "x".to_owned()),
            ("two three".to_owned(), "y".to_owned()),
        ],
    );
    assert!(matches!(overlap, Err(PatchError::Overlap)));

    let create = ProposedChangeSet::whole_replacement(
        "src/new.ts".to_owned(),
        "base".to_owned(),
        true,
        format(LineEnding::Lf, false),
        "",
        "created\n",
    )
    .unwrap();
    let applied = create
        .apply_selected("", &BTreeSet::from([create.edits[0].id.clone()]))
        .unwrap()
        .unwrap();
    assert_eq!(String::from_utf8(applied.bytes).unwrap(), "created");

    let too_large = ProposedChangeSet::new(
        "src/a.ts".to_owned(),
        "base".to_owned(),
        false,
        format(LineEnding::Lf, false),
        &"x".repeat(2 * 1024 * 1024 + 1),
        vec![],
    );
    assert!(matches!(too_large, Err(PatchError::TooLarge)));
    let too_many = ProposedChangeSet::new(
        "src/a.ts".to_owned(),
        "base".to_owned(),
        false,
        format(LineEnding::Lf, false),
        "x",
        (0..201)
            .map(|index| (format!("x{index}"), "y".to_owned()))
            .collect(),
    );
    assert!(matches!(too_many, Err(PatchError::TooManyHunks)));
}

#[test]
fn bom_crlf_and_final_newline_are_preserved() {
    let raw = b"\xef\xbb\xbfone\r\ntwo\r\n";
    let format = detect_text_format(raw).unwrap();
    let document = normalize_for_match(raw).unwrap();
    let change = ProposedChangeSet::new(
        "src/a.ts".to_owned(),
        "base".to_owned(),
        false,
        format,
        &document,
        vec![("two".to_owned(), "TWO".to_owned())],
    )
    .unwrap();
    let applied = change
        .apply_selected(&document, &BTreeSet::from([change.edits[0].id.clone()]))
        .unwrap()
        .unwrap();
    assert_eq!(applied.bytes, b"\xef\xbb\xbfone\r\nTWO\r\n");

    let no_final = detect_text_format(b"one\r\ntwo").unwrap();
    assert!(!no_final.final_newline);
    let change = ProposedChangeSet::new(
        "src/a.ts".to_owned(),
        "base".to_owned(),
        false,
        no_final,
        "one\ntwo",
        vec![("two".to_owned(), "TWO\n".to_owned())],
    )
    .unwrap();
    let applied = change
        .apply_selected("one\ntwo", &BTreeSet::from([change.edits[0].id.clone()]))
        .unwrap()
        .unwrap();
    assert_eq!(applied.bytes, b"one\r\nTWO");
}
