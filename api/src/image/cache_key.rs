//! Reads a cache key back into the settings that produce it, so that an image can
//! be made again when nothing but its key is left.

use std::sync::Arc;

use crate::cache::{self, ImageType};
use crate::image::serve::{self, LogoBackdropKind, FANART_FALLBACK_VARIANT};
use crate::services::db::{
    self, BadgeBackground, BadgeDirection, BadgePosition, BadgeShape, BadgeSize, BadgeStyle, FontSize, ImageSize,
    ImageSource, LabelStyle, PosterFit, RenderSettings,
};
use crate::services::fanart::PosterMatch;
use crate::services::ratings::RatingSource;

#[derive(Debug)]
pub struct ParsedKey<'a> {
    pub title_id: &'a str,
    /// Settings that lead to this key. Those of other image kinds are the defaults.
    pub settings: RenderSettings,
    pub image_size: ImageSize,
    /// Fanart was preferred but had nothing, so the poster shows TMDB art.
    pub fanart_fallback: bool,
}

/// The source, language and textless preference that a key's variant stands for.
struct Variant<'a> {
    image_source: ImageSource,
    lang: &'a str,
    textless: bool,
    fanart_fallback: bool,
}

/// Parse a cache value (a cache key without its id type). `None` if it doesn't
/// record all settings, which goes for keys from versions with fewer of them.
///
/// The parser needn't be strict, because the key is built again from the result:
/// only settings that give back the very same key are returned.
pub fn parse(kind: ImageType, cache_value: &str) -> Option<ParsedKey<'_>> {
    let title_id = cache::title_id(cache_value);
    if title_id.is_empty() {
        return None;
    }
    let (variant, suffix) = cache_value[title_id.len()..].split_once('@')?;
    let Variant { image_source, lang, textless, fanart_fallback } = parse_variant(kind, variant)?;
    db::validate_lang(lang).ok()?;

    let mut tokens = suffix.split('.');
    let (order, exclude, count) = parse_sources(tokens.next()?)?;
    let mut settings = RenderSettings {
        image_source,
        lang: lang.into(),
        textless,
        ratings_order: order,
        ratings_exclude: exclude,
        // The values of these are only recorded when they are not the following.
        poster_font_size: FontSize::Medium,
        logo_font_size: FontSize::Medium,
        backdrop_font_size: FontSize::Medium,
        episode_font_size: FontSize::Medium,
        poster_badge_split: false,
        poster_fit: PosterFit::Native,
        backdrop_edge_inset_x: 0,
        backdrop_edge_inset_y: 0,
        episode_blur: false,
        letterboxd_ten_point: false,
        ..RenderSettings::default()
    };
    match kind {
        ImageType::Poster => settings.ratings_limit = count,
        ImageType::Logo => settings.logo_ratings_limit = count,
        ImageType::Backdrop => settings.backdrop_ratings_limit = count,
        ImageType::Episode => settings.episode_ratings_limit = count,
    }
    let mut image_size = None;
    for token in tokens {
        if let Some(size) = parse_image_size(token) {
            image_size = Some(size);
        } else {
            apply_token(&mut settings, kind, token)?;
        }
    }
    let image_size = image_size?;
    // Not every kind can be rendered in every size.
    db::validate_image_size(image_size.query_str(), kind).ok()?;

    let rebuilt = format!(
        "{title_id}{}{}",
        build_variant(kind, &settings, fanart_fallback),
        serve::settings_cache_suffix(&settings, kind, Some(image_size)),
    );
    (rebuilt == cache_value).then_some(ParsedKey { title_id, settings, image_size, fanart_fallback })
}

