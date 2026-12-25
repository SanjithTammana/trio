//! Metered models: ones that spend credits, or drain a plan far faster than the rest. Trio never
//! moves an agent to one by itself.

/// A model is metered when one of these is a word of its name: `fable`, `claude-fable-5-2`,
/// `fable[1m]`, `gpt-6.2-astra`, `anthropic/claude-fable-5-2`.
const FAMILIES: &[&str] = &["fable", "astra"];

/// The metered family `text` names, if any.
pub fn family(text: &str) -> Option<&'static str> {
    text.to_ascii_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).find_map(|w| FAMILIES.iter().copied().find(|f| *f == w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_family_is_a_whole_word_of_the_name() {
        for (m, f) in [
            ("fable", "fable"),
            ("Fable[1m]", "fable"),
            ("claude-fable-5-2", "fable"),
            ("us.anthropic.claude-fable-5-v1:0", "fable"),
            ("gpt-6.3-astra", "astra"),
            ("openrouter/openai/gpt-6-astra", "astra"),
        ] {
            assert_eq!(family(m), Some(f), "{m}");
        }
        for m in ["opus", "gpt-6.2-sol", "fabled-7b", "astral", ""] {
            assert_eq!(family(m), None, "{m}");
        }
    }
}
