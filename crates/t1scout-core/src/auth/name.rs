//! Role and token names: 1–256 Unicode scalars, stored byte for byte.

use super::AccessModelError;
use crate::text::BoundedText;

const NAME_MAX: usize = 256;

/// Zero-width / invisible characters and bidi controls. `char::is_control` covers only Cc.
fn is_invisible_or_bidi(c: char) -> bool {
    matches!(
        c,
        '\u{200B}'..='\u{200D}'
            | '\u{2060}'
            | '\u{FEFF}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
    )
}

fn parse_name(s: String) -> Result<BoundedText<NAME_MAX>, AccessModelError> {
    if s.is_empty()
        || s.chars()
            .all(|c| c.is_whitespace() || is_invisible_or_bidi(c))
    {
        return Err(AccessModelError::InvalidName);
    }
    if s.chars().any(|c| c.is_control() || is_invisible_or_bidi(c)) {
        return Err(AccessModelError::InvalidName);
    }
    BoundedText::new(s).map_err(|_| AccessModelError::InvalidName)
}

/// A role name. Unique in `roles.name` (BINARY). Not trimmed.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RoleName(BoundedText<NAME_MAX>);

impl RoleName {
    /// 1..=256 Unicode scalars; reject empty, whitespace-only and only-invisible names; reject
    /// control characters (including NUL), zero-width / invisible characters and bidi controls.
    /// Does not trim.
    pub fn new(s: String) -> Result<Self, AccessModelError> {
        parse_name(s).map(Self)
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

/// A token name. Same rules as [`RoleName`]. Token names are not unique.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TokenName(BoundedText<NAME_MAX>);

impl TokenName {
    /// Same rules as [`RoleName::new`].
    pub fn new(s: String) -> Result<Self, AccessModelError> {
        parse_name(s).map(Self)
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

/// Notes of at most 16 384 Unicode scalars (ADR 0006 default notes cap).
pub fn parse_notes(s: String) -> Result<BoundedText<16384>, AccessModelError> {
    BoundedText::new(s).map_err(|_| AccessModelError::NotesTooLong)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_name_rejects_zero_width() {
        assert!(matches!(
            parse_name("a\u{200B}b".to_owned()),
            Err(AccessModelError::InvalidName)
        ));
        assert!(matches!(
            parse_name("a\u{200C}b".to_owned()),
            Err(AccessModelError::InvalidName)
        ));
        assert!(matches!(
            parse_name("a\u{200D}b".to_owned()),
            Err(AccessModelError::InvalidName)
        ));
        assert!(matches!(
            parse_name("a\u{2060}b".to_owned()),
            Err(AccessModelError::InvalidName)
        ));
    }

    #[test]
    fn parse_name_rejects_bom() {
        assert!(matches!(
            parse_name("a\u{FEFF}b".to_owned()),
            Err(AccessModelError::InvalidName)
        ));
    }

    #[test]
    fn parse_name_rejects_bidi_override() {
        assert!(matches!(
            parse_name("a\u{202A}b".to_owned()),
            Err(AccessModelError::InvalidName)
        ));
        assert!(matches!(
            parse_name("a\u{202B}b".to_owned()),
            Err(AccessModelError::InvalidName)
        ));
        assert!(matches!(
            parse_name("a\u{202C}b".to_owned()),
            Err(AccessModelError::InvalidName)
        ));
        assert!(matches!(
            parse_name("a\u{202D}b".to_owned()),
            Err(AccessModelError::InvalidName)
        ));
        assert!(matches!(
            parse_name("a\u{202E}b".to_owned()),
            Err(AccessModelError::InvalidName)
        ));
    }

    #[test]
    fn parse_name_rejects_bidi_isolate() {
        assert!(matches!(
            parse_name("a\u{2066}b".to_owned()),
            Err(AccessModelError::InvalidName)
        ));
        assert!(matches!(
            parse_name("a\u{2067}b".to_owned()),
            Err(AccessModelError::InvalidName)
        ));
        assert!(matches!(
            parse_name("a\u{2068}b".to_owned()),
            Err(AccessModelError::InvalidName)
        ));
        assert!(matches!(
            parse_name("a\u{2069}b".to_owned()),
            Err(AccessModelError::InvalidName)
        ));
    }

    #[test]
    fn parse_name_rejects_only_invisible() {
        assert!(matches!(
            parse_name("\u{200B}".to_owned()),
            Err(AccessModelError::InvalidName)
        ));
        assert!(matches!(
            parse_name("\u{200B}\u{FEFF}\u{2060}".to_owned()),
            Err(AccessModelError::InvalidName)
        ));
    }

    #[test]
    fn role_name_uses_parse_name() {
        assert!(matches!(
            RoleName::new("a\u{200B}b".to_owned()),
            Err(AccessModelError::InvalidName)
        ));
        assert_eq!(
            RoleName::new("Owner".to_owned())
                .expect("role name")
                .as_str(),
            "Owner"
        );
    }

    #[test]
    fn token_name_uses_parse_name() {
        assert!(matches!(
            TokenName::new("a\u{200B}b".to_owned()),
            Err(AccessModelError::InvalidName)
        ));
        assert_eq!(
            TokenName::new("phone".to_owned())
                .expect("token name")
                .as_str(),
            "phone"
        );
    }
}
