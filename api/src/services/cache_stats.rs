//! Statistics about the cached images, for the admin pages.
//!
//! There can be millions of images, so the rows are read in pages. Each page is a
//! statement of its own: no transaction stays open, which would keep the WAL from being
//! reset, and other work gets its turn in between. The price is that an image rendered
//! meanwhile can be missed.

use std::collections::{BTreeMap, HashMap};

use sea_orm::{ConnectionTrait, DbBackend, QueryResult, Statement, Value};
use serde::Serialize;

use crate::cache::{self, ImageType};
use crate::error::AppError;
use crate::image::cache_key::{self, ParsedKey};
use crate::services::ratings::RatingSource;

const DAY: i64 = 86_400;
const DAILY_DAYS: usize = 30;
const TOP_TITLES: usize = 10;
const PAGE_ROWS: i64 = 2000;

#[derive(Debug, Serialize)]
pub struct ValueCount {
    pub value: String,
    pub count: u64,
}

#[derive(Debug, Serialize)]
pub struct DailyImages {
    pub date: String,
    pub first_cached: u64,
    pub last_rendered: u64,
    /// Those of `last_rendered` that weren't new: they replaced an earlier render.
    pub updated: u64,
}

#[derive(Debug, Serialize)]
pub struct Breakdowns {
    pub id_type: Vec<ValueCount>,
    pub image_size: Vec<ValueCount>,
    /// Posters and logos. Other kinds are the same in every language.
    pub language: Vec<ValueCount>,
    pub badge_style: Vec<ValueCount>,
    /// The preferred source, which is not always the one that had the artwork.
    pub image_source: Vec<ValueCount>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct TopTitle {
    pub id_type: String,
    pub id_value: String,
    pub variants: u64,
}

#[derive(Debug, Serialize)]
pub struct DecadeTitles {
    pub decade: i32,
    pub titles: u64,
}

#[derive(Debug, Serialize)]
pub struct SourceTitles {
    pub source: &'static str,
    pub titles: u64,
}

#[derive(Debug, Serialize)]
pub struct RatingsCoverage {
    pub titles: u64,
    pub sources: Vec<SourceTitles>,
}

#[derive(Debug, Serialize)]
pub struct ApiKeyActivity {
    pub active_7d: i64,
    pub active_30d: i64,
    pub idle: i64,
    pub never_used: i64,
}

/// Body of `GET /api/admin/stats/cache`.
#[derive(Debug, Serialize)]
pub struct CacheStats {
    pub generated_at: i64,
    pub by_kind: BTreeMap<&'static str, u64>,
    pub daily: Vec<DailyImages>,
    pub breakdowns: Breakdowns,
    pub unparsed_images: u64,
    pub top_titles: Vec<TopTitle>,
    pub decades: Vec<DecadeTitles>,
    pub titles_without_date: u64,
    pub ratings: RatingsCoverage,
    pub api_keys: ApiKeyActivity,
}

pub async fn compute(db: &impl ConnectionTrait, now: i64) -> Result<CacheStats, AppError> {
    let first_day = now - now.rem_euclid(DAY) - (DAILY_DAYS as i64 - 1) * DAY;
    let mut images = ImageCounts::new(first_day);
    for kind in ImageType::ALL {
        count_images(db, kind, &mut images).await?;
    }
    let ImageCounts { by_kind, last_rendered, updated, id_type, image_size, language, badge_style, image_source, unparsed, .. } =
        images;

    let mut daily = Vec::with_capacity(DAILY_DAYS);
    for ((start, last_rendered), updated) in (first_day..).step_by(DAY as usize).zip(last_rendered).zip(updated) {
        daily.push(DailyImages {
            date: chrono::DateTime::from_timestamp(start, 0).unwrap_or_default().format("%Y-%m-%d").to_string(),
            first_cached: count_created(db, start).await?,
            last_rendered,
            updated,
        });
    }

    let titles = count_titles(db).await?;
    Ok(CacheStats {
        generated_at: now,
        by_kind,
        daily,
        breakdowns: Breakdowns {
            id_type: by_count(id_type),
            image_size: by_count(image_size),
            language: by_count(language),
            badge_style: by_count(badge_style),
            image_source: by_count(image_source),
        },
        unparsed_images: unparsed,
        top_titles: top_titles(db).await?,
        decades: titles.decades.into_iter().map(|(decade, titles)| DecadeTitles { decade, titles }).collect(),
        titles_without_date: titles.without_date,
        ratings: titles.ratings,
        api_keys: count_api_keys(db, now).await?,
    })
}

async fn query(
    db: &impl ConnectionTrait,
    sql: &str,
    values: impl IntoIterator<Item = Value>,
) -> Result<Vec<QueryResult>, AppError> {
    Ok(db.query_all(Statement::from_sql_and_values(DbBackend::Sqlite, sql, values)).await?)
}

type Tally = HashMap<String, u64>;

fn add(tally: &mut Tally, value: &str, n: u64) {
    match tally.get_mut(value) {
        Some(count) => *count += n,
        None => {
            tally.insert(value.to_string(), n);
        }
    }
}

/// Highest count first.
fn by_count(tally: Tally) -> Vec<ValueCount> {
    let mut counts: Vec<_> = tally.into_iter().map(|(value, count)| ValueCount { value, count }).collect();
    counts.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.value.cmp(&b.value)));
    counts
}

