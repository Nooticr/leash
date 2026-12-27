//! Programs that run in a container: `tools box { image: "python:3.13"
//! allow: [python3, bash]  root: "work" }`.
//!
//! Each program of such a set is a tool as any program of the machine is
//! (`machine.rs`): it takes a list of arguments and answers what it printed.
//! It is started in a container of the image, by the program of this machine
//! that runs containers (`docker`, `podman` or `nerdctl`), and sees nothing
//! of the machine but the folders the set names. A set without `allow` is one
//! tool, of the set's own name: what the image starts by itself.
//!
//! Each call has a container of its own, or the whole run has one
//! (`container: per run`), in which what one call installs or writes is
//! there for the next.
//!
//! The container of a call is known by the call's key. A run played again
//! after its engine died in the middle of a call finds the container it had
//! begun, waits for it, and reads what it printed, where a program of the
//! machine would be started a second time.

use crate::ast::Endpoint;
use crate::machine::{Awaited, Ended};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

/// What a set of tools says of the image its programs run in.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Image {
    /// `"python:3.13"`, or the variable of the machine that holds it.
    pub name: Option<String>,
    pub var: Option<String>,
    pub volumes: Vec<Volume>,
    /// On this machine, and in the container.
    pub ports: Vec<(u16, u16)>,
    pub network: Network,
    pub pull: Pull,
    pub per_run: bool,
    pub cleanup: Cleanup,
    pub memory: Option<u64>,
    /// Said to the program that runs containers as they are.
    pub options: Vec<String>,
    /// No program of it is listed: what it starts by itself is the one tool.
    pub itself: bool,
}

/// A folder of the program, seen in the container.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Volume {
    pub folder: String,
    pub at: String,
    pub read_only: bool,
}

/// To whom the container speaks.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Network {
    /// To nobody.
    #[default]
    None,
    Any,
    /// To the others on a network of this name.
    Named(String),
}

/// When an image is fetched.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Pull {
    #[default]
    Missing,
    /// Asked for again by each run.
    Always,
    Never,
}

/// What becomes of a container once it has ended.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Cleanup {
    #[default]
    Always,
    Never,
    /// Removed so long after: the duration as it is written.
    After(String),
}

/// The name a call gives its container: the program's to say.
pub const NAME: &str = "name";

/// Where `root` is seen in the container.
pub const WORK: &str = "/work";

/// What a container left by an engine that died is kept for: a day after it
/// ended, and one of a run that may still be gone on with, thirty.
const LEFT: u64 = 86_400;
const PARKED: u64 = 30 * LEFT;

/// How long an image may take to come.
const FETCH: Duration = Duration::from_secs(1_800);

/// Options the engine says itself, or that would take the container from it.
const ITS_OWN: [&str; 16] = [
    "--name",
    "--rm",
    "--detach",
    "-d",
    "--interactive",
    "-i",
    "--tty",
    "-t",
    "--entrypoint",
    "--cidfile",
    "--pull",
    "--network",
    "--net",
    "--env",
    "-e",
    "--restart",
];

/// What is wrong with an option of `options:`.
pub fn not_an_option(o: &str) -> Option<String> {
    let word = o.split('=').next().unwrap_or(o);
    let ours = ITS_OWN.contains(&word)
        // `-it`, `-dit`
        || (word.len() > 2
            && word.starts_with('-')
            && !word.starts_with("--")
            && word[1..].chars().all(|c| "dit".contains(c)));
    ours.then(|| {
        let instead = match word {
            "--name" => {
                ": the program gives a container its name with the call (`name: \"job-7\"`)"
            }
            "--rm" => ": `cleanup` says what becomes of a container",
            "--pull" => ": `pull: always` or `pull: never`",
            "--network" | "--net" => ": `network: any`, or the name of one",
            "--env" | "-e" => ": `env: [NAME]` or `env: { NAME: \"text\" }`",
            "--entrypoint" => ": `allow: [bash]` says which programs of the image are run",
            _ => "",
        };
        format!("`{word}` is said by the engine itself{instead}")
    })
}

impl Image {
    /// The image, as the program or this machine names it.
    pub fn named(&self) -> Result<String, String> {
        if let Some(n) = &self.name {
            return Ok(n.clone());
        }
        let var = self.var.as_deref().unwrap_or_default();
        match std::env::var(var).ok().filter(|v| !v.trim().is_empty()) {
            Some(v) if v.starts_with('-') || v.contains(char::is_whitespace) => {
                Err(format!("`{var}` holds no name of an image"))
            }
            Some(v) => Ok(v),
            None => Err(format!("`{var}` is not set here, and holds the image")),
        }
    }

    /// As a person is told of it.
    pub fn shown(&self) -> String {
        match (&self.name, &self.var) {
            (Some(n), _) => n.clone(),
            (_, Some(v)) => format!("${v}"),
            _ => String::new(),
        }
    }

    /// Whether nothing that runs there leaves a mark anywhere: it speaks to
    /// nobody, writes in no folder that stays, and is gone with the call.
    pub fn sealed(&self, root: Option<&str>) -> bool {
        self.network == Network::None
            && root.is_none()
            && self.volumes.iter().all(|v| v.read_only)
            && self.options.is_empty()
            && !self.per_run
    }
}

