//! Pencere ve hata metinlerinin dili: sistem dili, ayarlardan seçilen dil ya da İngilizce.

use std::collections::HashMap;
use std::sync::LazyLock;

/// Desteklenen diller. TOML ve ayarlarda küçük ISO koduyla saklanır.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Language {
    #[serde(rename = "en")]
    English,
    #[serde(rename = "zh")]
    Chinese,
    #[serde(rename = "hi")]
    Hindi,
    #[serde(rename = "es")]
    Spanish,
    #[serde(rename = "ar")]
    Arabic,
    #[serde(rename = "fr")]
    French,
    #[serde(rename = "bn")]
    Bengali,
    #[serde(rename = "pt")]
    Portuguese,
    #[serde(rename = "ru")]
    Russian,
    #[serde(rename = "id")]
    Indonesian,
    #[serde(rename = "tr")]
    Turkish,
}

impl Language {
    pub const ALL: [Self; 11] = [
        Self::English,
        Self::Chinese,
        Self::Hindi,
        Self::Spanish,
        Self::Arabic,
        Self::French,
        Self::Bengali,
        Self::Portuguese,
        Self::Russian,
        Self::Indonesian,
        Self::Turkish,
    ];

    /// Dilin kendi dilindeki adı.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "ayarlar sayfası dil listesini bununla gösterecek")
    )]
    pub fn name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Chinese => "中文",
            Self::Hindi => "हिन्दी",
            Self::Spanish => "Español",
            Self::Arabic => "العربية",
            Self::French => "Français",
            Self::Bengali => "বাংলা",
            Self::Portuguese => "Português",
            Self::Russian => "Русский",
            Self::Indonesian => "Bahasa Indonesia",
            Self::Turkish => "Türkçe",
        }
    }

    fn from_locale(locale: Option<&str>) -> Self {
        let primary = locale
            .and_then(|locale| locale.split(['_', '.', '@']).next())
            .map(str::to_ascii_lowercase);
        match primary.as_deref() {
            Some("en") => Self::English,
            Some("zh") => Self::Chinese,
            Some("hi") => Self::Hindi,
            Some("es") => Self::Spanish,
            Some("ar") => Self::Arabic,
            Some("fr") => Self::French,
            Some("bn") => Self::Bengali,
            Some("pt") => Self::Portuguese,
            Some("ru") => Self::Russian,
            Some("id") => Self::Indonesian,
            Some("tr") => Self::Turkish,
            _ => Self::English,
        }
    }
}

#[cfg(not(test))]
fn system_locale() -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty())
}

#[cfg(not(test))]
mod current {
    use super::Language;
    use std::sync::atomic::{AtomicU8, Ordering};

    /// `u8::MAX` henüz sistem dilinden okunmadı demektir.
    static CURRENT: AtomicU8 = AtomicU8::new(u8::MAX);

    pub fn get() -> Language {
        let mut code = CURRENT.load(Ordering::Relaxed);
        if code == u8::MAX {
            let initial = Language::from_locale(super::system_locale().as_deref());
            code = match CURRENT.compare_exchange(
                u8::MAX,
                initial as u8,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => initial as u8,
                Err(seen) => seen,
            };
        }
        Language::ALL
            .into_iter()
            .find(|language| *language as u8 == code)
            .unwrap_or(Language::English)
    }