/// Limits the memory for [`ImageCounts::endings`].
const MAX_ENDINGS: usize = 10_000;

struct ImageCounts {
    first_day: i64,
    by_kind: BTreeMap<&'static str, u64>,
    last_rendered: [u64; DAILY_DAYS],
    updated: [u64; DAILY_DAYS],
    id_type: Tally,
    image_size: Tally,
    language: Tally,
    badge_style: Tally,
    image_source: Tally,
    unparsed: u64,
    /// Images of the current kind by what follows the title id in their key. Many
    /// share it, and it alone decides how the key is parsed, so that this is done
    /// once for all of them.
    endings: Tally,
}

impl ImageCounts {
    fn new(first_day: i64) -> Self {
        Self {
            first_day,
            by_kind: ImageType::ALL.into_iter().map(|kind| (kind.label(), 0)).collect(),
            last_rendered: [0; DAILY_DAYS],
            updated: [0; DAILY_DAYS],
            id_type: Tally::new(),
            image_size: Tally::new(),
            language: Tally::new(),
            badge_style: Tally::new(),
            image_source: Tally::new(),
            unparsed: 0,
            endings: Tally::new(),
        }
    }

    fn add(&mut self, kind: ImageType, cache_key: &str, updated_at: i64, is_update: bool) {
        *self.by_kind.entry(kind.label()).or_default() += 1;
        if let Ok(day) = usize::try_from((updated_at - self.first_day).div_euclid(DAY))
            && day < DAILY_DAYS
        {
            self.last_rendered[day] += 1;
            self.updated[day] += u64::from(is_update);
        }
        let (id_type, cache_value) = cache_key.split_once('/').unwrap_or(("", cache_key));
        add(&mut self.id_type, id_type, 1);
        add(&mut self.endings, &cache_value[cache::title_id(cache_value).len()..], 1);
        if self.endings.len() >= MAX_ENDINGS {
            self.parse_endings(kind);
        }
    }

    fn parse_endings(&mut self, kind: ImageType) {
        for (ending, n) in std::mem::take(&mut self.endings) {
            // Any title id will do.
            let cache_value = format!("0{ending}");
            let Some(ParsedKey { settings, image_size, fanart_fallback, .. }) = cache_key::parse(kind, &cache_value) else {
                self.unparsed += n;
                continue;
            };
            let badge_style = match kind {
                ImageType::Poster => settings.poster_badge_style,
                ImageType::Logo => settings.logo_badge_style,
                ImageType::Backdrop => settings.backdrop_badge_style,
                ImageType::Episode => settings.episode_badge_style,
            };
            add(&mut self.image_size, image_size.query_str(), n);
            add(&mut self.badge_style, badge_style.as_str(), n);
            add(&mut self.image_source, settings.image_source.as_str(), n);
            // The key of a textless fanart poster doesn't tell the language.
            let is_textless_fanart = settings.textless && settings.image_source.is_fanart() && !fanart_fallback;
            if matches!(kind, ImageType::Poster | ImageType::Logo) && !is_textless_fanart {
                add(&mut self.language, &settings.lang, n);
            }
        }
    }
}

