//! `tools box { image: "python:3.13"  allow: [python3, bash]  root: "work" }`:
//! what a set of tools says of the container its programs run in
//! (`contained.rs`).

use super::{PResult, Parser};
use crate::ast::*;
use crate::contained::{Cleanup, Image, Network, Pull, Volume, WORK};
use crate::lexer::Tok;

/// The settings that are of a container, beside `allow`, `root` and `env`.
pub(super) const SAYS: [&str; 9] = [
    "image",
    "volumes",
    "ports",
    "network",
    "pull",
    "container",
    "cleanup",
    "memory",
    "options",
];

/// What a set lists, and says, when it is all parsed.
pub(super) struct Said {
    /// The first of these settings that is not `image`, and its line.
    first: Option<(String, usize)>,
    image: Option<Image>,
    seen: Vec<String>,
}

impl Said {
    pub(super) fn new() -> Said {
        Said {
            first: None,
            image: None,
            seen: vec![],
        }
    }
}

impl<'s> Parser<'s> {
    pub(super) fn image_setting(&mut self, key: &str, at: usize, s: &mut Said) -> PResult<()> {
        if s.seen.iter().any(|k| k == key) {
            return Err(format!("line {at}: `{key}` is said twice"));
        }
        s.seen.push(key.to_string());
        if key != "image" && s.first.is_none() {
            s.first = Some((key.to_string(), at));
        }
        let img = s.image.get_or_insert_with(Image::default);
        let wrong = |what: &str| Err(format!("line {at}: {what}"));
        match key {
            "image" => match self.bump() {
                Tok::Str(name) => {
                    let bad = |c: char| c.is_whitespace() || c == '{' || c == '"';
                    if name.is_empty() || name.starts_with('-') || name.contains(bad) {
                        return wrong("`image` is the name of an image (\"python:3.13\", \"ghcr.io/acme/tools:2\"), or the NAME of a variable that holds one");
                    }
                    img.name = Some(name);
                }
                Tok::Ident(var) => img.var = Some(var),
                _ => return wrong("`image` is the name of an image (\"python:3.13\"), or the NAME of a variable that holds one"),
            },
            "volumes" => {
                self.expect_sym("{")?;
                while !self.is_sym("}") {
                    img.volumes.push(self.volume()?);
                    self.eat_sym(",");
                }
                self.expect_sym("}")?;
            }
            "ports" => {
                self.expect_sym("{")?;
                while !self.is_sym("}") {
                    let here = self.port()?;
                    self.expect_sym(":")?;
                    let there = self.port()?;
                    img.ports.push((here, there));
                    self.eat_sym(",");
                }
                self.expect_sym("}")?;
            }
            "network" => {
                const TAKES: &str = "`network` is `none` (what is said by itself: the program speaks to nobody), `any`, or the name of a network of containers (\"shop\")";
                img.network = match self.bump() {
                    Tok::Str(n) if crate::contained::is_a_name(&n) => Network::Named(n),
                    Tok::Ident(w) if w == "none" => Network::None,
                    Tok::Ident(w) if w == "any" => Network::Any,
                    Tok::Sym("[") => return wrong(&format!("{TAKES}. A list of hosts is for the code a model writes (`sandbox {{ network: [\"pypi.org\"] }}`)")),
                    _ => return wrong(TAKES),
                };
            }
            "pull" => {
                img.pull = match self.bump() {
                    Tok::Ident(w) if w == "missing" => Pull::Missing,
                    Tok::Ident(w) if w == "always" => Pull::Always,
                    Tok::Ident(w) if w == "never" => Pull::Never,
                    _ => return wrong("`pull` says when the image is fetched: `missing` (what is said by itself: where it is not here), `always` (by each run) or `never`"),
                };
            }
            "container" => {
                let per = self.eat_kw("per");
                img.per_run = match (per, self.bump()) {
                    (true, Tok::Ident(w)) if w == "call" => false,
                    (true, Tok::Ident(w)) if w == "run" => true,
                    _ => return wrong("`container` is `per call` (what is said by itself: each call has a new one) or `per run` (the calls of a run share one, and what they leave in it)"),
                };
            }
            "cleanup" => {
                const TAKES: &str = "`cleanup` says when a container that has ended is removed: `always` (what is said by itself), `never`, or `after 2h`";
                img.cleanup = match self.bump() {
                    Tok::Ident(w) if w == "always" => Cleanup::Always,
                    Tok::Ident(w) if w == "never" => Cleanup::Never,
                    Tok::Ident(w) if w == "after" => Cleanup::After(self.set_time(&format!("{TAKES}, from 1s"), 1_000)?),
                    _ => return wrong(TAKES),
                };
            }
            "memory" => img.memory = Some(self.weight(at, "tools", "memory", 6 << 20, 1 << 42)?),
            _ => {
                self.expect_sym("[")?;
                while !self.is_sym("]") {
                    let line = self.line();
                    let o = self.raw_string()?;
                    if let Some(why) = crate::contained::not_an_option(&o) {
                        return Err(format!("line {line}: `options`: {why}"));
                    }
                    if img.options.is_empty() && !o.starts_with('-') {
                        return Err(format!(
                            "line {line}: `options` are said to the program that runs containers as they are, before the image: [\"--user=1000\", \"--read-only\"], not \"{o}\""
                        ));
                    }
                    img.options.push(o);
                    self.eat_sym(",");
                }
                self.expect_sym("]")?;
            }
        }
        Ok(())
    }