/// The programs that run containers, in the order they are looked for.
const RUNNERS: [&str; 3] = ["docker", "podman", "nerdctl"];

/// The program of this machine that runs containers: the one the variable
/// `LEASH_CONTAINERS` names, or the first there is.
pub fn runner() -> Result<String, String> {
    if let Some(r) = std::env::var("LEASH_CONTAINERS")
        .ok()
        .filter(|r| !r.is_empty())
    {
        return match crate::code::which(&r) {
            Some(_) => Ok(r),
            None => Err(format!(
                "`{r}`, which LEASH_CONTAINERS names, is not on this machine"
            )),
        };
    }
    (RUNNERS.iter())
        .find(|r| crate::machine::found(r))
        .map(|r| r.to_string())
        .ok_or_else(|| {
            "a program in an image needs one that runs containers, and this machine has neither `docker` nor `podman` nor `nerdctl`".to_string()
        })
}

/// It, with what it needs of the engine's environment to find its service
/// and its images, and nothing else.
fn client(runner: &str) -> Command {
    let mut cmd = Command::new(runner);
    cmd.env_clear();
    let wanted = |n: &str| {
        const PLAIN: [&str; 15] = [
            "PATH",
            "HOME",
            "USER",
            "LANG",
            "TMPDIR",
            "XDG_RUNTIME_DIR",
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
            "DBUS_SESSION_BUS_ADDRESS",
            "SSL_CERT_FILE",
            "SSL_CERT_DIR",
            "SYSTEMROOT",
            "USERPROFILE",
            "PROGRAMDATA",
            "PATHEXT",
        ];
        const BEGINS: [&str; 5] = [
            "DOCKER_",
            "CONTAINER_",
            "CONTAINERS_",
            "CONTAINERD_",
            "NERDCTL_",
        ];
        let up = n.to_ascii_uppercase();
        PLAIN.contains(&up.as_str())
            || BEGINS.iter().any(|b| up.starts_with(b))
            || ["HTTP_PROXY", "HTTPS_PROXY", "NO_PROXY"].contains(&up.as_str())
    };
    for (n, v) in std::env::vars_os() {
        if n.to_str().is_some_and(wanted) {
            cmd.env(n, v);
        }
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    cmd
}

/// Whether a variable is one the runner reads for itself.
fn is_the_clients(name: &str) -> bool {
    let up = name.to_ascii_uppercase();
    ["PATH", "HOME", "USER", "LANG", "TMPDIR", "SYSTEMROOT"].contains(&up.as_str())
        || up.contains("PROXY")
        || up.contains("DOCKER")
        || up.starts_with("CONTAINER")
        || up.starts_with("NERDCTL")
        || up.starts_with("XDG_")
        || up.starts_with("SSL_")
        || up.starts_with("DBUS_")
}

/// One thing asked of it: what it printed, or what it says is wrong.
fn ask(runner: &str, args: &[&str], limit: Duration) -> Result<String, String> {
    ask_while(runner, args, limit, || None)
}

/// The same, given up when there is a reason to.
fn ask_while(
    runner: &str,
    args: &[&str],
    limit: Duration,
    ended: fn() -> Option<String>,
) -> Result<String, String> {
    let mut child = client(runner)
        .args(args)
        .spawn()
        .map_err(|e| format!("`{runner}` could not be started: {e}"))?;
    let read = |from: Option<Box<dyn std::io::Read + Send>>| {
        std::thread::spawn(move || {
            let mut all = vec![];
            if let Some(mut f) = from {
                let _ = f.read_to_end(&mut all);
            }
            String::from_utf8_lossy(&all).trim().to_string()
        })
    };
    let out = read(child.stdout.take().map(|o| Box::new(o) as _));
    let err = read(child.stderr.take().map(|o| Box::new(o) as _));
    let began = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().map_err(|e| e.to_string())? {
            break s;
        }
        if let Some(why) = ended() {
            crate::machine::stop_group(&mut child);
            return Err(why);
        }
        if began.elapsed() > limit {
            crate::machine::stop_group(&mut child);
            return Err(format!(
                "`{runner} {}` did not answer within {}s",
                args.first().unwrap_or(&""),
                limit.as_secs()
            ));
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let (out, err) = (
        out.join().unwrap_or_default(),
        err.join().unwrap_or_default(),
    );
    match status.success() {
        true => Ok(out),
        false => Err(said(runner, &err)),
    }
}

/// What the runner says is wrong, without its own name before it and the
/// advice to read its help after.
fn said(runner: &str, err: &str) -> String {
    let lines = err.lines().map(str::trim);
    let lines =
        lines.filter(|l| !l.is_empty() && !l.starts_with("Run '") && !l.starts_with("See '"));
    let all: Vec<&str> = lines.collect();
    let all = all.join(" ");
    let mut m = all.as_str();
    let its = Path::new(runner).file_name().and_then(|n| n.to_str());
    for before in [
        &format!("{}: ", its.unwrap_or(runner)),
        "Error response from daemon: ",
        "Error: ",
    ] {
        m = m.strip_prefix(before).unwrap_or(m);
    }
    m.to_string()
}

/// A short question.
const SOON: Duration = Duration::from_secs(60);

/// The run a call is of.
#[derive(Debug, Clone, Default)]
pub struct Of {
    pub run: String,
    /// It was begun before, by an engine that died before its answer came.
    pub cut_off: bool,
    /// The run was played before.
    pub resumed: bool,
}

/// The containers of one play of a run: shared by its branches.
#[derive(Default)]
pub struct Boxes {
    /// Images looked for in this play.
    here: Mutex<HashSet<String>>,
    /// The containers sets have for a whole run, with what runs them.
    rooms: Mutex<HashMap<String, String>>,
    /// Those whose calls have ended, and when: removed once the answer is on
    /// record.
    ended: Mutex<Vec<(String, String, Instant)>>,
    /// The runs of which an engine that died has left nothing running.
    cleared: Mutex<HashSet<String>>,
    /// The removal of old containers, beside the work.
    tidies: Mutex<Option<std::thread::JoinHandle<()>>>,
}

fn held<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The runner's words where what runs the containers does not answer.
fn is_away(m: &str) -> bool {
    let m = m.to_lowercase();
    [
        "connect to the docker",
        "cannot connect",
        "daemon socket",
        "permission denied",
    ]
    .iter()
    .any(|w| m.contains(w))
}

/// The runner's words for a container's name that is taken.
fn is_taken(m: &str) -> bool {
    m.contains("already in use") || m.contains("already used")
}

/// Letters, digits and `_.-`: what a container's name may have.
pub(crate) fn is_a_name(n: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric();
    n.len() <= 128 && n.starts_with(plain) && n.chars().all(|c| plain(c) || "_.-".contains(c))
}

/// The container of a run and a set.
fn room_name(run: &str, set: &str) -> String {
    let plain = |c: char| match c.is_ascii_alphanumeric() || "_.-".contains(c) {
        true => c,
        false => '-',
    };
    let run: String = run.chars().map(plain).collect();
    format!("leash-{run}-{set}")
}

/// What runs in a container, as one asks for it to be stopped.
pub(crate) struct Inside {
    runner: String,
    container: String,
    /// The file in the run's container that says which process it is; `None`
    /// where the container is its own.
    pid: Option<String>,
    keeps: bool,
}

impl Inside {
    /// Stops it. `asks`: it is first asked to end.
    pub(crate) fn stop(&self, asks: bool) {
        let c = self.container.as_str();
        match (&self.pid, asks) {
            (Some(pid), asks) => {
                let kill = |with: &str| {
                    let sh = format!("kill -{with} -$(cat {pid}) 2>/dev/null");
                    let _ = ask(&self.runner, &["exec", c, "sh", "-c", &sh], SOON);
                };
                if asks {
                    kill("TERM");
                    std::thread::sleep(Duration::from_millis(500));
                }
                kill("KILL");
            }
            (None, true) => drop(ask(&self.runner, &["stop", "-t", "3", c], SOON)),
            (None, false) => drop(ask(&self.runner, &["kill", c], SOON)),
        }
    }

    /// It has ended: removed, where it is not kept.
    pub(crate) fn gone(&self) {
        if self.pid.is_none() && !self.keeps {
            let _ = ask(&self.runner, &["rm", "-f", &self.container], SOON);
        }
    }
}

/// How a container stands.
struct State {
    status: String,
    /// None: it never began.
    began: Option<SystemTime>,
}

fn state(runner: &str, name: &str) -> Option<State> {
    let v = ask(
        runner,
        &["container", "inspect", "-f", "{{json .State}}", name],
        SOON,
    );
    let v: Value = serde_json::from_str(&v.ok()?).ok()?;
    let began = v["StartedAt"].as_str().and_then(moment);
    Some(State {
        status: v["Status"].as_str().unwrap_or("").to_string(),
        began,
    })
}

/// `2026-12-26T01:47:58.060592722Z`, or with an offset.
fn moment(s: &str) -> Option<SystemTime> {
    // (`0001-01-01T00:00:00Z` is never.)
    let ms = Some(s).filter(|s| !s.starts_with('0'));
    let ms = ms.and_then(|s| crate::keep::moment(s, None))?;
    Some(SystemTime::UNIX_EPOCH + Duration::from_millis(ms))
}

/// The arguments of a call, as the container sees them: a file of the folder
/// that the run knows by its whole path is where that folder is there.
fn arguments(args: &Value, mounts: &[Mount]) -> Result<Vec<String>, String> {
    let given = match args["args"].is_null() {
        true => vec![],
        false => crate::machine::texts(args)?,
    };
    let there = |path: &str| -> Option<String> {
        mounts.iter().find_map(|m| {
            let rest = crate::machine::inside(&m.from, path)?;
            Some(format!("{}/{}", m.to, rest.trim_start_matches("./")))
        })
    };
    let as_seen = |a: String| {
        there(&a)
            .or_else(|| {
                a.match_indices(['=', ':', '@', ','])
                    .find_map(|(i, _)| Some(format!("{}{}", &a[..=i], there(&a[i + 1..])?)))
            })
            .unwrap_or(a)
    };
    Ok(given.into_iter().map(as_seen).collect())
}

/// A folder of the machine, and where the container sees it.
struct Mount {
    from: PathBuf,
    to: String,
    read_only: bool,
}

/// The folders of a set: inside the program's directory, reached through no
/// link; one that is written in holds nothing an agent never writes.
fn mounts(ep: &Endpoint, img: &Image, base: Option<&Path>) -> Result<Vec<Mount>, String> {
    let what = format!("tools {}", ep.name);
    let mut out = vec![];
    let root = ep.root.iter().map(|r| (r.as_str(), WORK, false));
    let more = (img.volumes.iter()).map(|v| (v.folder.as_str(), v.at.as_str(), v.read_only));
    for (folder, at, read_only) in root.chain(more) {
        let from = crate::code::folder_of(base, folder, &what, !read_only)?;
        if from.to_string_lossy().contains([',', '"']) {
            return Err(format!(
                "`{what}`: a folder whose path has `,` or `\"` in it is not seen in a container: {}",
                from.display()
            ));
        }
        // Its own `.git` is read, and not written: a hook would run outside.
        let git = from.join(".git");
        let to = at.trim_end_matches('/').to_string();
        out.push(Mount {
            from,
            to: to.clone(),
            read_only,
        });
        if !read_only && git.exists() {
            out.push(Mount {
                from: git,
                to: format!("{to}/.git"),
                read_only: true,
            });
        }
    }
    Ok(out)
}

/// The variables of a call: named to the runner, which reads what they hold
/// from its own environment, so that no other program of the machine sees
/// them in its arguments.
fn variables(
    cmd: &mut Command,
    ep: &Endpoint,
    args: &Value,
    key: &str,
) -> Result<Vec<String>, String> {
    let mut all: Vec<(String, String)> = vec![];
    for name in &ep.env {
        if let Ok(v) = std::env::var(name) {
            all.push((name.clone(), v));
        }
    }
    for h in &ep.env_set {
        let var = h.var.as_deref().unwrap_or(&h.name);
        let v = h
            .value()
            .ok_or_else(|| format!("`{var}` is not set here (`env` of `tools {}`)", ep.name))?;
        all.push((h.name.clone(), v));
    }
    all.extend(crate::reply::variables(args)?);
    all.push(("LEASH_CALL_KEY".into(), key.to_string()));
    let mut said = vec![];
    for (name, v) in all {
        said.push("--env".to_string());
        // (One it reads for itself is said whole: none of these is a secret.)
        match is_the_clients(&name) {
            true => said.push(format!("{name}={v}")),
            false => {
                cmd.env(&name, v);
                said.push(name);
            }
        }
    }
    Ok(said)
}

impl Boxes {
    /// What an engine that died has left running of this run's own programs
    /// (`start_process`): a run picked up later has none of them.
    fn clear_left(&self, runner: &str, of: &Of) {
        if of.resumed && held(&self.cleared).insert(of.run.clone()) {
            stop_beside(runner, &of.run);
        }
    }

    /// The image, here: fetched where it is not, or where each run asks.
    fn image(&self, runner: &str, img: &Image) -> Result<String, String> {
        let name = img.named()?;
        // One at a time: two branches would fetch it twice.
        let mut here = held(&self.here);
        if here.contains(&name) {
            return Ok(name);
        }
        let is_here = || ask(runner, &["image", "inspect", "-f", "{{.Id}}", &name], SOON);
        let fetch = match img.pull {
            Pull::Always => true,
            _ => match is_here() {
                Ok(_) => false,
                Err(m) if is_away(&m) => {
                    return Err(format!("`{runner}` has no answer from its service: {m}"))
                }
                Err(_) if img.pull == Pull::Never => {
                    return Err(format!(
                        "the image `{name}` is not on this machine, and `pull: never` says not to fetch it"
                    ))
                }
                Err(_) => true,
            },
        };
        if fetch {
            if img.pull != Pull::Always {
                eprintln!("leash: fetching the image {name}");
            }
            ask_while(runner, &["pull", "-q", &name], FETCH, crate::quiet::ended)
                .map_err(|m| format!("the image `{name}` could not be fetched: {m}"))?;
        }
        here.insert(name.clone());
        if let Some(t) = tidy_beside(runner) {
            *held(&self.tidies) = Some(t);
        }
        Ok(name)
    }

    /// What every container of the set is begun with.
    fn options(&self, img: &Image, ep: &Endpoint, mounts: &[Mount], of: &Of) -> Vec<String> {
        let mut o: Vec<String> = vec![];
        let mut say = |k: &str, v: String| {
            o.push(k.to_string());
            o.push(v);
        };
        say("--label", format!("leash.run={}", of.run));
        say("--label", format!("leash.set={}", ep.name));
        let keep = match &img.cleanup {
            Cleanup::Always => Some(LEFT),
            Cleanup::After(d) => crate::expr::fine_ms(d).map(|ms| (ms as u64).div_ceil(1_000)),
            Cleanup::Never => None,
        };
        if let Some(keep) = keep {
            say("--label", format!("leash.keep={keep}"));
        }
        for m in mounts {
            let ro = if m.read_only { ",readonly" } else { "" };
            say(
                "--mount",
                format!("type=bind,source={},target={}{ro}", m.from.display(), m.to),
            );
        }
        if ep.root.is_some() {
            say("--workdir", WORK.to_string());
        }
        match &img.network {
            Network::None => say("--network", "none".into()),
            Network::Any => {}
            Network::Named(n) => say("--network", n.clone()),
        }
        for (here, there) in &img.ports {
            say("--publish", format!("127.0.0.1:{here}:{there}"));
        }
        if let Some(m) = img.memory {
            say("--memory", m.to_string());
        }
        // (It is here: no word of a fetch is to stand among the program's.)
        o.push("--pull=never".into());
        o.extend(img.options.iter().cloned());
        o
    }

    /// The container a set has for the whole run, up. One the run had before
    /// it was parked, or before its engine died, is the same one, with its
    /// files; what still ran in it is stopped.
    fn room(
        &self,
        runner: &str,
        ep: &Endpoint,
        img: &Image,
        of: &Of,
        m: &[Mount],
    ) -> Result<String, String> {
        let image = self.image(runner, img)?;
        let mut rooms = held(&self.rooms);
        let name = room_name(&of.run, &ep.name);
        if rooms.contains_key(&name) {
            return Ok(name);
        }
        match state(runner, &name).map(|s| s.status) {
            Some(s) if s == "running" => ask(runner, &["restart", "-t", "0", &name], SOON),
            Some(_) => ask(runner, &["start", &name], SOON),
            None => {
                let mut args: Vec<String> = ["run", "-d", "--name", &name].map(String::from).into();
                args.extend(self.options(img, ep, m, of));
                args.extend(["--label", "leash.per=run", "--entrypoint", "sleep"].map(String::from));
                args.extend([image.clone(), "604800".into()]);
                let args: Vec<&str> = args.iter().map(String::as_str).collect();
                ask(runner, &args, SOON).inspect_err(|_| {
                    let _ = ask(runner, &["rm", "-f", &name], SOON);
                })
            }
        }
        .map_err(|m| match m.contains("\"sleep\"") {
            true => format!("the image `{image}` cannot be a container for a whole run (`container: per run`), which needs `sleep` and `sh` in it: {m}"),
            false => format!("no container of `{image}` could be begun: {m}"),
        })?;
        rooms.insert(name.clone(), runner.to_string());
        Ok(name)
    }

    /// A call, ready to be started: the runner's own command, and how what
    /// it starts is stopped. `beside`: it goes on beside the run.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn command(
        &self,
        ep: &Endpoint,
        img: &Image,
        base: Option<&Path>,
        program: Option<&str>,
        args: &Value,
        key: &str,
        of: &Of,
        beside: bool,
    ) -> Result<(Command, Inside), String> {
        self.clear(false);
        let runner = runner()?;
        self.clear_left(&runner, of);
        let mounts = mounts(ep, img, base)?;
        let argv = arguments(args, &mounts)?;
        let mut cmd = client(&runner);
        crate::reply::opens(&mut cmd, args);
        let env = variables(&mut cmd, ep, args, key)?;
        let reads = args[crate::reply::STDIN].is_string();
        if img.per_run {
            let name = self.room(&runner, ep, img, of, &mounts)?;
            let pid = format!("/dev/shm/.leash-{key}");
            cmd.arg("exec");
            if reads {
                cmd.arg("-i");
            }
            cmd.args(env).arg(&name).args(["sh", "-c"]);
            cmd.arg(format!(
                "command -v \"$1\" >/dev/null || {{ echo {NOT_THERE} >&2; exit 127; }}; echo $$ > {pid}; exec \"$@\""
            ));
            cmd.arg("sh").arg(program.unwrap_or("sh")).args(&argv);
            let inside = Inside {
                runner,
                container: name,
                pid: Some(pid),
                keeps: true,
            };
            return Ok((cmd, inside));
        }
        let image = self.image(&runner, img)?;
        let given = args[NAME].as_str();
        let name = match given {
            Some(n) if !is_a_name(n) => {
                return Err(format!(
                    "`{n}` is no name for a container: it has letters, digits, `_`, `.` and `-`, and begins with a letter or a digit"
                ))
            }
            Some(n) => n.to_string(),
            None => free_name(&runner, img, key),
        };
        cmd.args(["run", "--name", &name]);
        cmd.args(["--label", &format!("leash.call={key}")]);
        if beside {
            cmd.args(["--label", BESIDE]);
            // One of the same call, of an engine that died.
            if given.is_none() {
                let _ = ask(&runner, &["rm", "-f", &name], SOON);
            }
        }
        if reads {
            cmd.arg("-i");
        }
        cmd.args(env).args(self.options(img, ep, &mounts, of));
        if let Some(p) = program {
            cmd.args(["--entrypoint", p]);
        }
        cmd.arg(&image).args(&argv);
        let inside = Inside {
            runner,
            container: name,
            pid: None,
            keeps: img.cleanup != Cleanup::Always,
        };
        Ok((cmd, inside))
    }

    /// Runs a program of the image, waits for it at most `limit`, and answers
    /// what it printed.
    #[allow(clippy::too_many_arguments)]
    pub fn run(
        &self,
        ep: &Endpoint,
        img: &Image,
        base: Option<&Path>,
        program: Option<&str>,
        args: &Value,
        limit: Duration,
        key: &str,
        of: &Of,
    ) -> Result<Value, String> {
        let shown = program.unwrap_or(&ep.name);
        if of.cut_off && !img.per_run {
            if let Some(ended) = self.found_again(img, shown, args, limit, key)? {
                return ended.answers(shown, args);
            }
        }
        for again in [true, false] {
            let (mut cmd, inside) = self.command(ep, img, base, program, args, key, of, false)?;
            let child = (cmd.spawn())
                .map_err(|e| format!("`{}` could not be started: {e}", inside.runner))?;
            let ended = self.awaited(shown, limit, &inside).ends(child, args)?;
            let ours = args[NAME].is_null();
            match self.never_began(img, shown, &inside, &ended)? {
                Never::Not => return ended.answers(shown, args),
                // The run's own container had come to its end: it is begun
                // again, with its files.
                Never::Over if again => drop(held(&self.rooms).remove(&inside.container)),
                // One of an earlier try at the same call, whose outcome was
                // read, or is wanted no more.
                Never::Taken if again && ours => {
                    let _ = ask(&inside.runner, &["rm", "-f", &inside.container], SOON);
                }
                Never::Taken => {
                    return Err(format!(
                        "there is a container named `{}` already: it has that name for as long as it is kept (`cleanup`)",
                        inside.container
                    ))
                }
                Never::Over => {}
            }
        }
        Err(format!(
            "the container of `tools {}` does not stay up",
            ep.name
        ))
    }

    fn awaited<'a>(
        &'a self,
        program: &'a str,
        limit: Duration,
        inside: &'a Inside,
    ) -> Awaiting<'a> {
        Awaiting {
            program,
            limit,
            inside,
            boxes: self,
        }
    }

    /// The container has done what it was for. It goes once the call's answer
    /// is on record: until then, a run that is played again would find it.
    fn let_go(&self, inside: &Inside) {
        if !inside.keeps {
            let (r, c) = (inside.runner.clone(), inside.container.clone());
            held(&self.ended).push((r, c, Instant::now()));
        }
    }

    /// Those whose answer is on record by now, removed: that takes no two
    /// seconds, whichever branch of the run they were of.
    fn clear(&self, all: bool) {
        let done: Vec<_> = {
            let mut ended = held(&self.ended);
            let old = |t: &Instant| all || t.elapsed() > Duration::from_secs(2);
            let (done, left) = ended.drain(..).partition(|(_, _, t)| old(t));
            *ended = left;
            done
        };
        // Each on its own: `podman` removes none where one of them is gone.
        for some in done.chunks(8) {
            std::thread::scope(|s| {
                for (runner, name, _) in some {
                    s.spawn(|| ask(runner, &["rm", "-f", name], SOON));
                }
            });
        }
    }

    /// Whether no program ran at all, and what is wrong: the runner refused,
    /// or the image has no such program.
    fn never_began(
        &self,
        img: &Image,
        program: &str,
        inside: &Inside,
        ended: &Ended,
    ) -> Result<Never, String> {
        let err = said(&inside.runner, &ended.stderr);
        let image = img.shown();
        let missing = || Err(format!("the image `{image}` has no program `{program}`"));
        if inside.pid.is_some() {
            let gone = ["is not running", "No such container", "no such container"];
            if ended.code != Some(0) && gone.iter().any(|g| err.contains(g)) {
                return Ok(Never::Over);
            }
            return match ended.code {
                Some(127) if err == NOT_THERE => missing(),
                Some(126 | 127) if err.contains("OCI runtime exec failed") => {
                    Err(format!("the container of `{image}` has no `sh` in it, which `container: per run` needs: {err}"))
                }
                _ => Ok(Never::Not),
            };
        }
        if !matches!(ended.code, Some(125..=127)) {
            return Ok(Never::Not);
        }
        if is_taken(&err) {
            return Ok(Never::Taken);
        }
        if state(&inside.runner, &inside.container).is_some_and(|s| s.began.is_some()) {
            return Ok(Never::Not);
        }
        held(&self.ended).retain(|(_, n, _)| *n != inside.container);
        let _ = ask(&inside.runner, &["rm", "-f", &inside.container], SOON);
        match err.contains("executable file not found") || err.contains("no such file or directory")
        {
            true => missing(),
            false => Err(format!("no container of `{image}` could be begun: {err}")),
        }
    }

    /// The container that a call had begun when its engine died: waited for,
    /// and what it printed. `None` where there is none, or where it may have
    /// been given half of what it was to read.
    fn found_again(
        &self,
        img: &Image,
        program: &str,
        args: &Value,
        limit: Duration,
        key: &str,
    ) -> Result<Option<Ended>, String> {
        let runner = runner()?;
        let Some(name) = of_call(&runner, key).into_iter().next() else {
            return Ok(None);
        };
        let Some(s) = state(&runner, &name) else {
            return Ok(None);
        };
        let away = || {
            let _ = ask(&runner, &["rm", "-f", &name], SOON);
            Ok(None)
        };
        if s.began.is_none() || args[crate::reply::STDIN].is_string() {
            return away();
        }
        let inside = Inside {
            runner: runner.clone(),
            container: name.clone(),
            pid: None,
            keeps: img.cleanup != Cleanup::Always,
        };
        let since = s.began.and_then(|t| t.elapsed().ok()).unwrap_or_default();
        let left = limit.saturating_sub(since).max(Duration::from_secs(1));
        let left = match s.status == "running" {
            true => left,
            false => limit,
        };
        let child = client(&runner)
            .args(["logs", "-f", &name])
            .spawn()
            .map_err(|e| format!("`{runner}` could not be started: {e}"))?;
        let mut ended = self
            .awaited(program, left, &inside)
            .ends(child, &Value::Null)?;
        // What it printed is not kept here (`--log-driver=none`).
        if ended.code != Some(0) {
            return away();
        }
        let code = ask(&runner, &["wait", &name], SOON);
        let Some(code) = code.ok().and_then(|c| c.parse::<i64>().ok()) else {
            return away();
        };
        ended.code = Some(code);
        ended.counted = code;
        Ok(Some(ended))
    }
}

