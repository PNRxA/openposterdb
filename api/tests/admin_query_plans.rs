//! The admin queries must stay cheap with millions of images: no scan of the
//! `image_meta` table and no sort of all its rows. Each test runs the real function
//! and asks SQLite how it executes the very statements that were sent.

mod common;

use std::sync::Mutex;

use openposterdb_api::cache::{title_file_match, ImageType};
use openposterdb_api::id::IdType;
use openposterdb_api::services::cache_stats;
use openposterdb_api::services::cdn_stats::CdnStats;
use openposterdb_api::services::db::{self, ImageMetaFilter, ImageMetaSort, ImageSize, SortOrder};
use openposterdb_api::services::usage::UsageRange;
use sea_orm::prelude::async_trait::async_trait;
use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, DbErr, ExecResult, QueryResult, Statement};

const BY_UPDATED: &str = "idx_image_meta_type_updated";
const BY_CREATED: &str = "idx_image_meta_type_created";

/// Passes statements on to the database and keeps a copy.
struct Recorder<'a> {
    db: &'a DatabaseConnection,
    sent: Mutex<Vec<Statement>>,
}

#[async_trait]
impl ConnectionTrait for Recorder<'_> {
    fn get_database_backend(&self) -> DbBackend {
        self.db.get_database_backend()
    }
    async fn execute(&self, stmt: Statement) -> Result<ExecResult, DbErr> {
        self.sent.lock().unwrap().push(stmt.clone());
        self.db.execute(stmt).await
    }
    async fn execute_unprepared(&self, sql: &str) -> Result<ExecResult, DbErr> {
        self.db.execute_unprepared(sql).await
    }
    async fn query_one(&self, stmt: Statement) -> Result<Option<QueryResult>, DbErr> {
        self.sent.lock().unwrap().push(stmt.clone());
        self.db.query_one(stmt).await
    }
    async fn query_all(&self, stmt: Statement) -> Result<Vec<QueryResult>, DbErr> {
        self.sent.lock().unwrap().push(stmt.clone());
        self.db.query_all(stmt).await
    }
}

impl<'a> Recorder<'a> {
    fn new(db: &'a DatabaseConnection) -> Self {
        Self { db, sent: Mutex::default() }
    }

    /// The query plan of each statement sent, one string per statement.
    async fn plans(self) -> Vec<String> {
        let mut plans = Vec::new();
        for mut stmt in self.sent.into_inner().unwrap() {
            stmt.sql = format!("EXPLAIN QUERY PLAN {}", stmt.sql);
            let rows = self.db.query_all(stmt).await.unwrap();
            let steps: Vec<String> = rows.iter().map(|r| r.try_get("", "detail").unwrap()).collect();
            plans.push(steps.join("; "));
        }
        plans
    }
}

/// `n` posters, all of them recent.
async fn seed(db: &DatabaseConnection, n: u32) {
    db.execute_unprepared(&format!(
        "WITH RECURSIVE i(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM i WHERE n < {n}) \
         INSERT INTO image_meta (cache_key, image_type, created_at, updated_at) \
         SELECT 'imdb/tt' || n || '@i.zm', 'p', n, n / 3 FROM i"
    ))
    .await
    .unwrap();
}

/// Plans of the count and of the page query.
async fn list_plans(db: &DatabaseConnection, filter: &ImageMetaFilter) -> [String; 2] {
    let recorder = Recorder::new(db);
    let (items, _) = db::list_image_meta_by_kind(&recorder, ImageType::Poster, filter, 1, 50).await.unwrap();
    assert!(!items.is_empty(), "{filter:?}");
    recorder.plans().await.try_into().unwrap()
}

#[tokio::test]
async fn lists_are_served_by_an_index() {
    let (_app, state) = common::setup_test_app().await;
    seed(&state.db, 10_001).await;

    let filters = [
        ImageMetaFilter::default(),
        ImageMetaFilter { id_contains: Some("tt1".into()), ..Default::default() },
        ImageMetaFilter { id_type: Some(IdType::Imdb), size: Some(ImageSize::Medium), ..Default::default() },
        ImageMetaFilter { updated_since: Some(1), ..Default::default() },
    ];
    for filter in filters {
        for order in [SortOrder::Desc, SortOrder::Asc] {
            let filter = ImageMetaFilter { sort: ImageMetaSort::Updated, order, ..filter.clone() };
            let [count, page] = list_plans(&state.db, &filter).await;
            assert!(count.starts_with("SEARCH image_meta USING COVERING INDEX"), "{filter:?}: {count}");
            assert!(page.starts_with(&format!("SEARCH image_meta USING INDEX {BY_UPDATED}")), "{filter:?}: {page}");
            assert!(!page.contains("TEMP B-TREE"), "{filter:?}: {page}");
        }
    }

    // By creation: many matches come off the index in order, sorting only ties...
    for updated_since in [None, Some(0)] {
        for order in [SortOrder::Desc, SortOrder::Asc] {
            let filter = ImageMetaFilter { updated_since, order, ..Default::default() };
            let [_, page] = list_plans(&state.db, &filter).await;
            assert!(page.starts_with(&format!("SEARCH image_meta USING INDEX {BY_CREATED}")), "{filter:?}: {page}");
            assert!(!page.contains("B-TREE FOR ORDER BY"), "{filter:?}: {page}");
        }
    }
    // ...while few are picked out of the other index, which holds the keys, then sorted.
    let few = ImageMetaFilter { id_contains: Some("tt1".into()), ..Default::default() };
    let [_, page] = list_plans(&state.db, &few).await;
    assert!(page.starts_with(&format!("SEARCH image_meta USING INDEX {BY_UPDATED}")), "{page}");
}

