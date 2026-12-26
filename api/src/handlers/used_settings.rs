//! Which settings a request used, for the statistics. Names are those of the query
//! parameters, and values the codes that these take.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::cache::ImageType;
use crate::handlers::image::ImageQuery;
use crate::services::db::{BadgeAppearance, ImageSize, RenderSettings};
use crate::services::lang::known_language;
use crate::services::ratings::{normalize_sources, RatingSource};
use crate::services::usage::{SettingOrigin, SettingValue, UsedSetting, ANY_SOURCE, RATINGS_EXCLUDE};

/// The settings that have an effect on images of this kind. `settings` are those with
/// the overrides of `query` applied, and `global` the server's defaults.
pub fn used_settings(
    settings: &RenderSettings,
    global: &RenderSettings,
    query: &ImageQuery,
    kind: ImageType,
    image_size: Option<ImageSize>,
) -> Vec<UsedSetting> {
    let values = setting_values(settings, kind);
    let defaults = setting_values(global, kind);
    let of = |list: &[(&'static str, SettingValue)], setting: &str| -> Vec<SettingValue> {
        list.iter().filter(|(name, _)| *name == setting).map(|&(_, value)| value).collect()
    };
    let mut used: Vec<UsedSetting> = values
        .iter()
        .map(|&(setting, value)| {
            let changed = match setting {
                // Their values here only tell a part.
                "lang" => !settings.lang.eq_ignore_ascii_case(&global.lang),
                "ratings_order" => {
                    normalize_sources(&settings.ratings_order) != normalize_sources(&global.ratings_order)
                }
                _ => of(&values, setting) != of(&defaults, setting),
            };
            let origin = match (in_url(query, setting), changed) {
                (true, true) => SettingOrigin::Url,
                (true, false) => SettingOrigin::UrlDefault,
                (false, true) if !settings.is_default => SettingOrigin::ApiKey,
                (false, _) => SettingOrigin::Defaults,
            };
            UsedSetting { setting, value, origin }
        })
        .collect();

    // Not a saved setting.
    let origin = match image_size {
        None => SettingOrigin::Defaults,
        Some(ImageSize::Medium) => SettingOrigin::UrlDefault,
        Some(_) => SettingOrigin::Url,
    };
    let value = image_size.unwrap_or(ImageSize::Medium).query_str().into();
    used.push(UsedSetting { setting: "imageSize", value, origin });
    used
}

/// A default, with the kinds of images it is for.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct DefaultValue {
    pub value: String,
    pub images: Vec<&'static str>,
}

/// The server's defaults by setting, as the values that requests are counted under.
pub fn default_values(global: &RenderSettings) -> BTreeMap<&'static str, Vec<DefaultValue>> {
    let mut defaults: BTreeMap<_, Vec<DefaultValue>> = BTreeMap::new();
    for (kind, name) in [
        (ImageType::Poster, "poster"),
        (ImageType::Logo, "logo"),
        (ImageType::Backdrop, "backdrop"),
        (ImageType::Episode, "episode"),
    ] {
        let image_size = ("imageSize", ImageSize::Medium.query_str().into());
        for (setting, value) in setting_values(global, kind).into_iter().chain([image_size]) {
            let value = match value {
                SettingValue::Code(ANY_SOURCE) => continue,
                SettingValue::Code(code) => code.to_string(),
                SettingValue::Number(n) => n.to_string(),
            };
            let values = defaults.entry(setting).or_default();
            match values.iter_mut().find(|default| default.value == value) {
                Some(default) => default.images.push(name),
                None => values.push(DefaultValue { value, images: vec![name] }),
            }
        }
    }
    defaults
}

fn in_url(query: &ImageQuery, setting: &str) -> bool {
    match setting {
        "ratings_limit" => query.ratings_limit.is_some(),
        "badge_style" => query.badge_style.is_some(),
        "label_style" => query.label_style.is_some(),
        "badge_size" => query.badge_size.is_some(),
        "badge_shape" => query.badge_shape.is_some(),
        "badge_background" => query.badge_background.is_some(),
        "font_size" => query.font_size.is_some(),
        "ratings_order" => query.ratings_order.is_some(),
        RATINGS_EXCLUDE => query.ratings_exclude.is_some(),
        "position" => query.position.is_some(),
        "badge_direction" => query.badge_direction.is_some(),
        "image_source" => query.image_source.is_some(),
        "lang" => query.lang.is_some(),
        "textless" => query.textless.is_some(),
        "split" => query.split.is_some(),
        "fit" => query.fit.is_some(),
        "edge_inset_x" => query.edge_inset_x.is_some(),
        "edge_inset_y" => query.edge_inset_y.is_some(),
        "blur" => query.blur.is_some(),
        _ => false,
    }
}

