//! Pencere ve hata metinlerinin dili: sistem dili Türkçeyse Türkçe, değilse İngilizce.

use std::sync::LazyLock;

static TURKISH: LazyLock<bool> = LazyLock::new(|| {
    if cfg!(test) {
        // Testler makinenin diline bağlı olmasın; İngilizce ekran görüntüsü ayrıca istenir.
        return std::env::var_os("SNEK_TEST_ENGLISH").is_none();
    }
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty());
    is_turkish(locale.as_deref())
});

fn is_turkish(locale: Option<&str>) -> bool {
    locale.is_some_and(|locale| locale.split(['_', '.', '@']).next() == Some("tr"))
}

pub fn t<T>(turkish: T, english: T) -> T {
    if *TURKISH { turkish } else { english }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_turkish_locales_select_turkish() {
        for locale in ["tr", "tr_TR.UTF-8", "tr_CY", "tr.UTF-8"] {
            assert!(is_turkish(Some(locale)), "{locale}");
        }
        for locale in ["en_US.UTF-8", "C", "C.UTF-8", "trv_TW", "de_DE"] {
            assert!(!is_turkish(Some(locale)), "{locale}");
        }
        assert!(!is_turkish(None));
    }
}
