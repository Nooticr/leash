//! `leash deploy`: from a deployment file to containers and Kubernetes.
//!
//! A `deploy.toml` beside a workspace (or a program) says what runs where: the
//! members and what each asks of a machine, the NATS they talk through, the
//! model servers, the ingress, and the *names* of the secrets. Nothing in it is
//! a key. From it this module writes a Dockerfile (the one `leash docker`
//! writes, for a whole workspace), a `compose.yaml` or Kubernetes manifests, and
//! can hold the whole thing to what is known without a cluster.
//!
//! The file is TOML and not a declaration of the language: it names no
//! workflow, step or type, so there is nothing for the compiler to check in it,
//! and a `.leash` file anywhere in a workspace is a program or a member. What
//! the compiler can check is checked here, against the members it names.

use crate::workspace;
use crate::{container, Program};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

pub const FILE: &str = "deploy.toml";
const PORT: u16 = 7700;
/// The user the engine's image runs as.
const UID: u32 = 10001;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Compose,
    Kubernetes,
}

impl Target {
    pub fn parse(s: &str) -> Result<Target, String> {
        match s {
            "compose" => Ok(Target::Compose),
            "kubernetes" | "k8s" => Ok(Target::Kubernetes),
            _ => Err(format!("--target {s}: `compose` or `kubernetes`")),
        }
    }
    pub fn word(self) -> &'static str {
        match self {
            Target::Compose => "compose",
            Target::Kubernetes => "kubernetes",
        }
    }
}

// ---------------------------------------------------------------------------
// The file

#[derive(Debug, Clone, Default)]
pub struct MemberSpec {
    pub replicas: u32,
    pub cpu: String,
    pub cpu_limit: String,
    pub memory: String,
    pub memory_limit: String,
    pub storage: String,
    pub storage_class: Option<String>,
    /// How the volume of runs may be mounted on Kubernetes: `ReadWriteOnce`
    /// (one node: the default) or `ReadWriteMany`, which `replicas` over 1
    /// need, since every replica reads and writes the same folder of runs.
    pub runs_access: Option<String>,
    pub models_storage: String,
    pub max_runs: Option<u32>,
    pub env: Vec<String>,
    pub config: BTreeMap<String, String>,
    pub tenants: Option<String>,
    pub expose: bool,
    pub host: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Nats {
    pub deploy: bool,
    pub url: Option<String>,
    pub tls_secret: Option<String>,
    /// `(kind, name)` of a cert-manager issuer.
    pub issuer: Option<(String, String)>,
    pub ca_secret: Option<String>,
    pub trust_ca: bool,
    pub nkey_secret: Option<String>,
    pub creds_secret: Option<String>,
    pub nkeys: BTreeMap<String, String>,
    pub storage: String,
}

#[derive(Debug, Clone, Default)]
pub struct Ingress {
    pub host: String,
    pub class: Option<String>,
    pub tls_secret: Option<String>,
    pub cluster_issuer: Option<String>,
    pub issuer: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ModelServer {
    pub name: String,
    pub var: String,
    pub url: Option<String>,
    pub image: Option<String>,
    pub args: Vec<String>,
    pub port: u16,
    pub path: String,
    pub storage: Option<String>,
    pub cache_path: String,
    pub env: Vec<String>,
    pub limits: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default)]
pub struct Spec {
    pub name: String,
    pub namespace: Option<String>,
    pub image: Option<String>,
    pub workspace: String,
    pub secrets_name: String,
    pub secret_keys: Vec<String>,
    pub config: BTreeMap<String, String>,
    pub max_runs: Option<u32>,
    pub nats: Option<Nats>,
    pub ingress: Option<Ingress>,
    pub models: Vec<ModelServer>,
    pub members: BTreeMap<String, MemberSpec>,
}

type Table = toml::Table;

struct Reader<'a> {
    problems: &'a mut Vec<String>,
}

impl Reader<'_> {
    fn bad(&mut self, at: &str, why: &str) {
        self.problems.push(format!("{FILE}: {at}: {why}"));
    }

    fn only(&mut self, at: &str, t: &Table, known: &[&str]) {
        for k in t.keys() {
            if !known.contains(&k.as_str()) {
                self.bad(
                    &format!("{at}{}{k}", if at.is_empty() { "" } else { "." }),
                    &format!("unknown key (known: {})", known.join(", ")),
                );
            }
        }
    }

    fn string(&mut self, at: &str, t: &Table, key: &str) -> Option<String> {
        match t.get(key) {
            None => None,
            Some(toml::Value::String(s)) if !s.trim().is_empty() => Some(s.clone()),
            Some(_) => {
                self.bad(&format!("{at}{key}"), "a non-empty text");
                None
            }
        }
    }

    fn boolean(&mut self, at: &str, t: &Table, key: &str) -> Option<bool> {
        match t.get(key) {
            None => None,
            Some(toml::Value::Boolean(b)) => Some(*b),
            Some(_) => {
                self.bad(&format!("{at}{key}"), "true or false");
                None
            }
        }
    }

    fn int(&mut self, at: &str, t: &Table, key: &str) -> Option<u32> {
        match t.get(key) {
            None => None,
            Some(toml::Value::Integer(n)) if *n >= 0 && *n <= u32::MAX as i64 => Some(*n as u32),
            Some(_) => {
                self.bad(&format!("{at}{key}"), "a whole number");
                None
            }
        }
    }

    fn strings(&mut self, at: &str, t: &Table, key: &str) -> Vec<String> {
        match t.get(key) {
            None => vec![],
            Some(toml::Value::Array(a)) => {
                let mut out = vec![];
                for v in a {
                    match v {
                        toml::Value::String(s) => out.push(s.clone()),
                        _ => self.bad(&format!("{at}{key}"), "a list of texts"),
                    }
                }
                out
            }
            Some(_) => {
                self.bad(&format!("{at}{key}"), "a list of texts");
                vec![]
            }
        }
    }

    fn map(&mut self, at: &str, t: &Table, key: &str) -> BTreeMap<String, String> {
        match t.get(key) {
            None => BTreeMap::new(),
            Some(toml::Value::Table(m)) => {
                let mut out = BTreeMap::new();
                for (k, v) in m {
                    match v {
                        toml::Value::String(s) => {
                            out.insert(k.clone(), s.clone());
                        }
                        toml::Value::Integer(n) => {
                            out.insert(k.clone(), n.to_string());
                        }
                        _ => self.bad(&format!("{at}{key}.{k}"), "a text"),
                    }
                }
                out
            }
            Some(_) => {
                self.bad(&format!("{at}{key}"), "a table of names and texts");
                BTreeMap::new()
            }
        }
    }

    fn table<'t>(&mut self, at: &str, t: &'t Table, key: &str) -> Option<&'t Table> {
        match t.get(key) {
            None => None,
            Some(toml::Value::Table(m)) => Some(m),
            Some(_) => {
                self.bad(&format!("{at}{key}"), "a table");
                None
            }
        }
    }
}

/// What a name must be to be a variable of a program or a Secret's key.
fn is_var(s: &str) -> bool {
    !s.is_empty()
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !s.starts_with(|c: char| c.is_ascii_digit())
}

/// A DNS label, which is what Kubernetes calls most things.
fn is_label(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 63
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !s.starts_with('-')
        && !s.ends_with('-')
}

/// A DNS name (an ingress host, a secret's name).
fn is_dns(s: &str) -> bool {
    !s.is_empty() && s.len() <= 253 && s.split('.').all(is_label)
}

/// A NATS user's public NKey: `U` and 55 characters of base32.
fn is_nkey_public(s: &str) -> bool {
    s.len() == 56
        && s.starts_with('U')
        && s.chars()
            .all(|c| c.is_ascii_uppercase() || ('2'..='7').contains(&c))
}

/// Variables that hold nothing secret may be written in the file; the others
/// may not.
fn looks_secret(name: &str) -> bool {
    let n = name.to_ascii_uppercase();
    ["KEY", "TOKEN", "SECRET", "PASSWORD", "PASSWD", "CREDENTIAL"]
        .iter()
        .any(|w| n.contains(w))
}

fn quantity(s: &str) -> bool {
    let digits = s.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    !digits.is_empty() && digits.parse::<f64>().is_ok() && s.len() - digits.len() <= 2
}

