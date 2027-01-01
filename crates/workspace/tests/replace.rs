use engine_workspace::replace::{
    ReplaceError, ReplaceQuery, apply_replace, literal_matches, prepare_replace, undo_replace,
};
use std::collections::BTreeMap;

fn query(text: &str, case_sensitive: bool, whole_word: bool) -> ReplaceQuery {
    ReplaceQuery {
        query: text.to_owned(),
        case_sensitive,
        whole_word,
    }
}

#[test]
fn literal_case_whole_word_and_bounds() {
    assert_eq!(
        literal_matches("One one ONE", &query("one", false, false)).len(),
        3
    );
    assert_eq!(
        literal_matches("One one ONE", &query("one", true, false)).len(),
        1
    );
    assert_eq!(
        literal_matches("one two one", &query("one", false, true)).len(),
        2
    );
    assert_eq!(
        literal_matches("one two one", &query("one", false, false)).len(),
        2
    );
    assert!(
        prepare_replace(
            "p".to_owned(),
            query("", false, false),
            "x".to_owned(),
            &BTreeMap::new()
        )
        .is_err()
    );
    let documents = BTreeMap::from([("a".to_owned(), "x".repeat(20 * 1024 * 1024 + 1))]);
    assert!(matches!(
        prepare_replace(
            "p".to_owned(),
            query("x", false, false),
            "y".to_owned(),
            &documents
        ),
        Err(ReplaceError::Bound)
    ));
}

#[test]
fn apply_and_undo_are_hash_guarded() {
    let documents = BTreeMap::from([
        ("a.ts".to_owned(), "one two one".to_owned()),
        ("b.ts".to_owned(), "two".to_owned()),
    ]);
    let plan = prepare_replace(
        "plan-1".to_owned(),
        query("one", false, false),
        "1".to_owned(),
        &documents,
    )
    .unwrap();
    let outcome = apply_replace(&plan, &documents).unwrap();
    assert_eq!(outcome.applied, 2);
    assert_eq!(outcome.documents["a.ts"], "1 two 1");
    let undone = undo_replace(&plan, &outcome.documents).unwrap();
    assert_eq!(undone["a.ts"], "one two one");
    let mut changed = outcome.documents.clone();
    changed.insert("a.ts".to_owned(), "external".to_owned());
    assert!(matches!(
        undo_replace(&plan, &changed),
        Err(ReplaceError::Conflict)
    ));
}

#[test]
fn case_insensitive_matches_use_original_offsets_when_lowercasing_changes_length() {
    // 'İ' lowercases to two chars and 'ẞ' to one char of a different width.
    let document = "İstanbul ẞeta straße";
    assert_eq!(
        literal_matches(document, &query("ßeta", false, false)),
        vec![(10, 16)]
    );
    assert_eq!(&document[10..16], "ẞeta");
    assert_eq!(
        literal_matches(document, &query("STRASSE", false, false)),
        Vec::<(usize, usize)>::new()
    );
    assert_eq!(
        literal_matches(document, &query("i\u{307}stanbul", false, false)),
        vec![(0, 9)]
    );
    assert_eq!(
        literal_matches("İstanbul", &query("STANBUL", false, false)),
        vec![(2, 9)]
    );
}
