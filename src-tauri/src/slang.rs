//! Indexed once, shared by Parakeet and Hy-MT. Only matches from the
//! current sentence are sent to the translator.
use std::{collections::HashMap, sync::LazyLock};

#[derive(Default)]
struct Lexicon {
    english: HashMap<String, &'static str>,
    corrections: HashMap<String, String>,
    max_words: usize,
    hotwords: String,
}

static TERMS: LazyLock<Lexicon> = LazyLock::new(Lexicon::load);

fn rows(file: &'static str) -> impl Iterator<Item = (&'static str, &'static str)> {
    file.lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| l.split_once('\t').expect("two glossary columns"))
}

fn forms(expr: &str) -> impl Iterator<Item = (&str, &str)> {
    let (stem, endings) = expr
        .split_once('{')
        .map(|(stem, tail)| (stem, tail.strip_suffix('}').expect("closing brace")))
        .unwrap_or((expr, ""));
    endings.split(',').map(move |end| (stem, end))
}

fn joiner(c: char) -> bool {
    c.is_whitespace() || matches!(c, '-' | '‐' | '‑' | '–' | '—')
}

fn key(text: &str) -> String {
    text.split(joiner)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        .replace('ё', "е")
}

impl Lexicon {
    fn load() -> Self {
        let mut lex = Self::default();
        let mut hot = Vec::new();
        for (aliases, en) in rows(include_str!("glossary.tsv")) {
            for (i, alias) in aliases.trim_start_matches('+').split('|').enumerate() {
                for (stem, end) in forms(alias) {
                    let form = format!("{stem}{end}");
                    if i == 0 && aliases.starts_with('+') {
                        hot.push(form.clone());
                    }
                    let k = key(&form);
                    lex.max_words = lex.max_words.max(k.split_whitespace().count());
                    if let Some(old) = lex.english.insert(k, en) {
                        assert_eq!(old, en, "conflicting translations for {form}");
                    }
                }
            }
        }
        // sherpa-onnx accepts per-stream phrases separated by slashes.
        lex.hotwords = hot.join("/");
        for (target, aliases) in rows(include_str!("asr.tsv")) {
            for (stem, end) in forms(target) {
                let corrected = format!("{stem}{end}");
                let en = lex.english[&key(&corrected)];
                for alias in aliases.split('|') {
                    let k = key(&format!("{alias}{end}"));
                    lex.max_words = lex.max_words.max(k.split_whitespace().count());
                    // Also recognize these variants in typed messages, without rewriting the editor.
                    if let Some(old) = lex.english.insert(k.clone(), en) {
                        assert_eq!(old, en, "conflicting alias {alias}");
                    }
                    assert!(lex.corrections.insert(k, corrected.clone()).is_none());
                }
            }
        }
        lex
    }
}

// Byte ranges refer to the original text. Never combine words across a
// comma or sentence boundary. Prefer e.g. "Башня Арасаки" over "Арасаки".
fn matches<'a, T>(
    text: &str,
    index: &'a HashMap<String, T>,
    mut visit: impl FnMut(usize, usize, &'a T),
) {
    let mut offset = 0;
    while let Some(next) = text[offset..].find(char::is_alphanumeric) {
        let start = offset + next;
        let mut pos = start;
        let mut longest = None;
        let mut phrase = String::new();
        for n in 0..TERMS.max_words {
            if n > 0 {
                pos = text.len() - text[pos..].trim_start_matches(joiner).len();
                if !text[pos..].starts_with(char::is_alphanumeric) {
                    break;
                }
                phrase.push(' ');
            }
            let end = text[pos..]
                .find(|c: char| !c.is_alphanumeric())
                .map_or(text.len(), |i| pos + i);
            phrase.push_str(&text[pos..end].to_lowercase().replace('ё', "е"));
            if n == 0 {
                offset = end;
            }
            if let Some(value) = index.get(&phrase) {
                longest = Some((end, value));
            }
            pos = end;
        }
        if let Some((end, value)) = longest {
            visit(start, end, value);
            offset = end;
        }
    }
}

pub fn hotwords() -> &'static str {
    &TERMS.hotwords
}

pub fn correct(text: &str) -> String {
    let mut result = String::new();
    let mut copied = 0;
    matches(text, &TERMS.corrections, |start, end, word| {
        result.push_str(&text[copied..start]);
        result.push_str(word);
        copied = end;
    });
    result.push_str(&text[copied..]);
    result
}