    /// `"data": "/data"`, `"refs": "/refs" read only`.
    fn volume(&mut self) -> PResult<Volume> {
        let line = self.line();
        let folder = self.string()?;
        if folder.starts_with(['/', '~', '\\']) || folder.split(['/', '\\']).any(|p| p == "..") {
            return Err(format!(
                "line {line}: `volumes`: \"{folder}\": a folder that a container sees is one inside the program's directory, without `..`. For any other: `options: [\"--volume=/srv/data:/data\"]`"
            ));
        }
        if folder.split('/').all(|p| p.is_empty() || p == ".") {
            return Err(format!(
                "line {line}: `volumes`: \"{folder}\" is the program's directory itself, with the program, its keys and its journals: name a folder in it (\"data\")"
            ));
        }
        self.expect_sym(":")?;
        let at = self.string()?;
        let whole = at.starts_with('/') && at.trim_matches('/').len() > 1;
        if !whole || at.split('/').any(|p| p == "..") || at.contains([',', '"', ':']) {
            return Err(format!(
                "line {line}: `volumes`: \"{at}\" is to be the whole path at which the container sees \"{folder}\": \"/data\""
            ));
        }
        let read_only = self.is_kw("read") && self.is_kw_at(1, "only");
        if read_only {
            self.bump();
            self.bump();
        }
        Ok(Volume {
            folder,
            at,
            read_only,
        })
    }

    fn port(&mut self) -> PResult<u16> {
        let line = self.line();
        match self.bump() {
            Tok::Int(n @ 1..=65535) => Ok(n as u16),
            _ => Err(format!(
                "line {line}: `ports` is this machine's port, and the container's: `{{ 8080: 80 }}`"
            )),
        }
    }

