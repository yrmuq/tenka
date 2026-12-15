use std::{borrow::Cow, collections::HashMap, env, fs, sync::OnceLock};

const ENGLISH: &str = include_str!("../../../languages/English.ini");
const RUSSIAN: &str = include_str!("../../../languages/Russian.ini");
static INSTALLED_ENGLISH: OnceLock<Cow<'static, str>> = OnceLock::new();
static INSTALLED_RUSSIAN: OnceLock<Cow<'static, str>> = OnceLock::new();

fn resource(name: &str, fallback: &'static str) -> Cow<'static, str> {
    let installed = env::current_exe().ok().and_then(|executable| {
        let directory = executable.parent()?.parent()?.join("share/tenka/languages");
        let directory = directory.canonicalize().ok()?;
        let file = directory.join(name).canonicalize().ok()?;
        if file.parent()? != directory.as_path() {
            return None;
        }
        fs::read_to_string(file).ok()
    });
    installed.map_or(Cow::Borrowed(fallback), Cow::Owned)
}

pub struct Catalog(HashMap<u16, &'static str>);

impl Catalog {
    pub fn new(choice: &str) -> Self {
        let mut english: HashMap<u16, _> = entries(ENGLISH)
            .map(|(id, original, _)| (id, original))
            .collect();
        let installed = INSTALLED_ENGLISH.get_or_init(|| resource("English.ini", ENGLISH));
        let selected = if choice == "ru" || choice == "system" && system_language() == "ru" {
            INSTALLED_RUSSIAN.get_or_init(|| resource("Russian.ini", RUSSIAN))
        } else {
            installed
        };
        for (id, original, translation) in entries(selected) {
            if !translation.is_empty()
                && matching_placeholders(original, translation)
                && english.get(&id) == Some(&original)
            {
                english.insert(id, translation);
            }
        }
        Self(english)
    }

    pub fn text(&self, id: u16) -> &'static str {
        self.0.get(&id).copied().unwrap_or("")
    }

    pub fn translate<'a>(&self, original: &'a str) -> &'a str {
        entries(ENGLISH)
            .find_map(|(id, text, _)| (text == original).then(|| self.text(id)))
            .unwrap_or(original)
    }

    pub(crate) fn file_size(&self, bytes: u64) -> String {
        if bytes < 1024 {
            return format!("{bytes} {}", self.text(117));
        }
        let kib = bytes as f64 / 1024.0;
        // Display thousands of the previous KiB counter in the compact table.
        let (value, unit) = if (kib * 10.0).round() >= 10_000.0 {
            (kib / 1000.0, 119)
        } else {
            (kib, 118)
        };
        let value = format!("{value:.1}").replace('.', self.text(120));
        format!("{value} {}", self.text(unit))
    }

    pub(crate) fn duration(&self, seconds: u64) -> String {
        if seconds < 60 {
            return format!("{} {}", seconds.max(1), self.text(126));
        }
        let minutes = seconds.div_ceil(60);
        if minutes < 60 {
            return format!("{minutes} {}", self.text(127));
        }
        let hours = minutes / 60;
        let minutes = minutes % 60;
        if minutes == 0 {
            return format!("{hours} {}", self.text(128));
        }
        format!("{hours} {} {minutes} {}", self.text(128), self.text(127))
    }

    pub(crate) fn elapsed(&self, seconds: u64) -> String {
        let hours = seconds / 3600;
        let minutes = seconds / 60 % 60;
        let seconds = seconds % 60;
        [(hours, 128), (minutes, 127), (seconds, 126)]
            .into_iter()
            .filter(|&(value, unit)| value > 0 || unit == 126 && hours == 0 && minutes == 0)
            .map(|(value, unit)| format!("{value} {}", self.text(unit)))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

fn entries(catalog: &'static str) -> impl Iterator<Item = (u16, &'static str, &'static str)> {
    catalog
        .trim_start_matches('\u{feff}')
        .lines()
        .filter_map(|line| {
            let (id, body) = line.split_once('=')?;
            let (original, translation) = body
                .split_once(" = ")
                .or_else(|| body.split_once('='))?;
            Some((id.trim().parse().ok()?, original.trim(), translation.trim()))
        })
}

fn matching_placeholders(original: &str, translation: &str) -> bool {
    fn placeholders(mut text: &str) -> Option<(Vec<&str>, Vec<&str>)> {
        let mut positional = Vec::new();
        let mut named = Vec::new();
        while let Some(index) = text.find(['{', '}']) {
            let opening = text.as_bytes()[index] == b'{';
            text = &text[index + 1..];
            if let Some(after) = text.strip_prefix(if opening { '{' } else { '}' }) {
                text = after;
                continue;
            }
            if !opening {
                return None;
            }
            let (field, after) = text.split_once('}')?;
            let name = field.split_once(':').map_or(field, |(name, _)| name);
            if field.contains('{') {
                return None;
            }
            if name.is_empty() {
                positional.push(field);
            } else {
                named.push(field);
            }
            text = after;
        }
        named.sort_unstable();
        Some((positional, named))
    }

    placeholders(original).is_some_and(|expected| placeholders(translation) == Some(expected))
}

fn system_language() -> &'static str {
    language_from_vars(|key| env::var(key).ok())
}