pub fn hints(text: &str) -> Vec<String> {
    let mut hints = Vec::new();
    matches(text, &TERMS.english, |start, end, en| {
        if hints.len() < 10 {
            let hint = format!("{} translates to {en}", &text[start..end]);
            if !hints.contains(&hint) {
                hints.push(hint);
            }
        }
    });
    hints
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn all_forms_match_and_all_corrections_have_translations() {
        let terms = TERMS.english.values().collect::<HashSet<_>>();
        let hot: Vec<_> = hotwords().split('/').collect();
        println!(
            "{} translations, {} normalized forms, {} hotwords, {} corrections",
            terms.len(),
            TERMS.english.len(),
            hot.len(),
            TERMS.corrections.len()
        );
        assert!(terms.len() >= 350 && TERMS.english.len() > 2500);
        assert!(hot.contains(&"фиксеру") && hot.contains(&"Найт Сити"));
        for (ru, en) in &TERMS.english {
            assert!(!ru.is_empty() && !en.is_empty());
            assert_eq!(hints(ru), [format!("{ru} translates to {en}")]);
            assert_eq!(
                TERMS.english.get(&key(&correct(ru))),
                Some(en),
                "{ru} -> {}",
                correct(ru)
            );
        }
    }

    #[test]
    fn endings_and_agreement() {
        for (s, en) in [
            ("чумбой", "choom"),
            ("чумбами", "chooms"),
            ("рипперу", "ripperdoc"),
            ("нетраннеров", "netrunners"),
            ("кибердеку", "cyberdeck"),
            ("Тигриными когтями", "Tyger Claws"),
            ("Песьего города", "Dogtown"),
            ("чёрным заслоном", "Blackwall"),
            ("мальстрёмовцам", "Maelstromers"),
        ] {
            assert_eq!(hints(s), [format!("{s} translates to {en}")]);
        }
    }

    #[test]
    fn matches_longest_phrases_in_order_without_crossing_punctuation() {
        assert_eq!(
            hints("От башни Арасаки до Найт‑Сити и Найт‑Сити!"),
            [
                "башни Арасаки translates to Arasaka Tower",
                "Найт‑Сити translates to Night City"
            ]
        );
        assert!(hints("Найт. Сити, чёрный! Заслон.").is_empty());
        assert_eq!(hints("Фиксеру, чумба, эдди, риперу, гиг, Баргест, Найт Сити, КАБУКИ, Хейвуд, Сандевистан, Керри Евродин").len(), 10);
    }

    #[test]
    fn no_stemming_or_replacement_of_ambiguous_words() {
        let text = "Эту гонку и гонки на льду выиграли наши. Гонка, в гонке, по гонкам. Вижу птицу сойку. На небе облака, в реке лёд. Ветвь нова. Дельта реки.";
        assert!(hints(text).is_empty());
        assert_eq!(correct(text), text);
    }

    #[test]
    fn excluded_terms_do_not_survive_expansion_or_enter_either_model() {
        let phrase =
            "Гонк, гонка, гонку, гонком, гонке, гонки, гонков, гонкам, гонками, гонках, гонгк";
        assert!(hints(phrase).is_empty());
        assert_eq!(correct(phrase), phrase);
        let excluded = |s: &str| {
            ["гонк", "гонгк", "gonk"]
                .iter()
                .any(|term| s.to_lowercase().contains(term))
        };
        assert!(!excluded(hotwords()));
        assert!(
            !TERMS
                .english
                .iter()
                .any(|(ru, en)| excluded(ru) || excluded(en))
        );
        assert!(
            !TERMS
                .corrections
                .iter()
                .any(|(ru, target)| excluded(ru) || excluded(target))
        );
    }

    #[test]
    fn fixes_known_dictation_variants_without_losing_context_or_punctuation() {
        let result = correct("Эти нейтранеры, сэнди вистон и МАКС ТАК! В Дагтауне?");
        assert_eq!(
            result,
            "Эти нетраннеры, сандевистан и Макс-Так! В Догтауне?"
        );
        assert_eq!(correct(&result), result);
        assert_eq!(
            correct("Найди Тнитранера у Бани Арасаки."),
            "Найди нетраннера у башни Арасаки."
        );
        assert_eq!(
            correct("После бани закажи кофе."),
            "После бани закажи кофе."
        );
        assert_eq!(
            correct("Макс, так нельзя! Найти сети."),
            "Макс, так нельзя! Найти сети."
        );
    }
}
