//! What texts were turned into, kept from one process to the next: the
//! vectors of a knowledge source's passages and of what a memory holds, in
//! `board.json.vectors/` beside the board, so that a program started again
//! does not send every text to its embedding model again.
//!
//! One file for each source or memory, named after the server and the model
//! that made its vectors: another model begins another file. A file holds
//! the vectors of what the source or the memory holds now and of nothing
//! else: what is there no more goes at the next search, and a subject that
//! is erased takes the file with it (`board::kept`). Questions are never
//! kept, nor any text: a vector goes by the hash of what it was made from.

use crate::ast::AgentDecl;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

const HEAD: &[u8; 8] = b"leashv1\n";
const HASH: usize = 32;

type Hash = [u8; HASH];

fn hash(text: &str) -> Hash {
    use sha2::Digest;
    sha2::Sha256::digest(text.as_bytes()).into()
}

/// The vectors of one source or memory, while it is searched.
pub struct Shelf {
    path: PathBuf,
    /// The texts whose vectors may stand here.
    live: HashSet<Hash>,
    held: HashMap<Hash, Vec<f32>>,
    /// Whether the file is to be written: something was made, or something
    /// in it is of no text of today.
    moved: bool,
    /// The question's vector and those of the texts are not of one length:
    /// another model answers under the same name.
    other: bool,
}

impl Shelf {
    /// `what` is `knowledge` or `memory`, `name` the source's or the
    /// memory's, `live` every text it holds now.
    pub fn at<'t>(
        dir: &Path,
        what: &str,
        name: &str,
        by: &AgentDecl,
        live: impl Iterator<Item = &'t String>,
    ) -> Shelf {
        let by = by.here();
        let made_by = format!("{:?}", (&by.provider, &by.url, &by.model));
        let path = dir.join(format!(
            "{what}-{name}-{}.vec",
            &crate::knowledge::sha(made_by.as_bytes())[..12]
        ));
        let live: HashSet<Hash> = live.map(|t| hash(t)).collect();
        let mut held = std::fs::read(&path)
            .ok()
            .and_then(|b| read(&b))
            .unwrap_or_default();
        let before = held.len();
        held.retain(|h, _| live.contains(h));
        Shelf {
            path,
            live,
            moved: held.len() != before,
            held,
            other: false,
        }
    }

    /// The vectors of `texts`: those that are here, and the others as `ask`
    /// makes them. `sent[i]` is `texts[i]` as it may leave this machine.
    pub fn through(
        &mut self,
        texts: &[String],
        sent: &[String],
        ask: &mut crate::knowledge::Embed,
    ) -> Result<Vec<Vec<f32>>, String> {
        let hashes: Vec<Hash> = texts.iter().map(|t| hash(t)).collect();
        let mut seen = HashSet::new();
        let lacking: Vec<usize> = (0..texts.len())
            .filter(|i| !self.held.contains_key(&hashes[*i]) && seen.insert(hashes[*i]))
            .collect();
        let mut made: HashMap<Hash, Vec<f32>> = HashMap::new();
        if !lacking.is_empty() {
            let asked: Vec<String> = lacking.iter().map(|i| sent[*i].clone()).collect();
            let got = ask(&asked)?;
            if got.len() != asked.len() {
                return Ok(got);
            }
            for (i, v) in lacking.iter().zip(got) {
                self.other |= self
                    .held
                    .values()
                    .next()
                    .is_some_and(|h| h.len() != v.len());
                made.insert(hashes[*i], v);
            }
        }
        let out = hashes
            .iter()
            .map(|h| self.held.get(h).unwrap_or_else(|| &made[h]).clone())
            .collect();
        for (h, v) in made {
            if self.live.contains(&h) {
                self.moved = true;
                self.held.insert(h, v);
            }
        }
        Ok(out)
    }

    /// Whether what is here was made by another model than the one that
    /// answers now; it is dropped, and the search is to be made again.
    pub fn was_of_another(&mut self) -> bool {
        let was = std::mem::take(&mut self.other);
        if was {
            self.held.clear();
            self.moved = true;
        }
        was
    }

    /// Writes what is held, in place of what the file had and of the files
    /// other models left. Answers whether there was anything to write. A
    /// folder that cannot be written costs the next process a request.
    pub fn save(&self) -> bool {
        if !self.moved {
            return false;
        }
        let Some(dir) = self.path.parent() else {
            return false;
        };
        let named = |p: &Path| {
            let name = p.file_name()?.to_str()?;
            Some(name[..name.rfind('-')?].to_string())
        };
        let mine = named(&self.path);
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if e.path() != self.path && named(&e.path()) == mine {
                let _ = std::fs::remove_file(e.path());
            }
        }
        if self.held.is_empty() {
            let _ = std::fs::remove_file(&self.path);
            return true;
        }
        let _ = crate::private::create_dir_all(dir)
            .and_then(|_| crate::durable::replace(&self.path, &written(&self.held)));
        true
    }

    /// Takes the file away if it holds the vector of a text that is not
    /// among `live`: one that was erased while it was being written.
    pub fn still<'t>(&self, live: impl Iterator<Item = &'t String>) {
        let live: HashSet<Hash> = live.map(|t| hash(t)).collect();
        if self.held.keys().any(|h| !live.contains(h)) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Takes away what is kept of one memory, or of all of them: something it
/// held was erased.
pub fn forget(dir: &Path, memory: Option<&str>) -> Result<(), String> {
    let begins = match memory {
        Some(m) => format!("memory-{m}-"),
        None => "memory-".to_string(),
    };
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().contains(&begins) {
            match std::fs::remove_file(e.path()) {
                Err(why) if why.kind() != std::io::ErrorKind::NotFound => {
                    return Err(format!(
                        "it was erased, but not the numbers a model made of it: {}: {why}",
                        e.path().display()
                    ))
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// The head, how long a vector is, then each hash with its vector.
fn written(held: &HashMap<Hash, Vec<f32>>) -> Vec<u8> {
    let long = held.values().next().map_or(0, Vec::len);
    let mut out = Vec::with_capacity(HEAD.len() + 4 + held.len() * (HASH + 4 * long));
    out.extend(HEAD);
    out.extend((long as u32).to_le_bytes());
    for (h, v) in held.iter().filter(|(_, v)| v.len() == long) {
        out.extend(h);
        v.iter().for_each(|x| out.extend(x.to_le_bytes()));
    }
    out
}

fn read(bytes: &[u8]) -> Option<HashMap<Hash, Vec<f32>>> {
    let rest = bytes.strip_prefix(HEAD)?;
    let (long, rest) = rest.split_first_chunk::<4>()?;
    let long = u32::from_le_bytes(*long) as usize;
    let each = HASH + 4 * long;
    if long == 0 || rest.len() % each != 0 {
        return None;
    }
    let one = |r: &[u8]| {
        let (h, v) = r.split_first_chunk::<HASH>()?;
        let v = (v.as_chunks::<4>().0.iter())
            .map(|x| f32::from_le_bytes(*x))
            .collect();
        Some((*h, v))
    };
    rest.chunks_exact(each).map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_is_read_and_what_is_broken_is_not() {
        let held = HashMap::from([(hash("a"), vec![1.0, -0.5]), (hash("b"), vec![0.0, 2.5])]);
        let bytes = written(&held);
        assert_eq!(read(&bytes), Some(held));
        assert_eq!(read(&bytes[..bytes.len() - 1]), None);
        assert_eq!(read(b"something else"), None);
        assert_eq!(read(b""), None);
    }
}