    /// What is told when the set is all parsed: `listed`, whether it has an
    /// `allow`; `served`, whether it is a server's.
    pub(super) fn in_an_image(
        &self,
        e: &mut Endpoint,
        s: Said,
        listed: bool,
        served: bool,
    ) -> PResult<()> {
        let (line, set) = (e.line, e.name.clone());
        let Some(mut img) = s.image else {
            // A program is one of the PATH, but in an image, whose folders
            // the program's author knows.
            if let Some((_, p)) = e.remote.iter().find(|(_, p)| listed && p.starts_with('/')) {
                return Err(format!(
                    "line {line}: tools `{set}`: `allow` names programs on the PATH (`git`, `redis-cli`, `\"clang++\" as clang`), not a path nor a command line: \"{p}\""
                ));
            }
            return Ok(());
        };
        if let (Some((key, at)), true) = (&s.first, img.name.is_none() && img.var.is_none()) {
            return Err(format!(
                "line {at}: tools `{set}`: `{key}` is of a container, and the set names no image to begin one of: `image: \"python:3.13\"`"
            ));
        }
        if served {
            return Err(format!(
                "line {line}: `tools {set}` has an `image`, whose programs are its tools: it has no `url`, `command`, `use` or `tool` of its own. A server that runs in a container is started by its command: `command: \"docker\"  args: [\"run\", \"-i\", \"--rm\", ...]`"
            ));
        }
        if e.any_path {
            return Err(format!(
                "line {line}: tools `{set}`: `paths` is for programs of this machine: in a container, a path is one of the container's"
            ));
        }
        let root = e.root.as_deref();
        if root.is_some_and(|r| r.split('/').all(|p| p.is_empty() || p == ".")) {
            return Err(format!(
                "line {line}: tools `{set}`: the program's directory itself, with the program, its keys and its journals, is given to no container: name a folder in it (`root: \"work\"`)"
            ));
        }
        let mut seen: Vec<&str> = root.iter().map(|_| WORK).collect();
        for v in &img.volumes {
            let at = v.at.trim_end_matches('/');
            if seen.contains(&at) {
                let why = match at == WORK && root.is_some() {
                    true => " (`root` is there)",
                    false => "",
                };
                return Err(format!(
                    "line {line}: tools `{set}`: `volumes`: two folders are to be seen at \"{at}\"{why}"
                ));
            }
            seen.push(at);
        }
        if !img.ports.is_empty() && img.network == Network::None {
            return Err(format!(
                "line {line}: tools `{set}`: `ports` lets this machine speak to the container, which speaks to nobody until the set says so: `network: any`"
            ));
        }
        img.itself = !listed;
        if img.itself {
            // The image's own program is the set's one tool.
            e.cli = true;
            e.names.push(set.clone());
            e.contracts.push(ApiTool {
                inputs: vec![("args".into(), Type::List(Box::new(Type::Text)))],
                optional: vec!["args".into()],
                has_input: true,
                output: Some(Type::Text),
                line,
                name: set.clone(),
                ..Default::default()
            });
        }
        let sealed = img.sealed(root);
        // Where it can change nothing, no more needs to be said of it.
        if sealed && e.reads.is_none() {
            e.reads = Some(vec![EVERY.to_string()]);
        }
        let shown = img.shown();
        let mut beside = String::new();
        if let Some(r) = root {
            beside.push_str(&format!(
                " It starts in `{WORK}`, which is the folder `{r}` of the project."
            ));
        }
        for v in &img.volumes {
            let only = if v.read_only { ", to read only" } else { "" };
            beside.push_str(&format!(
                " `{}` is the folder `{}` of the project{only}.",
                v.at, v.folder
            ));
        }
        beside.push_str(match img.per_run {
            true => " What it installs or writes elsewhere stays for the next call.",
            false => " Whatever it writes elsewhere is gone after the call.",
        });
        if img.network == Network::None {
            beside.push_str(" It has no network.");
        }
        let programs: Vec<String> = (e.contracts.iter())
            .map(|c| e.remote_name(&c.name).to_string())
            .collect();
        for (c, program) in e.contracts.iter_mut().zip(programs) {
            c.describe = match img.itself {
                true => format!("Run the container image `{shown}`, with these arguments; answers what it printed.{beside}"),
                false => format!("Run the `{program}` program in a container of `{shown}`, with these arguments; answers what it printed.{beside}"),
            };
            if img.itself {
                crate::reply::add(c, &[crate::reply::STDIN, crate::reply::ENV]);
            }
            if !img.per_run {
                crate::reply::add(c, &[crate::contained::NAME]);
            }
        }
        e.image = Some(img);
        Ok(())
    }
}
