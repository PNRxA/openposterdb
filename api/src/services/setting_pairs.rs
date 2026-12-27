//! Which settings are chosen together in one request.
//!
//! A setting is chosen if the URL or the API key's own settings change it from the
//! server's default. A key saves all settings at once, and the URL builder of the web
//! interface always adds some, so those left at their default would seem to belong
//! together otherwise.
//!
//! Counted by UTC day and kind of image, for pairs of settings and for pairs of values.

use std::collections::{BTreeMap, HashMap};

use sea_orm::ConnectionTrait;
use serde::Serialize;

use super::usage::{sql_with, SettingOrigin, SettingValue, UsageRange, UsedSetting, ANY_SOURCE};
use crate::cache::ImageType;
use crate::error::AppError;

/// A setting (without a value) or a value of one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Choice {
    setting: &'static str,
    value: Option<SettingValue>,
}

/// Paired with itself, it counts all requests.
const ALL: Choice = Choice { setting: "", value: None };
/// Paired with itself, it counts the requests that choose any setting.
const ANY: Choice = Choice { setting: "*", value: None };

impl Choice {
    /// As saved in `usage_setting_pairs`.
    fn code(&self) -> String {
        match self.value {
            None => self.setting.to_string(),
            Some(SettingValue::Code(code)) => format!("{}={code}", self.setting),
            Some(SettingValue::Number(n)) => format!("{}={n}", self.setting),
        }
    }
}

pub type Pair = (Choice, Choice);

/// A pair as it is saved: each has one order only.
pub(super) fn codes(&(a, b): &Pair) -> [String; 2] {
    let mut codes = [a.code(), b.code()];
    codes.sort_unstable();
    codes
}

/// Whether a setting has an effect on this kind of image.
pub fn applies_to(setting: &str, kind: ImageType) -> bool {
    match setting {
        "position" | "badge_direction" => kind != ImageType::Logo,
        "image_source" => kind != ImageType::Episode,
        "lang" => matches!(kind, ImageType::Poster | ImageType::Logo),
        "textless" | "split" | "fit" => kind == ImageType::Poster,
        "edge_inset_x" | "edge_inset_y" => kind == ImageType::Backdrop,
        "blur" => kind == ImageType::Episode,
        _ => true,
    }
}

/// What to count for a request that used these settings. A choice paired with itself
/// counts on its own.
pub fn pairs(used: &[UsedSetting]) -> Vec<Pair> {
    let mut settings: Vec<Choice> = Vec::new();
    let mut chosen: Vec<Choice> = Vec::new();
    for u in used {
        if !matches!(u.origin, SettingOrigin::Url | SettingOrigin::ApiKey) {
            continue;
        }
        let setting = Choice { setting: u.setting, value: None };
        if !settings.contains(&setting) {
            settings.push(setting);
        }
        // Too many values of little interest, and the stand-in for all sources.
        if !u.setting.starts_with("edge_inset") && u.value != SettingValue::Code(ANY_SOURCE) {
            chosen.push(Choice { setting: u.setting, value: Some(u.value) });
        }
    }

    let mut pairs = vec![(ALL, ALL)];
    if !settings.is_empty() {
        pairs.push((ANY, ANY));
    }
    for list in [&settings, &chosen] {
        for (i, &a) in list.iter().enumerate() {
            pairs.push((a, a));
            pairs.extend(list[i + 1..].iter().map(|&b| (a, b)));
        }
    }
    pairs
}

