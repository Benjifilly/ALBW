//! The interface's language: every text the menus show is written in English
//! in the code, and looked up here by itself. A text with no translation in
//! the chosen language shows in English, so a missing line never breaks a page.

use std::borrow::Cow;
use std::collections::HashMap;
#[cfg(not(test))]
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

mod catalog;

/// What the player picks for the interface: the system's language, or one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiLanguage {
    #[default]
    Auto,
    English,
    French,
    Spanish,
    German,
    Italian,
    Portuguese,
    Dutch,
    Russian,
    Japanese,
    Korean,
    ChineseSimplified,
    ChineseTraditional,
}

/// A language the interface is written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lang {
    English,
    French,
    Spanish,
    German,
    Italian,
    Portuguese,
    Dutch,
    Russian,
    Japanese,
    Korean,
    ChineseSimplified,
    ChineseTraditional,
}

impl Lang {
    pub const ALL: [Lang; 12] = [
        Lang::English,
        Lang::French,
        Lang::Spanish,
        Lang::German,
        Lang::Italian,
        Lang::Portuguese,
        Lang::Dutch,
        Lang::Russian,
        Lang::Japanese,
        Lang::Korean,
        Lang::ChineseSimplified,
        Lang::ChineseTraditional,
    ];

    /// the language's own name for itself, as language lists show it.
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::English => "English",
            Lang::French => "Français",
            Lang::Spanish => "Español",
            Lang::German => "Deutsch",
            Lang::Italian => "Italiano",
            Lang::Portuguese => "Português",
            Lang::Dutch => "Nederlands",
            Lang::Russian => "Русский",
            Lang::Japanese => "日本語",
            Lang::Korean => "한국어",
            Lang::ChineseSimplified => "简体中文",
            Lang::ChineseTraditional => "繁體中文",
        }
    }

    #[allow(dead_code)]
    pub fn code(self) -> &'static str {
        match self {
            Lang::English => "en",
            Lang::French => "fr",
            Lang::Spanish => "es",
            Lang::German => "de",
            Lang::Italian => "it",
            Lang::Portuguese => "pt",
            Lang::Dutch => "nl",
            Lang::Russian => "ru",
            Lang::Japanese => "ja",
            Lang::Korean => "ko",
            Lang::ChineseSimplified => "zh-Hans",
            Lang::ChineseTraditional => "zh-Hant",
        }
    }

    /// the language a locale name such as `fr-CA`, `pt_BR` or `zh-TW` is.
    pub fn from_locale(locale: &str) -> Option<Lang> {
        let lower = locale.trim().to_ascii_lowercase().replace('_', "-");
        let lower = lower.split(['.', '@']).next().unwrap_or("");
        let mut parts = lower.split('-');
        let language = parts.next()?;
        let rest: Vec<&str> = parts.collect();
        Some(match language {
            "en" => Lang::English,
            "fr" => Lang::French,
            "es" => Lang::Spanish,
            "de" => Lang::German,
            "it" => Lang::Italian,
            "pt" => Lang::Portuguese,
            "nl" => Lang::Dutch,
            "ru" => Lang::Russian,
            "ja" => Lang::Japanese,
            "ko" => Lang::Korean,
            "zh" => {
                if rest.contains(&"hant") || (!rest.contains(&"hans") && rest.iter().any(|part| matches!(*part, "tw" | "hk" | "mo"))) {
                    Lang::ChineseTraditional
                } else {
                    Lang::ChineseSimplified
                }
            }
            _ => return None,
        })
    }

    #[cfg(not(test))]
    fn index(self) -> u8 {
        Lang::ALL.iter().position(|lang| *lang == self).unwrap_or(0) as u8
    }

    #[cfg(not(test))]
    fn from_index(index: u8) -> Lang {
        Lang::ALL.get(index as usize).copied().unwrap_or(Lang::English)
    }
}

impl UiLanguage {
    pub const ALL: [UiLanguage; 13] = [
        UiLanguage::Auto,
        UiLanguage::English,
        UiLanguage::French,
        UiLanguage::Spanish,
        UiLanguage::German,
        UiLanguage::Italian,
        UiLanguage::Portuguese,
        UiLanguage::Dutch,
        UiLanguage::Russian,
        UiLanguage::Japanese,
        UiLanguage::Korean,
        UiLanguage::ChineseSimplified,
        UiLanguage::ChineseTraditional,
    ];