/// Go through all images of a kind, last rendered first. An image that is rendered
/// again meanwhile moves to the front, so none is counted twice.
async fn count_images(db: &impl ConnectionTrait, kind: ImageType, counts: &mut ImageCounts) -> Result<(), AppError> {
    // `created_at` is not in the index that the rows are read through. `CASE` has SQLite
    // look it up only for images rendered on one of the days that are counted.
    let columns = "updated_at, cache_key, CASE WHEN updated_at >= ? THEN updated_at > created_at ELSE 0 END AS is_update";
    let same_second = format!(
        "SELECT {columns} FROM image_meta WHERE image_type = ? AND updated_at = ? AND cache_key > ? \
         ORDER BY cache_key LIMIT ?"
    );
    let older = format!(
        "SELECT {columns} FROM image_meta WHERE image_type = ? AND updated_at < ? \
         ORDER BY updated_at DESC, cache_key LIMIT ?"
    );
    let first_day = counts.first_day;
    let mut last = (i64::MAX, String::new());
    loop {
        // The rest of the images from the same second, then older ones. Two queries,
        // as one for both would go over all images from that second again.
        let mut rows = query(
            db,
            &same_second,
            [first_day.into(), kind.db_value().into(), last.0.into(), last.1.clone().into(), PAGE_ROWS.into()],
        )
        .await?;
        if rows.is_empty() {
            rows = query(
                db,
                &older,
                [first_day.into(), kind.db_value().into(), last.0.into(), PAGE_ROWS.into()],
            )
            .await?;
        }
        if rows.is_empty() {
            counts.parse_endings(kind);
            return Ok(());
        }
        for row in rows {
            last = (row.try_get("", "updated_at")?, row.try_get("", "cache_key")?);
            counts.add(kind, &last.1, last.0, row.try_get::<i64>("", "is_update")? != 0);
        }
    }
}

/// The number of images first cached on the day that begins at `start`.
async fn count_created(db: &impl ConnectionTrait, start: i64) -> Result<u64, AppError> {
    let mut count = 0;
    for kind in ImageType::ALL {
        let sql = "SELECT COUNT(*) AS n FROM image_meta WHERE image_type = ? AND created_at >= ? AND created_at < ?";
        for row in query(db, sql, [kind.db_value().into(), start.into(), (start + DAY).into()]).await? {
            count += row.try_get::<i64>("", "n")? as u64;
        }
    }
    Ok(count)
}

/// The titles with the most images, of whatever kind.
async fn top_titles(db: &impl ConnectionTrait) -> Result<Vec<TopTitle>, AppError> {
    let mut variants = VariantCounts::default();
    let mut last = String::new();
    loop {
        let sql = "SELECT cache_key FROM image_meta WHERE cache_key > ? ORDER BY cache_key LIMIT ?";
        let rows = query(db, sql, [last.clone().into(), PAGE_ROWS.into()]).await?;
        if rows.is_empty() {
            return Ok(variants.finish());
        }
        for row in rows {
            last = row.try_get("", "cache_key")?;
            variants.add(&last);
        }
    }
}

/// Counts the images of each title from the sorted cache keys, remembering only the
/// best titles and those that may have more to come.
#[derive(Default)]
struct VariantCounts {
    /// The current title and those whose keys it is in between: `tt1A@` sorts between
    /// `tt1@` and `tt1_t_de@`. Each begins with the one before it.
    open: Vec<(String, u64)>,
    top: Vec<(String, u64)>,
}

impl VariantCounts {
    fn add(&mut self, cache_key: &str) {
        // The id type contains neither of the characters that end a title id.
        let title = cache::title_id(cache_key);
        while let Some((open, count)) = self.open.last_mut() {
            if open == title {
                *count += 1;
                return;
            }
            if title.starts_with(open.as_str()) {
                break;
            }
            self.close();
        }
        self.open.push((title.to_string(), 1));
    }

    fn close(&mut self) {
        if let Some(title) = self.open.pop() {
            let rank = self.top.partition_point(|other| other.1 >= title.1);
            if rank < TOP_TITLES {
                self.top.insert(rank, title);
                self.top.truncate(TOP_TITLES);
            }
        }
    }

    fn finish(mut self) -> Vec<TopTitle> {
        while !self.open.is_empty() {
            self.close();
        }
        self.top
            .into_iter()
            .map(|(title, variants)| {
                let (id_type, id_value) = title.split_once('/').unwrap_or(("", &title));
                TopTitle { id_type: id_type.into(), id_value: id_value.into(), variants }
            })
            .collect()
    }
}

