//! Clearing one image kind deletes its `image_meta` rows in short batches, so
//! other writers are never locked out for long.

mod common;

use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use openposterdb_api::cache::{self, ImageType, MemCacheEntry};
use openposterdb_api::handlers::admin;
use openposterdb_api::services::db;
use openposterdb_api::AppState;
use sea_orm::{ConnectionTrait, DbBackend, Statement};

async fn setup() -> (Arc<AppState>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let (_app, state) = common::setup_test_app_with_options(common::TestAppOptions {
        cache_dir_override: Some(dir.path().to_string_lossy().into_owned()),
        ..Default::default()
    })
    .await;
    (state, dir)
}

async fn insert(state: &AppState, rowid: i64, kind: ImageType, updated_at: i64) {
    let sql = "INSERT INTO image_meta (rowid, cache_key, image_type, created_at, updated_at) VALUES (?, ?, ?, 0, ?)";
    let values = [rowid.into(), format!("imdb/{rowid}").into(), kind.db_value().into(), updated_at.into()];
    state.db.execute(Statement::from_sql_and_values(DbBackend::Sqlite, sql, values)).await.unwrap();
}

async fn rowids(state: &AppState) -> Vec<i64> {
    state
        .db
        .query_all(Statement::from_string(DbBackend::Sqlite, "SELECT rowid AS r FROM image_meta ORDER BY rowid"))
        .await
        .unwrap()
        .iter()
        .map(|row| row.try_get("", "r").unwrap())
        .collect()
}

#[tokio::test]
async fn empty_table_deletes_nothing() {
    let (state, _dir) = setup().await;
    assert_eq!(db::delete_image_meta_by_kind(&state.db, ImageType::Poster).await.unwrap(), 0);
}

#[tokio::test]
async fn many_batches_delete_only_that_kind() {
    let (state, _dir) = setup().await;
    // 30,000 rows need several batches however fast they run. Every third is a logo.
    let sql = format!(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 30000) \
         INSERT INTO image_meta (cache_key, image_type, created_at, updated_at) \
         SELECT 'imdb/' || i, CASE WHEN i % 3 = 0 THEN '{}' ELSE '{}' END, 0, 0 FROM n",
        ImageType::Logo.db_value(),
        ImageType::Poster.db_value(),
    );
    state.db.execute_unprepared(&sql).await.unwrap();

    assert_eq!(db::delete_image_meta_by_kind(&state.db, ImageType::Poster).await.unwrap(), 20_000);
    let left = rowids(&state).await;
    assert_eq!(left.len(), 10_000);
    assert!(left.iter().all(|r| r % 3 == 0));
    assert_eq!(db::delete_image_meta_by_kind(&state.db, ImageType::Poster).await.unwrap(), 0);
    assert_eq!(db::delete_image_meta_by_kind(&state.db, ImageType::Logo).await.unwrap(), 10_000);
}

#[tokio::test]
async fn huge_rowid_gaps_and_the_largest_rowid_are_handled() {
    let (state, _dir) = setup().await;
    let posters = [-5_000_000_000, 0, 1, 1000, 1001, 5_000_000_000, i64::MAX - 1, i64::MAX];
    for rowid in posters {
        insert(&state, rowid, ImageType::Poster, 0).await;
    }
    insert(&state, 2, ImageType::Logo, 0).await;
    insert(&state, 4_000_000_000, ImageType::Logo, 0).await;

    let deleted = tokio::time::timeout(
        Duration::from_secs(10),
        db::delete_image_meta_by_kind(&state.db, ImageType::Poster),
    )
    .await
    .expect("gaps must be skipped, not walked")
    .unwrap();
    assert_eq!(deleted, posters.len() as u64);
    assert_eq!(rowids(&state).await, [2, 4_000_000_000]);
}

#[tokio::test]
async fn rows_updated_after_the_start_are_kept() {
    let (state, _dir) = setup().await;
    let now = chrono::Utc::now().timestamp();
    insert(&state, 1, ImageType::Poster, now - 10).await;
    insert(&state, 2, ImageType::Poster, now + 3600).await;
    insert(&state, 3, ImageType::Poster, now).await;
    assert_eq!(db::delete_image_meta_by_kind(&state.db, ImageType::Poster).await.unwrap(), 2);
    assert_eq!(rowids(&state).await, [2]);
}

