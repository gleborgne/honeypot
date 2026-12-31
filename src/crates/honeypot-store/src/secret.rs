//! What a phone proves itself with. Everything comes from the random source of the system.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the system gives no random numbers")]
pub struct NoRandom;

fn random<const N: usize>() -> Result<[u8; N], NoRandom> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).map_err(|_| NoRandom)?;
    Ok(bytes)
}

/// 256 bits: one half of what a phone proves itself with.
pub fn token() -> Result<String, NoRandom> {
    Ok(URL_SAFE_NO_PAD.encode(random::<32>()?))
}

/// What the data folder keeps of a token.
pub fn sha256_hex(content: impl AsRef<[u8]>) -> String {
    use std::fmt::Write;
    let digest = Sha256::digest(content);
    digest.iter().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}

/// `000000` to `999999`, each as likely as the others.
pub fn six_digits() -> Result<String, NoRandom> {
    const CODES: u32 = 1_000_000;
    // The numbers above the last whole million would favour the first codes.
    const LIMIT: u32 = u32::MAX - u32::MAX % CODES;
    loop {
        let n = u32::from_le_bytes(random::<4>()?);
        if n < LIMIT {
            return Ok(format!("{:06}", n % CODES));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_hold_256_bits_and_differ() {
        let (a, b) = (token().expect("a"), token().expect("b"));
        assert_ne!(a, b);
        assert_eq!(URL_SAFE_NO_PAD.decode(&a).expect("base64").len(), 32);
        assert_eq!(sha256_hex(&a).len(), 64);
        assert_eq!(
            sha256_hex("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn codes_are_six_digits() {
        for _ in 0..200 {
            let code = six_digits().expect("code");
            assert!(code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit()));
        }
    }
}