/// How a call stands that ended at once.
enum Never {
    /// Its program ran.
    Not,
    /// The run's own container had ended before.
    Over,
    /// Another container has its name.
    Taken,
}

/// What the shell of a run's container says of a program it has not.
const NOT_THERE: &str = "leash: no such program";

/// The label of a container that runs beside its run.
const BESIDE: &str = "leash.beside=yes";

/// The name of a call's container. One kept from an earlier try at the same
/// call has it already: the next is numbered.
fn free_name(runner: &str, img: &Image, key: &str) -> String {
    let first = format!("leash-{key}");
    let before = match img.cleanup {
        Cleanup::Always => 0,
        _ => of_call(runner, key).len(),
    };
    match before {
        0 => first,
        n => format!("{first}-{}", n + 1),
    }
}

/// Stops the containers that ran beside a run.
fn stop_beside(runner: &str, run: &str) {
    let run = format!("label=leash.run={run}");
    let beside = format!("label={BESIDE}");
    let args = [
        "ps",
        "-a",
        "--filter",
        &run,
        "--filter",
        &beside,
        "--format",
        "{{.Names}}",
    ];
    let all = ask(runner, &args, SOON).unwrap_or_default();
    for name in all.lines() {
        let _ = ask(runner, &["rm", "-f", name], SOON);
    }
}

