//! What Kafka's protocol writes and reads: its words, a batch of records, the
//! ways a batch may be pressed together, and how a client proves who it is.

use super::MOST;

// ---- words

#[derive(Default)]
pub struct Put(pub Vec<u8>);

impl Put {
    pub fn i8(mut self, n: i8) -> Put {
        self.0.push(n as u8);
        self
    }
    pub fn i16(mut self, n: i16) -> Put {
        self.0.extend(n.to_be_bytes());
        self
    }
    pub fn i32(mut self, n: i32) -> Put {
        self.0.extend(n.to_be_bytes());
        self
    }
    pub fn i64(mut self, n: i64) -> Put {
        self.0.extend(n.to_be_bytes());
        self
    }
    pub fn text(self, s: &str) -> Put {
        let mut p = self.i16(s.len() as i16);
        p.0.extend_from_slice(s.as_bytes());
        p
    }
    pub fn bytes(self, b: &[u8]) -> Put {
        let mut p = self.i32(b.len() as i32);
        p.0.extend_from_slice(b);
        p
    }
    /// How many there are, and each.
    pub fn all<T>(self, items: &[T], each: impl Fn(Put, &T) -> Put) -> Put {
        let p = self.i32(items.len() as i32);
        items.iter().fold(p, each)
    }
    /// A number in as few bytes as it takes (zigzag).
    fn var(&mut self, n: i64) {
        let mut n = ((n << 1) ^ (n >> 63)) as u64;
        while n > 0x7f {
            self.0.push(n as u8 | 0x80);
            n >>= 7;
        }
        self.0.push(n as u8);
    }
    fn var_bytes(&mut self, b: Option<&[u8]>) {
        match b {
            Some(b) => {
                self.var(b.len() as i64);
                self.0.extend_from_slice(b);
            }
            None => self.var(-1),
        }
    }
}

pub struct Get<'b> {
    pub b: &'b [u8],
}

type R<T> = Result<T, String>;

fn cut<T>() -> R<T> {
    Err("Kafka sent something cut short".into())
}

impl<'b> Get<'b> {
    pub fn of(b: &'b [u8]) -> Get<'b> {
        Get { b }
    }
    fn some(&mut self, n: usize) -> R<&'b [u8]> {
        if n > self.b.len() {
            return cut();
        }
        let (a, rest) = self.b.split_at(n);
        self.b = rest;
        Ok(a)
    }
    pub fn i8(&mut self) -> R<i8> {
        Ok(self.some(1)?[0] as i8)
    }
    pub fn i16(&mut self) -> R<i16> {
        Ok(i16::from_be_bytes(self.some(2)?.try_into().expect("two")))
    }
    pub fn i32(&mut self) -> R<i32> {
        Ok(i32::from_be_bytes(self.some(4)?.try_into().expect("four")))
    }
    pub fn i64(&mut self) -> R<i64> {
        Ok(i64::from_be_bytes(self.some(8)?.try_into().expect("eight")))
    }
    /// A text; one that is null is empty.
    pub fn text(&mut self) -> R<String> {
        let n = self.i16()?;
        Ok(String::from_utf8_lossy(self.some(n.max(0) as usize)?).into_owned())
    }
    pub fn bytes(&mut self) -> R<&'b [u8]> {
        let n = self.i32()?;
        self.some(n.max(0) as usize)
    }
    pub fn all<T>(&mut self, mut each: impl FnMut(&mut Get<'b>) -> R<T>) -> R<Vec<T>> {
        let n = self.i32()?.max(0) as usize;
        // (A count that is a lie makes no room for itself.)
        let mut out = Vec::with_capacity(n.min(1024));
        for _ in 0..n {
            out.push(each(self)?);
        }
        Ok(out)
    }
    fn var(&mut self) -> R<i64> {
        let mut n = 0u64;
        for i in 0..10 {
            let b = self.some(1)?[0];
            n |= ((b & 0x7f) as u64) << (7 * i);
            if b & 0x80 == 0 {
                return Ok((n >> 1) as i64 ^ -((n & 1) as i64));
            }
        }
        cut()
    }
    fn var_bytes(&mut self) -> R<Option<&'b [u8]>> {
        match self.var()? {
            n if n < 0 => Ok(None),
            n => self.some(n as usize).map(Some),
        }
    }
}

// ---- sums

