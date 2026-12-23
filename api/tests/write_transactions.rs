//! Transactions that read before they write must wait for other writers rather
//! than fail with "database is locked". Needs a database on disk with several
//! connections: the in-memory one has a single connection and so no contention.

mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use openposterdb_api::services::db;
use openposterdb_api::{build_app, AppState};
use sea_orm::{ConnectionTrait, DatabaseConnection, SqlxSqliteConnector, TransactionTrait};
use tower::ServiceExt;

const WRITE: &str = "INSERT INTO global_settings (key, value) VALUES ('k', 'v') \
                     ON CONFLICT(key) DO UPDATE SET value = value || 'v'";
const HOLD: Duration = Duration::from_millis(200);

async fn file_db() -> (DatabaseConnection, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let pool = common::file_backed_pool(&dir).await;
    (SqlxSqliteConnector::from_sqlx_sqlite_pool(pool), dir)
}

/// Take the write lock on another connection and release it after [`HOLD`].
/// Returns once the lock is held.
async fn hold_write_lock(db: &DatabaseConnection) -> tokio::task::JoinHandle<()> {
    let txn = db.begin().await.unwrap();
    txn.execute_unprepared(WRITE).await.unwrap();
    tokio::spawn(async move {
        tokio::time::sleep(HOLD).await;
        txn.commit().await.unwrap();
    })
}

fn is_locked<T>(result: Result<T, sea_orm::DbErr>) -> bool {
    result.is_err_and(|e| e.to_string().contains("database is locked"))
}

/// The behaviour `begin_write` exists to avoid.
#[tokio::test]
async fn plain_begin_fails_when_writing_after_a_read() {
    let (db, _dir) = file_db().await;

    // Another writer holds the lock: no waiting, despite the busy timeout.
    let txn = db.begin().await.unwrap();
    db::count_admin_users(&txn).await.unwrap();
    let holder = db.begin().await.unwrap();
    holder.execute_unprepared(WRITE).await.unwrap();
    assert!(is_locked(txn.execute_unprepared(WRITE).await));

    // Nor does it help that the other writer has finished.
    holder.commit().await.unwrap();
    assert!(is_locked(txn.execute_unprepared(WRITE).await));
}

#[tokio::test]
async fn begin_write_waits_for_the_lock_and_then_holds_it() {
    let (db, _dir) = file_db().await;
    let start = Instant::now();
    let holder = hold_write_lock(&db).await;
    let txn = db::begin_write(&db).await.unwrap();
    assert!(start.elapsed() >= HOLD, "did not wait for the lock");
    holder.await.unwrap();

    // Another write now has to wait until this transaction is done.
    let other = tokio::spawn({
        let db = db.clone();
        async move { db.execute_unprepared(WRITE).await.map(|_| ()) }
    });
    db::count_admin_users(&txn).await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!other.is_finished(), "the write lock is not held");
    txn.execute_unprepared(WRITE).await.unwrap();
    txn.commit().await.unwrap();
    other.await.unwrap().unwrap();
}

#[tokio::test]
async fn first_admin_creation_waits_for_another_writer() {
    let (db, _dir) = file_db().await;
    let holder = hold_write_lock(&db).await;
    db::create_first_admin_user(&db, "admin", "hash").await.unwrap();
    holder.await.unwrap();
}

/// The app on a database on disk, and a valid refresh token.
async fn refresh_setup() -> (axum::Router, DatabaseConnection, String, tempfile::TempDir) {
    let (db, dir) = file_db().await;
    let (_, state) = common::setup_test_app().await;
    let state: AppState = AppState { db: db.clone(), ..(*state).clone() };
    let app = build_app(Arc::new(state));
    let req = Request::builder()
        .method("POST")
        .uri("/api/auth/setup")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"username": "admin", "password": "testpassword123"}"#))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let cookie = common::extract_set_cookie(res.headers()).unwrap();
    let token = common::extract_refresh_token(&cookie).unwrap();
    (app, db, token, dir)
}

async fn refresh(app: &axum::Router, token: &str) -> StatusCode {
    let req = Request::builder()
        .method("POST")
        .uri("/api/auth/refresh")
        .header("cookie", format!("refresh_token={token}"))
        .body(Body::empty())
        .unwrap();
    app.clone().oneshot(req).await.unwrap().status()
}

#[tokio::test]
async fn refresh_waits_for_another_writer() {
    let (app, db, token, _dir) = refresh_setup().await;
    let holder = hold_write_lock(&db).await;
    assert_eq!(refresh(&app, &token).await, StatusCode::OK);
    holder.await.unwrap();
}

#[tokio::test]
async fn unknown_refresh_token_does_not_wait_for_the_write_lock() {
    let (app, db, _token, _dir) = refresh_setup().await;
    let holder = db.begin().await.unwrap();
    holder.execute_unprepared(WRITE).await.unwrap();
    let status = tokio::time::timeout(Duration::from_secs(3), refresh(&app, "junk")).await;
    assert_eq!(status.expect("waited for the lock"), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn parallel_refreshes_with_one_token_have_one_winner() {
    let (app, db, token, _dir) = refresh_setup().await;
    // Both find the token before either can use it up.
    let holder = hold_write_lock(&db).await;
    let (a, b) = tokio::join!(refresh(&app, &token), refresh(&app, &token));
    holder.await.unwrap();
    let mut statuses = [a, b];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::OK, StatusCode::UNAUTHORIZED]);
}