struct Awaiting<'a> {
    program: &'a str,
    limit: Duration,
    inside: &'a Inside,
    boxes: &'a Boxes,
}

impl Awaiting<'_> {
    fn ends(&self, child: std::process::Child, args: &Value) -> Result<Ended, String> {
        let own = self.inside.pid.is_none();
        let what = Awaited {
            program: self.program,
            limit: self.limit,
            with: match own {
                true => "with its container",
                false => "in the container of the run",
            },
            after: "",
            stop: &|child, runs| {
                if runs {
                    self.inside.stop(false);
                }
                crate::machine::stop_group(child);
                self.boxes.let_go(self.inside);
            },
        };
        what.ends(child, args)
    }
}

/// The containers begun for a call, the newest first.
fn of_call(runner: &str, key: &str) -> Vec<String> {
    let label = format!("label=leash.call={key}");
    let args = ["ps", "-a", "--filter", &label, "--format", "{{.Names}}"];
    let all = ask(runner, &args, SOON).unwrap_or_default();
    all.lines().map(str::to_string).collect()
}

impl Drop for Boxes {
    /// The run's play has ended: what is on record goes, and the containers
    /// of a run that waits wait with it, stopped.
    fn drop(&mut self) {
        self.clear(true);
        for (name, runner) in held(&self.rooms).iter() {
            let _ = ask(runner, &["stop", "-t", "0", name], SOON);
        }
        if let Some(t) = held(&self.tidies).take() {
            let _ = t.join();
        }
    }
}

