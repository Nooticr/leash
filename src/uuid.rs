//! `let id = uuid()`: a name nothing else has, in the form everyone reads
//! (RFC 9562, version 7): the moment it was made, then chance, so that names
//! made one after the other sort in that order.

use sha2::{Digest, Sha256};

/// A new one, made at `ms`. With a `seed`, always the same: for a test.
pub fn new(ms: u64, seed: Option<&str>) -> Result<String, String> {
    let mut b = [0u8; 16];
    match seed {
        Some(s) => b.copy_from_slice(&Sha256::digest(s.as_bytes())[..16]),
        None => ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut b)
            .map_err(|_| "no randomness to make it from".to_string())?,
    }
    b[..6].copy_from_slice(&ms.to_be_bytes()[2..]);
    Ok(written(b, 0x70))
}

/// One of chance alone (version 4): it tells nothing of when it was made.
pub fn chance(seed: Option<&str>) -> Result<String, String> {
    let mut b = [0u8; 16];
    match seed {
        Some(s) => b.copy_from_slice(&Sha256::digest(s.as_bytes())[..16]),
        None => ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut b)
            .map_err(|_| "no randomness to make it from".to_string())?,
    }
    Ok(written(b, 0x40))
}

/// One that is always the same for the same words (version 8: made in a way of
/// its own).
pub fn of(words: &str) -> String {
    let mut b = [0u8; 16];
    b.copy_from_slice(&Sha256::digest(words.as_bytes())[..16]);
    written(b, 0x80)
}

fn written(mut b: [u8; 16], version: u8) -> String {
    b[6] = version | b[6] & 0x0f;
    b[8] = 0x80 | b[8] & 0x3f;
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

/// A whole number drawn between two, both included, each as likely as the
/// others. With a `seed`, always the same: for a test.
pub fn between(low: i64, high: i64, seed: Option<&str>) -> Result<i64, String> {
    let span = high.abs_diff(low);
    let mut b = [0u8; 16];
    match seed {
        Some(s) => b.copy_from_slice(&Sha256::digest(s.as_bytes())[..16]),
        None => ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut b)
            .map_err(|_| "no randomness to draw it from".to_string())?,
    }
    // Of 2^128 numbers, at most 2^64 of one more than of another: no draw
    // anybody could make would tell.
    let n = u128::from_be_bytes(b) % (u128::from(span) + 1);
    Ok((i128::from(low) + n as i128) as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_like_no_other_in_the_order_they_are_made() {
        let (a, b) = (new(1_000, None).unwrap(), new(1_001, None).unwrap());
        assert!(a < b, "{a} {b}");
        assert_ne!(new(1_000, None).unwrap(), a);
        let parts: Vec<usize> = a.split('-').map(str::len).collect();
        assert_eq!(parts, [8, 4, 4, 4, 12]);
        assert_eq!(&a[14..15], "7");
        assert!("89ab".contains(&a[19..20]), "{a}");
        assert!(a.starts_with("00000000-03e8-"), "{a}");
    }

    #[test]
    fn a_number_is_drawn_between_two_and_every_one_of_them_is() {
        let drawn: std::collections::BTreeSet<i64> =
            (0..600).map(|_| between(-1, 4, None).unwrap()).collect();
        assert_eq!(drawn.into_iter().collect::<Vec<_>>(), [-1, 0, 1, 2, 3, 4]);
        assert_eq!(between(7, 7, None), Ok(7));
        assert!(between(i64::MIN, i64::MAX, None).is_ok());
        assert_eq!(between(1, 1000, Some("a")), between(1, 1000, Some("a")));
    }

    #[test]
    fn a_seed_makes_the_same_one() {
        assert_eq!(new(0, Some("x")), new(0, Some("x")));
        assert_ne!(new(0, Some("x")), new(0, Some("y")));
    }
}