/// CRC-32C, which a batch is held to.
pub fn crc32c(b: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut t = [0u32; 256];
        let mut i = 0;
        while i < 256 {
            let mut c = i as u32;
            let mut k = 0;
            while k < 8 {
                c = if c & 1 == 1 {
                    (c >> 1) ^ 0x82F6_3B78
                } else {
                    c >> 1
                };
                k += 1;
            }
            t[i] = c;
            i += 1;
        }
        t
    };
    !b.iter().fold(!0u32, |c, x| {
        (c >> 8) ^ TABLE[((c ^ *x as u32) & 0xff) as usize]
    })
}

/// Which part of a topic a key belongs to, as Kafka's own clients say it
/// (murmur2), so that what others send with the same key is in the same part.
pub fn part_of(key: &[u8], parts: usize) -> usize {
    const M: u32 = 0x5bd1_e995;
    let mut h = 0x9747_b28cu32 ^ key.len() as u32;
    let mut four = key.chunks_exact(4);
    for c in &mut four {
        let mut k = u32::from_le_bytes(c.try_into().expect("four"));
        k = k.wrapping_mul(M);
        k ^= k >> 24;
        k = k.wrapping_mul(M);
        h = h.wrapping_mul(M) ^ k;
    }
    let rest = four.remainder();
    for (i, b) in rest.iter().enumerate() {
        h ^= (*b as u32) << (8 * i);
    }
    if !rest.is_empty() {
        h = h.wrapping_mul(M);
    }
    h ^= h >> 13;
    h = h.wrapping_mul(M);
    h ^= h >> 15;
    (h & 0x7fff_ffff) as usize % parts.max(1)
}

// ---- a batch of records

/// One record as a batch.
pub fn batch(key: Option<&str>, value: &[u8], headers: &[(String, String)], now: i64) -> Vec<u8> {
    let mut r = Put::default().i8(0);
    r.var(0);
    r.var(0);
    r.var_bytes(key.map(str::as_bytes));
    r.var_bytes(Some(value));
    r.var(headers.len() as i64);
    for (k, v) in headers {
        r.var_bytes(Some(k.as_bytes()));
        r.var_bytes(Some(v.as_bytes()));
    }
    let mut one = Put::default();
    one.var(r.0.len() as i64);
    one.0.extend(r.0);
    // From the attributes on: what the sum is of.
    let mut of = Put::default()
        .i16(0)
        .i32(0)
        .i64(now)
        .i64(now)
        .i64(-1)
        .i16(-1)
        .i32(-1)
        .i32(1);
    of.0.extend(one.0);
    let mut out = Put::default()
        .i64(0)
        .i32(4 + 1 + 4 + of.0.len() as i32)
        .i32(-1)
        .i8(2)
        .i32(crc32c(&of.0) as i32);
    out.0.extend(of.0);
    out.0
}

#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub offset: i64,
    pub at: i64,
    pub key: Option<Vec<u8>>,
    pub value: Vec<u8>,
    pub headers: Vec<(String, String)>,
}

/// The records of what a part gave, from `from` on, without those of a
/// transaction that was taken back; and the offset after the last batch.
pub fn records(b: &[u8], from: i64, undone: &[(i64, i64)]) -> R<(Vec<Record>, i64)> {
    let mut out = vec![];
    let mut next = from;
    let mut undone: Vec<(i64, i64)> = undone.to_vec();
    undone.sort_by_key(|u| u.1);
    let mut open = std::collections::HashSet::new();
    let mut g = Get::of(b);
    // The last batch may be cut where the answer had no more room.
    while g.b.len() > 17 {
        let base = g.i64()?;
        let n = g.i32()?;
        if n < 5 || n as usize > g.b.len() {
            break;
        }
        let one = g.some(n as usize)?;
        let mut g = Get::of(one);
        g.i32()?;
        let magic = g.i8()?;
        if magic != 2 {
            return Err(format!(
                "at {base}: a message in the form of Kafka before 0.11 ({magic}), which is not read"
            ));
        }
        let sum = g.i32()? as u32;
        if crc32c(g.b) != sum {
            return Err(format!("at {base}: a batch that does not add up (its CRC)"));
        }
        let how = g.i16()?;
        let last = g.i32()?;
        let first_at = g.i64()?;
        let max_at = g.i64()?;
        let producer = g.i64()?;
        g.i16()?;
        g.i32()?;
        let count = g.i32()?;
        let end = base + last as i64;
        next = next.max(end + 1);
        while undone.first().is_some_and(|u| u.1 <= end) {
            open.insert(undone.remove(0).0);
        }
        // What only says that a transaction is over.
        if how & 0x20 != 0 {
            open.remove(&producer);
            continue;
        }
        if how & 0x10 != 0 && open.contains(&producer) {
            continue;
        }
        let plain;
        let mut g = match how & 7 {
            0 => Get::of(g.b),
            way => {
                plain = pressed(way, g.b).map_err(|m| format!("at {base}: {m}"))?;
                Get::of(&plain)
            }
        };
        for _ in 0..count {
            let n = g.var()?;
            let mut r = Get::of(g.some(n.max(0) as usize)?);
            r.i8()?;
            let at = first_at + r.var()?;
            let offset = base + r.var()?;
            let key = r.var_bytes()?.map(<[u8]>::to_vec);
            let value = r.var_bytes()?.unwrap_or_default().to_vec();
            let mut headers = vec![];
            for _ in 0..r.var()?.max(0) {
                let k = r.var_bytes()?.unwrap_or_default();
                let v = r.var_bytes()?.unwrap_or_default();
                headers.push((
                    String::from_utf8_lossy(k).into_owned(),
                    String::from_utf8_lossy(v).into_owned(),
                ));
            }
            if offset >= from {
                out.push(Record {
                    offset,
                    // (The time the broker had it, where the topic says so.)
                    at: if how & 8 != 0 { max_at } else { at },
                    key,
                    value,
                    headers,
                });
            }
        }
    }
    Ok((out, next))
}