pub fn parse(text: &str) -> Result<Spec, Vec<String>> {
    let root: Table = text
        .parse()
        .map_err(|e: toml::de::Error| vec![format!("{FILE}: {}", e.to_string().trim_end())])?;
    let mut problems = vec![];
    let mut r = Reader {
        problems: &mut problems,
    };
    r.only(
        "",
        &root,
        &[
            "name",
            "namespace",
            "image",
            "workspace",
            "max_runs",
            "secrets",
            "config",
            "nats",
            "ingress",
            "model",
            "member",
        ],
    );
    let mut spec = Spec {
        workspace: r
            .string("", &root, "workspace")
            .unwrap_or_else(|| ".".into()),
        name: r.string("", &root, "name").unwrap_or_default(),
        namespace: r.string("", &root, "namespace"),
        image: r.string("", &root, "image"),
        max_runs: r.int("", &root, "max_runs"),
        config: r.map("", &root, "config"),
        ..Default::default()
    };
    if let Some(t) = r.table("", &root, "secrets") {
        r.only("secrets.", t, &["name", "keys"]);
        spec.secrets_name = r.string("secrets.", t, "name").unwrap_or_default();
        spec.secret_keys = r.strings("secrets.", t, "keys");
    }
    if let Some(t) = r.table("", &root, "nats") {
        r.only(
            "nats.",
            t,
            &[
                "deploy",
                "url",
                "tls_secret",
                "issuer",
                "issuer_kind",
                "ca_secret",
                "trust_ca",
                "nkey_secret",
                "creds_secret",
                "nkeys",
                "storage",
            ],
        );
        let issuer = r.string("nats.", t, "issuer").map(|n| {
            (
                r.string("nats.", t, "issuer_kind")
                    .unwrap_or_else(|| "ClusterIssuer".into()),
                n,
            )
        });
        spec.nats = Some(Nats {
            deploy: r.boolean("nats.", t, "deploy").unwrap_or(false),
            url: r.string("nats.", t, "url"),
            tls_secret: r.string("nats.", t, "tls_secret"),
            issuer,
            ca_secret: r.string("nats.", t, "ca_secret"),
            trust_ca: r.boolean("nats.", t, "trust_ca").unwrap_or(true),
            nkey_secret: r.string("nats.", t, "nkey_secret"),
            creds_secret: r.string("nats.", t, "creds_secret"),
            nkeys: r.map("nats.", t, "nkeys"),
            storage: r
                .string("nats.", t, "storage")
                .unwrap_or_else(|| "5Gi".into()),
        });
    }
    if let Some(t) = r.table("", &root, "ingress") {
        r.only(
            "ingress.",
            t,
            &["host", "class", "tls_secret", "cluster_issuer", "issuer"],
        );
        spec.ingress = Some(Ingress {
            host: r.string("ingress.", t, "host").unwrap_or_default(),
            class: r.string("ingress.", t, "class"),
            tls_secret: r.string("ingress.", t, "tls_secret"),
            cluster_issuer: r.string("ingress.", t, "cluster_issuer"),
            issuer: r.string("ingress.", t, "issuer"),
        });
    }
    if let Some(t) = r.table("", &root, "model") {
        for (name, v) in t {
            let at = format!("model.{name}.");
            let Some(m) = v.as_table() else {
                r.bad(&format!("model.{name}"), "a table");
                continue;
            };
            r.only(
                &at,
                m,
                &[
                    "url",
                    "var",
                    "image",
                    "args",
                    "port",
                    "path",
                    "storage",
                    "cache_path",
                    "env",
                    "limits",
                ],
            );
            let var = r.string(&at, m, "var").unwrap_or_else(|| {
                let up: String = name
                    .chars()
                    .map(|c| {
                        if c.is_ascii_alphanumeric() {
                            c.to_ascii_uppercase()
                        } else {
                            '_'
                        }
                    })
                    .collect();
                format!("{up}_URL")
            });
            spec.models.push(ModelServer {
                name: name.clone(),
                var,
                url: r.string(&at, m, "url"),
                image: r.string(&at, m, "image"),
                args: r.strings(&at, m, "args"),
                port: r.int(&at, m, "port").map(|p| p as u16).unwrap_or(8080),
                path: r.string(&at, m, "path").unwrap_or_else(|| "/v1".into()),
                storage: r.string(&at, m, "storage"),
                cache_path: r
                    .string(&at, m, "cache_path")
                    .unwrap_or_else(|| "/models".into()),
                env: r.strings(&at, m, "env"),
                limits: r.map(&at, m, "limits"),
            });
        }
    }
    if let Some(t) = r.table("", &root, "member") {
        for (name, v) in t {
            let at = format!("member.{name}.");
            let Some(m) = v.as_table() else {
                r.bad(&format!("member.{name}"), "a table");
                continue;
            };
            r.only(
                &at,
                m,
                &[
                    "replicas",
                    "cpu",
                    "cpu_limit",
                    "memory",
                    "memory_limit",
                    "storage",
                    "storage_class",
                    "models_storage",
                    "max_runs",
                    "env",
                    "config",
                    "tenants",
                    "expose",
                    "host",
                    "runs_access",
                ],
            );
            spec.members.insert(
                name.clone(),
                MemberSpec {
                    replicas: r.int(&at, m, "replicas").unwrap_or(1),
                    cpu: r.string(&at, m, "cpu").unwrap_or_else(|| "250m".into()),
                    cpu_limit: r.string(&at, m, "cpu_limit").unwrap_or_else(|| "1".into()),
                    memory: r.string(&at, m, "memory").unwrap_or_else(|| "512Mi".into()),
                    memory_limit: r
                        .string(&at, m, "memory_limit")
                        .unwrap_or_else(|| "1Gi".into()),
                    storage: r.string(&at, m, "storage").unwrap_or_else(|| "5Gi".into()),
                    storage_class: r.string(&at, m, "storage_class"),
                    runs_access: r.string(&at, m, "runs_access"),
                    models_storage: r
                        .string(&at, m, "models_storage")
                        .unwrap_or_else(|| "20Gi".into()),
                    max_runs: r.int(&at, m, "max_runs"),
                    env: r.strings(&at, m, "env"),
                    config: r.map(&at, m, "config"),
                    tenants: r.string(&at, m, "tenants"),
                    expose: r.boolean(&at, m, "expose").unwrap_or(false),
                    host: r.string(&at, m, "host"),
                },
            );
        }
    }
    if problems.is_empty() {
        Ok(spec)
    } else {
        Err(problems)
    }
}

// ---------------------------------------------------------------------------
// What is deployed

/// One member (or the one program) as the deployment sees it.
#[derive(Debug, Clone)]
pub struct Unit {
    pub name: String,
    /// Its folder, from the root of what the image holds.
    pub rel: String,
    /// The variables it names, with who asks for each, and whether it can do
    /// without; those that are an address come apart from keys.
    pub needs: Vec<(String, String, bool, bool)>,
    pub local: bool,
    pub makes: bool,
    pub writes: bool,
    pub tests: usize,
}

pub struct Plan {
    pub spec: Spec,
    /// The folder the image is built from: the workspace's, or the program's.
    pub root: PathBuf,
    pub workspace: Option<String>,
    pub units: Vec<Unit>,
    pub layers: container::Layers,
    /// Where the deployment file is.
    pub file: PathBuf,
    /// The programs, for the checks that need them (tests, versions).
    pub programs: Vec<(String, PathBuf, Program)>,
}

fn normal(p: &Path) -> PathBuf {
    let abs = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let mut out = PathBuf::new();
    for c in abs.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            c => out.push(c.as_os_str()),
        }
    }
    out
}

/// `to` as seen from the folder `from`, with `/`.
pub fn relative(from: &Path, to: &Path) -> String {
    let (f, t) = (normal(from), normal(to));
    let fc: Vec<_> = f.components().collect();
    let tc: Vec<_> = t.components().collect();
    let common = fc.iter().zip(&tc).take_while(|(a, b)| a == b).count();
    let mut parts: Vec<String> = vec![];
    for _ in common..fc.len() {
        parts.push("..".into());
    }
    for c in &tc[common..] {
        parts.push(c.as_os_str().to_string_lossy().to_string());
    }
    if parts.is_empty() {
        ".".into()
    } else {
        parts.join("/")
    }
}

fn unit_of(name: &str, rel: String, program: &Program) -> Unit {
    let mut needs: Vec<(String, String, bool, bool)> = vec![];
    for n in program.needs() {
        let address = n.what.ends_with("(its address)");
        match needs.iter_mut().find(|(v, ..)| *v == n.var) {
            Some((_, who, req, _)) => {
                who.push_str(", ");
                who.push_str(&n.what);
                *req |= n.required;
            }
            None => needs.push((n.var, n.what, n.required, address)),
        }
    }
    let file = &program.file;
    Unit {
        name: name.to_string(),
        rel,
        needs,
        local: file.agents.iter().any(|a| a.provider == "local"),
        makes: !container::layers(&[file]).out_env.is_empty(),
        writes: file
            .tools
            .iter()
            .any(|e| e.builtin && crate::files::writes_any(&e.names)),
        tests: file.tests.len(),
    }
}

impl Plan {
    /// Reads the deployment file in `dir` (or the one named), and the
    /// workspace or program it deploys, which has to compile.
    pub fn load(dir: &str, file: Option<&str>, image: Option<&str>) -> Result<Plan, Vec<String>> {
        let dir_path = PathBuf::from(dir);
        let file_path = match file {
            Some(f) => PathBuf::from(f),
            None => dir_path.join(FILE),
        };
        let text = std::fs::read_to_string(&file_path).map_err(|e| {
            vec![format!(
                "{}: {e} (`leash deploy` reads a `{FILE}` beside what it deploys)",
                file_path.display()
            )]
        })?;
        let mut spec = parse(&text)?;
        if let Some(i) = image {
            spec.image = Some(i.to_string());
        }
        let base = file_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        let root = if spec.workspace == "." {
            base.clone()
        } else {
            base.join(&spec.workspace)
        };
        let root_s = root.to_string_lossy().to_string();
        let mut units = vec![];
        let mut programs = vec![];
        let mut files: Vec<crate::ast::File> = vec![];
        let ws_name;
        if workspace::is_workspace(&root_s) {
            let ws = workspace::load(&root_s)?;
            ws_name = Some(ws.name().to_string());
            for m in ws.members.iter().filter(|m| !m.is_library()) {
                let rel = relative(&root, &m.dir);
                units.push(unit_of(&m.name, rel, &m.program));
            }
            for m in ws.members {
                files.push((*m.program.file).clone());
                programs.push((m.name.clone(), m.dir.clone(), m.program));
            }
            if spec.name.is_empty() {
                spec.name = container::image_name(ws.layout.decl.name.as_str());
            }
        } else {
            let program = Program::load(&root_s).map_err(|errs| {
                errs.iter()
                    .map(|e| crate::with_source(e))
                    .collect::<Vec<_>>()
            })?;
            ws_name = None;
            let n = container::image_name(
                &normal(&root)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default(),
            );
            units.push(unit_of(&n, ".".into(), &program));
            files.push((*program.file).clone());
            if spec.name.is_empty() {
                spec.name = n.clone();
            }
            programs.push((n, root.clone(), program));
        }
        if spec.secrets_name.is_empty() {
            spec.secrets_name = format!("{}-secrets", spec.name);
        }
        let refs: Vec<&crate::ast::File> = files.iter().collect();
        let layers = container::layers(&refs);
        Ok(Plan {
            spec,
            root,
            workspace: ws_name,
            units,
            layers,
            file: file_path,
            programs,
        })
    }

    pub fn member(&self, unit: &str) -> MemberSpec {
        self.spec
            .members
            .get(unit)
            .cloned()
            .unwrap_or_else(|| MemberSpec {
                replicas: 1,
                cpu: "250m".into(),
                cpu_limit: "1".into(),
                memory: "512Mi".into(),
                memory_limit: "1Gi".into(),
                storage: "5Gi".into(),
                models_storage: "20Gi".into(),
                ..Default::default()
            })
    }

