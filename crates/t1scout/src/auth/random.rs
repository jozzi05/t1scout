//! Random credentials: `BYTES` bytes from the OS (`getrandom`) as lower-case hex, with every buffer zeroized.
//! Shared by access tokens (`token.rs`) and the API secret reset (`secret.rs`).

use secrecy::{ExposeSecret, ExposeSecretMut, SecretBox, SecretString};

#[derive(Debug, thiserror::Error)]
pub enum RandomError {
    #[error("the system random source failed")]
    Source(#[source] getrandom::Error),
    #[error("hex encoding failed")]
    Encode,
}

/// `BYTES` random bytes as `2 * BYTES` lower-case hex characters.
pub(crate) fn random_lower_hex<const BYTES: usize>() -> Result<SecretString, RandomError> {
    let mut random = SecretBox::new(Box::new([0_u8; BYTES]));
    getrandom::fill(random.expose_secret_mut()).map_err(RandomError::Source)?;
    // `2 * BYTES` is not a valid array length for a generic `BYTES` on stable Rust, so the hex buffer is a slice.
    let mut hex = SecretBox::new(vec![0_u8; 2 * BYTES].into_boxed_slice());
    let text = base16ct::lower::encode_str(random.expose_secret(), hex.expose_secret_mut())
        .map_err(|_| RandomError::Encode)?;
    Ok(SecretString::from(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_lower_hex_is_lower_case_hex_of_twice_the_length_and_differs() {
        let first = random_lower_hex::<24>().expect("random");
        let second = random_lower_hex::<24>().expect("random");
        for value in [&first, &second] {
            let text = value.expose_secret();
            assert_eq!(text.len(), 48);
            assert!(
                text.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            );
        }
        assert_ne!(first.expose_secret(), second.expose_secret());
    }
}