/// What the name of a run's container ends with once the run is over.
const OVER: &str = "-over";

/// The sets of a program that run in a container of the run's own.
pub fn per_run(file: &crate::ast::File) -> impl Iterator<Item = &Endpoint> {
    let own = |e: &&Endpoint| e.image.as_ref().is_some_and(|i| i.per_run);
    file.tools.iter().filter(own)
}

impl Boxes {
    /// The run is over: the containers that it had for the whole of it in
    /// these sets are done with, as each set says.
    pub fn over(&self, file: &crate::ast::File, run: &str, sets: &[String]) {
        for name in over(file, run, sets) {
            held(&self.rooms).remove(&name);
        }
    }
}

/// Those of the sets that a run has called a program of, by its events; and
/// `leash.start_process`, which may have begun one beside it.
pub fn used(file: &crate::ast::File, events: &[Value]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    if per_run(file).next().is_none() {
        return out;
    }
    for e in events.iter().filter(|e| e["kind"] == "tool.called") {
        let full = e["data"]["tool"].as_str().unwrap_or("");
        if full == "leash.start_process" {
            return per_run(file).map(|e| e.name.clone()).collect();
        }
        let set = full.split('.').next().unwrap_or("");
        if !out.iter().any(|s| s == set) && per_run(file).any(|e| e.name == set) {
            out.push(set.to_string());
        }
    }
    out
}