#[tokio::test]
async fn both_statements_search_a_rowid_range() {
    let (state, _dir) = setup().await;
    for sql in [db::DELETE_IMAGE_META_BATCH_SQL, db::NEXT_IMAGE_META_OF_KIND_SQL] {
        let values = [0.into(), 1000.into(), "p".into(), 0.into()];
        let plan: Vec<String> = state
            .db
            .query_all(Statement::from_sql_and_values(DbBackend::Sqlite, format!("EXPLAIN QUERY PLAN {sql}"), values))
            .await
            .unwrap()
            .iter()
            .map(|row| row.try_get("", "detail").unwrap())
            .collect();
        assert_eq!(plan.len(), 1, "{plan:?}");
        assert!(plan[0].contains("USING INTEGER PRIMARY KEY (rowid>? AND rowid<?)"), "{plan:?}");
    }
}

/// The request future is dropped when a client or proxy disconnects.
#[tokio::test]
async fn disconnect_does_not_stop_the_clear() {
    let (state, _dir) = setup().await;
    for i in 1..=3000 {
        insert(&state, i, ImageType::Poster, 0).await;
    }
    let file = cache::typed_cache_path(&state.config.cache_dir, ImageType::Poster, "imdb", "1").unwrap();
    cache::write(&file, b"x").await.unwrap();
    let entry = MemCacheEntry { bytes: "x".into(), release_date: None, last_checked: std::time::Instant::now(), address_known: Default::default() };
    state.image_mem_cache.insert("imdb/1".into(), entry).await;

    // Polled once, then dropped before it could finish.
    let request = admin::clear_posters(State(state.clone()));
    assert!(tokio::time::timeout(Duration::ZERO, request).await.is_err());

    for _ in 0..400 {
        if state.image_mem_cache.get("imdb/1").await.is_none() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(state.image_mem_cache.get("imdb/1").await.is_none());
    assert!(rowids(&state).await.is_empty());
    assert!(!file.exists());
}

/// A database from [`common::file_backed_pool`] holding
/// `rows` image rows of which every third is a logo and the rest posters.
async fn image_rows_pool(dir: &tempfile::TempDir, rows: u32) -> sqlx::SqlitePool {
    let pool = common::file_backed_pool(dir).await;
    // Keys in no particular order, like real titles.
    let sql = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?) \
               INSERT INTO image_meta (cache_key, image_type, created_at, updated_at) \
               SELECT hex(randomblob(16)) || i, CASE WHEN i % 3 = 0 THEN ? ELSE ? END, i, 0 FROM n";
    sqlx::query(sql)
        .bind(rows)
        .bind(ImageType::Logo.db_value())
        .bind(ImageType::Poster.db_value())
        .execute(&pool)
        .await
        .unwrap();
    pool
}

/// Every pooled connection has the settings it started with.
async fn assert_connections_restored(pool: &sqlx::SqlitePool) {
    let mut conns = Vec::new();
    for _ in 0..4 {
        conns.push(pool.acquire().await.unwrap());
    }
    for conn in &mut conns {
        for (pragma, expected) in [("wal_autocheckpoint", 1000), ("busy_timeout", 5000)] {
            let value: i64 = sqlx::query_scalar(&format!("PRAGMA {pragma}")).fetch_one(&mut **conn).await.unwrap();
            assert_eq!(value, expected, "{pragma}");
        }
    }
}

#[tokio::test]
async fn wal_clear_restores_connection_settings() {
    let dir = tempfile::tempdir().unwrap();
    let pool = image_rows_pool(&dir, 30_000).await;
    let conn = sea_orm::SqlxSqliteConnector::from_sqlx_sqlite_pool(pool.clone());
    assert_eq!(db::delete_image_meta_by_kind(&conn, ImageType::Poster).await.unwrap(), 20_000);
    assert_connections_restored(&pool).await;

    // Also when a delete fails.
    sqlx::raw_sql("CREATE TRIGGER t BEFORE DELETE ON image_meta BEGIN SELECT RAISE(ABORT, 'no'); END")
        .execute(&pool)
        .await
        .unwrap();
    assert!(db::delete_image_meta_by_kind(&conn, ImageType::Logo).await.is_err());
    assert_connections_restored(&pool).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_writer_never_gets_a_lock_error() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let dir = tempfile::tempdir().unwrap();
    let pool = image_rows_pool(&dir, 60_000).await;
    let conn = sea_orm::SqlxSqliteConnector::from_sqlx_sqlite_pool(pool.clone());

    let done = Arc::new(AtomicBool::new(false));
    let writer = tokio::spawn({
        let (conn, done) = (conn.clone(), done.clone());
        async move {
            let mut written = 0u64;
            while !done.load(Ordering::Relaxed) {
                let key = format!("imdb/w{written}");
                cache::upsert_meta_db(&conn, &key, None, ImageType::Logo).await.unwrap();
                written += 1;
            }
            written
        }
    });
    let deleted = db::delete_image_meta_by_kind(&conn, ImageType::Poster).await;
    done.store(true, Ordering::Relaxed);
    let written = writer.await.expect("a write failed during the clear");
    assert_eq!(deleted.unwrap(), 40_000);
    assert!(written > 0);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM image_meta").fetch_one(&pool).await.unwrap();
    assert_eq!(left as u64, 20_000 + written);
    assert_connections_restored(&pool).await;
}

