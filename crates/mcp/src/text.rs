//! Server text is attacker-controlled. Characters that render as nothing can
//! hide instructions from the person approving a server while the model still
//! reads them, so they are spelled out instead of dropped.

use std::fmt::Write as _;

/// Spell out control, zero-width, bidirectional and tag characters. What the
/// user reviews is then exactly what the model receives.
pub fn visible(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut previous = None;
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        if character == '\r' && characters.peek() == Some(&'\n') {
            continue;
        }
        if is_hidden(character, previous) {
            let _ = write!(output, "⟨U+{:04X}⟩", u32::from(character));
        } else {
            output.push(character);
        }
        previous = Some(character);
    }
    output
}

fn is_hidden(character: char, previous: Option<char>) -> bool {
    match character {
        '\n' | '\t' => false,
        // One presentation selector after a symbol is ordinary emoji text; a
        // run of selectors is a known way to smuggle bytes.
        '\u{FE0E}' | '\u{FE0F}' => previous.is_none_or(is_variation_selector),
        '\u{00AD}'
        | '\u{034F}'
        | '\u{061C}'
        | '\u{115F}'
        | '\u{1160}'
        | '\u{17B4}'
        | '\u{17B5}'
        | '\u{180B}'..='\u{180F}'
        | '\u{200B}'..='\u{200F}'
        | '\u{2028}'..='\u{202E}'
        | '\u{2060}'..='\u{206F}'
        | '\u{3164}'
        | '\u{FE00}'..='\u{FE0D}'
        | '\u{FEFF}'
        | '\u{FFA0}'
        | '\u{FFF0}'..='\u{FFFB}'
        | '\u{E0000}'..='\u{E0FFF}' => true,
        character => character.is_control(),
    }
}

fn is_variation_selector(character: char) -> bool {
    matches!(character, '\u{FE00}'..='\u{FE0F}' | '\u{E0100}'..='\u{E01EF}')
}

/// A short, printable form of an error that may quote the server.
pub(crate) fn brief(text: &str, limit: usize) -> String {
    let text = visible(text.trim());
    if text.chars().count() <= limit {
        return text;
    }
    let mut brief = text.chars().take(limit).collect::<String>();
    brief.push('…');
    brief
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_characters_are_spelled_out_and_ordinary_text_is_kept() {
        assert_eq!(visible("Läs filen\n\tå 日本 ⚠️"), "Läs filen\n\tå 日本 ⚠️");
        assert_eq!(visible("a\r\nb"), "a\nb");
        assert_eq!(visible("a\u{200B}b"), "a⟨U+200B⟩b");
        assert_eq!(visible("\u{202E}x"), "⟨U+202E⟩x");
        assert_eq!(visible("\u{E0041}"), "⟨U+E0041⟩");
        assert_eq!(visible("\u{1b}[8m"), "⟨U+001B⟩[8m");
        assert_eq!(visible("x\u{FE0F}\u{FE0F}"), "x\u{FE0F}⟨U+FE0F⟩");
    }

    #[test]
    fn brief_bounds_quoted_server_text() {
        assert_eq!(brief("  short ", 10), "short");
        assert_eq!(brief("abcdef", 3), "abc…");
    }
}