    fn res(&self, unit: &Unit) -> String {
        format!("{}-{}", self.spec.name, container::image_name(&unit.name))
    }

    /// Where the transport is, from inside a container.
    fn transport(&self, target: Target) -> Option<String> {
        let n = self.spec.nats.as_ref()?;
        if let Some(u) = &n.url {
            return Some(u.clone());
        }
        let host = match target {
            Target::Compose => "nats".to_string(),
            Target::Kubernetes => format!("{}-nats", self.spec.name),
        };
        Some(format!("tls://{host}:4222"))
    }

    /// The address of a model server of the file, as a member sees it.
    fn model_url(&self, m: &ModelServer, target: Target) -> Option<String> {
        if let Some(u) = &m.url {
            return Some(u.clone());
        }
        let host = match target {
            Target::Compose => m.name.clone(),
            Target::Kubernetes => format!("{}-{}", self.spec.name, container::image_name(&m.name)),
        };
        Some(format!("http://{host}:{}{}", m.port, m.path))
    }

    /// A variable's value, if the file gives one (never a key's).
    fn config_for(&self, unit: &Unit, var: &str, target: Target) -> Option<String> {
        let m = self.member(&unit.name);
        if let Some(v) = m.config.get(var).or_else(|| self.spec.config.get(var)) {
            return Some(v.clone());
        }
        self.spec
            .models
            .iter()
            .find(|s| s.var == var)
            .and_then(|s| self.model_url(s, target))
    }

    /// Every variable a member is given, and where from.
    fn env_of(&self, unit: &Unit, target: Target) -> Vec<(String, Source)> {
        let mut out: Vec<(String, Source)> = vec![("LEASH_TOKEN".into(), Source::Secret)];
        let m = self.member(&unit.name);
        let mut names: Vec<&str> = unit.needs.iter().map(|(v, ..)| v.as_str()).collect();
        names.extend(m.env.iter().map(String::as_str));
        for var in names {
            if out.iter().any(|(v, _)| v == var) {
                continue;
            }
            let src = match self.config_for(unit, var, target) {
                Some(v) => Source::Value(v),
                None if self.spec.secret_keys.iter().any(|k| k == var) => Source::Secret,
                None => continue,
            };
            out.push((var.to_string(), src));
        }
        out
    }
}

enum Source {
    Secret,
    Value(String),
}

// ---------------------------------------------------------------------------
// Checks that need no cluster

pub struct Verdict {
    pub problems: Vec<String>,
    pub warnings: Vec<String>,
}