/// The same for a run that nobody plays (cancelled while it waited).
pub fn over(file: &crate::ast::File, run: &str, sets: &[String]) -> Vec<String> {
    let mine = per_run(file).filter(|e| sets.contains(&e.name));
    let mine: Vec<&Endpoint> = mine.collect();
    let (false, Ok(runner)) = (mine.is_empty(), runner()) else {
        return vec![];
    };
    let told = |ep: &&Endpoint| {
        let name = room_name(run, &ep.name);
        let ask = |args: &[&str]| drop(ask(&runner, args, SOON));
        match ep.image.as_ref().map(|i| &i.cleanup) {
            Some(Cleanup::Always) | None => ask(&["rm", "-f", &name]),
            Some(Cleanup::After(_)) => {
                ask(&["stop", "-t", "0", &name]);
                ask(&["rename", &name, &format!("{name}{OVER}")]);
            }
            Some(Cleanup::Never) => ask(&["stop", "-t", "0", &name]),
        }
        name
    };
    mine.iter().map(told).collect()
}

/// Removes the containers whose time is over: `cleanup: after 2h`, and what
/// engines that died have left. At most once a minute, beside the work.
pub fn tidy_beside(runner: &str) -> Option<std::thread::JoinHandle<()>> {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut last = held(&LAST);
    if last.is_some_and(|t| t.elapsed() < Duration::from_secs(60)) {
        return None;
    }
    *last = Some(Instant::now());
    let runner = runner.to_string();
    Some(std::thread::spawn(move || tidy(&runner)))
}

