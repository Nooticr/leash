//! The words of what a program remembers: `memory`, `knowledge` and
//! `session` at the top of a file, and what a task says of them (`reads:
//! [customer(c.id)]`, `remembers:`, `knows:`). Read here so that the
//! parser itself grows by a few lines.

use super::{PResult, Parser};
use crate::ast::*;
use crate::lexer::Tok;

impl<'s> Parser<'s> {
    /// Whether the words ahead begin one of the declarations of this file.
    pub(super) fn at_kept_decl(&self) -> bool {
        let ident = |n: usize| matches!(self.peek_n(n), Tok::Ident(_));
        (self.is_kw("memory") && ident(1) && matches!(self.peek_n(2), Tok::Sym(":")))
            || (self.is_kw("lessons") && ident(1) && matches!(self.peek_n(2), Tok::Sym("{")))
            || (self.is_kw("knowledge") && ident(1) && matches!(self.peek_n(2), Tok::Sym("{")))
            || (self.is_kw("session")
                && ident(1)
                && matches!(self.peek_n(2), Tok::Ident(w) if w == "by"))
    }

    /// `memory customer: Profile by customer_id { keep 365d  redact emails
    /// after 30d  erase on request }`, `knowledge ...` or `session ...`.
    pub(super) fn kept_decl(&mut self, f: &mut File) -> PResult<()> {
        let line = self.line();
        if self.eat_kw("memory") {
            let name = self.ident()?;
            self.expect_sym(":")?;
            let ty = self.ty()?;
            if !self.eat_kw("by") {
                return Err(format!(
                    "line {line}: a memory says which field names its subject: `memory {name}: Profile by customer_id`"
                ));
            }
            let by = self.ident()?;
            let (keep, redact, erasable, window) = self.kept_body(line, &name, false)?;
            debug_assert!(window.is_none());
            f.memories.push(MemoryDecl {
                name,
                ty,
                by,
                keep,
                redact,
                erasable,
                line,
            });
        } else if self.eat_kw("lessons") {
            // `lessons copy_lessons { window 5  keep 90d }`: a session the
            // engine writes, one turn for each result refused.
            let name = self.ident()?;
            let (keep, redact, erasable, window) = self.kept_body(line, &name, true)?;
            f.sessions.push(SessionDecl {
                name,
                by: "task".into(),
                window: window.unwrap_or(5),
                keep,
                redact,
                erasable,
                lessons: true,
                line,
            });
        } else if self.eat_kw("session") {
            let name = self.ident()?;
            self.expect_kw("by")?;
            let by = self.ident()?;
            let (keep, redact, erasable, window) = self.kept_body(line, &name, true)?;
            f.sessions.push(SessionDecl {
                name,
                by,
                window: window.unwrap_or(20),
                keep,
                redact,
                erasable,
                lessons: false,
                line,
            });
        } else {
            self.expect_kw("knowledge")?;
            let name = self.ident()?;
            self.expect_sym("{")?;
            let mut k = KnowledgeDecl {
                name: name.clone(),
                index: "bm25".into(),
                line,
                ..Default::default()
            };
            while !self.is_sym("}") {
                let l = self.line();
                if self.is_kw("from") && matches!(self.peek_n(1), Tok::Ident(w) if w == "tool") {
                    // `from tool crm.search_articles`
                    self.bump();
                    self.bump();
                    k.tool = Some(self.dotted()?);
                } else if self.setting("from")? {
                    if self.is_sym("[") {
                        self.bump();
                        while !self.is_sym("]") {
                            k.from.push(self.string()?);
                            self.eat_sym(",");
                        }
                        self.expect_sym("]")?;
                    } else {
                        k.from.push(self.string()?);
                    }
                } else if self.setting("index")? {
                    k.index = self.ident()?;
                } else if self.eat_kw("lock") {
                    k.lock = true;
                } else {
                    return Err(format!(
                        "line {l}: knowledge `{name}` takes `from: \"kb/*.md\"` (or `from tool name`), `index: bm25` and `lock`, found {}",
                        super::describe(self.peek())
                    ));
                }
                self.eat_sym(",");
            }
            self.expect_sym("}")?;
            f.knowledge.push(k);
        }
        Ok(())
    }

