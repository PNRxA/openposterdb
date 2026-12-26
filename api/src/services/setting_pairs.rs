//! Which settings are chosen together in one request.
//!
//! A setting is chosen if it is in the URL, or if the API key's own value differs from
//! the global default. A key saves all settings at once, so without that condition all
//! of them would seem to belong together.
//!
//! Counted by UTC day and kind of image, for pairs of settings and for pairs of values.

use std::collections::{BTreeMap, HashMap};

use sea_orm::ConnectionTrait;
use serde::Serialize;

use super::usage::{sql_with, SettingOrigin, SettingValue, UsageRange, UsedSetting, ANY_SOURCE};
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

/// What to count for a request that used these settings. `defaults` are those that it
/// would have used with nothing chosen. A choice paired with itself counts on its own.
pub fn pairs(used: &[UsedSetting], defaults: &[UsedSetting]) -> Vec<Pair> {
    fn values<'a>(all: &'a [UsedSetting], setting: &'a str) -> impl Iterator<Item = SettingValue> + 'a {
        all.iter().filter(move |u| u.setting == setting).map(|u| u.value)
    }
    let mut settings: Vec<Choice> = Vec::new();
    let mut chosen: Vec<Choice> = Vec::new();
    for u in used {
        let is_chosen = match u.origin {
            SettingOrigin::Url => true,
            SettingOrigin::ApiKey => !values(used, u.setting).eq(values(defaults, u.setting)),
            SettingOrigin::Defaults => false,
        };
        if !is_chosen {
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
            pairs.extend(list[i + 1..].iter().filter(|b| b.setting != a.setting).map(|&b| (a, b)));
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
    pub setting_pairs: Vec<PairUsage>,
    pub values: Vec<ChoiceUsage>,
    /// At most [`MAX_VALUE_PAIRS`].
    pub value_pairs: Vec<PairUsage>,
}

pub const MAX_VALUE_PAIRS: usize = 3000;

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
    let mut totals: BTreeMap<&str, i64> = BTreeMap::new();
    // Per kind of image: a poster setting and an episode setting never meet, and one
    // for posters only is not rare just because there are many logos.
    let mut kinds: Vec<(&str, i64)> = Vec::new();
    for ((kind, code), &n) in &alone {
        match code.as_str() {
            "" => {
                report.requests += n;
                kinds.push((kind, n));
            }
            "*" => report.requests_with_choice += n,
            _ => *totals.entry(code).or_default() += n,
        }
    }
    let mut pairs: BTreeMap<(String, String), i64> = BTreeMap::new();
    for (_, a, b, n) in together {
        *pairs.entry((a, b)).or_default() += n;
    }

    for (code, requests) in totals {
        let choice = ReportedChoice::parse(code);
        let list = if choice.value.is_some() { &mut report.values } else { &mut report.settings };
        list.push(ChoiceUsage { choice, requests });
    }
    let count = |kind: &str, code: &str| alone.get(&(kind.to_string(), code.to_string())).copied().unwrap_or(0) as f64;
    for ((a, b), requests) in pairs {
        let expected = kinds.iter().map(|&(kind, n)| count(kind, &a) * count(kind, &b) / n as f64).sum();
        let (a, b) = (ReportedChoice::parse(&a), ReportedChoice::parse(&b));
        let list = if a.value.is_some() { &mut report.value_pairs } else { &mut report.setting_pairs };
        list.push(PairUsage { a, b, requests, expected });
    }
    // Stable sorts of what comes in order of the codes.
    report.settings.sort_by_key(|c| -c.requests);
    report.values.sort_by_key(|c| -c.requests);
    report.setting_pairs.sort_by_key(|p| -p.requests);
    report.value_pairs.sort_by_key(|p| -p.requests);
    report.value_pairs.truncate(MAX_VALUE_PAIRS);
    Ok(report)
}