fn parse_variant(kind: ImageType, variant: &str) -> Option<Variant<'_>> {
    let tmdb = |lang, textless| Variant { image_source: ImageSource::Tmdb, lang, textless, fanart_fallback: false };
    let fanart = |lang, textless| Variant { image_source: ImageSource::Fanart, lang, textless, fanart_fallback: false };
    match kind {
        ImageType::Poster => {
            if let Some(rest) = variant.strip_prefix(FANART_FALLBACK_VARIANT) {
                let Variant { lang, textless, .. } = parse_tmdb_poster_variant(rest)?;
                return Some(Variant { fanart_fallback: true, ..fanart(lang, textless) });
            }
            match variant.strip_prefix("_f_") {
                // Also what the language `tl` (Tagalog) gives. Textless is far more
                // common, and its language isn't recorded.
                Some("tl") => Some(fanart("en", true)),
                Some(lang) => Some(fanart(lang, false)),
                None => parse_tmdb_poster_variant(variant),
            }
        }
        ImageType::Logo => {
            let (source, lang) = variant.strip_prefix("_l_")?.split_once('_')?;
            match source {
                "t" => Some(tmdb(lang, false)),
                "f" => Some(fanart(lang, false)),
                _ => None,
            }
        }
        ImageType::Backdrop => match variant {
            "_b_t" => Some(tmdb("en", false)),
            "_b_f" => Some(fanart("en", false)),
            _ => None,
        },
        ImageType::Episode => variant.is_empty().then(|| tmdb("en", false)),
    }
}

fn parse_tmdb_poster_variant(variant: &str) -> Option<Variant<'_>> {
    let (lang, textless) = match variant.strip_prefix("_t_") {
        None if variant.is_empty() => ("en", false),
        None => return None,
        // Textless again, rather than the language `tl`.
        Some("tl") => ("en", true),
        Some(rest) => match rest.strip_suffix("_tl") {
            Some(lang) => (lang, true),
            None => (rest, false),
        },
    };
    Some(Variant { image_source: ImageSource::Tmdb, lang, textless, fanart_fallback: false })
}

fn build_variant(kind: ImageType, settings: &RenderSettings, fanart_fallback: bool) -> String {
    match kind {
        ImageType::Poster if !settings.image_source.is_fanart() => {
            serve::tmdb_poster_variant(&settings.lang, settings.textless)
        }
        ImageType::Poster => {
            let art = if settings.textless { PosterMatch::Textless } else { PosterMatch::Language };
            serve::fanart_poster_variant(settings, (!fanart_fallback).then_some(art))
        }
        ImageType::Logo => serve::logo_backdrop_variant(settings, LogoBackdropKind::Logo),
        ImageType::Backdrop => serve::logo_backdrop_variant(settings, LogoBackdropKind::Backdrop),
        ImageType::Episode => String::new(),
    }
}

/// The ratings order, exclusion and limit that show exactly these sources. The rest
/// is excluded, so that one which has a rating by now doesn't add a badge.
fn parse_sources(chars: &str) -> Option<(Arc<str>, Arc<str>, i32)> {
    let mut shown: Vec<&str> = Vec::new();
    for c in chars.chars() {
        let key = RatingSource::from_cache_char(c)?.key();
        if shown.contains(&key) {
            return None;
        }
        shown.push(key);
    }
    let hidden: Vec<&str> = RatingSource::all_keys().into_iter().filter(|key| !shown.contains(key)).collect();
    Some((shown.join(",").into(), hidden.join(",").into(), i32::try_from(shown.len()).ok()?))
}

fn parse_image_size(token: &str) -> Option<ImageSize> {
    [ImageSize::Small, ImageSize::Medium, ImageSize::Large, ImageSize::VeryLarge]
        .into_iter()
        .find(|size| is_suffix(token, size.cache_suffix()))
}

/// Whether a token is this suffix, which has a leading dot unless it is empty.
fn is_suffix(token: &str, suffix: &str) -> bool {
    suffix.strip_prefix('.') == Some(token)
}

