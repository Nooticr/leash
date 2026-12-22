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
    b[6] = 0x70 | b[6] & 0x0f;
    b[8] = 0x80 | b[8] & 0x3f;
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    ))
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
    fn a_seed_makes_the_same_one() {
        assert_eq!(new(0, Some("x")), new(0, Some("x")));
        assert_ne!(new(0, Some("x")), new(0, Some("y")));
    }
}
