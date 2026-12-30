use engine_code::ProjectFiles;
use engine_search::{Embedder, HashingEmbedder, SearchChunk, VectorRecord, code_tokens, fts_query};
use engine_store::{Store, StoreError};
use engine_ucm::UcmGraph;
use rusqlite::{Connection, params};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::tempdir;

fn project_files(root: &Path) -> ProjectFiles {
    ProjectFiles {
        root: root.to_path_buf(),
        files: Vec::new(),
        ucm: UcmGraph::default(),
        providers: Vec::new(),
        errors: Vec::new(),
    }
}

fn chunk(id: &str, path: &str, symbol: &str, body: &str) -> SearchChunk {
    let title = format!("{path} · {symbol}");
    let document = format!("Path: {path}\nSymbol: {symbol}\n\n{body}");
    let mut tokens = code_tokens(&title);
    tokens.extend(code_tokens(&document));
    SearchChunk {
        id: id.into(),
        path: path.into(),
        language: Some("typescript".into()),
        kind: "function".into(),
        symbol_name: Some(symbol.into()),
        qualified_name: Some(symbol.into()),
        origin: Some("grammar".into()),
        confidence: Some("syntactic".into()),
        start_line: 1,
        end_line: 3,
        title,
        body: body.into(),
        document,
        content_hash: format!("hash-{id}"),
        tokens: tokens.join(" "),
    }
}

fn model_info() -> engine_search::EmbeddingModelInfo {
    HashingEmbedder::new().info()
}

fn vector(dimension: usize) -> Vec<f32> {
    let mut value = vec![0.0_f32; dimension];
    value[0] = 1.0;
    value
}

fn setup() -> (tempfile::TempDir, PathBuf, PathBuf, Store) {
    let dir = tempdir().unwrap();
    let repo = dir.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let root = repo.canonicalize().unwrap();
    let data = dir.path().join("data");
    let store = Store::open(&data).unwrap();
    store.ensure_project(&root, "fixture").unwrap();
    (dir, root, data, store)
}

