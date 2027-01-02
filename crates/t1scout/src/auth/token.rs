//! Access tokens (auth spec auth-token-003, -005, #146): generation, stored tags, and which tag a presented
//! value is looked up by.
//!
//! - **Format:** `<name prefix>-<32 lower-case hex>`, 128 random bits from the OS (`getrandom`). The prefix is
//!   Nightscout's rule: the name lower-cased, everything but ASCII letters, digits and `_` removed (JS `\W`
//!   without the `u` flag), first 10 characters; it may be empty (`-<hex>`).
//! - **Storage:** HMAC-SHA256 tags (key `T1SCOUT_PEPPER`) over the part after the last `-` and over the SHA-1 of
//!   the whole token (raw 20 bytes). Never the token or a plain digest.
//! - **Matching:** exactly 40 lower-case hex → the SHA-1 form only. Otherwise the part after the last `-` (the
//!   whole value without one), looked up only when it is 32 characters long; so the name part is ignored, like
//!   Nightscout's "last part" rule. No prefix matching. The 32-character gate is a pre-filter: the migration
//!   issue widens it to 16 for re-derived legacy tokens.

use secrecy::{ExposeSecret, ExposeSecretMut, SecretBox, SecretString};
use sha1::{Digest, Sha1};
use t1scout_core::auth::{TAG_LEN, TokenName, TokenSecretTags, TokenTagForm};

use super::secret::{CredentialMac, SHA1_HEX_LEN, SHA1_LEN};

const LABEL_TOKEN_SECRET: &[u8] = b"t1scout/token/secret\0";
const LABEL_TOKEN_SHA1: &[u8] = b"t1scout/token/sha1\0";

const SECRET_BYTES: usize = 16;
const SECRET_HEX_LEN: usize = 2 * SECRET_BYTES;
const PREFIX_CHARS: usize = 10;