fn language_from_vars(get: impl Fn(&str) -> Option<String>) -> &'static str {
    let parse = |value: &str| {
        for locale in value.split(':') {
            match locale.split(['_', '-', '.', '@']).next() {
                Some("ru") => return Some("ru"),
                Some("en" | "C" | "POSIX") => return Some("en"),
                _ => {}
            }
        }
        None
    };
    if let Some(lc_all) = get("LC_ALL").filter(|value| !value.is_empty()) {
        return parse(&lc_all).unwrap_or("en");
    }
    let active_locale = get("LC_MESSAGES")
        .filter(|value| !value.is_empty())
        .or_else(|| get("LANG").filter(|value| !value.is_empty()));
    if let Some(locale) = active_locale.as_deref()
        && matches!(locale.split(['.', '@']).next(), Some("C" | "POSIX"))
    {
        return "en";
    }
    for value in [get("LANGUAGE"), active_locale] {
        if let Some(lang) = value.as_deref().and_then(parse) {
            return lang;
        }
    }
    "en"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn russian_entries_match_their_english_keys() {
        let english: HashMap<_, _> = entries(ENGLISH)
            .map(|(id, original, _)| (id, original))
            .collect();
        let russian: HashMap<_, _> = entries(RUSSIAN)
            .map(|(id, original, _)| (id, original))
            .collect();
        assert_eq!(english, russian);
        assert_eq!(Catalog::new("ru").text(22), "Конвертировать");
    }

    #[test]
    fn translations_preserve_placeholder_arguments_and_formats() {
        assert!(matching_placeholders(
            "{file} {0:.2} {{example}}",
            "{0:.2} — {file}"
        ));
        assert!(!matching_placeholders("{file}", "{path}"));
        assert!(!matching_placeholders("{0:.2}", "{1:.2}"));
        assert!(!matching_placeholders("{0:.2}", "{0:.1}"));
        assert!(!matching_placeholders("{:x} {:.2}", "{:.2} {:x}"));
        assert!(!matching_placeholders("Input", "{"));
    }

    #[test]
    fn file_sizes_use_the_catalog_units_and_decimal_separator() {
        let ru = Catalog::new("ru");
        let en = Catalog::new("en");
        assert_eq!(ru.file_size(18_907_265), "18,5 МБ");
        assert_eq!(ru.file_size(1_462_628), "1,4 МБ");
        assert_eq!(en.file_size(1_462_628), "1.4 MB");
        assert_eq!(en.file_size(1_023_950), "1.0 MB");
        assert_eq!(en.file_size(1_536), "1.5 KB");
        assert_eq!(en.file_size(512), "512 B");
    }

    #[test]
    fn posix_c_locale_ignores_language_fallback_list() {
        assert_eq!(
            language_from_vars(|key| match key {
                "LC_ALL" => Some("C.UTF-8".into()),
                "LANGUAGE" => Some("ru".into()),
                _ => None,
            }),
            "en"
        );
        assert_eq!(
            language_from_vars(|key| match key {
                "LANG" => Some("POSIX".into()),
                "LANGUAGE" => Some("ru".into()),
                _ => None,
            }),
            "en"
        );
        assert_eq!(
            language_from_vars(|key| match key {
                "LANG" => Some("en_US.UTF-8".into()),
                "LANGUAGE" => Some("ru:en".into()),
                _ => None,
            }),
            "ru"
        );
    }
}
