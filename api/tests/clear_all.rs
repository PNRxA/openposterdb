//! Clearing the whole cache deletes the rows of both tables in short batches, like
//! clearing one image kind (see `clear_by_kind.rs`), and can keep the ratings index.

mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::{Query, State};
use axum::http::{Request, StatusCode};
use axum::Json;
use http_body_util::BodyExt;
use openposterdb_api::cache::{self, AvailableRatingsEntry, ImageType, MemCacheEntry};
use openposterdb_api::handlers::admin::{self, PurgeAllQuery};
use openposterdb_api::services::db;
use openposterdb_api::AppState;
use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, Statement};
use tower::ServiceExt;

const TABLES: [&str; 2] = ["image_meta", "available_ratings"];

async fn setup() -> (axum::Router, Arc<AppState>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let (app, state) = common::setup_test_app_with_options(common::TestAppOptions {
        cache_dir_override: Some(dir.path().join("cache").to_string_lossy().into_owned()),
        ..Default::default()
    })
    .await;
    (app, state, dir)
}

/// Like [`setup`], but with a database on disk, whose connections can lock each other out.
async fn setup_file_backed() -> (Arc<AppState>, sqlx::SqlitePool, tempfile::TempDir) {
    let (_app, state, dir) = setup().await;
    let pool = common::file_backed_pool(&dir).await;
    let db = sea_orm::SqlxSqliteConnector::from_sqlx_sqlite_pool(pool.clone());
    (Arc::new(AppState { db, ..(*state).clone() }), pool, dir)
}

async fn insert(db: &DatabaseConnection, table: &str, rowid: i64, updated_at: i64) {
    let sql = match table {
        // The type is that of rows from before the `image_type` column, which are of no kind.
        "image_meta" => "INSERT INTO image_meta (rowid, cache_key, image_type, created_at, updated_at) VALUES (?, ?, 'poster', 0, ?)",
        _ => "INSERT INTO available_ratings (rowid, id_key, sources, updated_at) VALUES (?, ?, 'i', ?)",
    };
    let values = [rowid.into(), format!("imdb/{rowid}").into(), updated_at.into()];
    db.execute(Statement::from_sql_and_values(DbBackend::Sqlite, sql, values)).await.unwrap();
}

/// Fill both tables with `rows` old rows each.
async fn fill(db: &DatabaseConnection, rows: u32) {
    let numbers = format!("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {rows})");
    // Keys in no particular order, like real titles, and all kinds.
    let images = "INSERT INTO image_meta (cache_key, image_type, created_at, updated_at) \
                  SELECT hex(randomblob(16)) || i, substr('plbe', i % 4 + 1, 1), i, 0 FROM n";
    let ratings = "INSERT INTO available_ratings (id_key, sources, updated_at) SELECT hex(randomblob(16)) || i, 'i', 0 FROM n";
    for insert in [images, ratings] {
        db.execute_unprepared(&format!("{numbers} {insert}")).await.unwrap();
    }
}

async fn rowids(db: &DatabaseConnection, table: &str) -> Vec<i64> {
    db.query_all(Statement::from_string(DbBackend::Sqlite, format!("SELECT rowid AS r FROM {table} ORDER BY rowid")))
        .await
        .unwrap()
        .iter()
        .map(|row| row.try_get("", "r").unwrap())
        .collect()
}

async fn delete_all(db: &DatabaseConnection, table: &str, cutoff: i64) -> u64 {
    match table {
        "image_meta" => db::delete_all_image_meta(db, cutoff).await.unwrap(),
        _ => db::delete_all_available_ratings(db, cutoff).await.unwrap(),
    }
}

/// Put an image, its ratings and its index entry in memory.
async fn fill_memory(state: &AppState) {
    state.image_mem_cache.insert("imdb/tt1@i".into(), MemCacheEntry::new("x".into(), None)).await;
    state.ratings_cache.insert("movie/1".into(), Default::default()).await;
    let entry = AvailableRatingsEntry { sources: Some("i".into()), is_expired: false, persisted: None };
    state.available_ratings_cache.insert("imdb/tt1".into(), entry).await;
}

/// Whether the image, the ratings and the index entry are still there.
async fn in_memory(state: &AppState) -> [bool; 3] {
    [
        state.image_mem_cache.get("imdb/tt1@i").await.is_some(),
        state.ratings_cache.get("movie/1").await.is_some(),
        state.available_ratings_cache.get("imdb/tt1").await.is_some(),
    ]
}

/// The JSON of a clear with this query string, or the status if it is refused.
async fn purge(app: &axum::Router, query: &str) -> Result<serde_json::Value, StatusCode> {
    let token = common::setup_admin(app).await;
    let req = Request::builder()
        .method("POST")
        .uri(format!("/api/admin/cache/purge{query}"))
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    if res.status() != StatusCode::OK {
        return Err(res.status());
    }
    let body = res.into_body().collect().await.unwrap().to_bytes();
    Ok(serde_json::from_slice(&body).unwrap())
}