/// Visitors choose the values, so each has to come from a small set: they are counted
/// in rows of their own.
fn setting_values(s: &RenderSettings, kind: ImageType) -> Vec<(&'static str, SettingValue)> {
    let mut all = Vec::with_capacity(24);
    let mut add = |setting: &'static str, value: SettingValue| all.push((setting, value));
    let flag = |on: bool| SettingValue::Code(if on { "true" } else { "false" });

    let (limit, style, label, size, BadgeAppearance { shape, background, font_size }) = match kind {
        ImageType::Poster => {
            (s.ratings_limit, s.poster_badge_style, s.poster_label_style, s.poster_badge_size, s.poster_appearance())
        }
        ImageType::Logo => {
            (s.logo_ratings_limit, s.logo_badge_style, s.logo_label_style, s.logo_badge_size, s.logo_appearance())
        }
        ImageType::Backdrop => (
            s.backdrop_ratings_limit,
            s.backdrop_badge_style,
            s.backdrop_label_style,
            s.backdrop_badge_size,
            s.backdrop_appearance(),
        ),
        ImageType::Episode => (
            s.episode_ratings_limit,
            s.episode_badge_style,
            s.episode_label_style,
            s.episode_badge_size,
            s.episode_appearance(),
        ),
    };
    add("ratings_limit", SettingValue::Number(limit));
    add("badge_style", style.as_str().into());
    add("label_style", label.as_str().into());
    add("badge_size", size.as_str().into());
    add("badge_shape", shape.as_str().into());
    add("badge_background", background.as_str().into());
    add("font_size", font_size.as_str().into());

    // There are too many orders to count each: only what comes first.
    let mut order = sources(&s.ratings_order);
    add("ratings_order", order.next().unwrap_or_default().into());
    // In a fixed order, so that equal lists have equal values.
    let excluded = |source: &&RatingSource| sources(&s.ratings_exclude).any(|key| key == source.key());
    let mut excluded = RatingSource::ALL.iter().filter(excluded).peekable();
    add(RATINGS_EXCLUDE, if excluded.peek().is_some() { ANY_SOURCE } else { "" }.into());
    for source in excluded {
        add(RATINGS_EXCLUDE, source.key().into());
    }

    let position = match kind {
        ImageType::Poster => Some((s.poster_position, s.poster_badge_direction)),
        ImageType::Logo => None,
        ImageType::Backdrop => Some((s.backdrop_position, s.backdrop_badge_direction)),
        ImageType::Episode => Some((s.episode_position, s.episode_badge_direction)),
    };
    if let Some((position, direction)) = position {
        add("position", position.as_str().into());
        add("badge_direction", direction.as_str().into());
    }

    // Episode stills only come from TMDB, and only posters and logos have a language.
    if kind != ImageType::Episode {
        add("image_source", s.image_source.as_str().into());
    }
    if matches!(kind, ImageType::Poster | ImageType::Logo) {
        add("lang", known_language(&s.lang).unwrap_or("other").into());
    }
    match kind {
        ImageType::Poster => {
            add("textless", flag(s.textless));
            add("split", flag(s.poster_badge_split));
            add("fit", s.poster_fit.as_str().into());
        }
        ImageType::Backdrop => {
            add("edge_inset_x", SettingValue::Number(s.backdrop_edge_inset_x));
            add("edge_inset_y", SettingValue::Number(s.backdrop_edge_inset_y));
        }
        ImageType::Episode => add("blur", flag(s.episode_blur)),
        ImageType::Logo => {}
    }

    all
}

fn sources(list: &str) -> impl Iterator<Item = &'static str> + '_ {
    list.split(',').filter_map(|key| RatingSource::from_key(key.trim())).map(|source| source.key())
}