fn on_this_machine(url: &str) -> bool {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let host = rest.split(['/', '?']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or(host);
    let host = if host.starts_with('[') {
        host.split(']').next().unwrap_or("").trim_start_matches('[')
    } else {
        host.split(':').next().unwrap_or("")
    };
    matches!(host, "localhost" | "127.0.0.1" | "::1")
}

pub fn validate(plan: &Plan, target: Target) -> Verdict {
    let spec = &plan.spec;
    let mut problems: Vec<String> = vec![];
    let mut warnings: Vec<String> = vec![];
    let mut bad = |s: String| problems.push(format!("{FILE}: {s}"));

    if !is_label(&spec.name) {
        bad(format!(
            "name `{}`: lower-case letters, digits and `-`, at most 63",
            spec.name
        ));
    }
    if let Some(ns) = &spec.namespace {
        if !is_label(ns) {
            bad(format!(
                "namespace `{ns}`: lower-case letters, digits and `-`"
            ));
        }
    }
    if target == Target::Kubernetes && spec.image.is_none() {
        bad("image: Kubernetes pulls an image from a registry: give `image = \"registry/name:tag\"` or `--image`".into());
    }
    if let Some(i) = &spec.image {
        if i.chars().any(char::is_whitespace) {
            bad(format!("image `{i}`: no spaces"));
        }
        if i.ends_with(":latest") || !i.rsplit('/').next().unwrap_or("").contains(':') {
            warnings.push(format!("image `{i}` has no fixed tag: a rollout is not repeatable (and `:latest` is pulled each time); give a version or a digest"));
        }
    }
    if !is_dns(&spec.secrets_name) {
        bad(format!(
            "secrets.name `{}`: a Kubernetes name",
            spec.secrets_name
        ));
    }
    for k in &spec.secret_keys {
        if !is_var(k) {
            bad(format!("secrets.keys: `{k}` is not a variable's name"));
        }
    }
    let dup: Vec<&String> = spec
        .secret_keys
        .iter()
        .enumerate()
        .filter(|(i, k)| spec.secret_keys[..*i].contains(k))
        .map(|(_, k)| k)
        .collect();
    for k in dup {
        bad(format!("secrets.keys: `{k}` is listed twice"));
    }
    if !spec.secret_keys.iter().any(|k| k == "LEASH_TOKEN") {
        bad("secrets.keys: `LEASH_TOKEN` is not listed: every server beyond its machine must ask callers for it".into());
    }
    for (k, v) in &spec.config {
        if looks_secret(k) {
            bad(format!("config.{k}: a name that holds a key goes in `secrets.keys`, never with its value in this file"));
        }
        if !is_var(k) {
            bad(format!("config.{k}: not a variable's name"));
        }
        if spec.secret_keys.contains(k) {
            bad(format!("config.{k} is also in secrets.keys: one place"));
        }
        let _ = v;
    }

    // Members.
    let names: BTreeSet<&str> = plan.units.iter().map(|u| u.name.as_str()).collect();
    for name in spec.members.keys() {
        if !names.contains(name.as_str()) {
            bad(format!(
                "member.{name}: no such member (deployable: {})",
                names.iter().copied().collect::<Vec<_>>().join(", ")
            ));
        }
    }
    let mut resources: BTreeMap<String, &str> = BTreeMap::new();
    for u in &plan.units {
        let r = plan.res(u);
        if let Some(other) = resources.insert(r.clone(), &u.name) {
            bad(format!(
                "members `{other}` and `{}` would both be called `{r}`",
                u.name
            ));
        }
        if !is_label(&r) {
            bad(format!("`{r}` (member `{}`) is not a name Kubernetes accepts: {r} is longer than 63 or not lower-case", u.name));
        }
        let m = plan.member(&u.name);
        // Replicas share one folder of runs: a run is walked by one of them
        // at a time (its mark), and any of them answers for any run.
        match m.runs_access.as_deref() {
            None | Some("ReadWriteOnce" | "ReadWriteMany") => {}
            Some(other) => bad(format!(
                "member.{}.runs_access `{other}`: `ReadWriteOnce` (the default) or `ReadWriteMany`",
                u.name
            )),
        }
        if m.replicas == 0 {
            bad(format!("member.{}.replicas: 1 or more", u.name));
        }
        if m.replicas > 1 && u.local {
            bad(format!(
                "member.{}.replicas = {}: its agents run a model on the machine itself, built in each container's own volume; give the model a server of the deployment ([model.NAME]) and the member can have replicas",
                u.name, m.replicas
            ));
        }
        if m.replicas > 1
            && target == Target::Kubernetes
            && m.runs_access.as_deref() != Some("ReadWriteMany")
        {
            bad(format!(
                "member.{}.replicas = {}: the replicas share one folder of runs, so on Kubernetes its volume must be mounted by several pods at once: set member.{}.runs_access = \"ReadWriteMany\" with a storage_class that provides it (NFS, EFS, CephFS, Azure Files). A ReadWriteOnce volume is one node's: the other pods could not mount it",
                u.name, m.replicas, u.name
            ));
        }
        for (k, q) in [
            ("cpu", &m.cpu),
            ("cpu_limit", &m.cpu_limit),
            ("memory", &m.memory),
            ("memory_limit", &m.memory_limit),
            ("storage", &m.storage),
            ("models_storage", &m.models_storage),
        ] {
            if !quantity(q) {
                bad(format!(
                    "member.{}.{k} `{q}`: a Kubernetes quantity (`500m`, `2`, `1Gi`)",
                    u.name
                ));
            }
        }
        if m.max_runs == Some(0) || spec.max_runs == Some(0) {
            bad(format!("member.{}: max_runs is 1 or more", u.name));
        }
        // Names of variables, and that each is somewhere.
        for e in &m.env {
            if !is_var(e) {
                bad(format!(
                    "member.{}.env: `{e}` is not a variable's name",
                    u.name
                ));
            } else if !spec.secret_keys.contains(e) && plan.config_for(u, e, target).is_none() {
                bad(format!(
                    "member.{}.env: `{e}` is not in secrets.keys (nor in config)",
                    u.name
                ));
            }
        }
        for k in m.config.keys() {
            if looks_secret(k) {
                bad(format!(
                    "member.{}.config.{k}: keys go in `secrets.keys`, never with their value here",
                    u.name
                ));
            }
        }
        for (var, who, required, address) in &u.needs {
            let given = plan.config_for(u, var, target).is_some();
            if !given && !spec.secret_keys.contains(var) {
                if *required {
                    bad(format!(
                        "member `{}` needs {var} ({who}): add it to secrets.keys{}",
                        u.name,
                        if *address {
                            ", or give its value in `config` (an address is no secret) or as a `model`"
                        } else {
                            ""
                        }
                    ));
                } else {
                    warnings.push(format!(
                        "member `{}` can use {var} ({who}) and is not given it",
                        u.name
                    ));
                }
            }
        }
        if m.host.is_some() && !m.expose {
            bad(format!(
                "member.{}.host: without `expose = true` nothing is routed to it",
                u.name
            ));
        }
        if let Some(h) = &m.host {
            if !is_dns(h) {
                bad(format!("member.{}.host `{h}`: a host name", u.name));
            }
        }
        if let Some(t) = &m.tenants {
            let dir = plan.file.parent().unwrap_or(Path::new("")).join(t);
            match std::fs::read_dir(&dir) {
                Err(e) => bad(format!(
                    "member.{}.tenants `{t}`: {}: {e}",
                    u.name,
                    dir.display()
                )),
                Ok(rd) => {
                    let json = rd
                        .flatten()
                        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
                        .count();
                    if json == 0 {
                        bad(format!(
                            "member.{}.tenants `{t}`: no `ID.json` file there",
                            u.name
                        ));
                    }
                }
            }
        }
        if u.writes && target == Target::Kubernetes {
            warnings.push(format!(
                "member `{}` writes files (`write_file`) under /app: its root filesystem is left writable, and what it writes goes with the pod",
                u.name
            ));
        }
    }

    // Ingress.
    let exposed: Vec<&Unit> = plan
        .units
        .iter()
        .filter(|u| plan.member(&u.name).expose)
        .collect();
    match (&spec.ingress, exposed.is_empty()) {
        (None, false) if target == Target::Kubernetes => {
            bad(format!(
                "member `{}` has `expose = true` and there is no [ingress]",
                exposed[0].name
            ));
        }
        (Some(_), true) => bad("[ingress] routes nothing: no member has `expose = true`".into()),
        _ => {}
    }
    if let Some(i) = &spec.ingress {
        if !is_dns(&i.host) {
            bad(format!("ingress.host `{}`: a host name", i.host));
        }
        let ways = [
            i.tls_secret.is_some(),
            i.cluster_issuer.is_some(),
            i.issuer.is_some(),
        ];
        if ways.iter().filter(|w| **w).count() != 1 {
            bad("ingress: TLS is required (the server speaks plain HTTP and the token is in every call): give exactly one of `tls_secret` (an existing Secret), `cluster_issuer` or `issuer` (cert-manager)".into());
        }
        let shared = exposed
            .iter()
            .filter(|u| plan.member(&u.name).host.is_none())
            .count();
        if shared > 0 && i.class.as_deref() != Some("nginx") {
            bad(format!(
                "ingress: members share `{}` under `/<member>`, which takes ingress-nginx's rewrite (`class = \"nginx\"`); with another controller give each exposed member its own `host`",
                i.host
            ));
        }
    }

    // NATS.
    if plan.workspace.is_some() && plan.units.len() > 1 && spec.nats.is_none() {
        bad("nats: the members are separate processes and talk through NATS: add a [nats] (deploy = true, or url = \"tls://...\")".into());
    }
    if let Some(n) = &spec.nats {
        if n.deploy == n.url.is_some() {
            bad("nats: exactly one of `deploy = true` (a NATS server of this deployment) and `url` (one that exists)".into());
        }
        if let Some(u) = &n.url {
            let scheme = u.split("://").next().unwrap_or("");
            if !matches!(scheme, "nats" | "tls") || !u.contains("://") {
                bad(format!(
                    "nats.url `{u}`: nats://host:4222 or tls://host:4222"
                ));
            } else if scheme == "nats" && !on_this_machine(u) {
                bad(format!(
                    "nats.url `{u}`: clear text beyond this machine is refused: use `tls://`"
                ));
            }
            if on_this_machine(u) {
                bad(format!(
                    "nats.url `{u}`: inside a container that address is the container itself"
                ));
            }
            if u.contains('@') {
                bad(
                    "nats.url: no password in the address: use `nkey_secret` or `creds_secret`"
                        .into(),
                );
            }
        }
        if n.nkey_secret.is_some() && n.creds_secret.is_some() {
            bad("nats: `nkey_secret` or `creds_secret`, not both".into());
        }
        if n.deploy {
            let tls = [n.tls_secret.is_some(), n.issuer.is_some()];
            if tls.iter().filter(|w| **w).count() != 1 {
                bad("nats: a NATS server beyond loopback is TLS only: give exactly one of `tls_secret` (a Secret with tls.crt, tls.key and ca.crt) or `issuer` (cert-manager makes the certificate)".into());
            }
            if n.creds_secret.is_some() {
                bad("nats: a NATS server of this deployment knows NKey users (`nkeys`), not .creds: for .creds, point `url` at a server that has an operator".into());
            }
            for u in &plan.units {
                match n.nkeys.get(&u.name) {
                    None => bad(format!("nats.nkeys.{}: the member's public NKey (`nk -gen user -pubout`, second line), so the server lets it in", u.name)),
                    Some(k) if !is_nkey_public(k) => bad(format!("nats.nkeys.{}: not a public user NKey (U and 55 characters)", u.name)),
                    _ => {}
                }
            }
            for k in n.nkeys.keys() {
                if !names.contains(k.as_str()) {
                    bad(format!("nats.nkeys.{k}: no such member"));
                }
            }
            if !n.storage.is_empty() && !quantity(&n.storage) {
                bad(format!("nats.storage `{}`: a quantity", n.storage));
            }
        } else if n.nkey_secret.is_none() && n.creds_secret.is_none() {
            warnings.push("nats: no `nkey_secret` or `creds_secret`: the members connect without a user. Only a server that lets anyone in answers".into());
        }
        let nk = n
            .nkey_secret
            .clone()
            .or_else(|| n.deploy.then(|| format!("{}-nats-nkeys", spec.name)));
        for s in [&n.tls_secret, &n.ca_secret, &n.creds_secret, &nk]
            .into_iter()
            .flatten()
        {
            if !is_dns(s) {
                bad(format!("nats: secret `{s}` is not a Kubernetes name"));
            }
        }
    }

    // Model servers.
    let mut seen = BTreeSet::new();
    for m in &spec.models {
        if !seen.insert(&m.name) || !is_label(&container::image_name(&m.name)) {
            bad(format!(
                "model.{}: a name once, of letters and digits",
                m.name
            ));
        }
        if m.url.is_some() == m.image.is_some() {
            bad(format!("model.{}: exactly one of `url` (a server that exists, e.g. vLLM on Inferentia) and `image` (one this deployment runs)", m.name));
        }
        if !is_var(&m.var) {
            bad(format!(
                "model.{}.var `{}`: not a variable's name",
                m.name, m.var
            ));
        }
        if let Some(u) = &m.url {
            if on_this_machine(u) {
                bad(format!(
                    "model.{}.url `{u}`: inside a container that address is the container itself",
                    m.name
                ));
            }
            if u.starts_with("http://")
                && !u.contains(".svc")
                && !u.contains(".internal")
                && !u.contains(".local")
                && !is_private_host(u)
            {
                warnings.push(format!(
                    "model.{}.url `{u}` is plain HTTP: keep it inside the network, or use https",
                    m.name
                ));
            }
        }
        for e in &m.env {
            if !spec.secret_keys.contains(e) {
                bad(format!(
                    "model.{}.env: `{e}` is not in secrets.keys",
                    m.name
                ));
            }
        }
        if !plan
            .units
            .iter()
            .any(|u| u.needs.iter().any(|(v, ..)| *v == m.var))
        {
            warnings.push(format!(
                "model.{}: no member names `{}` (`url: {}` of an agent): nothing uses it",
                m.name, m.var, m.var
            ));
        }
        if let Some(s) = &m.storage {
            if !quantity(s) {
                bad(format!("model.{}.storage `{s}`: a quantity", m.name));
            }
        }
    }
    let _ = &mut bad;
    Verdict { problems, warnings }
}

fn is_private_host(u: &str) -> bool {
    let rest = u.split("://").nth(1).unwrap_or("");
    let host = rest.split(['/', ':']).next().unwrap_or("");
    !host.contains('.') // a service name in the same network
        || host.starts_with("10.")
        || host.starts_with("192.168.")
        || host.starts_with("172.")
}

// ---------------------------------------------------------------------------
// YAML

fn plain_ok(s: &str) -> bool {
    let Some(first) = s.chars().next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '/') {
        return false;
    }
    if !s
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '/' | '-'))
    {
        return false;
    }
    !matches!(
        s.to_ascii_lowercase().as_str(),
        "true" | "false" | "yes" | "no" | "on" | "off" | "null" | "y" | "n" | "inf" | "nan"
    )
}

fn scalar(v: &Value) -> String {
    match v {
        Value::String(s) if plain_ok(s) => s.clone(),
        Value::String(s) => serde_json::to_string(s).unwrap_or_default(),
        Value::Null => "null".into(),
        other => other.to_string(),
    }
}

fn key(k: &str) -> String {
    if plain_ok(k) {
        k.to_string()
    } else {
        serde_json::to_string(k).unwrap_or_default()
    }
}

fn emit(v: &Value, indent: usize, out: &mut String) {
    let pad = " ".repeat(indent);
    match v {
        Value::Object(m) if !m.is_empty() => {
            for (k, x) in m {
                emit_entry(&pad, &key(k), x, indent, out);
            }
        }
        Value::Array(a) if !a.is_empty() => {
            for x in a {
                match x {
                    Value::Object(m) if !m.is_empty() => {
                        let mut first = true;
                        for (k, y) in m {
                            let lead = if first {
                                format!("{pad}- ")
                            } else {
                                format!("{pad}  ")
                            };
                            first = false;
                            emit_entry(&lead, &key(k), y, indent + 2, out);
                        }
                    }
                    Value::Array(b) if !b.is_empty() => {
                        out.push_str(&format!("{pad}-\n"));
                        emit(x, indent + 2, out);
                    }
                    _ => out.push_str(&format!("{pad}- {}\n", flow(x))),
                }
            }
        }
        _ => out.push_str(&format!("{pad}{}\n", flow(v))),
    }
}

/// A scalar, or an empty list or map.
fn flow(v: &Value) -> String {
    match v {
        Value::Object(_) => "{}".into(),
        Value::Array(_) => "[]".into(),
        other => scalar(other),
    }
}

fn emit_entry(lead: &str, k: &str, x: &Value, indent: usize, out: &mut String) {
    match x {
        Value::Object(m) if !m.is_empty() => {
            out.push_str(&format!("{lead}{k}:\n"));
            emit(x, indent + 2, out);
        }
        Value::Array(a) if !a.is_empty() => {
            out.push_str(&format!("{lead}{k}:\n"));
            emit(x, indent + 2, out);
        }
        _ => out.push_str(&format!("{lead}{k}: {}\n", flow(x))),
    }
}

/// A value as a YAML document.
pub fn yaml(v: &Value) -> String {
    let mut out = String::new();
    emit(v, 0, &mut out);
    out
}