// ---- pressed together

fn most(n: usize) -> R<()> {
    match n > 4 * MOST {
        true => Err(format!("a batch of more than {} MB", (4 * MOST) >> 20)),
        false => Ok(()),
    }
}

fn pressed(way: i16, b: &[u8]) -> R<Vec<u8>> {
    let whole = |r: &mut dyn std::io::Read, what: &str| -> R<Vec<u8>> {
        let mut out = vec![];
        std::io::Read::take(r, 4 * MOST as u64 + 1)
            .read_to_end(&mut out)
            .map_err(|e| format!("{what}: {e}"))?;
        most(out.len())?;
        Ok(out)
    };
    use std::io::Read;
    match way {
        1 => whole(&mut flate2::read::MultiGzDecoder::new(b), "gzip"),
        2 => snappy_framed(b),
        3 => lz4_frame(b),
        4 => {
            let mut d =
                ruzstd::decoding::StreamingDecoder::new(b).map_err(|e| format!("zstd: {e}"))?;
            whole(&mut d, "zstd")
        }
        n => Err(format!("a batch pressed in a way that is not known ({n})")),
    }
}

/// Kafka's own clients put snappy blocks one after the other behind a head of
/// their own; others write one block.
fn snappy_framed(b: &[u8]) -> R<Vec<u8>> {
    const HEAD: &[u8] = b"\x82SNAPPY\0";
    if !b.starts_with(HEAD) {
        return snappy(b);
    }
    let mut g = Get::of(b.get(16..).unwrap_or(&[]));
    let mut out = vec![];
    while !g.b.is_empty() {
        out.extend(snappy(g.bytes()?)?);
        most(out.len())?;
    }
    Ok(out)
}

/// Copies what was written `back` bytes ago, `n` of them; the two may overlap.
fn copy(out: &mut Vec<u8>, back: usize, n: usize, what: &str) -> R<()> {
    if back == 0 || back > out.len() {
        return Err(format!("{what}: it points before its beginning"));
    }
    most(out.len() + n)?;
    let from = out.len() - back;
    for i in 0..n {
        out.push(out[from + i]);
    }
    Ok(())
}

fn little(b: &[u8]) -> usize {
    b.iter().rev().fold(0, |n, x| n << 8 | *x as usize)
}

pub fn snappy(b: &[u8]) -> R<Vec<u8>> {
    let mut g = Get::of(b);
    // How long it is to be.
    let mut want = 0usize;
    for i in 0..5 {
        let x = g.some(1)?[0];
        want |= ((x & 0x7f) as usize) << (7 * i);
        if x & 0x80 == 0 {
            break;
        }
    }
    most(want)?;
    let mut out = Vec::with_capacity(want.min(1 << 20));
    while !g.b.is_empty() {
        let t = g.some(1)?[0] as usize;
        match t & 3 {
            0 => {
                let n = match t >> 2 {
                    n if n < 60 => n,
                    n => little(g.some(n - 59)?),
                } + 1;
                most(out.len() + n)?;
                out.extend_from_slice(g.some(n)?);
            }
            1 => {
                let back = (t >> 5) << 8 | g.some(1)?[0] as usize;
                copy(&mut out, back, (t >> 2 & 7) + 4, "snappy")?;
            }
            k => {
                let back = little(g.some(if k == 2 { 2 } else { 4 })?);
                copy(&mut out, back, (t >> 2) + 1, "snappy")?;
            }
        }
    }
    match out.len() == want {
        true => Ok(out),
        false => Err("snappy: it is not as long as it says".into()),
    }
}