#[test]
fn bm25_finds_code_path_and_doc_tokens_and_replaces_project_chunks() {
    let (_dir, root, _data, store) = setup();
    let checkout = chunk(
        "checkout",
        "web/src/orders.ts",
        "checkoutCart",
        "checkoutCart sends the cart to the order service; shopping flow",
    );
    let theme = chunk("theme", "web/src/theme.css", "theme", "button color");
    store
        .save_project_index_with_search(
            &project_files(&root),
            &[checkout.clone(), theme.clone()],
            100,
        )
        .unwrap();

    for query in ["cart", "checkoutCart", "orders", "shopping"] {
        let hits = store
            .search_lexical(&root, &fts_query(query).unwrap(), 10)
            .unwrap();
        assert_eq!(hits[0].chunk.id, "checkout", "query {query}");
        assert!(hits[0].score > 0.0, "query {query}: {:?}", hits[0].score);
    }
    let hits = store
        .search_lexical(&root, &fts_query("button").unwrap(), 10)
        .unwrap();
    assert_eq!(hits[0].chunk.id, "theme");
    assert_eq!(
        store.load_search_chunks(&root).unwrap(),
        vec![checkout, theme.clone()]
    );

    store
        .save_project_index(&project_files(&root), 200)
        .unwrap();
    assert!(
        !store
            .search_lexical(&root, &fts_query("cart").unwrap(), 10)
            .unwrap()
            .is_empty()
    );

    store
        .save_project_index_with_search(&project_files(&root), std::slice::from_ref(&theme), 300)
        .unwrap();
    assert!(
        store
            .search_lexical(&root, &fts_query("cart").unwrap(), 10)
            .unwrap()
            .is_empty()
    );
    assert_eq!(store.load_search_chunks(&root).unwrap(), vec![theme]);

    store
        .save_project_index_with_search(&project_files(&root), &[], 400)
        .unwrap();
    assert!(store.load_search_chunks(&root).unwrap().is_empty());
    assert!(
        store
            .search_lexical(&root, &fts_query("button").unwrap(), 10)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn vectors_survive_unchanged_chunks_and_removed_chunks_are_pruned() {
    let (_dir, root, _data, store) = setup();
    let info = model_info();
    let other = engine_search::EmbeddingModelInfo {
        version: "2".into(),
        ..info.clone()
    };
    let a = chunk("a", "src/a.ts", "a", "cart function");
    let b = chunk("b", "src/b.ts", "b", "order function");
    let c = chunk("c", "src/c.ts", "c", "shipping function");
    store
        .save_project_index_with_search(&project_files(&root), &[a.clone(), b.clone()], 100)
        .unwrap();
    store
        .save_search_vectors(
            &root,
            &info,
            &[
                ("a".into(), vector(info.dimension)),
                ("b".into(), vector(info.dimension)),
            ],
            &[
                ("a".into(), a.content_hash.clone()),
                ("b".into(), b.content_hash.clone()),
            ],
        )
        .unwrap();
    let coverage = store.search_coverage(&root, &info).unwrap();
    assert_eq!(coverage.total_chunks, 2);
    assert_eq!(coverage.embedded_chunks, 2);
    assert!(
        store
            .chunks_missing_vectors(&root, &info, 10)
            .unwrap()
            .is_empty()
    );
    assert_eq!(store.load_search_vectors(&root, &info).unwrap().len(), 2);

    store
        .save_project_index_with_search(&project_files(&root), &[a.clone(), c.clone()], 200)
        .unwrap();
    let coverage = store.search_coverage(&root, &info).unwrap();
    assert_eq!(coverage.total_chunks, 2);
    assert_eq!(coverage.embedded_chunks, 1);
    assert_eq!(
        store
            .chunks_missing_vectors(&root, &info, 10)
            .unwrap()
            .iter()
            .map(|chunk| chunk.id.as_str())
            .collect::<Vec<_>>(),
        vec!["c"]
    );
    assert!(
        store
            .chunks_missing_vectors(&root, &info, 0)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store
            .load_search_vectors(&root, &info)
            .unwrap()
            .iter()
            .map(|record| record.chunk_id.as_str())
            .collect::<Vec<_>>(),
        vec!["a"]
    );

    store
        .save_search_vectors(
            &root,
            &other,
            &[("a".into(), vector(other.dimension))],
            &[("a".into(), a.content_hash.clone())],
        )
        .unwrap();
    assert_eq!(
        store
            .search_coverage(&root, &other)
            .unwrap()
            .embedded_chunks,
        1
    );
    assert_eq!(
        store.search_coverage(&root, &info).unwrap().embedded_chunks,
        1
    );
    let records = store.load_search_vectors(&root, &other).unwrap();
    assert_eq!(
        records,
        vec![VectorRecord {
            chunk_id: "a".into(),
            vector: vector(other.dimension),
            content_hash: a.content_hash.clone(),
        }]
    );
}

#[test]
fn vector_writes_refuse_stale_absent_and_wrong_dimension_vectors() {
    let (_dir, root, _data, store) = setup();
    let info = model_info();
    let a = chunk("a", "src/a.ts", "a", "cart function");
    store
        .save_project_index_with_search(&project_files(&root), std::slice::from_ref(&a), 100)
        .unwrap();
    let stale = store
        .save_search_vectors(
            &root,
            &info,
            &[("a".into(), vector(info.dimension))],
            &[("a".into(), "stale-hash".into())],
        )
        .unwrap_err();
    assert!(matches!(stale, StoreError::Conversion(_)), "{stale:?}");
    assert_eq!(
        store.search_coverage(&root, &info).unwrap().embedded_chunks,
        0
    );
    let absent = store
        .save_search_vectors(
            &root,
            &info,
            &[("missing".into(), vector(info.dimension))],
            &[("missing".into(), "hash-missing".into())],
        )
        .unwrap_err();
    assert!(matches!(absent, StoreError::Conversion(_)), "{absent:?}");
    assert_eq!(
        store.search_coverage(&root, &info).unwrap().embedded_chunks,
        0
    );
    let error = store
        .save_search_vectors(
            &root,
            &info,
            &[("a".into(), vec![0.0; info.dimension - 1])],
            &[("a".into(), a.content_hash.clone())],
        )
        .unwrap_err();
    assert!(matches!(error, StoreError::Conversion(_)), "{error:?}");
    store
        .save_search_vectors(
            &root,
            &info,
            &[("a".into(), vector(info.dimension))],
            &[("a".into(), a.content_hash.clone())],
        )
        .unwrap();
    assert_eq!(
        store.search_coverage(&root, &info).unwrap().embedded_chunks,
        1
    );
}

#[test]
fn search_settings_round_trip_and_delete_cascades_search_rows() {
    let (_dir, root, data, store) = setup();
    let info = model_info();
    let a = chunk("a", "src/a.ts", "a", "cart function");
    store
        .save_project_index_with_search(&project_files(&root), std::slice::from_ref(&a), 100)
        .unwrap();
    store
        .save_search_vectors(
            &root,
            &info,
            &[("a".into(), vector(info.dimension))],
            &[("a".into(), a.content_hash.clone())],
        )
        .unwrap();
    store
        .set_search_setting("search_model_directory", Some("/tmp/model"))
        .unwrap();
    assert_eq!(
        store
            .search_setting("search_model_directory")
            .unwrap()
            .as_deref(),
        Some("/tmp/model")
    );
    store
        .set_search_setting("search_model_directory", None)
        .unwrap();
    assert_eq!(
        store.search_setting("search_model_directory").unwrap(),
        None
    );
    drop(store);

    {
        let conn = Connection::open(data.join("engine.db")).unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        conn.execute(
            "DELETE FROM projects WHERE root = ?1",
            params![root.to_string_lossy()],
        )
        .unwrap();
        let chunks: i64 = conn
            .query_row("SELECT COUNT(*) FROM search_chunks", [], |row| row.get(0))
            .unwrap();
        let vectors: i64 = conn
            .query_row("SELECT COUNT(*) FROM search_vectors", [], |row| row.get(0))
            .unwrap();
        let fts: i64 = conn
            .query_row("SELECT COUNT(*) FROM search_chunks_fts", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!((chunks, vectors, fts), (0, 0, 0));
    }
}

#[test]
fn clear_search_index_removes_chunks_vectors_and_matches() {
    let (_dir, root, _data, store) = setup();
    let info = model_info();
    let a = chunk("a", "src/a.ts", "a", "cart function");
    store
        .save_project_index_with_search(&project_files(&root), std::slice::from_ref(&a), 100)
        .unwrap();
    store
        .save_search_vectors(
            &root,
            &info,
            &[("a".into(), vector(info.dimension))],
            &[("a".into(), a.content_hash.clone())],
        )
        .unwrap();
    store.clear_search_index(&root).unwrap();
    assert!(store.load_search_chunks(&root).unwrap().is_empty());
    assert!(store.load_search_vectors(&root, &info).unwrap().is_empty());
    assert!(
        store
            .search_lexical(&root, &fts_query("cart").unwrap(), 10)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store.search_coverage(&root, &info).unwrap(),
        engine_store::SearchCoverage {
            total_chunks: 0,
            embedded_chunks: 0,
        }
    );
}

#[test]
fn migration_five_backs_up_v4_and_enables_fts5() {
    let dir = tempdir().unwrap();
    let repo = dir.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let root = repo.canonicalize().unwrap();
    let data = dir.path().join("data");
    {
        let store = Store::open(&data).unwrap();
        store.ensure_project(&root, "fixture").unwrap();
        let a = chunk("a", "src/a.ts", "a", "cart function");
        store
            .save_project_index_with_search(&project_files(&root), &[a], 100)
            .unwrap();
    }
    {
        let conn = Connection::open(data.join("engine.db")).unwrap();
        conn.execute_batch(
            "DROP TRIGGER IF EXISTS search_chunks_ai;
             DROP TRIGGER IF EXISTS search_chunks_ad;
             DROP TRIGGER IF EXISTS search_chunks_au;
             DROP TABLE IF EXISTS search_chunks_fts;
             DROP TABLE IF EXISTS search_chunks;
             DROP TABLE IF EXISTS search_vectors;
             DROP TABLE IF EXISTS search_settings;
             DROP TABLE IF EXISTS run_plans;
             DROP TABLE IF EXISTS run_sessions;
             DELETE FROM schema_migrations WHERE version IN (5, 6, 7);",
        )
        .unwrap();
    }
    let store = Store::open(&data).unwrap();
    let loaded = store
        .load_project_index(&root)
        .unwrap()
        .expect("existing project/index survives migration");
    assert_eq!(loaded.project.indexed_at_ms, Some(100));
    let backups = fs::read_dir(&data)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("engine.db.pre-migration-v4-to-v7-")
        })
        .count();
    assert_eq!(backups, 1);
    let conn = Connection::open(data.join("engine.db")).unwrap();
    let version: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM schema_migrations WHERE version = 5",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let fts: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name = 'search_chunks_fts'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!((version, fts), (1, 1));
    drop(conn);

    store
        .save_project_index_with_search(
            &project_files(&root),
            &[chunk("b", "src/b.ts", "b", "cart again")],
            200,
        )
        .unwrap();
    let hits = store
        .search_lexical(&root, &fts_query("cart").unwrap(), 10)
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].chunk.id, "b");
}