#[tokio::test]
async fn the_ratings_index_is_cleared_by_default() {
    for query in ["", "?ratings_index=true"] {
        let (app, state, _dir) = setup().await;
        fill(&state.db, 10).await;
        fill_memory(&state).await;

        let json = purge(&app, query).await.unwrap();
        assert_eq!((&json["meta_deleted"], &json["ratings_deleted"]), (&10.into(), &10.into()), "{query}");
        for table in TABLES {
            assert!(rowids(&state.db, table).await.is_empty(), "{query}: {table}");
        }
        assert_eq!(in_memory(&state).await, [false, false, false], "{query}");
    }
}

#[tokio::test]
async fn the_ratings_index_can_be_kept() {
    let (app, state, _dir) = setup().await;
    fill(&state.db, 10).await;
    fill_memory(&state).await;

    let json = purge(&app, "?ratings_index=false").await.unwrap();
    assert_eq!((&json["meta_deleted"], &json["ratings_deleted"]), (&10.into(), &0.into()));
    assert!(rowids(&state.db, "image_meta").await.is_empty());
    assert_eq!(rowids(&state.db, "available_ratings").await.len(), 10);
    assert_eq!(in_memory(&state).await, [false, false, true]);
}

#[tokio::test]
async fn an_unclear_choice_clears_nothing() {
    let (app, state, _dir) = setup().await;
    fill(&state.db, 10).await;
    assert_eq!(purge(&app, "?ratings_index=no").await, Err(StatusCode::BAD_REQUEST));
    for table in TABLES {
        assert_eq!(rowids(&state.db, table).await.len(), 10, "{table}");
    }
}

#[tokio::test]
async fn many_batches_delete_every_row() {
    let (_app, state, _dir) = setup().await;
    // More than the largest batch.
    fill(&state.db, 30_000).await;
    for table in TABLES {
        assert_eq!(delete_all(&state.db, table, 0).await, 30_000, "{table}");
        assert!(rowids(&state.db, table).await.is_empty(), "{table}");
        assert_eq!(delete_all(&state.db, table, 0).await, 0, "{table}");
    }
}

#[tokio::test]
async fn huge_rowid_gaps_are_skipped_and_newer_rows_kept() {
    let (_app, state, _dir) = setup().await;
    let old = [-5_000_000_000, 0, 1, 1000, 1001, 5_000_000_000, i64::MAX - 1, i64::MAX];
    let newer = [2, 4_000_000_000, i64::MAX - 2];
    for table in TABLES {
        for rowid in old {
            insert(&state.db, table, rowid, 100).await;
        }
        for rowid in newer {
            insert(&state.db, table, rowid, 101).await;
        }
        let deleted = tokio::time::timeout(Duration::from_secs(10), delete_all(&state.db, table, 100))
            .await
            .expect("gaps must be skipped, not walked");
        assert_eq!(deleted, old.len() as u64, "{table}");
        assert_eq!(rowids(&state.db, table).await, newer, "{table}");
    }
}

#[tokio::test]
async fn all_statements_search_by_rowid() {
    let (_app, state, _dir) = setup().await;
    let plan = async |sql: &str, values: Vec<sea_orm::Value>| -> Vec<String> {
        let rows = state
            .db
            .query_all(Statement::from_sql_and_values(DbBackend::Sqlite, format!("EXPLAIN QUERY PLAN {sql}"), values))
            .await
            .unwrap();
        rows.iter().map(|row| row.try_get("", "detail").unwrap()).collect()
    };
    for table in TABLES {
        let rows = db::RowsToDelete::whole_table(table);
        for sql in [&rows.next_sql, &rows.delete_sql] {
            let plan = plan(sql, vec![0.into(), 1000.into(), 0.into()]).await;
            assert_eq!(plan.len(), 1, "{plan:?}");
            assert!(plan[0].contains("USING INTEGER PRIMARY KEY (rowid>? AND rowid<?)"), "{plan:?}");
        }
        // SQLite calls the lookup of a table's first or last row a search.
        let plan = plan(&rows.bounds_sql, vec![]).await;
        assert_eq!(plan.iter().filter(|step| step.starts_with(&format!("SEARCH {table}"))).count(), 2, "{plan:?}");
        assert!(!plan.iter().any(|step| step.starts_with(&format!("SCAN {table}"))), "{plan:?}");
    }
}