struct TitleCounts {
    decades: BTreeMap<i32, u64>,
    without_date: u64,
    ratings: RatingsCoverage,
}

/// Go through the `available_ratings` index, which has a row per title and id form.
async fn count_titles(db: &impl ConnectionTrait) -> Result<TitleCounts, AppError> {
    let mut decades = BTreeMap::new();
    let (mut titles, mut without_date) = (0, 0);
    let mut sources: HashMap<&'static str, u64> = HashMap::new();
    let mut last = 0_i64;
    loop {
        let sql = "SELECT rowid AS id, sources, release_date FROM available_ratings WHERE rowid > ? ORDER BY rowid LIMIT ?";
        let rows = query(db, sql, [last.into(), PAGE_ROWS.into()]).await?;
        if rows.is_empty() {
            break;
        }
        for row in rows {
            last = row.try_get("", "id")?;
            titles += 1;
            let date: Option<String> = row.try_get("", "release_date")?;
            match date.as_deref().and_then(release_year) {
                Some(year) => *decades.entry(year - year % 10).or_default() += 1,
                None => without_date += 1,
            }
            let chars: String = row.try_get("", "sources")?;
            for source in chars.chars().filter_map(RatingSource::from_cache_char) {
                *sources.entry(source.key()).or_default() += 1;
            }
        }
    }
    let mut sources: Vec<_> = sources.into_iter().map(|(source, titles)| SourceTitles { source, titles }).collect();
    sources.sort_by(|a, b| b.titles.cmp(&a.titles).then_with(|| a.source.cmp(b.source)));
    Ok(TitleCounts { decades, without_date, ratings: RatingsCoverage { titles, sources } })
}

/// The year of a `YYYY-MM-DD` date.
fn release_year(date: &str) -> Option<i32> {
    date.split_once('-')?.0.parse().ok().filter(|year| (1000..=9999).contains(year))
}

async fn count_api_keys(db: &impl ConnectionTrait, now: i64) -> Result<ApiKeyActivity, AppError> {
    // As the times are stored, which sort like the times themselves.
    let days_ago = |days| {
        let time = chrono::DateTime::from_timestamp(now - days * DAY, 0).unwrap_or_default();
        Value::from(time.format("%Y-%m-%d %H:%M:%S").to_string())
    };
    let sql = "SELECT COUNT(*) FILTER (WHERE last_used_at >= ?1) AS active_7d, \
               COUNT(*) FILTER (WHERE last_used_at >= ?2 AND last_used_at < ?1) AS active_30d, \
               COUNT(*) FILTER (WHERE last_used_at < ?2) AS idle, \
               COUNT(*) FILTER (WHERE last_used_at IS NULL) AS never_used FROM api_keys";
    let row = query(db, sql, [days_ago(7), days_ago(30)]).await?;
    let get = |column| row.first().map_or(Ok(0), |row| row.try_get("", column));
    Ok(ApiKeyActivity {
        active_7d: get("active_7d")?,
        active_30d: get("active_30d")?,
        idle: get("idle")?,
        never_used: get("never_used")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variants_are_counted_across_titles_in_between() {
        let mut keys = vec!["imdb/tt1", "imdb/tt1@i", "imdb/tt10@i", "imdb/tt1A@i", "imdb/tt1AB@i", "imdb/tt1A_l@i",
            "imdb/tt1_b_t@i", "imdb/tt1_l_t_en@i", "imdb/tt2@i", "tmdb/tt1@i"];
        keys.sort();
        let mut variants = VariantCounts::default();
        for key in keys {
            variants.add(key);
        }
        let found: Vec<_> = variants.finish().into_iter().map(|t| (t.id_type, t.id_value, t.variants)).collect();
        let title = |id_type: &str, id: &str, n| (id_type.to_string(), id.to_string(), n);
        assert_eq!(found[..2], [title("imdb", "tt1", 4), title("imdb", "tt1A", 2)]);
        assert_eq!(found.len(), 6);
    }

    #[test]
    fn release_year_needs_a_real_date() {
        assert_eq!(release_year("1994-09-23"), Some(1994));
        for date in ["", "1994", "0000-00-00", "soon-ish", "-5-01-01"] {
            assert_eq!(release_year(date), None, "{date}");
        }
    }
}