/// Apply one dot-separated token of a cache suffix. The longer prefixes come first:
/// `sh` is the horizontal style, `shr` a rounded shape.
fn apply_token(s: &mut RenderSettings, kind: ImageType, token: &str) -> Option<()> {
    use ImageType::*;
    /// Set the field that the image kind has for this value, if it has one.
    macro_rules! set {
        ($value:expr; $($kind:ident: $field:ident),+) => {{
            let value = $value;
            $(if kind == $kind {
                s.$field = value;
                return Some(());
            })+
            return None;
        }};
    }

    if is_suffix(token, serve::LETTERBOXD_TEN_POINT_SUFFIX) {
        s.letterboxd_ten_point = true;
        return Some(());
    }
    match token {
        "x1" => set!(true; Poster: poster_badge_split),
        "blur" => set!(true; Episode: episode_blur),
        "sh" | "sv" | "sd" => {
            set!(BadgeStyle::parse(&token[1..]).ok()?; Poster: poster_badge_style, Logo: logo_badge_style, Backdrop: backdrop_badge_style, Episode: episode_badge_style)
        }
        _ => {}
    }
    for fit in [PosterFit::Cover, PosterFit::Pad, PosterFit::Blur] {
        if is_suffix(token, fit.cache_suffix()) {
            set!(fit; Poster: poster_fit);
        }
    }
    if let Some(v) = token.strip_prefix("sh") {
        set!(BadgeShape::parse(v).ok()?; Poster: poster_badge_shape, Logo: logo_badge_shape, Backdrop: backdrop_badge_shape, Episode: episode_badge_shape);
    }
    if let Some(v) = token.strip_prefix("bg") {
        set!(BadgeBackground::parse(v).ok()?; Poster: poster_badge_background, Logo: logo_badge_background, Backdrop: backdrop_badge_background, Episode: episode_badge_background);
    }
    if let Some(v) = token.strip_prefix("eh") {
        set!(v.parse().ok()?; Backdrop: backdrop_edge_inset_x);
    }
    if let Some(v) = token.strip_prefix("ev") {
        set!(v.parse().ok()?; Backdrop: backdrop_edge_inset_y);
    }
    if let Some(v) = token.strip_prefix('p') {
        set!(BadgePosition::parse(v).ok()?; Poster: poster_position, Backdrop: backdrop_position, Episode: episode_position);
    }
    if let Some(v) = token.strip_prefix('l') {
        set!(LabelStyle::parse(v).ok()?; Poster: poster_label_style, Logo: logo_label_style, Backdrop: backdrop_label_style, Episode: episode_label_style);
    }
    if let Some(v) = token.strip_prefix('d') {
        set!(BadgeDirection::parse(v).ok()?; Poster: poster_badge_direction, Backdrop: backdrop_badge_direction, Episode: episode_badge_direction);
    }
    if let Some(v) = token.strip_prefix('b') {
        set!(BadgeSize::parse(v).ok()?; Poster: poster_badge_size, Logo: logo_badge_size, Backdrop: backdrop_badge_size, Episode: episode_badge_size);
    }
    if let Some(v) = token.strip_prefix('t') {
        set!(FontSize::parse(v).ok()?; Poster: poster_font_size, Logo: logo_font_size, Backdrop: backdrop_font_size, Episode: episode_font_size);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [ImageType; 4] = [ImageType::Poster, ImageType::Logo, ImageType::Backdrop, ImageType::Episode];
    const STYLES: [&str; 3] = ["h", "v", "d"];
    const SIZES: [&str; 5] = ["xs", "s", "m", "l", "xl"];

    /// Settings with every value of every setting in turn, by way of their JSON so
    /// that the settings of all kinds can be looped over.
    fn every_setting() -> Vec<RenderSettings> {
        let values: [(&str, &[&str]); 9] = [
            ("position", &["bc", "tc", "l", "r", "tl", "tr", "bl", "br"]),
            ("badge_style", &STYLES),
            ("label_style", &["t", "i", "o"]),
            ("badge_direction", &STYLES),
            ("badge_size", &SIZES),
            ("badge_shape", &["r", "p"]),
            ("badge_background", &["d", "k", "t", "n", "b"]),
            ("font_size", &SIZES),
            ("fit", &["native", "cover", "pad", "blur"]),
        ];
        let base = serde_json::to_value(RenderSettings::default()).unwrap();
        let mut all = vec![base.clone()];
        for kind in ["poster", "logo", "backdrop", "episode"] {
            for (setting, values) in values {
                let field = format!("{kind}_{setting}");
                if base.get(&field).is_none() {
                    continue;
                }
                for value in values {
                    let mut s = base.clone();
                    s[&field] = (*value).into();
                    all.push(s);
                }
            }
        }
        for field in ["poster_badge_split", "episode_blur", "letterboxd_ten_point"] {
            let mut s = base.clone();
            s[field] = true.into();
            all.push(s);
        }
        for (position, x, y) in [("tr", 1, 50), ("l", 7, 7), ("bc", 7, 7)] {
            let mut s = base.clone();
            s["backdrop_position"] = position.into();
            s["backdrop_edge_inset_x"] = x.into();
            s["backdrop_edge_inset_y"] = y.into();
            all.push(s);
        }
        all.into_iter().map(|s| serde_json::from_value(s).unwrap()).collect()
    }

    fn variants(kind: ImageType) -> &'static [&'static str] {
        match kind {
            ImageType::Poster => &[
                "", "_t_tl", "_t_de", "_t_pt-BR", "_t_de_tl", "_t_tl_tl", "_f_tl", "_f_en", "_f_de",
                "_f_fallback", "_f_fallback_t_tl", "_f_fallback_t_de", "_f_fallback_t_de_tl",
            ],
            ImageType::Logo => &["_l_t_en", "_l_f_en", "_l_t_tl", "_l_f_pt-BR"],
            ImageType::Backdrop => &["_b_t", "_b_f"],
            ImageType::Episode => &[""],
        }
    }

    #[test]
    fn every_setting_of_every_kind_round_trips() {
        for kind in KINDS {
            for settings in every_setting() {
                for size in [ImageSize::Small, ImageSize::Medium, ImageSize::Large, ImageSize::VeryLarge] {
                    if db::validate_image_size(size.query_str(), kind).is_err() {
                        continue;
                    }
                    for sources in ["@", "@i", "@lir", "@milractkde"] {
                        for variant in variants(kind) {
                            let suffix = serve::settings_cache_suffix_with_ratings(&settings, kind, Some(size), sources);
                            let key = format!("tt1{variant}{suffix}");
                            let parsed = parse(kind, &key).unwrap_or_else(|| panic!("{kind:?} {key}"));
                            assert_eq!((parsed.title_id, parsed.image_size), ("tt1", size), "{key}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn values_end_up_in_the_right_fields() {
        let p = parse(ImageType::Poster, "movie-550_f_fallback_t_de_tl@lr.ptl.sv.lt.dv.bxs.shp.bgk.txl.x1.fb.zvl");
        assert!(p.is_none(), "a pill is always horizontal");
        let p = parse(ImageType::Poster, "movie-550_f_fallback_t_de_tl@lr.ptl.sh.lt.dv.bxs.shp.bgk.txl.x1.fb.zvl").unwrap();
        let s = p.settings;
        assert_eq!((p.title_id, p.image_size, p.fanart_fallback), ("movie-550", ImageSize::VeryLarge, true));
        assert_eq!((s.image_source, &*s.lang, s.textless), (ImageSource::Fanart, "de", true));
        assert_eq!((&*s.ratings_order, s.ratings_limit), ("lb,rt", 2));
        assert_eq!(&*s.ratings_exclude, "imdb,tmdb,rta,mc,trakt,mal,mdblist,ebert");
        assert_eq!((s.poster_position, s.poster_badge_direction), (BadgePosition::TopLeft, BadgeDirection::Vertical));
        assert_eq!((s.poster_label_style, s.poster_badge_size), (LabelStyle::Text, BadgeSize::ExtraSmall));
        assert_eq!((s.poster_badge_shape, s.poster_badge_background), (BadgeShape::Pill, BadgeBackground::Dark));
        assert_eq!((s.poster_font_size, s.poster_badge_split, s.poster_fit), (FontSize::ExtraLarge, true, PosterFit::Blur));

        let s = parse(ImageType::Backdrop, "79168_b_f@.ptr.sv.lo.dd.bm.shr.bgd.eh5.ev10.zs").unwrap().settings;
        assert_eq!((s.backdrop_edge_inset_x, s.backdrop_edge_inset_y, s.backdrop_ratings_limit), (5, 10, 0));
        for (kind, key) in [
            (ImageType::Poster, "tt1@il.pbc.sh.lo.dh.bm.shr.bgd.tl.lb10.x1.zm"),
            (ImageType::Logo, "tt1_l_t_en@il.sv.lo.bm.shr.bgd.lb10.zm"),
        ] {
            assert!(parse(kind, key).unwrap().settings.letterboxd_ten_point, "{key}");
            assert!(!parse(kind, &key.replace(".lb10", "")).unwrap().settings.letterboxd_ten_point, "{key}");
        }
        // Textless and the language `tl` give the same key.
        let s = parse(ImageType::Poster, "tt1_t_tl@.pbc.sh.lo.dh.bm.shr.bgd.zm").unwrap().settings;
        assert_eq!((&*s.lang, s.textless), ("en", true));
    }

    #[test]
    fn keys_that_do_not_record_everything_are_not_parsed() {
        use ImageType::*;
        let good = "@il.pbc.sh.lo.dh.bm.shr.bgd.zm";
        assert!(parse(Poster, &format!("tt1{good}")).is_some());
        for (kind, key) in [
            (Poster, "tt1".to_string()),
            (Poster, good.to_string()),
            // From before the shape and background existed.
            (Poster, "tt1@il.pbc.sh.lo.dh.bm.zm".to_string()),
            (Poster, "tt1@il.pbc.sh.lo.dh.bm.shr.bgd".to_string()),
            // Another kind's.
            (Poster, "tt1@il.pbc.sh.lo.dh.bm.shr.bgd.blur.zm".to_string()),
            (Poster, format!("tt1_b_t{good}")),
            (Episode, "tt1@il.pbc.sh.lo.dh.bm.shr.bgd.x1.zm".to_string()),
            (Logo, format!("tt1_l_t_en{good}")),
            (Backdrop, format!("tt1{good}")),
            // Never rendered in this size.
            (Poster, "tt1@il.pbc.sh.lo.dh.bm.shr.bgd.zs".to_string()),
            // Unknown or repeated values, and ones that are never written like this.
            (Poster, "tt1@ix.pbc.sh.lo.dh.bm.shr.bgd.zm".to_string()),
            (Poster, "tt1@i.pbc.sh.lo.dh.bm.shr.bgd.lb10.zm".to_string()),
            (Poster, "tt1@ii.pbc.sh.lo.dh.bm.shr.bgd.zm".to_string()),
            (Poster, "tt1@il.pbc.sh.lo.dh.bm.shr.bgd.tm.zm".to_string()),
            (Poster, "tt1@il.pbc.pbc.sh.lo.dh.bm.shr.bgd.zm".to_string()),
            (Poster, "tt1@il.pzz.sh.lo.dh.bm.shr.bgd.zm".to_string()),
            (Poster, format!("tt1_t_en{good}")),
            (Poster, format!("tt1_t_{good}")),
            (Poster, format!("tt1_x_de{good}")),
            (Backdrop, "tt1_b_t@.ptr.sv.lo.dd.bm.shr.bgd.eh05.zm".to_string()),
            (Backdrop, "tt1_b_t@.ptr.sv.lo.dd.bm.shr.bgd.eh51.zm".to_string()),
            (Backdrop, "tt1_b_t@.pbc.sv.lo.dd.bm.shr.bgd.eh5.zm".to_string()),
        ] {
            assert!(parse(kind, &key).is_none(), "{kind:?} {key}");
        }
    }
}