fn lz4_frame(b: &[u8]) -> R<Vec<u8>> {
    let mut g = Get::of(b);
    if g.some(4)? != [0x04, 0x22, 0x4D, 0x18] {
        return Err("lz4: this is no frame".into());
    }
    let flags = g.some(1)?[0];
    g.some(1)?;
    if flags & 0x08 != 0 {
        g.some(8)?;
    }
    if flags & 0x01 != 0 {
        g.some(4)?;
    }
    g.some(1)?;
    let mut out = vec![];
    loop {
        let n = little(g.some(4)?);
        if n == 0 {
            return Ok(out);
        }
        let block = g.some(n & 0x7fff_ffff)?;
        if n & 0x8000_0000 != 0 {
            most(out.len() + block.len())?;
            out.extend_from_slice(block);
        } else {
            lz4_block(block, &mut out)?;
        }
        if flags & 0x10 != 0 {
            g.some(4)?;
        }
    }
}

/// (A block may point back into the ones before it.)
pub fn lz4_block(b: &[u8], out: &mut Vec<u8>) -> R<()> {
    let mut g = Get::of(b);
    let long = |g: &mut Get, n: usize| -> R<usize> {
        let mut n = n;
        if n == 15 {
            loop {
                let x = g.some(1)?[0];
                n += x as usize;
                if x != 255 {
                    break;
                }
            }
        }
        Ok(n)
    };
    while !g.b.is_empty() {
        let t = g.some(1)?[0] as usize;
        let n = long(&mut g, t >> 4)?;
        most(out.len() + n)?;
        out.extend_from_slice(g.some(n)?);
        // The last of a block has nothing to copy.
        if g.b.is_empty() {
            break;
        }
        let back = little(g.some(2)?);
        let n = long(&mut g, t & 15)? + 4;
        copy(out, back, n, "lz4")?;
    }
    Ok(())
}

// ---- who the client is

/// A password proved without being sent (SCRAM, RFC 5802), and the broker
/// held to knowing it too.
pub struct Scram {
    wide: bool,
    password: String,
    first: String,
    /// What the broker is to answer last.
    proof: Vec<u8>,
}

impl Scram {
    pub fn new(wide: bool, user: &str, password: &str, nonce: &str) -> Scram {
        let user = user.replace('=', "=3D").replace(',', "=2C");
        Scram {
            wide,
            password: password.to_string(),
            first: format!("n={user},r={nonce}"),
            proof: vec![],
        }
    }

    pub fn first(&self) -> String {
        format!("n,,{}", self.first)
    }

    fn sign(&self, key: &[u8], text: &[u8]) -> Vec<u8> {
        let how = match self.wide {
            true => ring::hmac::HMAC_SHA512,
            false => ring::hmac::HMAC_SHA256,
        };
        ring::hmac::sign(&ring::hmac::Key::new(how, key), text)
            .as_ref()
            .to_vec()
    }

    pub fn last(&mut self, said: &str) -> R<String> {
        use base64::engine::general_purpose::STANDARD;
        use base64::Engine;
        let part = |k: &str| said.split(',').find_map(|p| p.strip_prefix(k));
        let (Some(nonce), Some(salt), Some(times)) = (part("r="), part("s="), part("i=")) else {
            return Err("its answer to the greeting cannot be read".into());
        };
        let mine = self.first.rsplit("r=").next().unwrap_or("");
        if !nonce.starts_with(mine) || nonce.len() == mine.len() {
            return Err("it answers somebody else's greeting".into());
        }
        let salt = STANDARD.decode(salt).map_err(|e| e.to_string())?;
        let times = (times.parse::<u32>().ok())
            .filter(|n| *n <= 1_000_000)
            .and_then(std::num::NonZeroU32::new)
            .ok_or("its answer to the greeting cannot be read")?;
        let (how, sha, n) = match self.wide {
            true => (ring::pbkdf2::PBKDF2_HMAC_SHA512, &ring::digest::SHA512, 64),
            false => (ring::pbkdf2::PBKDF2_HMAC_SHA256, &ring::digest::SHA256, 32),
        };
        let mut salted = vec![0u8; n];
        ring::pbkdf2::derive(how, times, &salt, self.password.as_bytes(), &mut salted);
        let client = self.sign(&salted, b"Client Key");
        let stored = ring::digest::digest(sha, &client);
        let bare = format!("c=biws,r={nonce}");
        let all = format!("{},{said},{bare}", self.first);
        let signed = self.sign(stored.as_ref(), all.as_bytes());
        let proof: Vec<u8> = client.iter().zip(&signed).map(|(a, b)| a ^ b).collect();
        let server = self.sign(&salted, b"Server Key");
        self.proof = self.sign(&server, all.as_bytes());
        Ok(format!("{bare},p={}", STANDARD.encode(proof)))
    }

