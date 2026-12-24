//! `sandbox { root: "work"  timeout: 60s }` at the top of a file: where the
//! code a model writes runs, and for how long (`code.rs`).

use super::{PResult, Parser};
use crate::ast::*;
use crate::lexer::Tok;

impl<'s> Parser<'s> {
    pub(super) fn at_sandbox(&self) -> bool {
        self.is_kw("sandbox") && matches!(self.peek_n(1), Tok::Sym("{"))
    }

    pub(super) fn sandbox_decl(&mut self, f: &mut File) -> PResult<()> {
        let line = self.line();
        self.bump();
        if f.sandbox.is_some() {
            return Err(format!("line {line}: a program has one `sandbox`"));
        }
        let mut s = Sandbox {
            line,
            ..Default::default()
        };
        self.expect_sym("{")?;
        while !self.is_sym("}") {
            let at = self.line();
            let key = self.ident()?;
            self.expect_sym(":")?;
            match key.as_str() {
                "root" => {
                    let r = self.string()?;
                    let parts: Vec<&str> = r
                        .split(['/', '\\'])
                        .filter(|p| !p.is_empty() && *p != ".")
                        .collect();
                    if r.starts_with('/')
                        || r.starts_with('~')
                        || r.starts_with('\\')
                        || parts.contains(&"..")
                    {
                        return Err(format!(
                            "line {at}: `sandbox`: `root` is a folder inside the program's directory, without `..`"
                        ));
                    }
                    if parts.is_empty() {
                        return Err(format!(
                            "line {at}: `sandbox`: `root` is a folder inside the program's directory, not the directory itself: the program, its keys and its journals are there (`root: \"work\"`)"
                        ));
                    }
                    if parts
                        .iter()
                        .any(|p| crate::files::kept(std::path::Path::new(p)))
                    {
                        return Err(format!(
                            "line {at}: `sandbox`: \"{r}\" is not a folder code may work on"
                        ));
                    }
                    s.root = Some(r);
                }
                "timeout" => match self.bump() {
                    Tok::Dur(d)
                        if crate::expr::duration_ms(&d)
                            .is_some_and(|ms| (1000..=600_000).contains(&ms)) =>
                    {
                        s.timeout = Some(d)
                    }
                    _ => {
                        return Err(format!(
                        "line {at}: `sandbox`: `timeout` takes a duration from 1s to 10m: 30s, 2m"
                    ))
                    }
                },
                "memory" => s.memory = Some(self.weight(at, "memory", 64 << 20, 1 << 40)?),
                "file" => s.file = Some(self.weight(at, "file", 1 << 20, 1 << 40)?),
                "network" => {
                    s.network = self.sandbox_network(at)?;
                    if self.is_kw("untrusted") {
                        self.bump();
                        s.untrusted = true;
                    }
                }
                _ => {
                    return Err(format!(
                        "line {at}: `sandbox` takes `root`, `timeout`, `memory`, `file` and `network`, not `{key}`"
                    ))
                }
            }
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        f.sandbox = Some(s);
        Ok(())
    }

    /// `["pypi.org", "files.pythonhosted.org"]`, or `none`.
    fn sandbox_network(&mut self, at: usize) -> PResult<Vec<String>> {
        if self.is_kw("none") {
            self.bump();
            return Ok(vec![]);
        }
        if !self.is_sym("[") {
            return Err(format!(
                "line {at}: `sandbox`: `network` takes the hosts the code may speak to: `[\"pypi.org\", \"files.pythonhosted.org\"]`, or `none`"
            ));
        }
        self.bump();
        let mut hosts: Vec<String> = vec![];
        while !self.is_sym("]") {
            let at = self.line();
            let host = self.string()?;
            if let Some(why) = crate::way_out::problem(&host) {
                return Err(format!("line {at}: `sandbox`: `network`: {why}"));
            }
            hosts.push(host.to_ascii_lowercase());
            self.eat_sym(",");
        }
        self.expect_sym("]")?;
        Ok(hosts)
    }

    /// `8 GB`, `256 MB`, in quotes or not.
    fn weight(&mut self, at: usize, key: &str, least: u64, most: u64) -> PResult<u64> {
        let said = match self.bump() {
            Tok::Str(s) => s,
            Tok::Int(n) => match self.peek().clone() {
                Tok::Ident(unit) => {
                    self.bump();
                    format!("{n} {unit}")
                }
                _ => n.to_string(),
            },
            _ => String::new(),
        };
        let digits = said.trim_end_matches(|c: char| !c.is_ascii_digit());
        let shift = match said[digits.len()..].trim().to_ascii_lowercase().as_str() {
            "mb" => Some(20),
            "gb" => Some(30),
            _ => None,
        };
        let bytes = shift.and_then(|by| digits.trim().parse::<u64>().ok()?.checked_mul(1 << by));
        bytes.filter(|n| (least..=most).contains(n)).ok_or_else(|| {
            format!(
                "line {at}: `sandbox`: `{key}` takes a size from {} MB: `256 MB`, `8 GB`",
                least >> 20
            )
        })
    }
}