    /// the language itself, none for the system's.
    pub fn lang(self) -> Option<Lang> {
        Some(match self {
            UiLanguage::Auto => return None,
            UiLanguage::English => Lang::English,
            UiLanguage::French => Lang::French,
            UiLanguage::Spanish => Lang::Spanish,
            UiLanguage::German => Lang::German,
            UiLanguage::Italian => Lang::Italian,
            UiLanguage::Portuguese => Lang::Portuguese,
            UiLanguage::Dutch => Lang::Dutch,
            UiLanguage::Russian => Lang::Russian,
            UiLanguage::Japanese => Lang::Japanese,
            UiLanguage::Korean => Lang::Korean,
            UiLanguage::ChineseSimplified => Lang::ChineseSimplified,
            UiLanguage::ChineseTraditional => Lang::ChineseTraditional,
        })
    }

    /// what the language picker shows; the system's choice is the one text
    /// that is translated, the others are named in themselves.
    pub fn label(self) -> &'static str {
        match self.lang() {
            Some(lang) => lang.native_name(),
            None => "Automatic (system language)",
        }
    }

    pub fn resolve(self) -> Lang {
        self.lang().unwrap_or_else(system_language)
    }
}

// Tests render different languages on independent threads.
#[cfg(test)]
thread_local! { static LOCAL: std::cell::Cell<Lang> = const { std::cell::Cell::new(Lang::English) }; }

#[cfg(not(test))]
static CURRENT: AtomicU8 = AtomicU8::new(0);

pub fn set(lang: Lang) {
    #[cfg(test)]
    LOCAL.set(lang);
    #[cfg(not(test))]
    CURRENT.store(lang.index(), Ordering::Relaxed);
}

pub fn current() -> Lang {
    #[cfg(test)]
    { LOCAL.get() }
    #[cfg(not(test))]
    Lang::from_index(CURRENT.load(Ordering::Relaxed))
}

/// the operating system's language, English when it is none of ours.
pub fn system_language() -> Lang {
    system_locale().as_deref().and_then(Lang::from_locale).unwrap_or(Lang::English)
}

#[cfg(windows)]
fn system_locale() -> Option<String> {
    extern "system" {
        fn GetUserDefaultLocaleName(name: *mut u16, count: i32) -> i32;
    }
    let mut buffer = [0u16; 85];
    // SAFETY: the buffer is the 85 UTF-16 units the call is told it has.
    let written = unsafe { GetUserDefaultLocaleName(buffer.as_mut_ptr(), buffer.len() as i32) };
    (written > 1).then(|| String::from_utf16_lossy(&buffer[..(written as usize - 1)]))
}

#[cfg(not(windows))]
fn system_locale() -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty() && value != "C" && value != "POSIX"))
}

type Table = HashMap<&'static str, &'static str>;

static TABLES: LazyLock<HashMap<Lang, Table>> = LazyLock::new(|| {
    Lang::ALL
        .iter()
        .filter(|lang| **lang != Lang::English)
        .map(|lang| (*lang, catalog::entries(*lang).iter().copied().collect()))
        .collect()
});

/// the names the console's languages go by in a language list: each in itself,
/// whatever the interface speaks.
fn native(text: &str) -> Option<&'static str> {
    Some(match text {
        "English" => "English",
        "French" => "Français",
        "Spanish" => "Español",
        "German" => "Deutsch",
        "Italian" => "Italiano",
        "Portuguese" => "Português",
        "Dutch" => "Nederlands",
        "Russian" => "Русский",
        "Japanese" => "日本語",
        "Korean" => "한국어",
        "Chinese (Simplified)" => "简体中文",
        "Chinese (Traditional)" => "繁體中文",
        _ => return None,
    })
}

/// a text of the interface in the chosen language.
pub fn tr(text: &str) -> Cow<'_, str> {
    translate(current(), text)
}

pub fn translate(lang: Lang, text: &str) -> Cow<'_, str> {
    Cow::Borrowed(lookup(lang, text))
}

pub fn lookup(lang: Lang, text: &str) -> &str {
    native(text).or_else(|| TABLES.get(&lang)?.get(text).copied()).unwrap_or(text)
}

/// a text with places for values, `{}` or `{0}`, `{1}`, filled in the order
/// the language wants them. the template is the English one.
pub fn tf(template: &str, values: &[&dyn std::fmt::Display]) -> String {
    fill(&translate(current(), template), values)
}

pub fn fill(template: &str, values: &[&dyn std::fmt::Display]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut next = 0usize;
    let mut chars = template.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if c != '{' {
            out.push(c);
            continue;
        }
        let Some(end) = template[at..].find('}').map(|end| at + end) else {
            out.push(c);
            continue;
        };
        let name = &template[at + 1..end];
        let index = if name.is_empty() {
            let index = next;
            next += 1;
            Some(index)
        } else {
            name.parse::<usize>().ok()
        };
        match index.and_then(|index| values.get(index)) {
            Some(value) => {
                use std::fmt::Write;
                let _ = write!(out, "{value}");
                while let Some(&(position, _)) = chars.peek() {
                    if position <= end {
                        chars.next();
                    } else {
                        break;
                    }
                }
            }
            None => out.push(c),
        }
    }
    out
}