    pub fn set(language: Option<Language>) {
        let language =
            language.unwrap_or_else(|| Language::from_locale(super::system_locale().as_deref()));
        CURRENT.store(language as u8, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod current {
    use super::Language;
    use std::cell::Cell;

    thread_local! {
        static CURRENT: Cell<Option<Language>> = const { Cell::new(None) };
    }

    fn initial() -> Language {
        if let Ok(code) = std::env::var("SNEK_TEST_LANG") {
            return Language::from_locale(Some(&code));
        }
        if std::env::var_os("SNEK_TEST_ENGLISH").is_some() {
            return Language::English;
        }
        Language::Turkish
    }

    pub fn get() -> Language {
        CURRENT.with(|cell| cell.get().unwrap_or_else(initial))
    }

    pub fn set(language: Option<Language>) {
        CURRENT.with(|cell| cell.set(Some(language.unwrap_or_else(initial))));
    }
}

fn load(text: &'static str) -> HashMap<String, String> {
    toml::from_str(text).unwrap_or_default()
}

macro_rules! catalog {
    ($name:ident, $file:literal) => {
        static $name: LazyLock<HashMap<String, String>> =
            LazyLock::new(|| load(include_str!(concat!("../assets/lang/", $file))));
    };
}

catalog!(CHINESE, "zh.toml");
catalog!(HINDI, "hi.toml");
catalog!(SPANISH, "es.toml");
catalog!(FRENCH, "fr.toml");
catalog!(BENGALI, "bn.toml");
catalog!(PORTUGUESE, "pt.toml");
catalog!(RUSSIAN, "ru.toml");
catalog!(INDONESIAN, "id.toml");

static ARABIC: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    load(include_str!("../assets/lang/ar.toml"))
        .into_iter()
        .map(|(key, value)| (key, visual(&value)))
        .collect()
});

fn catalog(language: Language) -> Option<&'static HashMap<String, String>> {
    Some(match language {
        Language::Chinese => &CHINESE,
        Language::Hindi => &HINDI,
        Language::Spanish => &SPANISH,
        Language::Arabic => &ARABIC,
        Language::French => &FRENCH,
        Language::Bengali => &BENGALI,
        Language::Portuguese => &PORTUGUESE,
        Language::Russian => &RUSSIAN,
        Language::Indonesian => &INDONESIAN,
        Language::English | Language::Turkish => return None,
    })
}

/// `None`: sistem dilini izle.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "ayarlar sayfası seçilen dili bununla uygulayacak")
)]
pub fn set(language: Option<Language>) {
    current::set(language);
}

pub fn t(turkish: &'static str, english: &'static str) -> &'static str {
    match current::get() {
        Language::Turkish => turkish,
        Language::English => english,
        language => catalog(language)
            .and_then(|catalog| catalog.get(english))
            .map_or(english, String::as_str),
    }
}

/// Şablondaki her "{}" yerine sıradaki değeri koyar.
pub fn fill(template: &str, values: &[&str]) -> String {
    let mut text = template.to_owned();
    for value in values {
        let Some(start) = text.find("{}") else {
            break;
        };
        text.replace_range(start..start + 2, value);
    }
    text
}

/// Satır sonundaki ve başındaki ASCII noktalama; `{}` ve `%` yer tutucuya ait olduğu için dışarıda.
const PUNCTUATION: &str = ".,:!()";

fn mirror(c: char) -> char {
    match c {
        '(' => ')',
        ')' => '(',
        other => other,
    }
}

/// Tek kelimeyi görsel soldan sağa sıraya çevirir: baştaki noktalama sona, sondaki başa geçer.
fn visual_word(word: &str) -> String {
    let leading_len = word
        .chars()
        .take_while(|c| PUNCTUATION.contains(*c))
        .map(char::len_utf8)
        .sum::<usize>();
    let rest = &word[leading_len..];
    let trailing_len = rest
        .chars()
        .rev()
        .take_while(|c| PUNCTUATION.contains(*c))
        .map(char::len_utf8)
        .sum::<usize>();
    let (core, trailing) = rest.split_at(rest.len() - trailing_len);
    let leading = &word[..leading_len];
    let mut out = String::with_capacity(word.len());
    out.extend(trailing.chars().rev().map(mirror));
    out.push_str(core);
    out.extend(leading.chars().rev().map(mirror));
    out
}

fn visual_line(line: &str) -> String {
    let leading = line.len() - line.trim_start_matches(' ').len();
    let trailing = line.len() - line.trim_end_matches(' ').len();
    let end = line.len() - trailing;
    let inner = &line[leading..end];
    if inner.is_empty() {
        return line.to_owned();
    }
    let words = inner
        .split(' ')
        .rev()
        .map(visual_word)
        .collect::<Vec<_>>()
        .join(" ");
    format!("{}{words}{}", &line[..leading], &line[end..])
}