    /// The braces after a memory or a session: how long it is kept, what is
    /// scrubbed, whether a subject may be erased, and, for a session, how
    /// many turns it holds.
    #[allow(clippy::type_complexity)]
    fn kept_body(
        &mut self,
        line: usize,
        name: &str,
        session: bool,
    ) -> PResult<(
        Option<String>,
        Vec<(Vec<String>, String)>,
        bool,
        Option<usize>,
    )> {
        let (mut keep, mut redact, mut erasable, mut window) = (None, vec![], false, None);
        if !self.eat_sym("{") {
            return Ok((keep, redact, erasable, window));
        }
        while !self.is_sym("}") {
            let l = self.line();
            if self.eat_kw("keep") {
                self.eat_kw("for");
                match self.bump() {
                    Tok::Dur(d) if crate::expr::duration_ms(&d).is_some_and(|ms| ms >= 3_600_000) => {
                        keep = Some(d)
                    }
                    _ => {
                        return Err(format!(
                            "line {l}: `keep` takes a duration of an hour or more: `keep 365d`"
                        ))
                    }
                }
            } else if self.eat_kw("redact") {
                let mut kinds = vec![self.ident()?];
                while self.eat_sym(",") {
                    kinds.push(self.ident()?);
                }
                if !self.eat_kw("after") {
                    return Err(format!(
                        "line {l}: `redact` says after how long: `redact emails, cards after 30d`"
                    ));
                }
                match self.bump() {
                    Tok::Dur(d) if crate::expr::duration_ms(&d).is_some_and(|ms| ms >= 60_000) => {
                        redact.push((kinds, d))
                    }
                    _ => {
                        return Err(format!(
                            "line {l}: `after` takes a duration of a minute or more: `redact emails after 30d`"
                        ))
                    }
                }
            } else if self.is_kw("erase") {
                self.bump();
                self.expect_kw("on")?;
                self.expect_kw("request")?;
                erasable = true;
            } else if session && self.is_kw("window") {
                self.bump();
                let n = self.int()?;
                if !(1..=1000).contains(&n) {
                    return Err(format!(
                        "line {l}: `window` takes a number of turns from 1 to 1000: `window 20 turns`"
                    ));
                }
                self.eat_kw("turns");
                window = Some(n as usize);
            } else {
                return Err(format!(
                    "line {l}: {} `{name}` takes {}, found {}",
                    if session { "session" } else { "memory" },
                    if session {
                        "`window 20 turns`, `keep 30d`, `redact emails after 7d` and `erase on request`"
                    } else {
                        "`keep 365d`, `redact emails after 30d` and `erase on request`"
                    },
                    super::describe(self.peek())
                ));
            }
            self.eat_sym(",");
        }
        let _ = line;
        self.expect_sym("}")?;
        Ok((keep, redact, erasable, window))
    }

    /// `reads: [ticket, customer(c.id)]`: names of values, and memories or
    /// sessions with the key they are read for.
    pub(super) fn reads_list(&mut self, kept: &mut TaskKept) -> PResult<Vec<String>> {
        self.expect_sym("[")?;
        let mut names = vec![];
        while !self.is_sym("]") {
            let line = self.line();
            let name = self.ident()?;
            if self.is_sym("(") {
                self.bump();
                let (key, src) = self.expr_src()?;
                self.expect_sym(")")?;
                kept.reads.push(KeptRef {
                    name,
                    key,
                    src,
                    line,
                });
            } else {
                names.push(name);
            }
            self.eat_sym(",");
        }
        self.expect_sym("]")?;
        Ok(names)
    }

    /// `remembers: customer(c.id) { language, last_issue: r.summary }`
    pub(super) fn remembers(&mut self) -> PResult<Remembers> {
        let line = self.line();
        let name = self.ident()?;
        self.expect_sym("(")?;
        let (key, src) = self.expr_src()?;
        self.expect_sym(")")?;
        self.expect_sym("{")?;
        let mut fields = vec![];
        while !self.is_sym("}") {
            let field = self.ident()?;
            if self.eat_sym(":") {
                let (e, s) = self.expr_src()?;
                fields.push((field, e, s));
            } else {
                // `language` alone: the same field of the result.
                fields.push((field.clone(), Expr::Var(String::new()), field));
            }
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        Ok(Remembers {
            name,
            key,
            src,
            fields,
            line,
        })
    }

    /// `learns: copy_lessons last 3`: what was refused before is shown to
    /// the task. Read as `reads: [copy_lessons("<this task>")]`, so that it
    /// is read once, on the journal, and replayed from it.
    pub(super) fn learns(&mut self, task: &str, kept: &mut TaskKept) -> PResult<()> {
        let line = self.line();
        let store = self.ident()?;
        let last = if self.eat_kw("last") {
            let n = self.int()?;
            if !(1..=20).contains(&n) {
                return Err(format!(
                    "line {line}: `last` takes a number of examples from 1 to 20: `learns: {store} last 5`"
                ));
            }
            Some(n as usize)
        } else {
            None
        };
        if kept.learns.is_some() {
            return Err(format!("line {line}: a task learns from one `lessons` store"));
        }
        let key = Expr::Str(vec![Part::Lit(task.to_string())]);
        kept.reads.push(KeptRef {
            name: store.clone(),
            key,
            src: format!("\"{task}\""),
            line,
        });
        kept.learns = Some(Learns { store, last, line });
        Ok(())
    }

    /// `knows: [policies top 4, faq top 2 about ticket.body]`
    pub(super) fn knows_list(&mut self) -> PResult<Vec<Knows>> {
        self.expect_sym("[")?;
        let mut out = vec![];
        while !self.is_sym("]") {
            let line = self.line();
            let source = self.ident()?;
            let mut top = 4;
            if self.eat_kw("top") {
                let n = self.int()?;
                if !(1..=50).contains(&n) {
                    return Err(format!(
                        "line {line}: `top` takes a number of passages from 1 to 50: `{source} top 4`"
                    ));
                }
                top = n as usize;
            }
            let about = if self.eat_kw("about") {
                Some(self.expr_src()?)
            } else {
                None
            };
            out.push(Knows {
                source,
                top,
                about,
                line,
            });
            self.eat_sym(",");
        }
        self.expect_sym("]")?;
        Ok(out)
    }
}