async fn count(pool: &sqlx::SqlitePool, kind: ImageType) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM image_meta WHERE image_type = ?")
        .bind(kind.db_value())
        .fetch_one(pool)
        .await
        .unwrap()
}

/// Make the delete fail on its very last row. Earlier batches have committed by
/// then; one big statement or transaction would have been undone entirely.
#[tokio::test]
async fn rows_are_deleted_in_separately_committed_batches() {
    let dir = tempfile::tempdir().unwrap();
    let pool = image_rows_pool(&dir, 30_000).await;
    let conn = sea_orm::SqlxSqliteConnector::from_sqlx_sqlite_pool(pool.clone());
    sqlx::raw_sql(
        "CREATE TRIGGER t BEFORE DELETE ON image_meta WHEN OLD.rowid = 29999 BEGIN SELECT RAISE(ABORT, 'no'); END",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert!(db::delete_image_meta_by_kind(&conn, ImageType::Poster).await.is_err());
    let left = count(&pool, ImageType::Poster).await;
    assert!(0 < left && left < 20_000, "{left} of 20000 rows left");
}

/// `(busy, log, checkpointed)`, in WAL frames.
async fn passive_checkpoint(pool: &sqlx::SqlitePool) -> (i64, i64, i64) {
    sqlx::query_as("PRAGMA wal_checkpoint(PASSIVE)").fetch_one(pool).await.unwrap()
}

#[tokio::test]
async fn large_wal_is_restarted_and_busy_timeout_restored() {
    let dir = tempfile::tempdir().unwrap();
    let pool = image_rows_pool(&dir, 30).await;
    let conn = sea_orm::SqlxSqliteConnector::from_sqlx_sqlite_pool(pool.clone());

    // Grow the WAL past the restart threshold.
    let mut grow = pool.acquire().await.unwrap();
    sqlx::raw_sql(
        "PRAGMA wal_autocheckpoint = 0; CREATE TABLE filler (b BLOB); \
         INSERT INTO filler VALUES (zeroblob(70000000)); PRAGMA wal_autocheckpoint = 1000;",
    )
    .execute(&mut *grow)
    .await
    .unwrap();
    drop(grow);

    // A reader keeps the WAL from being restarted. Nearly all of it is copied, so
    // a restart is attempted, and waits for the reader.
    let mut reader = pool.begin().await.unwrap();
    let _: i64 = sqlx::query_scalar("SELECT count(*) FROM image_meta").fetch_one(&mut *reader).await.unwrap();
    let (_, log, _) = passive_checkpoint(&pool).await;
    assert!(log > 16_384, "{log} frames");

    let start = std::time::Instant::now();
    assert_eq!(db::delete_image_meta_by_kind(&conn, ImageType::Poster).await.unwrap(), 20);
    let took = start.elapsed();
    assert!(took >= Duration::from_millis(90), "no restart was attempted: {took:?}");
    assert!(took < Duration::from_secs(4), "the restart waited for the full busy timeout: {took:?}");
    let (_, log, _) = passive_checkpoint(&pool).await;
    assert!(log > 16_384, "restarted under a reader: {log} frames");
    reader.rollback().await.unwrap();
    assert_connections_restored(&pool).await;

    // With the reader gone the restart succeeds, and the next write starts over.
    assert_eq!(db::delete_image_meta_by_kind(&conn, ImageType::Logo).await.unwrap(), 10);
    cache::upsert_meta_db(&conn, "imdb/tt1", None, ImageType::Logo).await.unwrap();
    let (_, log, _) = passive_checkpoint(&pool).await;
    assert!(log < 100, "WAL was not restarted: {log} frames");
    assert_connections_restored(&pool).await;
}
