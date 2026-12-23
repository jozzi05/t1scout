//! Bounded text.

/// Text of at most `MAX` Unicode scalar values: the Rust side of a `length(x) <= MAX` CHECK. SQLite's `length()`
/// counts characters, and only those before the first NUL, so this bound is never looser than the CHECK.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BoundedText<const MAX: usize>(String);

impl<const MAX: usize> BoundedText<MAX> {
    pub fn new(s: String) -> Result<Self, TextTooLong> {
        // A string of at most MAX bytes has at most MAX characters; count only longer ones.
        if s.len() <= MAX || s.chars().count() <= MAX {
            Ok(Self(s))
        } else {
            Err(TextTooLong { max: MAX })
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("text is longer than {max} characters")]
pub struct TextTooLong {
    pub max: usize,
}