    pub fn check(&self, said: &str) -> R<()> {
        use base64::engine::general_purpose::STANDARD;
        use base64::Engine;
        let v = said.split(',').find_map(|p| p.strip_prefix("v="));
        match v.and_then(|v| STANDARD.decode(v).ok()) {
            Some(v) if v == self.proof => Ok(()),
            _ => Err(
                "it does not know the password itself: this is not the broker it says it is".into(),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_are_the_known_ones() {
        assert_eq!(crc32c(b"123456789"), 0xE306_9283);
        // Of Kafka's own test of murmur2, made positive.
        for (k, h) in [
            ("21", -973_932_308i32),
            ("foobar", -790_332_482),
            ("a-little-bit-long-string", -985_981_536),
            ("abc", 479_470_107),
        ] {
            let want = (h & 0x7fff_ffff) as usize;
            assert_eq!(part_of(k.as_bytes(), usize::MAX), want, "{k}");
        }
    }

    #[test]
    fn a_batch_is_read_as_it_is_written() {
        let h = vec![("content-type".to_string(), "application/json".to_string())];
        let b = batch(Some("ana"), b"{\"a\":1}", &h, 1700);
        let (r, next) = records(&b, 0, &[]).unwrap();
        assert_eq!(next, 1);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].key.as_deref(), Some(b"ana".as_slice()));
        assert_eq!((r[0].at, &r[0].headers), (1700, &h));
        // Cut where the answer was full, it is asked for again.
        assert_eq!(records(&b[..b.len() - 1], 0, &[]).unwrap().0, []);
        // One bit wrong is found.
        let mut bad = b.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert!(records(&bad, 0, &[]).unwrap_err().contains("add up"));
        // What was read already is not given again.
        assert_eq!(records(&b, 1, &[]).unwrap().0, []);
    }

    #[test]
    fn a_number_takes_few_bytes_and_comes_back() {
        for n in [0i64, -1, 1, 63, 64, -65, 300, i64::MAX, i64::MIN] {
            let mut p = Put::default();
            p.var(n);
            assert_eq!(Get::of(&p.0).var().unwrap(), n);
        }
    }

    #[test]
    fn snappy_and_lz4_are_read() {
        // "abcabcabcabc" as a literal and a copy that overlaps itself.
        let s = [12, 2 << 2, b'a', b'b', b'c', (5 << 2) | 1, 3];
        assert_eq!(snappy(&s).unwrap(), b"abcabcabcabc");
        assert!(snappy(&[4, 1, 9]).is_err());
        let mut l = vec![0x04, 0x22, 0x4D, 0x18, 0x40, 0x40, 0];
        let block = [0x35, b'a', b'b', b'c', 3, 0, 0];
        l.extend((block.len() as u32).to_le_bytes());
        l.extend(block);
        l.extend([0; 4]);
        assert_eq!(lz4_frame(&l).unwrap(), b"abcabcabcabc");
        assert!(lz4_frame(&l[..9]).is_err());
    }

    /// The exchange that RFC 7677 writes out.
    #[test]
    fn scram_is_that_of_the_standard() {
        let mut s = Scram::new(false, "user", "pencil", "rOprNGfwEbeRWgbNEkqO");
        assert_eq!(s.first(), "n,,n=user,r=rOprNGfwEbeRWgbNEkqO");
        let last = s
            .last("r=rOprNGfwEbeRWgbNEkqO%hvYDpWUa2RaTCAfuxFIlj)hNlF$k0,s=W22ZaJ0SNY7soEsUEjb6gQ==,i=4096")
            .unwrap();
        assert!(last.ends_with(",p=dHzbZapWIk4jUhN+Ute9ytag9zjfMHgsqmmiz7AndVQ="));
        s.check("v=6rriTRBi23WpRR/wtup+mMhUZUn/dB5nLTJRsjl95G4=")
            .unwrap();
        assert!(s.check("v=AAAA").is_err());
        assert!(s.last("r=other,s=W22Z,i=1").is_err());
    }
}
