//! Translate a conservative subset of flagless JavaScript regular expressions.
//! Refuse constructs that the Rust engine would interpret differently.
use crate::invalid;
use regex::Regex;

pub(super) struct Pattern(Regex);

const SPACE: &str =
    r"\x09-\x0D\x20\x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}";

fn unit(unit: u16) -> char {
    char::from_u32(if (0xd800..=0xdfff).contains(&unit) {
        0x100000 + u32::from(unit - 0xd800)
    } else {
        u32::from(unit)
    })
    .unwrap_or(char::REPLACEMENT_CHARACTER)
}

impl Pattern {
    fn compile(source: &str) -> crate::EngineResult<Self> {
        let unsupported = || {
            invalid(
                "until is not a usable pattern: use a JavaScript regular expression without lookaround, backreferences, or ambiguous escapes.",
            )
        };
        if source.len() > 4096 {
            return Err(invalid("The output pattern exceeds 4 KiB.").into());
        }
        let mut chars = source.chars().peekable();
        let mut translated = String::new();
        let mut in_class = false;
        let mut class_empty = false;
        let mut repeatable = false;
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                let escaped = chars.next().ok_or_else(unsupported)?;
                match escaped {
                    'w' => translated.push_str("[a-zA-Z0-9_]"),
                    'W' => translated.push_str("[^a-zA-Z0-9_]"),
                    'd' => translated.push_str("[0-9]"),
                    'D' => translated.push_str("[^0-9]"),
                    's' => translated.push_str(&format!("[{SPACE}]")),
                    'S' => translated.push_str(&format!("[^{SPACE}]")),
                    'b' if in_class => translated.push_str(r"\x08"),
                    'b' => translated.push_str(r"(?-u:\b)"),
                    'B' if !in_class => translated.push_str(r"(?-u:\B)"),
                    'v' => translated.push_str(r"\x0B"),
                    '0' if !chars.peek().is_some_and(char::is_ascii_digit) => {
                        translated.push_str(r"\x00");
                    }
                    code @ ('u' | 'x') => {
                        let len = if code == 'u' { 4 } else { 2 };
                        let digits: String = chars.by_ref().take(len).collect();
                        let value = u16::from_str_radix(&digits, 16)
                            .ok()
                            .filter(|_| {
                                digits.len() == len && digits.bytes().all(|b| b.is_ascii_hexdigit())
                            })
                            .ok_or_else(unsupported)?;
                        translated.push_str(&regex::escape(&unit(value).to_string()));
                    }
                    c @ ('f' | 'n' | 'r' | 't' | '^' | '$' | '.' | '*' | '+' | '?' | '(' | ')'
                    | '[' | ']' | '{' | '}' | '|' | '\\' | '-' | '/') => {
                        if c != '/' {
                            translated.push('\\');
                        }
                        translated.push(c);
                    }
                    _ => return Err(unsupported().into()),
                }
                class_empty = false;
                repeatable = in_class || !matches!(escaped, 'b' | 'B');
                continue;
            }
            if in_class {
                match ch {
                    '^' if class_empty => {
                        translated.push(ch);
                        if chars.peek() == Some(&']') {
                            return Err(unsupported().into());
                        }
                    }
                    ']' if !class_empty => {
                        in_class = false;
                        repeatable = true;
                        translated.push(ch);
                    }
                    '[' | ']' => return Err(unsupported().into()),
                    c @ ('&' | '-' | '~' | '|') if chars.peek() == Some(&c) => {
                        return Err(unsupported().into());
                    }
                    c if c.len_utf16() == 1 => translated.push(c),
                    _ => return Err(unsupported().into()),
                }
                class_empty = false;
                continue;
            }
            match ch {
                '[' => {
                    in_class = true;
                    class_empty = true;
                    translated.push(ch);
                }
                '(' => {
                    repeatable = false;
                    translated.push(ch);
                    if chars.next_if_eq(&'?').is_some() {
                        if chars.next() != Some(':') {
                            return Err(unsupported().into());
                        }
                        translated.push_str("?:");
                    }
                }
                '.' => {
                    repeatable = true;
                    translated.push_str(r"[^\r\n\x{2028}\x{2029}]");
                }
                '^' | '$' | '|' => {
                    repeatable = false;
                    translated.push(ch);
                }
                '*' | '+' | '?' | '{' if repeatable => {
                    repeatable = false;
                    translated.push(ch);
                    if ch == '{' {
                        let lower: String =
                            std::iter::from_fn(|| chars.next_if(char::is_ascii_digit)).collect();
                        if lower.is_empty() {
                            return Err(unsupported().into());
                        }
                        translated.push_str(&lower);
                        if chars.next_if_eq(&',').is_some() {
                            translated.push(',');
                            translated
                                .extend(std::iter::from_fn(|| chars.next_if(char::is_ascii_digit)));
                        }
                        if chars.next() != Some('}') {
                            return Err(unsupported().into());
                        }
                        translated.push('}');
                    }
                    if chars.next_if_eq(&'?').is_some() {
                        translated.push('?');
                    }
                }
                '*' | '+' | '?' | '{' | '}' | ']' => return Err(unsupported().into()),
                c => {
                    repeatable = true;
                    translated.extend(c.encode_utf16(&mut [0; 2]).iter().copied().map(unit));
                }
            }
        }
        Regex::new(&translated)
            .map(Self)
            .map_err(|error| invalid(format!("until is not a usable pattern: {error}")))
            .map_err(Into::into)
    }

    pub(super) fn is_match(&self, text: &str) -> bool {
        if text.chars().any(|ch| ch.len_utf16() == 2) {
            let units: String = text.encode_utf16().map(unit).collect();
            self.0.is_match(&units)
        } else {
            self.0.is_match(text)
        }
    }
}

pub(super) fn output_pattern(until: Option<&str>) -> crate::EngineResult<Option<Pattern>> {
    until
        .filter(|source| !source.is_empty())
        .map(Pattern::compile)
        .transpose()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_units_map_to_distinct_scalars() {
        for value in 0..=u16::MAX {
            let mapped = unit(value);
            if let Ok(ch) = char::try_from(u32::from(value)) {
                assert_eq!(mapped, ch);
            } else {
                assert_eq!(u32::from(mapped), 0x10_0000 + u32::from(value) - 0xd800);
            }
        }
    }

    #[test]
    fn translates_javascript_classes_and_utf16_and_refuses_ambiguous_patterns() {
        for (pattern, text, matches) in [
            (r"^\w+$", "café", false),
            (r"\bfoo\b", "éfooé", true),
            (r"^\d+$", "١", false),
            (r"^[\D]+$", "١z", true),
            (r"^\s$", "\u{feff}", true),
            (r"^\s$", "\u{85}", false),
            ("^.$", "\u{2028}", false),
            ("^.$", "🙂", false),
            ("^..$", "🙂", true),
            (r"^\ud83d\ude42$", "🙂", true),
            (r"^[\x2d]$", "-", true),
            ("[a-z]+|ready", "ready", true),
        ] {
            assert_eq!(
                Pattern::compile(pattern).unwrap().is_match(text),
                matches,
                "{pattern}: {text:?}"
            );
        }
        for pattern in [
            r"(.)\1",
            "(?i)ready",
            "(?=ready)",
            "[a&&b]",
            "[[]",
            r"\p{L}",
            r"\xG4",
        ] {
            assert!(Pattern::compile(pattern).is_err(), "{pattern}");
        }
    }
}