/// (Some of them, so that a run does not end late for the others' sake.)
fn tidy(runner: &str) {
    let args = [
        "ps",
        "-a",
        "--filter",
        "label=leash.keep",
        "--filter",
        "status=exited",
        "--format",
        "{{.Names}}",
    ];
    let names = ask(runner, &args, SOON).unwrap_or_default();
    let names: Vec<&str> = names.lines().collect();
    let mut left = 50;
    // (The oldest are listed last.)
    for some in names.rchunks(100) {
        let mut args = vec!["container", "inspect", "-f", TOLD];
        args.extend(some);
        // (One that went meanwhile makes it end badly, and it still tells of
        // the others: those are looked at the next time.)
        let told = ask(runner, &args, SOON).unwrap_or_default();
        let old = told.lines().filter_map(|l| old(l, SystemTime::now()));
        for name in old.take(left) {
            let _ = ask(runner, &["rm", name], SOON);
            left -= 1;
        }
    }
}

const TOLD: &str =
    "{{.Name}} {{json .State.FinishedAt}} {{index .Config.Labels \"leash.keep\"}} {{index .Config.Labels \"leash.per\"}}";

/// The name of a container that ended and whose time is over.
fn old(told: &str, now: SystemTime) -> Option<&str> {
    let mut words = told.split(' ');
    let name = words.next()?.trim_start_matches('/');
    let ended = words.next().map(|w| w.trim_matches('"')).and_then(moment);
    let keep = words.next().and_then(|w| w.parse::<u64>().ok());
    let waits = words.next() == Some("run") && !name.ends_with(OVER);
    let keep = if waits { keep?.max(PARKED) } else { keep? };
    let since = now.duration_since(ended?).ok()?;
    (since > Duration::from_secs(keep)).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_container_is_old_once_its_time_is_over() {
        let at = |s: &str| moment(s).unwrap();
        let now = at("2026-12-26T12:00:00Z");
        let told = |ended: &str, keep: &str, per: &str| {
            let line = format!("/leash-a {ended} {keep} {per}");
            old(&line, now).map(str::to_string)
        };
        let ended = "\"2026-12-26T11:59:00.123456789Z\"";
        assert_eq!(told(ended, "30", ""), Some("leash-a".to_string()));
        assert_eq!(told(ended, "90", ""), None);
        // One that says no time is kept, and one that never ended.
        assert_eq!(told(ended, "", ""), None);
        assert_eq!(told("\"0001-01-01T00:00:00Z\"", "30", ""), None);
        // The container of a run that may still go on waits for it, until
        // the run is over.
        assert_eq!(told(ended, "30", "run"), None);
        let over = format!("leash-1-box{OVER} {ended} 30 run");
        assert_eq!(old(&over, now), Some("leash-1-box-over"));
    }

    #[test]
    fn what_the_engine_says_itself_is_no_option() {
        for o in [
            "--rm",
            "-d",
            "-it",
            "--name=x",
            "--network=host",
            "-e",
            "--env=A=1",
        ] {
            assert!(not_an_option(o).is_some(), "{o}");
        }
        for o in ["--read-only", "--memory=1g", "-v", "--gpus", "all", "-u"] {
            assert!(not_an_option(o).is_none(), "{o}");
        }
    }

    #[test]
    fn what_the_runner_says_is_told_without_its_frame() {
        let m = "docker: Error response from daemon: No such image: x\n\nRun 'docker run --help' for more information\n";
        assert_eq!(said("docker", m), "No such image: x");
    }
}