/// The request future is dropped when a client or proxy disconnects.
#[tokio::test]
async fn disconnect_does_not_stop_the_clear() {
    let (_app, state, _dir) = setup().await;
    fill(&state.db, 3000).await;
    fill_memory(&state).await;
    let file = cache::typed_cache_path(&state.config.cache_dir, ImageType::Poster, "imdb", "1").unwrap();
    cache::write(&file, b"x").await.unwrap();

    // Polled once, then dropped before it could finish.
    let request = admin::purge_all(State(state.clone()), Query(PurgeAllQuery { ratings_index: true }));
    assert!(tokio::time::timeout(Duration::ZERO, request).await.is_err());

    // The index leaves memory last.
    let deadline = Instant::now() + Duration::from_secs(10);
    while in_memory(&state).await[2] {
        assert!(Instant::now() < deadline, "the clear did not finish");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(in_memory(&state).await, [false, false, false]);
    for table in TABLES {
        assert!(rowids(&state.db, table).await.is_empty(), "{table}");
    }
    assert!(!file.exists());
}

/// Both tables have the same cutoff, although the index has to wait for the images,
/// and nothing in memory from before the clear is used meanwhile.
#[tokio::test]
async fn rows_written_during_the_clear_are_kept() {
    let (state, pool, _dir) = setup_file_backed().await;
    for table in TABLES {
        insert(&state.db, table, 1, 0).await;
    }
    fill_memory(&state).await;

    // Another writer holds up the first delete.
    let mut writer = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
    let query = Query(PurgeAllQuery { ratings_index: true });
    let clear = tokio::spawn(admin::purge_all(State(state.clone()), query));
    // Into a later second than that of the start.
    tokio::time::sleep(Duration::from_millis(2100)).await;
    assert_eq!(in_memory(&state).await, [false, false, true]);
    // A request that was under way at the start puts old data back.
    fill_memory(&state).await;
    let now = chrono::Utc::now().timestamp();
    for sql in [
        "INSERT INTO image_meta (cache_key, image_type, created_at, updated_at) VALUES ('imdb/tt2@i', 'p', ?1, ?1)",
        "INSERT INTO available_ratings (id_key, sources, updated_at) VALUES ('imdb/tt2', 'i', ?)",
    ] {
        sqlx::query(sql).bind(now).execute(&mut *writer).await.unwrap();
    }
    writer.commit().await.unwrap();

    let Json(cleared) = clear.await.unwrap().unwrap();
    assert_eq!((cleared.meta_deleted, cleared.ratings_deleted), (1, 1));
    for table in TABLES {
        assert_eq!(rowids(&state.db, table).await, [2], "{table}");
    }
    assert_eq!(in_memory(&state).await, [false, false, false]);
}

#[tokio::test(flavor = "multi_thread")]
async fn other_writes_succeed_during_two_clears_at_once() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let (state, _pool, _dir) = setup_file_backed().await;
    fill(&state.db, 60_000).await;

    let done = Arc::new(AtomicBool::new(false));
    let writer = tokio::spawn({
        let (db, done) = (state.db.clone(), done.clone());
        async move {
            let mut written = 0u64;
            while !done.load(Ordering::Relaxed) {
                let id = format!("imdb/w{written}");
                cache::upsert_meta_db(&db, &format!("{id}@i"), None, ImageType::Logo).await.unwrap();
                cache::upsert_available_ratings(&db, &id, "i", None).await.unwrap();
                written += 1;
            }
            written
        }
    });
    let clear = || admin::purge_all(State(state.clone()), Query(PurgeAllQuery { ratings_index: true }));
    let (first, second) = tokio::join!(clear(), clear());
    done.store(true, Ordering::Relaxed);
    assert!(writer.await.expect("a write failed during the clear") > 0);
    let (Json(first), Json(second)) = (first.unwrap(), second.unwrap());
    // Also some of the writer's, if they were made in the second in which a clear began.
    assert!(first.meta_deleted + second.meta_deleted >= 60_000);
    assert!(first.ratings_deleted + second.ratings_deleted >= 60_000);
    for table in TABLES {
        let sql = format!("SELECT count(*) AS n FROM {table} WHERE updated_at = 0");
        let old = state.db.query_one(Statement::from_string(DbBackend::Sqlite, sql)).await.unwrap().unwrap();
        assert_eq!(old.try_get::<i64>("", "n").unwrap(), 0, "{table}");
    }
}

/// The delete fails on its very last row. Earlier batches have committed by then, and
/// the files are gone, so memory must not keep the images.
#[tokio::test]
async fn a_failed_delete_still_clears_memory() {
    for table in TABLES {
        let (_app, state, _dir) = setup().await;
        fill(&state.db, 30_000).await;
        fill_memory(&state).await;
        let sql = format!(
            "CREATE TRIGGER t BEFORE DELETE ON {table} WHEN OLD.rowid = 30000 BEGIN SELECT RAISE(ABORT, 'no'); END"
        );
        state.db.execute_unprepared(&sql).await.unwrap();

        let query = Query(PurgeAllQuery { ratings_index: true });
        assert!(admin::purge_all(State(state.clone()), query).await.is_err(), "{table}");
        let left = rowids(&state.db, table).await.len();
        assert!(0 < left && left < 30_000, "{left} of 30000 rows left in {table}");
        assert_eq!(in_memory(&state).await, [false, false, false], "{table}");
    }
}