fn docs(header: &str, items: &[Value]) -> String {
    let mut out = String::new();
    for l in header.lines() {
        out.push_str(&format!("# {l}\n").replace("# \n", "#\n"));
    }
    for v in items {
        out.push_str("---\n");
        out.push_str(&yaml(v));
    }
    out
}

// ---------------------------------------------------------------------------
// The files

pub struct Output {
    /// Each file, by its path under the output folder.
    pub files: Vec<(String, String)>,
    /// What whoever deploys should know; said once.
    pub notes: Vec<String>,
    /// The commands that build and start it.
    pub commands: Vec<String>,
    /// The folder the image is built from, seen from the output folder.
    pub context: String,
}

pub fn dockerfile(plan: &Plan) -> String {
    let l = &plan.layers;
    let mut vars: Vec<(String, String)> = vec![];
    for u in &plan.units {
        for (v, who, ..) in &u.needs {
            match vars.iter_mut().find(|(x, _)| x == v) {
                Some((_, w)) => {
                    if !w.contains(&u.name) {
                        w.push_str(&format!(", {}", u.name));
                    }
                }
                None => vars.push((v.clone(), format!("{} ({who})", u.name))),
            }
        }
    }
    let listed: String = if vars.is_empty() {
        "#   (the programs name none)\n".into()
    } else {
        vars.iter()
            .map(|(v, w)| format!("#   {v:<24} {w}\n"))
            .collect()
    };
    format!(
        r#"# Written by `leash deploy`. One image for every member of {}, on the engine's:
# each container serves the member its command names.
#
# The engine's image is built once, from Leash's repository:
#   docker build -t leash <the leash repository>
ARG LEASH_IMAGE=leash
FROM ${{LEASH_IMAGE}}

WORKDIR /app
COPY . /app

# The image is not built if the compiler refuses a member or one of the
# tests fails. Tests play with no model, no key and no network.
RUN leash check /app && leash test /app

# Runs live outside the image, in a volume of the member's own.
VOLUME /runs
{}{}{}
# Keys and addresses are the machine's: given when the container starts,
# never copied into the image. `.env` stays out of it.
{listed}
EXPOSE {PORT}
ENTRYPOINT ["leash"]
CMD ["serve", "/app", "--host", "0.0.0.0", "--port", "{PORT}", "--runs", "/runs"]
"#,
        plan.workspace.as_deref().unwrap_or(&plan.spec.name),
        l.models_env,
        l.servers_env,
        l.out_env
    )
}

fn dockerignore(ignored_out: Option<String>) -> String {
    let mut s = String::from(
        "# Written by `leash deploy`: what stays out of the image.\n# Keys and addresses are given to the container, not built into it.\n.env\n.env.*\n!.env.example\n*.jsonl\n*.jsonl.playing\nruns/\nout/\n.git/\ntarget/\nnode_modules/\n# What `leash fetch` fetched is part of the program; the rest of .leash is not.\n.leash/*\n!.leash/packages/\n!.leash/documents/\n",
    );
    if let Some(o) = ignored_out {
        s.push_str(&format!("{o}/\n"));
    }
    s
}