#[tokio::test]
async fn stats_count_from_an_index() {
    let (_app, state) = common::setup_test_app().await;
    let recorder = Recorder::new(&state.db);
    db::count_image_meta_by_kind(&recorder).await.unwrap();
    let plans = recorder.plans().await;
    assert_eq!(plans.len(), 1);
    assert!(plans[0].starts_with("SCAN image_meta USING COVERING INDEX"), "{plans:?}");
    assert!(!plans[0].contains("TEMP B-TREE"), "{plans:?}");
}

#[tokio::test]
async fn cache_stats_read_indexes_in_pages() {
    let (_app, state) = common::setup_test_app().await;
    seed(&state.db, 10_001).await;
    let insert = "INSERT INTO available_ratings (id_key, sources, updated_at) VALUES ('imdb/tt1', 'i', 1)";
    state.db.execute_unprepared(insert).await.unwrap();
    let recorder = Recorder::new(&state.db);
    cache_stats::compute(&recorder, 86_400).await.unwrap();
    for plan in recorder.plans().await {
        assert!(!plan.contains("TEMP B-TREE"), "{plan}");
        let expected = if plan.contains("available_ratings") {
            "SEARCH available_ratings USING INTEGER PRIMARY KEY"
        } else if plan.contains("api_keys") {
            "SCAN api_keys"
        } else {
            "SEARCH image_meta USING COVERING INDEX"
        };
        assert!(plan.starts_with(expected), "{plan}");
    }
}

/// Only the summary of everything fetched reads the whole table, which is small.
#[tokio::test]
async fn cdn_stats_read_their_range() {
    let (_app, state) = common::setup_test_app().await;
    let insert = "INSERT INTO usage_cdn VALUES (0, 'p', 1, 1, 0, 1, 1), (3600, 'p', 1, 1, 0, 1, 1); \
                  INSERT INTO usage_images (hour, kind, hits) VALUES (0, 'p', 1), (3600, 'p', 1)";
    state.db.execute_unprepared(insert).await.unwrap();
    let recorder = Recorder::new(&state.db);
    let stats = CdnStats::new("zone".into(), "token".into(), reqwest::Client::new());
    let report = stats.report(&recorder, UsageRange::Day, 7200).await.unwrap();
    assert!(report.combined.is_some());
    let (summaries, others): (Vec<_>, Vec<_>) = recorder.plans().await.into_iter().partition(|p| p == "SCAN usage_cdn");
    assert_eq!((summaries.len(), others.len()), (1, 3));
    for plan in others {
        assert!(plan.contains("SEARCH usage_cdn USING PRIMARY KEY (hour>? AND hour<?)"), "{plan}");
        assert!(!plan.contains("SCAN usage_"), "{plan}");
    }
}

#[tokio::test]
async fn title_keys_are_exact_and_read_from_the_primary_key() {
    let (_app, state) = common::setup_test_app().await;
    let values = [
        "tt1", "tt1@", "tt1@i.zm", "tt1_t_de@i", "tt1_l@i", "tt1_", // the title
        "tt", "tt12@i", "tt1-S1E1@i", "tt1A@i", "tt1a@i", "tt1`@i", "tt1^@i", "tt1:x", "tt1é@i", "TT1@i", "tt0@i", "tt2@i",
    ];
    let sql = values.map(|v| format!("('imdb/{v}', 'p', 1, 1), ('tmdb/{v}', 'p', 1, 1)")).join(",");
    state
        .db
        .execute_unprepared(&format!("INSERT INTO image_meta (cache_key, image_type, created_at, updated_at) VALUES {sql}"))
        .await
        .unwrap();

    let recorder = Recorder::new(&state.db);
    let mut found: Vec<String> =
        db::title_cache_keys(&recorder, "imdb", "tt1").await.unwrap().into_iter().map(|(key, _)| key).collect();
    found.sort();
    let mut expected: Vec<String> =
        values.iter().filter(|v| title_file_match(v, "tt1")).map(|v| format!("imdb/{v}")).collect();
    expected.sort();
    assert_eq!(expected.len(), 6);
    assert_eq!(found, expected);

    // Enough keys that a poor plan would rather look at every row of the kind.
    let mut keys = found;
    keys.extend((0..200).map(|i| format!("imdb/none{i}")));
    assert_eq!(db::delete_image_meta_keys(&recorder, keys).await.unwrap(), 6);

    for plan in recorder.plans().await {
        assert!(plan.contains("sqlite_autoindex_image_meta_1 (cache_key"), "{plan}");
        assert!(!plan.contains("SCAN") && !plan.contains("image_type="), "{plan}");
    }
}
