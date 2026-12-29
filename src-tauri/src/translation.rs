use crate::Result;
pub fn prompt(text: &str, cyberpunk: bool) -> String {
    let hints = if cyberpunk {
        crate::slang::hints(text)
    } else {
        Vec::new()
    };
    let prefix = if hints.is_empty() {
        String::new()
    } else {
        format!(
            "Reference the following translations:\n{}\n\n",
            hints.join("\n")
        )
    };
    format!(
        "{prefix}Translate the following text into English. Note that you should only output the translated result without any additional explanation:\n\n{text}"
    )
}

pub fn flush(text: &str, emit: &mut impl FnMut(&str) -> Result<()>) -> Result<()> {
    if text.chars().any(|c| c.is_ascii_alphanumeric()) {
        emit(text.trim())?;
    }
    Ok(())
}

// Keep the last sentence until the next word. Avoid splitting decimals,
// initials, ellipses and common titles. Reuse these boundaries on cache hits.
pub fn sentences(text: &str, emit: &mut impl FnMut(&str) -> Result<()>) -> Result<usize> {
    let mut start = 0;
    for (i, ch) in text.char_indices() {
        if !ch.is_whitespace() || !text[i..].trim_start().starts_with(char::is_alphanumeric) {
            continue;
        }
        let prefix = &text[start..i];
        let word = prefix.split_whitespace().next_back().unwrap_or("");
        if prefix.ends_with(['!', '?'])
            || (prefix.ends_with('.')
                && word.len() > 2
                && word.matches('.').count() == 1
                && !matches!(
                    word,
                    "Dr." | "Mr." | "Mrs." | "Ms." | "Prof." | "St." | "vs."
                ))
        {
            flush(prefix, emit)?;
            start = i;
        }
    }
    Ok(start)
}

pub fn replay(text: &str, mut emit: impl FnMut(&str) -> Result<()>) -> Result<()> {
    let sent = sentences(text, &mut emit)?;
    flush(&text[sent..], &mut emit)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matches_terms_but_not_substrings() {
        let s = prompt("Чумба! Еду к риперу в Найт-Сити.", true);
        assert!(s.contains("choom") && s.contains("ripperdoc") && s.contains("Night City"));
        assert!(!prompt("Гонки, риперский, сэр Эддингтон", true).contains("translates to"));
        assert!(!prompt("Чумба", false).contains("choom"));
    }
    #[test]
    fn streams_sentences_and_keeps_decimals_and_titles() {
        let mut parts = Vec::new();
        replay("Dr. V paid 2.50 eddies! Wait.", |p| {
            parts.push(p.to_owned());
            Ok(())
        })
        .unwrap();
        assert_eq!(parts, ["Dr. V paid 2.50 eddies!", "Wait."]);
    }
}