/// Arapçada egui her font dilimini soldan sağa dizer; metin bu yüzden bir kez görsel sıraya çevrilir.
fn visual(text: &str) -> String {
    text.split('\n')
        .map(visual_line)
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn locales_map_to_languages() {
        assert_eq!(
            Language::from_locale(Some("tr_TR.UTF-8")),
            Language::Turkish
        );
        assert_eq!(Language::from_locale(Some("tr")), Language::Turkish);
        assert_eq!(
            Language::from_locale(Some("zh_CN.UTF-8")),
            Language::Chinese
        );
        assert_eq!(Language::from_locale(Some("hi_IN")), Language::Hindi);
        assert_eq!(
            Language::from_locale(Some("es_ES.UTF-8")),
            Language::Spanish
        );
        assert_eq!(Language::from_locale(Some("ar_EG")), Language::Arabic);
        assert_eq!(Language::from_locale(Some("fr_FR.UTF-8")), Language::French);
        assert_eq!(Language::from_locale(Some("bn_BD")), Language::Bengali);
        assert_eq!(
            Language::from_locale(Some("pt_BR.UTF-8")),
            Language::Portuguese
        );
        assert_eq!(
            Language::from_locale(Some("ru_RU.UTF-8")),
            Language::Russian
        );
        assert_eq!(Language::from_locale(Some("id_ID")), Language::Indonesian);
        for locale in ["en_US.UTF-8", "C", "C.UTF-8", "trv_TW", "de_DE"] {
            assert_eq!(
                Language::from_locale(Some(locale)),
                Language::English,
                "{locale}"
            );
        }
        assert_eq!(Language::from_locale(None), Language::English);
    }

    #[test]
    fn languages_serialize_as_iso_codes() {
        let codes = [
            (Language::Turkish, "tr"),
            (Language::English, "en"),
            (Language::Chinese, "zh"),
            (Language::Hindi, "hi"),
            (Language::Spanish, "es"),
            (Language::Arabic, "ar"),
            (Language::French, "fr"),
            (Language::Bengali, "bn"),
            (Language::Portuguese, "pt"),
            (Language::Russian, "ru"),
            (Language::Indonesian, "id"),
        ];
        assert_eq!(Language::ALL.len(), codes.len());
        for (language, code) in codes {
            assert!(Language::ALL.contains(&language));
            let value = toml::Value::try_from(language).unwrap();
            assert_eq!(value.as_str(), Some(code));
            let round_trip: Language = value.try_into().unwrap();
            assert_eq!(round_trip, language);
        }
    }

    #[test]
    fn fill_replaces_placeholders_in_order() {
        assert_eq!(fill("%{}", &["50"]), "%50");
        assert_eq!(fill("{}%", &["50"]), "50%");
        assert_eq!(fill("row {} column {}", &["2", "3"]), "row 2 column 3");
        assert_eq!(fill("plain", &["x"]), "plain");
        assert_eq!(fill("{}, {}", &["a"]), "a, {}");
    }

    #[test]
    fn visual_reverses_words_and_moves_punctuation() {
        assert_eq!(visual("مرحبا بالعالم"), "بالعالم مرحبا");
        assert_eq!(visual("مرحبا."), ".مرحبا");
        assert_eq!(visual("(مرحبا)"), "(مرحبا)");
        assert_eq!(visual("USB."), ".USB");
        assert_eq!(visual("USB"), "USB");
        assert_eq!(visual("{}%"), "{}%");
        assert_eq!(visual("Alt+F4"), "Alt+F4");
        assert_eq!(visual("مرحبا،"), "مرحبا،");
        assert_eq!(visual("كيف؟"), "كيف؟");
        assert_eq!(visual("أول سطر\nثاني سطر"), "سطر أول\nسطر ثاني");
        assert_eq!(visual(" دقيقة"), " دقيقة");
        assert_eq!(visual("نص (USB)."), ".(USB) نص");
    }

    #[test]
    fn set_changes_the_language_on_this_thread_only() {
        set(Some(Language::Turkish));
        assert_eq!(t("Pil {}", "Battery {}"), "Pil {}");
        set(Some(Language::Spanish));
        assert_eq!(t("Pil {}", "Battery {}"), "Batería {}");
        set(Some(Language::Turkish));
        assert_eq!(t("Pil {}", "Battery {}"), "Pil {}");
        set(Some(Language::English));
        assert_eq!(t("Pil {}", "Battery {}"), "Battery {}");
        set(None);
    }

    fn string_literal(text: &str, start: usize) -> Option<(String, usize)> {
        let bytes = text.as_bytes();
        if bytes.get(start) != Some(&b'"') {
            return None;
        }
        let mut index = start + 1;
        let mut out = String::new();
        while index < bytes.len() {
            let c = bytes[index] as char;
            if c == '\\' {
                let next = *bytes.get(index + 1)?;
                if next == b'\n' || next == b'\r' {
                    index += 2;
                    if bytes.get(index) == Some(&b'\r') {
                        index += 1;
                    }
                    if bytes.get(index) == Some(&b'\n') {
                        index += 1;
                    }
                    while bytes
                        .get(index)
                        .is_some_and(|byte| byte.is_ascii_whitespace())
                    {
                        index += 1;
                    }
                    continue;
                }
                let decoded = match next {
                    b'n' => '\n',
                    b't' => '\t',
                    b'"' => '"',
                    b'\\' => '\\',
                    other => other as char,
                };
                out.push(decoded);
                index += 2;
            } else if c == '"' {
                return Some((out, index + 1));
            } else {
                let rest = &text[index..];
                let ch = rest.chars().next()?;
                out.push(ch);
                index += ch.len_utf8();
            }
        }
        None
    }

    fn scan_t_pairs(text: &str) -> Vec<(String, String)> {
        let mut pairs = Vec::new();
        let bytes = text.as_bytes();
        let mut index = 0;
        while index < bytes.len() {
            if text[index..].starts_with("t(") {
                let before_is_ident = index > 0
                    && (bytes[index - 1].is_ascii_alphanumeric() || bytes[index - 1] == b'_');
                if before_is_ident {
                    index += 1;
                    continue;
                }
                let mut cursor = index + 2;
                let skip = |cursor: &mut usize| {
                    while bytes
                        .get(*cursor)
                        .is_some_and(|byte| byte.is_ascii_whitespace())
                    {
                        *cursor += 1;
                    }
                };
                skip(&mut cursor);
                if let Some((first, after)) = string_literal(text, cursor) {
                    cursor = after;
                    skip(&mut cursor);
                    if bytes.get(cursor) == Some(&b',') {
                        cursor += 1;
                        skip(&mut cursor);
                        if let Some((second, _)) = string_literal(text, cursor) {
                            pairs.push((first, second));
                            index = cursor;
                            continue;
                        }
                    }
                }
            }
            index += text[index..].chars().next().map_or(1, char::len_utf8);
        }
        pairs
    }

    /// `("Türkçe", "English")` ikililerini bir kaynak parçasından toplar.
    fn scan_tuple_pairs(text: &str) -> Vec<(String, String)> {
        let mut pairs = Vec::new();
        let mut index = 0;
        while index < text.len() {
            if text[index..].starts_with("(\"") {
                let start = index + 1;
                if let Some((first, after)) = string_literal(text, start) {
                    let mut cursor = after;
                    while text
                        .as_bytes()
                        .get(cursor)
                        .is_some_and(|byte| byte.is_ascii_whitespace())
                    {
                        cursor += 1;
                    }
                    if text.as_bytes().get(cursor) == Some(&b',') {
                        cursor += 1;
                        while text
                            .as_bytes()
                            .get(cursor)
                            .is_some_and(|byte| byte.is_ascii_whitespace())
                        {
                            cursor += 1;
                        }
                        if let Some((second, _)) = string_literal(text, cursor) {
                            pairs.push((first, second));
                        }
                    }
                }
            }
            index += text[index..].chars().next().map_or(1, char::len_utf8);
        }
        pairs
    }

    fn expected_keys() -> HashSet<String> {
        let gui = include_str!("gui.rs");
        let daemon = include_str!("daemon.rs");
        let label_start = daemon.find("pub fn label(self)").unwrap();
        let label_end = label_start + daemon[label_start..].find("fn infix").unwrap();
        let mut pairs = Vec::new();
        for source in [
            gui,
            include_str!("gui/performance.rs"),
            include_str!("gui/widgets.rs"),
            &daemon[label_start..label_end],
            include_str!("pairing.rs"),
        ] {
            pairs.extend(scan_t_pairs(source));
        }
        let families = &gui[gui.find("const FAMILIES").unwrap()..gui.find("struct App").unwrap()];
        let speeds = &gui[gui.find("fn speeds").unwrap()..gui.find("fn brightness_row").unwrap()];
        pairs.extend(scan_tuple_pairs(families));
        pairs.extend(scan_tuple_pairs(speeds));
        let extras = [
            ("Settings", "Ayarlar"),
            ("Language", "Dil"),
            ("System language", "Sistem dili"),
            ("Battery in the tray", "Tepside pil"),
            (
                "The battery icon stays visible when this window is closed.",
                "Pencere kapalıyken de pil simgesi görünür.",
            ),
            ("Devices to show", "Gösterilecek cihazlar"),
            ("No device with a battery found.", "Pilli cihaz bulunamadı."),
            (
                "This desktop has no tray area. On GNOME, install the “AppIndicator and KStatusNotifierItem Support” extension, then log out and back in.",
                "Masaüstünde tepsi alanı yok. GNOME'da “AppIndicator and KStatusNotifierItem Support” eklentisini kur, sonra oturumu kapatıp aç.",
            ),
            ("About", "Hakkında"),
            ("Version {}", "Sürüm {}"),
            (
                "Solid Snek is independent software and is not affiliated with Razer.",
                "Solid Snek bağımsız bir yazılımdır, Razer ile bağlantısı yoktur.",
            ),
            ("Headset", "Kulaklık"),
            (
                "The headset is off or out of range.",
                "Kulaklık kapalı ya da menzil dışında.",
            ),
            ("Battery about {}", "Pil yaklaşık {}"),
            (
                "Could not read the headset status",
                "Kulaklığın durumu okunamadı",
            ),
            ("Open window", "Pencereyi aç"),
            ("Turn off this icon", "Simgeyi kapat"),
            ("No battery information", "Pil bilgisi yok"),
            ("Off", "Kapalı"),
            ("{} (charging)", "{} (şarj oluyor)"),
        ];
        for (english, _) in extras {
            pairs.push((String::new(), english.to_owned()));
        }
        pairs.into_iter().map(|(_, english)| english).collect()
    }

    const SOURCES: [(Language, &str); 9] = [
        (Language::Chinese, include_str!("../assets/lang/zh.toml")),
        (Language::Hindi, include_str!("../assets/lang/hi.toml")),
        (Language::Spanish, include_str!("../assets/lang/es.toml")),
        (Language::Arabic, include_str!("../assets/lang/ar.toml")),
        (Language::French, include_str!("../assets/lang/fr.toml")),
        (Language::Bengali, include_str!("../assets/lang/bn.toml")),
        (Language::Portuguese, include_str!("../assets/lang/pt.toml")),
        (Language::Russian, include_str!("../assets/lang/ru.toml")),
        (Language::Indonesian, include_str!("../assets/lang/id.toml")),
    ];

    #[test]
    fn every_catalog_has_exactly_the_window_texts() {
        let expected = expected_keys();
        for (language, text) in SOURCES {
            let catalog: HashMap<String, String> = toml::from_str(text).unwrap();
            for key in &expected {
                let value = catalog
                    .get(key)
                    .unwrap_or_else(|| panic!("{}: missing {key:?}", language.name()));
                assert_eq!(
                    value.matches("{}").count(),
                    key.matches("{}").count(),
                    "{}: placeholder count for {key:?}",
                    language.name()
                );
            }
            for key in catalog.keys() {
                assert!(
                    expected.contains(key),
                    "{}: unused key {key:?}",
                    language.name()
                );
            }
        }
    }

    #[test]
    fn arabic_lines_wrap_by_themselves() {
        let arabic: HashMap<String, String> =
            toml::from_str(include_str!("../assets/lang/ar.toml")).unwrap();
        for (key, value) in &arabic {
            for line in value.split('\n') {
                assert!(
                    line.chars().count() <= 60,
                    "ar {key:?}: line longer than 60: {line:?}"
                );
            }
            if value.chars().count() > 55 {
                assert!(
                    value.contains('\n'),
                    "ar {key:?}: needs a line break: {value:?}"
                );
            }
        }
    }

    #[test]
    fn every_catalog_character_has_a_glyph() {
        let ctx = eframe::egui::Context::default();
        crate::theme::install(&ctx);
        let families = [
            crate::theme::body(),
            eframe::egui::FontFamily::Name("bold".into()),
            eframe::egui::FontFamily::Name("display".into()),
        ];
        let mut missing = Vec::new();
        ctx.fonts_mut(|fonts| {
            for (language, text) in SOURCES {
                let catalog: HashMap<String, String> = toml::from_str(text).unwrap();
                let mut chars = HashSet::new();
                chars.extend(language.name().chars());
                for value in catalog.values() {
                    chars.extend(value.chars());
                }
                for family in &families {
                    let font = eframe::egui::FontId::new(15.0, family.clone());
                    for c in &chars {
                        if *c != '\n' && !fonts.has_glyphs(&font, &c.to_string()) {
                            missing.push((language.name(), family.clone(), *c));
                        }
                    }
                }
            }
        });
        assert!(missing.is_empty(), "missing glyphs: {missing:?}");
    }
}