#[derive(Debug, thiserror::Error)]
pub enum TokenGenerateError {
    #[error("cannot generate an access token: the system random source failed")]
    Random(#[source] getrandom::Error),
    #[error("cannot generate an access token: hex encoding failed")]
    Encode,
}

/// Nightscout's name prefix (auth-token-003): lower-case, ASCII word characters only, first 10.
fn name_prefix(name: &str) -> String {
    name.to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .take(PREFIX_CHARS)
        .collect()
}

/// A new token for `name`: `<prefix>-<32 hex>`. Shown once by the caller; only [`token_tags`] are stored.
pub fn generate_token(name: &TokenName) -> Result<SecretString, TokenGenerateError> {
    let mut random = SecretBox::new(Box::new([0_u8; SECRET_BYTES]));
    getrandom::fill(random.expose_secret_mut()).map_err(TokenGenerateError::Random)?;
    let mut hex = SecretBox::new(Box::new([0_u8; SECRET_HEX_LEN]));
    let secret = base16ct::lower::encode_str(random.expose_secret(), hex.expose_secret_mut())
        .map_err(|_| TokenGenerateError::Encode)?;
    let prefix = name_prefix(name.as_str());
    // Sized up front so the string never reallocates and leaves a copy behind.
    let mut token = String::with_capacity(prefix.len() + 1 + SECRET_HEX_LEN);
    token.push_str(&prefix);
    token.push('-');
    token.push_str(secret);
    Ok(SecretString::from(token))
}

/// The part after the last `-`, or the whole value without one (Nightscout `findSubject`).
fn last_part(value: &str) -> &str {
    value.rsplit_once('-').map_or(value, |(_, suffix)| suffix)
}

/// The tags stored for `token` in `token_secrets`.
pub fn token_tags(mac: &CredentialMac, token: &SecretString) -> TokenSecretTags {
    let value = token.expose_secret();
    let mut sha1 = SecretBox::<[u8; SHA1_LEN]>::default();
    Sha1::new()
        .chain_update(value.as_bytes())
        .finalize_into(sha1.expose_secret_mut().into());
    TokenSecretTags {
        secret: mac.tag(LABEL_TOKEN_SECRET, last_part(value).as_bytes()),
        sha1: mac.tag(LABEL_TOKEN_SHA1, sha1.expose_secret()),
    }
}

/// The stored tag `presented` is looked up by, or `None` when it cannot be a token (no database query).
/// Branches only on the presented length; the hex decode is constant-time.
pub(crate) fn lookup_tag(
    mac: &CredentialMac,
    presented: &SecretString,
) -> Option<(TokenTagForm, [u8; TAG_LEN])> {
    let value = presented.expose_secret();
    if value.len() == SHA1_HEX_LEN {
        let mut raw = SecretBox::<[u8; SHA1_LEN]>::default();
        if base16ct::lower::decode(value.as_bytes(), raw.expose_secret_mut()).is_ok() {
            return Some((
                TokenTagForm::Sha1,
                mac.tag(LABEL_TOKEN_SHA1, raw.expose_secret()),
            ));
        }
    }
    let secret = last_part(value);
    (secret.len() == SECRET_HEX_LEN).then(|| {
        (
            TokenTagForm::Secret,
            mac.tag(LABEL_TOKEN_SECRET, secret.as_bytes()),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::secret::{LABEL_SHA1, LABEL_SHA512};
    use crate::auth::test_mac;

    fn name(s: &str) -> TokenName {
        TokenName::new(s.to_owned()).expect("name")
    }

    fn secret(s: &str) -> SecretString {
        SecretString::from(s.to_owned())
    }

    fn sha1_hex(s: &str) -> String {
        let digest = Sha1::digest(s.as_bytes());
        let mut buf = [0_u8; SHA1_HEX_LEN];
        base16ct::lower::encode_str(&digest, &mut buf)
            .expect("hex")
            .to_owned()
    }

    #[test]
    fn prefix_follows_the_nightscout_rule() {
        assert_eq!(name_prefix("phone"), "phone");
        assert_eq!(name_prefix("My Phone"), "myphone");
        assert_eq!(name_prefix("Reader-2 (kitchen)!"), "reader2kit");
        assert_eq!(name_prefix("snake_case_name"), "snake_case");
        assert_eq!(name_prefix("Zoë phone"), "zophone");
        assert_eq!(name_prefix("İstanbul"), "istanbul");
        assert_eq!(name_prefix("ąę żółć"), "");
    }

    #[test]
    fn generated_token_is_prefix_dash_32_lower_hex_and_random() {
        let first = generate_token(&name("Kitchen Reader")).expect("token");
        let second = generate_token(&name("Kitchen Reader")).expect("token");
        let value = first.expose_secret();
        let (prefix, hex) = value.rsplit_once('-').expect("dash");
        assert_eq!(prefix, "kitchenrea");
        assert_eq!(hex.len(), 32);
        assert!(
            hex.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        );
        assert_ne!(value, second.expose_secret());
    }

    #[test]
    fn generated_token_for_a_name_without_word_characters_starts_with_dash() {
        let token = generate_token(&name("żółć")).expect("token");
        let value = token.expose_secret();
        assert_eq!(value.len(), 33);
        assert!(value.starts_with('-'));
    }

    #[test]
    fn tags_differ_by_label_and_from_the_api_secret_labels() {
        let mac = test_mac(1);
        let data = b"0123456789abcdef0123456789abcdef";
        let tags = [
            mac.tag(LABEL_TOKEN_SECRET, data),
            mac.tag(LABEL_TOKEN_SHA1, data),
            mac.tag(LABEL_SHA1, data),
            mac.tag(LABEL_SHA512, data),
        ];
        for (i, a) in tags.iter().enumerate() {
            for b in &tags[i + 1..] {
                assert_ne!(a, b);
            }
        }
    }

    #[test]
    fn stored_tags_match_the_lookup_of_each_accepted_form() {
        let mac = test_mac(1);
        let token = "reader-0123456789abcdef0123456789abcdef";
        let tags = token_tags(&mac, &secret(token));
        let secret_form = Some((TokenTagForm::Secret, tags.secret));
        assert_eq!(lookup_tag(&mac, &secret(token)), secret_form);
        assert_eq!(
            lookup_tag(&mac, &secret(&format!("token={token}"))),
            secret_form
        );
        assert_eq!(
            lookup_tag(&mac, &secret("renamed-0123456789abcdef0123456789abcdef")),
            secret_form
        );
        assert_eq!(
            lookup_tag(&mac, &secret("0123456789abcdef0123456789abcdef")),
            secret_form
        );
        assert_eq!(
            lookup_tag(&mac, &secret(&sha1_hex(token))),
            Some((TokenTagForm::Sha1, tags.sha1))
        );
    }

    #[test]
    fn a_40_character_raw_token_takes_the_secret_path() {
        let mac = test_mac(1);
        let token = "abcdefg-0123456789abcdef0123456789abcdef";
        assert_eq!(token.len(), 40);
        let tags = token_tags(&mac, &secret(token));
        assert_eq!(
            lookup_tag(&mac, &secret(token)),
            Some((TokenTagForm::Secret, tags.secret))
        );
    }

    #[test]
    fn values_that_cannot_be_a_token_are_not_looked_up() {
        let mac = test_mac(1);
        let token = "reader-0123456789abcdef0123456789abcdef";
        let sha1 = sha1_hex(token);
        for value in [
            "reader-0123456789abcdef0123456789abcde".to_owned(),
            "reader-0123456789abcdef0123456789abcdef0".to_owned(),
            sha1.to_uppercase(),
            sha1[..16].to_owned(),
            "reader-".to_owned(),
        ] {
            assert_eq!(lookup_tag(&mac, &secret(&value)), None, "{value}");
        }
    }
}