// --- Report ---

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct ReportedChoice {
    pub setting: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

impl ReportedChoice {
    fn parse(code: &str) -> Self {
        match code.split_once('=') {
            Some((setting, value)) => Self { setting: setting.into(), value: Some(value.into()) },
            None => Self { setting: code.into(), value: None },
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ChoiceUsage {
    #[serde(flatten)]
    pub choice: ReportedChoice,
    pub requests: i64,
}

#[derive(Debug, Serialize)]
pub struct PairUsage {
    pub a: ReportedChoice,
    pub b: ReportedChoice,
    pub requests: i64,
    /// Requests with `a`, for the kinds of images that both have an effect on.
    pub a_requests: i64,
    pub b_requests: i64,
    /// How many there would be if the two had nothing to do with each other.
    pub expected: f64,
}

/// Body of `GET /api/admin/stats/settings`. Lists have the most used first.
#[derive(Debug, Default, Serialize)]
pub struct SettingPairsReport {
    pub range: &'static str,
    /// Requests with a valid key and valid settings.
    pub requests: i64,
    /// Those that choose any setting.
    pub requests_with_choice: i64,
    pub settings: Vec<ChoiceUsage>,
    /// All pairs that can meet, also if they never did.
    pub setting_pairs: Vec<PairUsage>,
    pub values: Vec<ChoiceUsage>,
    pub value_pairs: Vec<PairUsage>,
}

/// `range` has to be made of whole days.
pub async fn report(db: &impl ConnectionTrait, range: UsageRange, now: i64) -> Result<SettingPairsReport, AppError> {
    if range == UsageRange::Day {
        return Err(AppError::BadRequest("range must be 7d, 30d or 90d".into()));
    }
    let (start, end) = range.bounds(now);
    let sql = "SELECT kind, a, b, SUM(requests) AS requests FROM usage_setting_pairs \
               WHERE hour >= ? AND hour < ? GROUP BY kind, a, b";
    let mut alone: HashMap<(String, String), i64> = HashMap::new();
    let mut together: Vec<(String, String, String, i64)> = Vec::new();
    for row in db.query_all(sql_with(sql, [start.into(), end.into()])).await? {
        let (kind, a, b): (String, String, String) =
            (row.try_get("", "kind")?, row.try_get("", "a")?, row.try_get("", "b")?);
        let requests = row.try_get("", "requests")?;
        if a == b {
            alone.insert((kind, a), requests);
        } else {
            together.push((kind, a, b, requests));
        }
    }

    let mut report = SettingPairsReport { range: range.as_str(), ..Default::default() };
    let mut totals: BTreeMap<String, i64> = BTreeMap::new();
    // Per kind of image: a poster setting and an episode setting never meet, and one
    // for posters only is not rare just because there are many logos.
    let mut kinds: Vec<(ImageType, i64)> = Vec::new();
    for ((kind, code), &n) in &alone {
        match code.as_str() {
            "" => {
                report.requests += n;
                kinds.extend(ImageType::ALL.into_iter().find(|k| k.db_value() == kind).map(|k| (k, n)));
            }
            "*" => report.requests_with_choice += n,
            _ => *totals.entry(code.clone()).or_default() += n,
        }
    }
    let mut pairs: BTreeMap<(String, String), i64> = BTreeMap::new();
    for (_, a, b, n) in together {
        *pairs.entry((a, b)).or_default() += n;
    }

    for (code, requests) in totals {
        let choice = ReportedChoice::parse(&code);
        let list = if choice.value.is_some() { &mut report.values } else { &mut report.settings };
        list.push(ChoiceUsage { choice, requests });
    }
    for (i, a) in report.settings.iter().enumerate() {
        for b in &report.settings[i + 1..] {
            pairs.entry((a.choice.setting.clone(), b.choice.setting.clone())).or_default();
        }
    }
    let count = |kind: ImageType, code: &str| {
        alone.get(&(kind.db_value().to_string(), code.to_string())).copied().unwrap_or(0)
    };
    for ((a_code, b_code), requests) in pairs {
        let (a, b) = (ReportedChoice::parse(&a_code), ReportedChoice::parse(&b_code));
        let (mut shared, mut a_requests, mut b_requests, mut expected) = (false, 0, 0, 0.0);
        for &(kind, n) in &kinds {
            if applies_to(&a.setting, kind) && applies_to(&b.setting, kind) {
                let (in_a, in_b) = (count(kind, &a_code), count(kind, &b_code));
                shared = true;
                a_requests += in_a;
                b_requests += in_b;
                expected += in_a as f64 * in_b as f64 / n as f64;
            }
        }
        if !shared {
            continue;
        }
        let list = if a.value.is_some() { &mut report.value_pairs } else { &mut report.setting_pairs };
        list.push(PairUsage { a, b, requests, a_requests, b_requests, expected });
    }
    // Stable sorts of what comes in order of the codes.
    report.settings.sort_by_key(|c| -c.requests);
    report.values.sort_by_key(|c| -c.requests);
    report.setting_pairs.sort_by_key(|p| -p.requests);
    report.value_pairs.sort_by_key(|p| -p.requests);
    Ok(report)
}