/// The command a member's container runs.
fn command(plan: &Plan, unit: &Unit, target: Target) -> Vec<String> {
    let _ = target;
    let m = plan.member(&unit.name);
    let path = if unit.rel == "." {
        "/app".to_string()
    } else {
        format!("/app/{}", unit.rel)
    };
    let mut c: Vec<String> = [
        "serve", &path, "--host", "0.0.0.0", "--port", "7700", "--runs", "/runs",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    if let Some(n) = m.max_runs.or(plan.spec.max_runs) {
        c.push("--max-runs".into());
        c.push(n.to_string());
    }
    c
}

pub fn generate(plan: &Plan, target: Target, out_dir: &Path, apply_note: bool) -> Output {
    let _ = apply_note;
    let context = relative(out_dir, &plan.root);
    let into_context = relative(&plan.root, out_dir);
    let ignored =
        (!into_context.starts_with("..") && into_context != ".").then(|| into_context.clone());
    let mut files = vec![
        ("Dockerfile".to_string(), dockerfile(plan)),
        ("Dockerfile.dockerignore".to_string(), dockerignore(ignored)),
    ];
    let mut notes = vec![];
    let image = plan.spec.image.clone();
    let tag = image
        .clone()
        .unwrap_or_else(|| format!("{}:latest", plan.spec.name));
    let mut commands = vec![
        "docker build -t leash <the leash repository>    # the engine's image, once".to_string(),
        format!(
            "docker build -f {}/Dockerfile -t {tag} {}",
            if out_dir.is_absolute() {
                out_dir.display().to_string()
            } else {
                relative(Path::new("."), out_dir)
            },
            if plan.root.is_absolute() {
                plan.root.display().to_string()
            } else {
                relative(Path::new("."), &plan.root)
            },
        ),
    ];
    if plan.layers.local {
        notes.push("some agents run a model on the machine itself: the member's container builds the model server at its first start (minutes, once) and keeps it with the models in a volume. For a shared or faster one, make the agent `provider: openai` with `url: VAR` and give a [model.NAME] (a llama.cpp or vLLM server of this deployment, or one that exists, as vLLM on AWS Inferentia)".to_string());
    }
    match target {
        Target::Compose => compose(
            plan,
            out_dir,
            &context,
            &mut files,
            &mut notes,
            &mut commands,
        ),
        Target::Kubernetes => kubernetes(plan, &mut files, &mut notes, &mut commands),
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Output {
        files,
        notes,
        commands,
        context,
    }
}

fn secret_env(secret: &str, var: &str) -> Value {
    json!({"name": var, "valueFrom": {"secretKeyRef": {"name": secret, "key": var}}})
}

// -- compose ----------------------------------------------------------------

fn compose(
    plan: &Plan,
    out_dir: &Path,
    context: &str,
    files: &mut Vec<(String, String)>,
    notes: &mut Vec<String>,
    commands: &mut Vec<String>,
) {
    let spec = &plan.spec;
    let target = Target::Compose;
    let mut services = Map::new();
    let mut volumes = Map::new();
    let nats = spec.nats.as_ref();
    let nk_dir = "keys";
    let build = json!({"context": context, "dockerfile": format!("{}/Dockerfile", relative(&plan.root, out_dir)),
        "args": {"LEASH_IMAGE": "${LEASH_IMAGE:-leash}"}});
    let mut port = PORT + 1;
    for u in &plan.units {
        let m = plan.member(&u.name);
        let name = container::image_name(&u.name);
        let mut env = Map::new();
        for (var, src) in plan.env_of(u, target) {
            let val = match src {
                Source::Secret => Value::String(format!("${{{var}:?set {var}}}")),
                Source::Value(v) => Value::String(v.replace('$', "$$")),
            };
            env.insert(var, val);
        }
        let mut vols = vec![json!(format!("{name}-runs:/runs"))];
        volumes.insert(format!("{name}-runs"), json!({}));
        if u.local {
            vols.push(json!(format!("{name}-models:/models")));
            volumes.insert(format!("{name}-models"), json!({}));
        }
        if u.makes {
            vols.push(json!(format!("{name}-out:/out")));
            volumes.insert(format!("{name}-out"), json!({}));
        }
        if let Some(t) = &m.tenants {
            let from = plan.file.parent().unwrap_or(Path::new("")).join(t);
            vols.push(json!(format!(
                "{}:/app/{}/tenants:ro",
                relative(out_dir, &from),
                u.rel
            )
            .replace("/app/./", "/app/")));
        }
        let mut depends = vec![];
        if let Some(n) = nats {
            if let Some(url) = plan.transport(target) {
                env.insert("LEASH_TRANSPORT".into(), json!(url));
            }
            if (n.deploy || n.ca_secret.is_some() || n.tls_secret.is_some() || n.issuer.is_some())
                && (n.trust_ca || n.deploy)
            {
                env.insert("LEASH_NATS_CA".into(), json!("/nats/ca.pem"));
                vols.push(json!("./nats/ca.pem:/nats/ca.pem:ro"));
            }
            if n.nkey_secret.is_some() || n.deploy {
                env.insert(
                    "LEASH_NATS_NKEY".into(),
                    json!(format!("/keys/{}.seed", u.name)),
                );
                vols.push(json!(format!(
                    "./{nk_dir}/{}.seed:/keys/{}.seed:ro",
                    u.name, u.name
                )));
            }
            if n.creds_secret.is_some() {
                env.insert(
                    "LEASH_NATS_CREDS".into(),
                    json!(format!("/keys/{}.creds", u.name)),
                );
                vols.push(json!(format!(
                    "./{nk_dir}/{}.creds:/keys/{}.creds:ro",
                    u.name, u.name
                )));
            }
            if n.deploy {
                depends.push("nats");
            }
        }
        for s in &spec.models {
            if s.image.is_some() && u.needs.iter().any(|(v, ..)| *v == s.var) {
                depends.push(&s.name);
            }
        }
        let mut svc = Map::new();
        svc.insert(
            "image".into(),
            json!(spec
                .image
                .clone()
                .unwrap_or_else(|| format!("{}:latest", spec.name))),
        );
        svc.insert("build".into(), build.clone());
        // One copy: the same name each time, so the container that replaces
        // it takes its runs over at once. Several: each keeps the name the
        // engine gives it, since a run's mark says which machine walks it.
        if m.replicas > 1 {
            svc.insert("deploy".into(), json!({"replicas": m.replicas}));
        } else {
            svc.insert("hostname".into(), json!(name));
        }
        svc.insert("init".into(), json!(true));
        svc.insert("command".into(), json!(command(plan, u, target)));
        svc.insert("environment".into(), Value::Object(env));
        svc.insert("volumes".into(), Value::Array(vols));
        if !depends.is_empty() {
            svc.insert("depends_on".into(), json!(depends));
        }
        if m.expose {
            if m.replicas > 1 {
                let last = port + m.replicas as u16 - 1;
                svc.insert(
                    "ports".into(),
                    json!([format!("127.0.0.1:{port}-{last}:{PORT}")]),
                );
                port = last + 1;
            } else {
                svc.insert("ports".into(), json!([format!("127.0.0.1:{port}:{PORT}")]));
                port += 1;
            }
        }
        svc.insert("read_only".into(), json!(!u.writes));
        svc.insert("tmpfs".into(), json!(["/tmp"]));
        svc.insert("cap_drop".into(), json!(["ALL"]));
        svc.insert("security_opt".into(), json!(["no-new-privileges:true"]));
        svc.insert("restart".into(), json!("unless-stopped"));
        // `leash serve` drains in 25 seconds when stopped: it is given 30
        // before it is killed.
        svc.insert("stop_grace_period".into(), json!("30s"));
        services.insert(name, Value::Object(svc));
    }
    if let Some(n) = nats.filter(|n| n.deploy) {
        services.insert(
            "nats".into(),
            json!({"image": "nats:2-alpine", "command": ["-c", "/nats/nats.conf"],
                "volumes": ["nats-data:/data", "./nats:/nats:ro"],
                "user": format!("{UID}:{UID}"), "read_only": true, "cap_drop": ["ALL"],
                "security_opt": ["no-new-privileges:true"], "restart": "unless-stopped"}),
        );
        volumes.insert("nats-data".into(), json!({}));
        files.push(("nats/nats.conf".into(), nats_conf(n, "/nats", true)));
        notes.push("NATS: put the certificate of `nats` in nats/server.pem and nats/server.key and its CA in nats/ca.pem, and each member's NKey seed in keys/<member>.seed (never in a repository: both folders are the machine's). The public keys are in nats/nats.conf".to_string());
    } else if nats.is_some() {
        notes.push("NATS: the seeds (keys/<member>.seed) or .creds files are the machine's, beside compose.yaml; a CA, if the server's is private, is nats/ca.pem".to_string());
    }
    for s in &spec.models {
        if s.image.is_none() {
            continue;
        }
        let mut svc = Map::new();
        svc.insert("image".into(), json!(s.image));
        svc.insert("command".into(), json!(s.args));
        let mut env = Map::new();
        for e in &s.env {
            env.insert(e.clone(), json!(format!("${{{e}:?set {e}}}")));
        }
        if !env.is_empty() {
            svc.insert("environment".into(), Value::Object(env));
        }
        if s.storage.is_some() {
            svc.insert(
                "volumes".into(),
                json!([format!(
                    "{}-cache:{}",
                    container::image_name(&s.name),
                    s.cache_path
                )]),
            );
            volumes.insert(
                format!("{}-cache", container::image_name(&s.name)),
                json!({}),
            );
        }
        svc.insert("restart".into(), json!("unless-stopped"));
        services.insert(container::image_name(&s.name), Value::Object(svc));
    }
    let mut top = Map::new();
    top.insert("name".into(), json!(spec.name));
    top.insert("services".into(), Value::Object(services));
    top.insert("volumes".into(), Value::Object(volumes));
    let header = "Written by `leash deploy`; written again each time, so a change goes in deploy.toml.\nKeys are taken from the shell that starts compose, or the `.env` beside this file: only their names are here.\n  docker compose up -d";
    files.push((
        "compose.yaml".into(),
        docs_free(header, &Value::Object(top)),
    ));
    commands.push(format!(
        "docker compose -f {}/compose.yaml up -d",
        out_dir.display()
    ));
    if spec.ingress.is_some() {
        notes.push("[ingress] is for Kubernetes: with compose, put a proxy with TLS in front of the published ports (127.0.0.1 only)".to_string());
    }
}

/// One document, with a header of comments and no `---`.
fn docs_free(header: &str, v: &Value) -> String {
    let mut out = String::new();
    for l in header.lines() {
        out.push_str(&format!("# {l}\n"));
    }
    out.push_str(&yaml(v));
    out
}

fn nats_conf(n: &Nats, dir: &str, compose: bool) -> String {
    let (cert, keyf) = if compose {
        (format!("{dir}/server.pem"), format!("{dir}/server.key"))
    } else {
        (format!("{dir}/tls.crt"), format!("{dir}/tls.key"))
    };
    let mut users = String::new();
    for (m, k) in &n.nkeys {
        users.push_str(&format!("    {{ nkey: {k} }}  # {m}\n"));
    }
    format!(
        "# Written by `leash deploy`: JetStream, TLS, and the members as NKey users.\nport: 4222\nhttp: 8222\njetstream {{\n  store_dir: /data\n}}\ntls {{\n  cert_file: \"{cert}\"\n  key_file: \"{keyf}\"\n}}\nauthorization {{\n  users: [\n{users}  ]\n}}\n"
    )
}

// -- kubernetes ---------------------------------------------------------------

fn labels(plan: &Plan, component: &str) -> Value {
    json!({"app.kubernetes.io/name": "leash", "app.kubernetes.io/instance": plan.spec.name,
        "app.kubernetes.io/component": component, "app.kubernetes.io/part-of": plan.spec.name})
}

fn meta(plan: &Plan, name: &str, component: &str) -> Value {
    let mut m = Map::new();
    m.insert("name".into(), json!(name));
    if let Some(ns) = &plan.spec.namespace {
        m.insert("namespace".into(), json!(ns));
    }
    m.insert("labels".into(), labels(plan, component));
    Value::Object(m)
}

fn selector(plan: &Plan, component: &str) -> Value {
    json!({"app.kubernetes.io/instance": plan.spec.name, "app.kubernetes.io/component": component})
}

fn pvc(name: &str, size: &str, class: &Option<String>) -> Value {
    let mut spec = Map::new();
    spec.insert("accessModes".into(), json!(["ReadWriteOnce"]));
    spec.insert("resources".into(), json!({"requests": {"storage": size}}));
    if let Some(c) = class {
        spec.insert("storageClassName".into(), json!(c));
    }
    json!({"metadata": {"name": name}, "spec": Value::Object(spec)})
}

fn kubernetes(
    plan: &Plan,
    files: &mut Vec<(String, String)>,
    notes: &mut Vec<String>,
    commands: &mut Vec<String>,
) {
    let spec = &plan.spec;
    let target = Target::Kubernetes;
    let image = spec.image.clone().unwrap_or_default();
    let nats = spec.nats.as_ref();
    let mut resources: Vec<String> = vec![];
    let note_header =
        "Written by `leash deploy` from deploy.toml; written again each time: a change goes there.";

    if let Some(ns) = &spec.namespace {
        files.push((
            "00-namespace.yaml".into(),
            docs(note_header, &[json!({"apiVersion": "v1", "kind": "Namespace", "metadata": {"name": ns, "labels": labels(plan, "namespace")}})]),
        ));
        resources.push("00-namespace.yaml".into());
    }

    // NATS.
    let nats_name = format!("{}-nats", spec.name);
    let nkey_secret = nats.and_then(|n| {
        n.nkey_secret
            .clone()
            .or_else(|| n.deploy.then(|| format!("{}-nats-nkeys", spec.name)))
    });
    let tls_secret = nats.and_then(|n| {
        n.tls_secret
            .clone()
            .or_else(|| n.issuer.as_ref().map(|_| format!("{}-nats-tls", spec.name)))
    });
    if let Some(n) = nats.filter(|n| n.deploy) {
        let mut items: Vec<Value> = vec![];
        if let Some((kind, issuer)) = &n.issuer {
            let ns = spec.namespace.clone();
            let mut dns = vec![nats_name.clone()];
            if let Some(ns) = &ns {
                dns.push(format!("{nats_name}.{ns}"));
                dns.push(format!("{nats_name}.{ns}.svc"));
                dns.push(format!("{nats_name}.{ns}.svc.cluster.local"));
            }
            items.push(
                json!({"apiVersion": "cert-manager.io/v1", "kind": "Certificate",
                "metadata": meta(plan, &format!("{}-nats-tls", spec.name), "nats"),
                "spec": {"secretName": format!("{}-nats-tls", spec.name), "dnsNames": dns,
                    "usages": ["server auth", "client auth"],
                    "privateKey": {"algorithm": "ECDSA", "size": 256},
                    "issuerRef": {"group": "cert-manager.io", "kind": kind, "name": issuer}}}),
            );
        }
        items.push(json!({"apiVersion": "v1", "kind": "ConfigMap", "metadata": meta(plan, &format!("{nats_name}-config"), "nats"),
            "data": {"nats.conf": nats_conf(n, "/etc/nats-tls", false)}}));
        items.push(json!({"apiVersion": "v1", "kind": "Service", "metadata": meta(plan, &nats_name, "nats"),
            "spec": {"selector": selector(plan, "nats"), "ports": [{"name": "client", "port": 4222, "targetPort": "client"}]}}));
        let probe = |delay: u32| json!({"httpGet": {"path": "/healthz", "port": "monitor"}, "initialDelaySeconds": delay, "periodSeconds": 10});
        items.push(json!({"apiVersion": "apps/v1", "kind": "StatefulSet", "metadata": meta(plan, &nats_name, "nats"),
            "spec": {"serviceName": nats_name, "replicas": 1, "selector": {"matchLabels": selector(plan, "nats")},
                "template": {"metadata": {"labels": labels(plan, "nats")},
                    "spec": {"automountServiceAccountToken": false,
                        "securityContext": {"runAsNonRoot": true, "runAsUser": UID, "runAsGroup": UID, "fsGroup": UID, "seccompProfile": {"type": "RuntimeDefault"}},
                        "containers": [{"name": "nats", "image": "nats:2-alpine", "args": ["-c", "/etc/nats/nats.conf"],
                            "ports": [{"name": "client", "containerPort": 4222}, {"name": "monitor", "containerPort": 8222}],
                            "readinessProbe": probe(2), "livenessProbe": probe(10),
                            "resources": {"requests": {"cpu": "100m", "memory": "128Mi"}, "limits": {"cpu": "1", "memory": "512Mi"}},
                            "securityContext": {"allowPrivilegeEscalation": false, "readOnlyRootFilesystem": true, "capabilities": {"drop": ["ALL"]}},
                            "volumeMounts": [{"name": "data", "mountPath": "/data"},
                                {"name": "config", "mountPath": "/etc/nats", "readOnly": true},
                                {"name": "tls", "mountPath": "/etc/nats-tls", "readOnly": true}]}],
                        "volumes": [{"name": "config", "configMap": {"name": format!("{nats_name}-config")}},
                            {"name": "tls", "secret": {"secretName": tls_secret.clone().unwrap_or_default()}}]}},
                "volumeClaimTemplates": [pvc("data", &n.storage, &None)]}}));
        files.push(("nats.yaml".into(), docs(note_header, &items)));
        resources.push("nats.yaml".into());
    }

    // Model servers of the deployment.
    for s in spec.models.iter().filter(|s| s.image.is_some()) {
        let rn = format!("{}-{}", spec.name, container::image_name(&s.name));
        let comp = format!("model-{}", container::image_name(&s.name));
        let mut items: Vec<Value> = vec![];
        let mut mounts = vec![];
        let mut vols = vec![];
        if let Some(size) = &s.storage {
            items.push(json!({"apiVersion": "v1", "kind": "PersistentVolumeClaim",
                "metadata": meta(plan, &format!("{rn}-cache"), &comp),
                "spec": pvc("x", size, &None)["spec"].clone()}));
            mounts.push(json!({"name": "cache", "mountPath": s.cache_path}));
            vols.push(json!({"name": "cache", "persistentVolumeClaim": {"claimName": format!("{rn}-cache")}}));
        }
        mounts.push(json!({"name": "shm", "mountPath": "/dev/shm"}));
        vols.push(json!({"name": "shm", "emptyDir": {"medium": "Memory"}}));
        let mut c = Map::new();
        c.insert("name".into(), json!("server"));
        c.insert("image".into(), json!(s.image));
        if !s.args.is_empty() {
            c.insert("args".into(), json!(s.args));
        }
        c.insert(
            "ports".into(),
            json!([{"name": "http", "containerPort": s.port}]),
        );
        let env: Vec<Value> = s
            .env
            .iter()
            .map(|e| secret_env(&spec.secrets_name, e))
            .collect();
        if !env.is_empty() {
            c.insert("env".into(), Value::Array(env));
        }
        let mut limits = Map::new();
        for (k, v) in &s.limits {
            limits.insert(k.clone(), json!(v));
        }
        if !limits.is_empty() {
            c.insert("resources".into(), json!({"limits": Value::Object(limits)}));
        }
        c.insert(
            "startupProbe".into(),
            json!({"tcpSocket": {"port": "http"}, "periodSeconds": 10, "failureThreshold": 180}),
        );
        c.insert(
            "readinessProbe".into(),
            json!({"tcpSocket": {"port": "http"}, "periodSeconds": 10}),
        );
        c.insert(
            "securityContext".into(),
            json!({"allowPrivilegeEscalation": false, "capabilities": {"drop": ["ALL"]}}),
        );
        c.insert("volumeMounts".into(), Value::Array(mounts));
        items.push(json!({"apiVersion": "v1", "kind": "Service", "metadata": meta(plan, &rn, &comp),
            "spec": {"selector": selector(plan, &comp), "ports": [{"name": "http", "port": s.port, "targetPort": "http"}]}}));
        items.push(json!({"apiVersion": "apps/v1", "kind": "Deployment", "metadata": meta(plan, &rn, &comp),
            "spec": {"replicas": 1, "strategy": {"type": "Recreate"}, "selector": {"matchLabels": selector(plan, &comp)},
                "template": {"metadata": {"labels": labels(plan, &comp)},
                    "spec": {"automountServiceAccountToken": false,
                        "securityContext": {"seccompProfile": {"type": "RuntimeDefault"}},
                        "containers": [Value::Object(c)], "volumes": vols}}}}));
        let file = format!("model-{}.yaml", container::image_name(&s.name));
        files.push((file.clone(), docs(note_header, &items)));
        resources.push(file);
    }

    // Members.
    let mut ingress_rules: Vec<(String, Vec<(String, String)>)> = vec![]; // host -> (path, service)
    for u in &plan.units {
        let m = plan.member(&u.name);
        let rn = plan.res(u);
        let comp = container::image_name(&u.name);
        let mut env: Vec<Value> = vec![];
        for (var, src) in plan.env_of(u, target) {
            env.push(match src {
                Source::Secret => secret_env(&spec.secrets_name, &var),
                Source::Value(v) => json!({"name": var, "value": v}),
            });
        }
        let mut mounts = vec![
            json!({"name": "runs", "mountPath": "/runs"}),
            json!({"name": "tmp", "mountPath": "/tmp"}),
        ];
        let mut vols = vec![json!({"name": "tmp", "emptyDir": {}})];
        let mut claims = vec![];
        let mut items: Vec<Value> = vec![];
        // One pod: its volumes are its own (a claim template). Several: the
        // runs, and what they made, are one volume every pod mounts, which
        // the validation has made sure is ReadWriteMany.
        let volume = |name: &str,
                      size: &str,
                      claims: &mut Vec<Value>,
                      vols: &mut Vec<Value>,
                      items: &mut Vec<Value>| {
            if m.replicas > 1 {
                let claim = format!("{rn}-{name}");
                let mut c = pvc(name, size, &m.storage_class);
                c["spec"]["accessModes"] = json!(["ReadWriteMany"]);
                items.push(json!({"apiVersion": "v1", "kind": "PersistentVolumeClaim",
                    "metadata": meta(plan, &claim, &comp), "spec": c["spec"].clone()}));
                vols.push(json!({"name": name, "persistentVolumeClaim": {"claimName": claim}}));
            } else {
                let mut c = pvc(name, size, &m.storage_class);
                if let Some(a) = &m.runs_access {
                    c["spec"]["accessModes"] = json!([a]);
                }
                claims.push(c);
            }
        };
        volume("runs", &m.storage, &mut claims, &mut vols, &mut items);
        if u.local {
            mounts.push(json!({"name": "models", "mountPath": "/models"}));
            claims.push(pvc("models", &m.models_storage, &m.storage_class));
        }
        if u.makes {
            mounts.push(json!({"name": "out", "mountPath": "/out"}));
            volume("out", &m.storage, &mut claims, &mut vols, &mut items);
        }
        if let Some(t) = &m.tenants {
            let dir = plan.file.parent().unwrap_or(Path::new("")).join(t);
            let mut data = Map::new();
            let mut names: Vec<PathBuf> = std::fs::read_dir(&dir)
                .map(|rd| rd.flatten().map(|e| e.path()).collect())
                .unwrap_or_default();
            names.sort();
            for p in names
                .iter()
                .filter(|p| p.extension().is_some_and(|x| x == "json"))
            {
                if let (Some(n), Ok(text)) = (p.file_name(), std::fs::read_to_string(p)) {
                    data.insert(n.to_string_lossy().to_string(), Value::String(text));
                }
            }
            items.push(json!({"apiVersion": "v1", "kind": "ConfigMap", "metadata": meta(plan, &format!("{rn}-tenants"), &comp),
                "data": Value::Object(data)}));
            let at = if u.rel == "." {
                "/app/tenants".to_string()
            } else {
                format!("/app/{}/tenants", u.rel)
            };
            mounts.push(json!({"name": "tenants", "mountPath": at, "readOnly": true}));
            vols.push(json!({"name": "tenants", "configMap": {"name": format!("{rn}-tenants")}}));
        }
        if let Some(n) = nats {
            if let Some(url) = plan.transport(target) {
                env.push(json!({"name": "LEASH_TRANSPORT", "value": url}));
            }
            let ca = match (&tls_secret, &n.ca_secret) {
                (Some(s), _) if n.trust_ca => Some(s.clone()),
                (None, Some(s)) => Some(s.clone()),
                _ => None,
            };
            if let Some(s) = ca {
                env.push(json!({"name": "LEASH_NATS_CA", "value": "/nats-tls/ca.crt"}));
                mounts
                    .push(json!({"name": "nats-tls", "mountPath": "/nats-tls", "readOnly": true}));
                vols.push(json!({"name": "nats-tls", "secret": {"secretName": s, "items": [{"key": "ca.crt", "path": "ca.crt"}]}}));
            }
            if let Some(s) = &nkey_secret {
                env.push(json!({"name": "LEASH_NATS_NKEY", "value": format!("/nats-keys/{}.seed", u.name)}));
                mounts.push(
                    json!({"name": "nats-keys", "mountPath": "/nats-keys", "readOnly": true}),
                );
                vols.push(json!({"name": "nats-keys", "secret": {"secretName": s, "defaultMode": 0o400,
                    "items": [{"key": format!("{}.seed", u.name), "path": format!("{}.seed", u.name)}]}}));
            }
            if let Some(s) = &n.creds_secret {
                env.push(json!({"name": "LEASH_NATS_CREDS", "value": format!("/nats-keys/{}.creds", u.name)}));
                mounts.push(
                    json!({"name": "nats-keys", "mountPath": "/nats-keys", "readOnly": true}),
                );
                vols.push(json!({"name": "nats-keys", "secret": {"secretName": s, "defaultMode": 0o400,
                    "items": [{"key": format!("{}.creds", u.name), "path": format!("{}.creds", u.name)}]}}));
            }
        }
        let probe = |path: &str, extra: Value| {
            let mut p = Map::new();
            p.insert("httpGet".into(), json!({"path": path, "port": "http"}));
            if let Value::Object(e) = extra {
                p.extend(e);
            }
            Value::Object(p)
        };
        let container_v = json!({"name": "leash", "image": image, "args": command(plan, u, target),
            "ports": [{"name": "http", "containerPort": PORT}],
            "env": env,
            "resources": {"requests": {"cpu": m.cpu, "memory": m.memory}, "limits": {"cpu": m.cpu_limit, "memory": m.memory_limit}},
            "startupProbe": probe("/ready", json!({"periodSeconds": 5, "failureThreshold": 120})),
            "readinessProbe": probe("/ready", json!({"periodSeconds": 10})),
            "livenessProbe": probe("/health", json!({"periodSeconds": 20, "failureThreshold": 3})),
            "securityContext": {"allowPrivilegeEscalation": false, "readOnlyRootFilesystem": !u.writes, "capabilities": {"drop": ["ALL"]}},
            "volumeMounts": mounts});
        items.push(json!({"apiVersion": "v1", "kind": "Service", "metadata": meta(plan, &rn, &comp),
            "spec": {"selector": selector(plan, &comp), "ports": [{"name": "http", "port": PORT, "targetPort": "http"}]}}));
        items.push(json!({"apiVersion": "apps/v1", "kind": "StatefulSet", "metadata": meta(plan, &rn, &comp),
            "spec": {"serviceName": rn, "replicas": m.replicas,
                "selector": {"matchLabels": selector(plan, &comp)},
                "updateStrategy": {"type": "RollingUpdate"},
                "template": {"metadata": {"labels": labels(plan, &comp)},
                    "spec": {"automountServiceAccountToken": false, "terminationGracePeriodSeconds": 30,
                        "securityContext": {"runAsNonRoot": true, "runAsUser": UID, "runAsGroup": UID, "fsGroup": UID, "seccompProfile": {"type": "RuntimeDefault"}},
                        "containers": [container_v], "volumes": vols}},
                "volumeClaimTemplates": claims}}));
        if let Some(set) = items.last_mut() {
            if set["spec"]["volumeClaimTemplates"]
                .as_array()
                .is_some_and(|c| c.is_empty())
            {
                set["spec"]
                    .as_object_mut()
                    .map(|o| o.remove("volumeClaimTemplates"));
            }
        }
        let file = format!("member-{comp}.yaml");
        files.push((file.clone(), docs(note_header, &items)));
        resources.push(file);
        if m.expose {
            match (&m.host, &spec.ingress) {
                (Some(h), _) => ingress_rules.push((h.clone(), vec![("/".into(), rn.clone())])),
                (None, Some(i)) => match ingress_rules.iter_mut().find(|(h, _)| *h == i.host) {
                    Some((_, p)) => p.push((format!("/{comp}"), rn.clone())),
                    None => {
                        ingress_rules.push((i.host.clone(), vec![(format!("/{comp}"), rn.clone())]))
                    }
                },
                _ => {}
            }
        }
    }

    // Ingress.
    if let Some(i) = spec.ingress.as_ref().filter(|_| !ingress_rules.is_empty()) {
        let secret = i
            .tls_secret
            .clone()
            .unwrap_or_else(|| format!("{}-web-tls", spec.name));
        let mut ann = Map::new();
        if let Some(c) = &i.cluster_issuer {
            ann.insert("cert-manager.io/cluster-issuer".into(), json!(c));
        }
        if let Some(c) = &i.issuer {
            ann.insert("cert-manager.io/issuer".into(), json!(c));
        }
        let nginx = i.class.as_deref() == Some("nginx");
        if nginx
            && ingress_rules
                .iter()
                .any(|(h, p)| *h == i.host && p.iter().any(|(path, _)| path != "/"))
        {
            ann.insert(
                "nginx.ingress.kubernetes.io/use-regex".into(),
                json!("true"),
            );
            ann.insert(
                "nginx.ingress.kubernetes.io/rewrite-target".into(),
                json!("/$2"),
            );
        }
        let mut rules = vec![];
        let mut hosts = vec![];
        for (host, paths) in &ingress_rules {
            hosts.push(host.clone());
            let shared = *host == i.host && nginx && paths.iter().any(|(p, _)| p != "/");
            let ps: Vec<Value> = paths
                .iter()
                .map(|(p, svc)| {
                    let (path, kind) = if shared && p != "/" {
                        (format!("{p}(/|$)(.*)"), "ImplementationSpecific")
                    } else {
                        (p.clone(), "Prefix")
                    };
                    json!({"path": path, "pathType": kind, "backend": {"service": {"name": svc, "port": {"name": "http"}}}})
                })
                .collect();
            rules.push(json!({"host": host, "http": {"paths": ps}}));
        }
        let mut meta_v = meta(plan, &spec.name, "ingress");
        if !ann.is_empty() {
            meta_v["annotations"] = Value::Object(ann);
        }
        let mut sp = Map::new();
        if let Some(c) = &i.class {
            sp.insert("ingressClassName".into(), json!(c));
        }
        sp.insert(
            "tls".into(),
            json!([{"hosts": hosts, "secretName": secret}]),
        );
        sp.insert("rules".into(), Value::Array(rules));
        files.push((
            "ingress.yaml".into(),
            docs(note_header, &[json!({"apiVersion": "networking.k8s.io/v1", "kind": "Ingress", "metadata": meta_v, "spec": Value::Object(sp)})]),
        ));
        resources.push("ingress.yaml".into());
    }

    // Kustomization, and the example of what the cluster must hold.
    resources.sort();
    files.push((
        "kustomization.yaml".into(),
        docs_free(
            note_header,
            &json!({"apiVersion": "kustomize.config.k8s.io/v1beta1", "kind": "Kustomization", "resources": resources}),
        ),
    ));
    files.push((
        "examples/secrets.example.yaml".into(),
        secrets_example(plan, nkey_secret.as_deref(), tls_secret.as_deref()),
    ));
    let out = "<out>";
    commands.push("kubectl apply -f <out>/examples/secrets.example.yaml    # after replacing every REPLACE_ME, or make the Secrets as you keep yours".to_string());
    commands.push(format!("kubectl apply -k {out}"));
    notes.push(format!(
        "Secrets are not here: the cluster must hold `{}` (keys {}){}. `examples/secrets.example.yaml` shows their shape with placeholders and is not part of the kustomization",
        spec.secrets_name,
        spec.secret_keys.join(", "),
        match (&nkey_secret, nats) {
            (Some(s), _) => format!(", and `{s}` (keys: <member>.seed)"),
            _ => String::new(),
        }
    ));
    if let Some(ns) = &spec.namespace {
        notes.push(format!(
            "namespace `{ns}` is made by 00-namespace.yaml; the Secrets go in it"
        ));
    }
    if spec.ingress.is_some() {
        notes.push("the ingress speaks to the members' own plain HTTP; the token (LEASH_TOKEN) is what lets a caller in, and TLS ends at the ingress".to_string());
    }
}

fn secrets_example(plan: &Plan, nkeys: Option<&str>, tls: Option<&str>) -> String {
    let spec = &plan.spec;
    let ns = spec.namespace.clone();
    let mk = |name: &str, data: Vec<String>| {
        let mut d = Map::new();
        for k in data {
            d.insert(k, json!("REPLACE_ME"));
        }
        let mut m = Map::new();
        m.insert("name".into(), json!(name));
        if let Some(ns) = &ns {
            m.insert("namespace".into(), json!(ns));
        }
        json!({"apiVersion": "v1", "kind": "Secret", "metadata": Value::Object(m), "type": "Opaque", "stringData": Value::Object(d)})
    };
    let mut items = vec![mk(&spec.secrets_name, spec.secret_keys.clone())];
    if let Some(n) = nkeys {
        items.push(mk(
            n,
            plan.units
                .iter()
                .map(|u| format!("{}.seed", u.name))
                .collect(),
        ));
    }
    let nats = spec.nats.as_ref();
    if let (Some(t), Some(n)) = (tls, nats) {
        if n.tls_secret.is_some() {
            items.push(mk(
                t,
                vec!["tls.crt".into(), "tls.key".into(), "ca.crt".into()],
            ));
        }
    }
    if let Some(n) = nats {
        if let Some(c) = &n.creds_secret {
            items.push(mk(
                c,
                plan.units
                    .iter()
                    .map(|u| format!("{}.creds", u.name))
                    .collect(),
            ));
        }
        if let Some(c) = &n.ca_secret {
            items.push(mk(c, vec!["ca.crt".into()]));
        }
    }
    docs(
        "Placeholders only. Fill in with the values of the machine that holds them (a secret manager, `kubectl create secret`),\nand never commit a file that holds the real ones. Not part of kustomization.yaml.",
        &items,
    )
}

// ---------------------------------------------------------------------------
// Pre-flight, diff and apply

/// What changes between what is there and what would be written.
pub fn diff(out_dir: &Path, files: &[(String, String)]) -> Vec<String> {
    let mut lines = vec![];
    let mut seen = BTreeSet::new();
    for (name, text) in files {
        seen.insert(name.clone());
        match std::fs::read_to_string(out_dir.join(name)) {
            Err(_) => lines.push(format!(
                "+ new file {name} ({} lines)",
                text.lines().count()
            )),
            Ok(old) if old == *text => {}
            Ok(old) => {
                lines.push(format!("~ changed {name}"));
                lines.extend(
                    line_diff(&old, text)
                        .into_iter()
                        .map(|l| format!("    {l}")),
                );
            }
        }
    }
    let mut stack = vec![out_dir.to_path_buf()];
    let mut there = vec![];
    while let Some(d) = stack.pop() {
        if let Ok(rd) = std::fs::read_dir(&d) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else {
                    there.push(relative(out_dir, &p));
                }
            }
        }
    }
    there.sort();
    for n in there {
        if !seen.contains(&n) {
            lines.push(format!("- no longer generated: {n} (left in place)"));
        }
    }
    lines
}

