/// Extract the base ISO 639-1 language code from a regional variant.
/// e.g. "pt-BR" → "pt", "zh-CN" → "zh", "en" → "en"
pub fn lang_base(lang: &str) -> &str {
    lang.split('-').next().unwrap_or(lang)
}

/// Extract the ISO 3166-1 region from a regional language code.
/// e.g. "pt-BR" → Some("BR"), "en" → None
pub fn lang_region(lang: &str) -> Option<&str> {
    lang.split_once('-').map(|(_, r)| r)
}

/// The languages that the web interface offers (`LANGUAGES` in `web/src/lib/constants.ts`).
const LANGUAGES: &[&str] = &[
    "ar", "bg", "ca", "zh", "zh-CN", "zh-TW", "hr", "cs", "da", "nl", "en", "en-US", "en-GB", "fi",
    "fr", "fr-CA", "de", "el", "he", "hi", "hu", "id", "it", "ja", "ko", "ms", "no", "fa", "pl",
    "pt", "pt-BR", "pt-PT", "ro", "ru", "sr", "sk", "sl", "es", "es-MX", "es-AR", "sv", "th", "tr",
    "uk", "vi",
];

/// The code of a language in [`LANGUAGES`]. Others work too, but anyone can make them up.
pub fn known_language(lang: &str) -> Option<&'static str> {
    LANGUAGES.iter().copied().find(|code| code.eq_ignore_ascii_case(lang))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lang_base_and_region() {
        assert_eq!(lang_base("pt-BR"), "pt");
        assert_eq!(lang_base("zh-CN"), "zh");
        assert_eq!(lang_base("en"), "en");
        assert_eq!(lang_base(""), "");

        assert_eq!(lang_region("pt-BR"), Some("BR"));
        assert_eq!(lang_region("zh-CN"), Some("CN"));
        assert_eq!(lang_region("en"), None);
        assert_eq!(lang_region(""), None);
    }

    #[test]
    fn only_offered_languages_are_known() {
        assert_eq!(known_language("en"), Some("en"));
        assert_eq!(known_language("pt-br"), Some("pt-BR"));
        assert_eq!(known_language("en-XX"), None);
        assert_eq!(known_language("zz"), None);
    }

    #[test]
    fn languages_match_the_web_interface() {
        let web = include_str!("../../../web/src/lib/constants.ts");
        let codes: Vec<&str> =
            web.split("{ code: '").skip(1).map(|rest| rest.split('\'').next().unwrap()).collect();
        assert_eq!(codes, LANGUAGES);
    }
}
