//! Which settings a request used, for the statistics. Names are those of the query
//! parameters, and values the codes that these take.

use crate::cache::ImageType;
use crate::handlers::image::ImageQuery;
use crate::services::db::{BadgeAppearance, ImageSize, RenderSettings};
use crate::services::lang::known_language;
use crate::services::ratings::RatingSource;
use crate::services::usage::{SettingOrigin, SettingValue, UsedSetting, ANY_SOURCE, RATINGS_EXCLUDE};

/// The settings that have an effect on images of this kind. `settings` are those with
/// the overrides of `query` applied.
///
/// Visitors choose the values, so each has to come from a small set: they are counted
/// in rows of their own.
pub fn used_settings(
    settings: &RenderSettings,
    query: &ImageQuery,
    kind: ImageType,
    image_size: Option<ImageSize>,
) -> Vec<UsedSetting> {
    let s = settings;
    let saved = if s.is_default { SettingOrigin::Defaults } else { SettingOrigin::ApiKey };
    let mut used = Vec::with_capacity(24);
    let mut add = |setting: &'static str, value: SettingValue, in_url: bool| {
        used.push(UsedSetting { setting, value, origin: if in_url { SettingOrigin::Url } else { saved } });
    };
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
    add("ratings_limit", SettingValue::Number(limit), query.ratings_limit.is_some());
    add("badge_style", style.as_str().into(), query.badge_style.is_some());
    add("label_style", label.as_str().into(), query.label_style.is_some());
    add("badge_size", size.as_str().into(), query.badge_size.is_some());
    add("badge_shape", shape.as_str().into(), query.badge_shape.is_some());
    add("badge_background", background.as_str().into(), query.badge_background.is_some());
    add("font_size", font_size.as_str().into(), query.font_size.is_some());

    // There are too many orders to count each: only what comes first.
    let mut order = sources(&s.ratings_order);
    add("ratings_order", order.next().unwrap_or_default().into(), query.ratings_order.is_some());
    let mut excluded = sources(&s.ratings_exclude).peekable();
    let any = if excluded.peek().is_some() { ANY_SOURCE } else { "" };
    add(RATINGS_EXCLUDE, any.into(), query.ratings_exclude.is_some());
    for source in excluded {
        add(RATINGS_EXCLUDE, source.into(), query.ratings_exclude.is_some());
    }

    let position = match kind {
        ImageType::Poster => Some((s.poster_position, s.poster_badge_direction)),
        ImageType::Logo => None,
        ImageType::Backdrop => Some((s.backdrop_position, s.backdrop_badge_direction)),
        ImageType::Episode => Some((s.episode_position, s.episode_badge_direction)),
    };
    if let Some((position, direction)) = position {
        add("position", position.as_str().into(), query.position.is_some());
        add("badge_direction", direction.as_str().into(), query.badge_direction.is_some());
    }

    // Episode stills only come from TMDB, and only posters and logos have a language.
    if kind != ImageType::Episode {
        add("image_source", s.image_source.as_str().into(), query.image_source.is_some());
    }
    if matches!(kind, ImageType::Poster | ImageType::Logo) {
        add("lang", known_language(&s.lang).unwrap_or("other").into(), query.lang.is_some());
    }
    match kind {
        ImageType::Poster => {
            add("textless", flag(s.textless), query.textless.is_some());
            add("split", flag(s.poster_badge_split), query.split.is_some());
            add("fit", s.poster_fit.as_str().into(), query.fit.is_some());
        }
        ImageType::Backdrop => {
            add("edge_inset_x", SettingValue::Number(s.backdrop_edge_inset_x), query.edge_inset_x.is_some());
            add("edge_inset_y", SettingValue::Number(s.backdrop_edge_inset_y), query.edge_inset_y.is_some());
        }
        ImageType::Episode => add("blur", flag(s.episode_blur), query.blur.is_some()),
        ImageType::Logo => {}
    }

    // Not a saved setting.
    let origin = if image_size.is_some() { SettingOrigin::Url } else { SettingOrigin::Defaults };
    let value = image_size.unwrap_or(ImageSize::Medium).query_str().into();
    used.push(UsedSetting { setting: "imageSize", value, origin });
    used
}

fn sources(list: &str) -> impl Iterator<Item = &'static str> + '_ {
    list.split(',').filter_map(|key| RatingSource::from_key(key.trim())).map(|source| source.key())
}
