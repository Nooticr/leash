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
                _ => {
                    return Err(format!(
                        "line {at}: `sandbox` takes `root` and `timeout`, not `{key}`"
                    ))
                }
            }
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        f.sandbox = Some(s);
        Ok(())
    }
}