fn line_diff(old: &str, new: &str) -> Vec<String> {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let pre = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let suf = a[pre..]
        .iter()
        .rev()
        .zip(b[pre..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (a, b) = (&a[pre..a.len() - suf], &b[pre..b.len() - suf]);
    if a.len() * b.len() > 4_000_000 {
        return vec![format!("{} lines out, {} lines in", a.len(), b.len())];
    }
    // Longest common subsequence of what is left.
    let mut t = vec![vec![0u32; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            t[i][j] = if a[i] == b[j] {
                t[i + 1][j + 1] + 1
            } else {
                t[i + 1][j].max(t[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = vec![];
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            i += 1;
            j += 1;
        } else if j < b.len() && (i == a.len() || t[i][j + 1] >= t[i + 1][j]) {
            out.push(format!("+ {}", b[j]));
            j += 1;
        } else {
            out.push(format!("- {}", a[i]));
            i += 1;
        }
    }
    if out.len() > 60 {
        let n = out.len();
        out.truncate(60);
        out.push(format!("... {} more changed lines", n - 60));
    }
    out
}

/// Whether a command is on the PATH.
pub fn on_path(tool: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| {
        std::env::split_paths(&p).any(|d| {
            let f = d.join(tool);
            f.is_file()
        })
    })
}