/// the places a template fills, in the order they come, for checking that a
/// translation keeps every one of the English text's.
#[cfg(test)]
pub fn placeholders(template: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}') else { break };
        found.push(rest[open..open + close + 1].to_owned());
        rest = &rest[open + close + 1..];
    }
    found
}

#[cfg(test)]
pub fn entries_of(lang: Lang) -> &'static [(&'static str, &'static str)] {
    catalog::entries(lang)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locales_name_their_language() {
        assert_eq!(Lang::from_locale("fr-FR"), Some(Lang::French));
        assert_eq!(Lang::from_locale("pt_BR.UTF-8"), Some(Lang::Portuguese));
        assert_eq!(Lang::from_locale("zh-TW"), Some(Lang::ChineseTraditional));
        assert_eq!(Lang::from_locale("zh-Hant-HK"), Some(Lang::ChineseTraditional));
        assert_eq!(Lang::from_locale("zh-CN"), Some(Lang::ChineseSimplified));
        assert_eq!(Lang::from_locale("ja-JP"), Some(Lang::Japanese));
        assert_eq!(Lang::from_locale("sv-SE"), None);
        assert_eq!(Lang::from_locale(""), None);
    }

    #[test]
    fn values_fill_the_places_of_a_text_in_any_order() {
        assert_eq!(fill("{} of {} files", &[&3, &7]), "3 of 7 files");
        assert_eq!(fill("{1} sur {0}", &[&"A", &"B"]), "B sur A");
        assert_eq!(fill("100% sure {}", &[&"x"]), "100% sure x");
        assert_eq!(fill("no {} value", &[]), "no {} value");
    }

    #[test]
    fn an_untranslated_text_stays_english_and_language_names_stay_native() {
        assert_eq!(translate(Lang::French, "A text nobody translated"), "A text nobody translated");
        for lang in Lang::ALL {
            assert_eq!(translate(lang, "French"), "Français");
            assert_eq!(translate(lang, "Chinese (Simplified)"), "简体中文");
        }
    }

    #[test]
    fn every_catalog_keeps_the_places_of_the_texts_it_translates() {
        for lang in Lang::ALL.iter().filter(|lang| **lang != Lang::English) {
            for (english, translated) in entries_of(*lang) {
                let mut want = placeholders(english);
                let mut have = placeholders(translated);
                want.sort();
                have.sort();
                assert_eq!(want, have, "{}: {english:?} -> {translated:?}", lang.code());
                assert!(!translated.trim().is_empty(), "{}: {english:?} is empty", lang.code());
            }
        }
    }

    #[test]
    fn all_catalogs_have_exactly_the_same_unique_keys() {
        use std::collections::BTreeSet;
        let keys = |lang| entries_of(lang).iter().map(|(key, _)| *key).collect::<BTreeSet<_>>();
        let required = keys(Lang::French);
        for lang in Lang::ALL.into_iter().filter(|l| *l != Lang::English) {
            assert_eq!(entries_of(lang).len(), keys(lang).len(), "duplicate key in {lang:?}");
            assert_eq!(keys(lang), required, "{lang:?}");
            for &(key, text) in entries_of(lang) {
                let args = ["A", "B", "C", "D"];
                let rendered = fill(text, &[&args[0], &args[1], &args[2], &args[3]]);
                assert!(!rendered.contains(['{', '}']), "{lang:?}: {key} -> {rendered}");
            }
        }
    }

    #[test]
    fn download_progress_and_notice_templates_resolve_in_every_language() {
        for lang in Lang::ALL {
            for key in ["Downloading compiler {}%", "{} fell!", "{} fell together!", "{} is back!", "{} are back!", "Watching {}", "{} revived you!"] {
                let template = lookup(lang, key);
                if lang != Lang::English {
                    assert!(TABLES[&lang].contains_key(key), "{lang:?} missing {key}");
                }
                let filled = fill(template, &[&"73"]);
                assert_eq!(filled.matches("73").count(), 1);
                assert!(!filled.contains(['{', '}']));
            }
        }
    }

    #[test]
    fn the_picker_names_each_language_in_itself() {
        for language in UiLanguage::ALL {
            let label = language.label();
            for lang in Lang::ALL {
                if language.lang().is_some() {
                    assert_eq!(translate(lang, label), label, "{label} must not change with {}", lang.code());
                }
            }
        }
    }
}
