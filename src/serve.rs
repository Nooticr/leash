//! Leash as a server. An application starts a run, follows it, and passes on
//! what humans answer, with four calls. It keeps nothing of Leash in its own
//! process: the journals on disk are the runs.
//!
//!   POST /runs                 {workflow?, inputs, context?, as}  -> {id}
//!   GET  /runs/{id}?as=role    where the run stands
//!   GET  /runs/{id}/events     the live feed (server-sent events)
//!   POST /runs/{id}/answers    {ask, answer, value?, as, always?, when?}
//!   POST /runs/{id}/cancel     {as, reason, spawned}: the run is stopped
//!   POST /runs/cancel          {workflow, as, reason, spawned}: every run of it
//!   GET  /rules                the rules the owner can adjust, as set now
//!   POST /rules/{name}         {level, when?, as, reason?} or {reset: true, as}
//!   GET  /runs?as=role&state=  the runs this role may watch (`&called=NAME`:
//!                              those where an agent started that workflow
//!                              as a tool, with each call)
//!   GET  /workflows            what this program can run
//!
//! A workflow that says `expose "/sdr" as visitor { ... }` is also reached
//! at that path, by anyone the endpoint lets in: see `endpoint.rs`.

pub(crate) mod accounts;

use crate::a2a;
use crate::ast::{Expose, Reply, Workflow};
use crate::endpoint::{self, Incoming};
use crate::held_up::by_the_machine;
use crate::inbox::{About, Signal};
use crate::mcp;
use crate::mcp_sse;
use crate::page_sign_in;
use crate::real::Real as _;
use crate::serve_ops::lock;
use crate::serve_tls::Conn;
use crate::transport::{self, Transport};
use crate::webhook;
use crate::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The other servers of a workspace, by name, set once they are all made.
type Peers = Arc<std::sync::OnceLock<Vec<(String, Arc<Server>)>>>;

struct Server {
    program: Arc<Program>,
    runs: String,
    /// Whose runs these are: `default` for the runs folder itself, or a
    /// tenant, whose folder is `<runs>/tenants/<id>` (`tenant.rs`). Every
    /// path of this server is made from `runs`, so what a tenant's server
    /// reads and writes is its folder and no other.
    tenant: String,
    /// The tenants of this server, shared by the server of each of them.
    tenants: Arc<Tenants>,
    /// The profile of the tenant read for a run about to begin, by run id.
    profiles: Mutex<std::collections::HashMap<String, Value>>,
    /// Runs accepted whose journal has no first line yet, with their workflow.
    starting: Mutex<std::collections::HashMap<String, String>>,
    /// The person who started a run, by name, from the request that began
    /// it (`"who"`): put on its first line when it is played.
    starters: Mutex<std::collections::HashMap<String, String>>,
    /// Runs a thread is working on right now.
    active: Mutex<HashSet<String>>,
    /// Runs accepted that could not begin yet (the tenant's key had not
    /// come), each with why: tried again at every sweep and when a key comes.
    unbegun: Mutex<std::collections::HashMap<String, String>>,
    /// Runs whose record could not be written, left where they were.
    held_up: crate::held_up::HeldUp,
    /// Runs somebody waits for (asked for over HTTP, answered, begun by an
    /// `ahead` listener or by such a run), until they end or wait again:
    /// they go before the tenant's others.
    ahead: Mutex<HashSet<String>>,
    /// The runs the sweeper looks at on each tick: every run this server
    /// has walked or begun and not yet seen end, and those its full looks
    /// at the folder found not ended. A run that ended (done, failed,
    /// cancelled) has nothing more for the sweeper; it is dropped, and the
    /// tick costs the runs still going, not every journal ever kept.
    watch: Mutex<HashSet<String>>,
    /// The runs parked on a lock (`hold`): under which name each waits, the
    /// run, and whether the lock is one of the workspace (`meet`) and not of
    /// the board. Looked at as soon as a run here lets go of one, and every
    /// second (`look_at_locks`).
    for_locks: Mutex<ForLocks>,
    /// The runs parked until something the program keeps is as they say
    /// (`until.rs`), and how what they read stood when each was last played.
    for_data: Mutex<std::collections::BTreeMap<String, ForData>>,
    /// Where the locks this member shares with the others are held.
    meet: Option<crate::meet::Meet>,
    /// A run may hold one of them that it is done with: looked at, and let go
    /// of, when they can be asked (`settle_locks`). So it is at the start.
    unsaid: AtomicBool,
    /// The listed name of a run that is going, by the id it began with
    /// (`_meta.leash.run` of its tool calls, `origin.run` of what it begins):
    /// learned on the first read by that id ([`journal_path`]).
    own_ids: Mutex<std::collections::HashMap<String, String>>,
    /// If set, every call to the server's own routes must carry it as a
    /// bearer token.
    token: Option<String>,
    counter: AtomicU64,
    /// For each endpoint that has a `key`, by its path: the token its
    /// callers present, read from the variable it names as the server began.
    keys: std::collections::HashMap<String, String>,
    /// What the calls at each `webhook` of the default tenant are signed
    /// with. A tenant's own are read as it is called (`hook_keys`).
    hooks: std::collections::HashMap<String, Vec<String>>,
    /// The hours the tenant set for the program's shifts, and the moments it
    /// skips. The clock holds it while it begins a run, so that a moment
    /// answered as skipped has not begun and does not.
    shifts: Mutex<TenantShifts>,
    /// How many runs each caller of an endpoint has begun lately.
    limiter: Mutex<endpoint::Limiter>,
    /// What the ids of runs begun from outside are made from: nobody can
    /// guess the id of a run that is not theirs.
    secret: Arc<Secret>,
    /// Ask the models for their answers as they come, and keep the pieces
    /// beside each journal for the owner's feed (`leash serve --stream yes`).
    stream: bool,
    /// The server listens on this machine's own address only.
    loopback: bool,
    /// In a workspace: the name of this member, and all the members (this one
    /// among them), set once every one of them is built. A signal this
    /// member's runs emit is handed to the others. Empty for a program served
    /// alone.
    me: String,
    peers: Peers,
    /// The signals this program has a workflow that begins on, or a run that
    /// waits for: what another member's emit is worth handing over for.
    hears: HashSet<String>,
    /// What a probe asks (`/ready`): bit 1, the migration pass is done; bit 2,
    /// the transport is connected (set at once when there is none).
    up: AtomicU8,
    /// Over a transport, signals between members cross machines: what this
    /// member says is published from its journals, and what it hears is taken
    /// from durable consumers. None: members of one process hand signals over
    /// by a call.
    remote: Option<RemoteState>,
    /// What sends its signals to other programs (`events`), to be told that
    /// there is one.
    events_now: Mutex<Vec<std::sync::mpsc::Sender<()>>>,
}

/// What a tenant set of its shifts, as this process knows it.
struct TenantShifts {
    set: crate::shift::Shifts,
    /// Counted at each change: what the clock worked out from the ones before
    /// is worked out again.
    version: u64,
    /// Why what the folder keeps could not be read: the schedules of a shift
    /// then begin nothing, since the program's hours may not be the tenant's.
    unread: Option<String>,
}

impl TenantShifts {
    fn load(folder: &std::path::Path) -> TenantShifts {
        let (set, unread) = match crate::shift::Shifts::load(folder) {
            Ok(set) => (set, None),
            Err(why) => (Default::default(), Some(why)),
        };
        TenantShifts {
            set,
            version: 0,
            unread,
        }
    }
}

/// What a member that talks over a transport holds.
struct RemoteState {
    transport: Arc<dyn Transport>,
    workspace: String,
    records: crate::transport::Records,
    /// Told when a run has said a signal, so that it is published at once and
    /// not at the next look.
    publish_now: Mutex<Option<std::sync::mpsc::Sender<()>>>,
    /// How many signals each consumer has taken, for the member's account.
    taken: AtomicU64,
}

impl Server {
    /// A run has said a signal: what sends it on looks at once.
    fn said_one(&self) {
        let remote = self.remote.iter().map(|r| &r.publish_now);
        for tx in remote.flat_map(|p| lock(p).clone()) {
            let _ = tx.send(());
        }
        for tx in lock(&self.events_now).iter() {
            let _ = tx.send(());
        }
    }

    /// Hears what its `events` blocks name at a message broker, from now on.
    /// (What comes there names no tenant: it is the default one's.)
    fn hear_events(self: &Arc<Server>) {
        let runs = std::path::Path::new(&self.runs);
        for ears in crate::bus::hear::all(&self.program.file, runs) {
            let who = match self.me.is_empty() {
                true => String::new(),
                false => format!("[{}] ", self.me),
            };
            println!("leash: {who}{}", ears.says());
            let server = self.clone();
            std::thread::spawn(move || {
                ears.keep(&who, crate::serve_ops::draining, |hook, event| {
                    use crate::bus::hear::Took;
                    let (code, body) = hears(&server, hook, event);
                    let why = || {
                        body["error"]
                            .as_str()
                            .unwrap_or("it was not taken")
                            .to_string()
                    };
                    match code {
                        200..=299 => Took::Yes,
                        429 | 500..=599 => Took::Yet(why()),
                        _ => Took::Refused(why()),
                    }
                })
            });
        }
    }

    /// Sends the signals its `events` blocks name, from now on.
    fn send_events(&self) -> Result<(), String> {
        let runs = std::path::Path::new(&self.runs);
        for bus in crate::bus::all(&self.program.file, Some(runs), &self.me, &self.tenant)? {
            let (tx, rx) = std::sync::mpsc::channel();
            lock(&self.events_now).push(tx);
            let who = match self.me.is_empty() {
                true => String::new(),
                false => format!("[{}] ", self.me),
            };
            std::thread::spawn(move || crate::bus::keep_sending(bus, rx, &who));
        }
        Ok(())
    }
}

/// The tenants of a served program: one server of its own for each, over its
/// own folder, made when the tenant first begins something (or when its
/// folder is found), and the one fair queue they share.
struct Tenants {
    /// The default tenant's server: the one the others were made from.
    root: std::sync::OnceLock<Arc<Server>>,
    map: Mutex<std::collections::HashMap<String, Arc<Server>>>,
    gate: crate::tenant::Gate,
    /// When the parked runs go on, those of every tenant together.
    alarms: Alarms,
    addr: Mutex<String>,
    /// The runs folder `leash serve` was given, whose `.access` holds the
    /// tenants' tokens: one for every member of a workspace.
    access: std::path::PathBuf,
}

/// How many runs of all tenants are played at once (`--max-runs`): the rest
/// wait their turn, by tenant, in the fair queue. 0: no limit.
static MAX_RUNS: AtomicU64 = AtomicU64::new(0);

/// Sets the number of runs played at once, for the servers made after.
pub fn max_runs(n: usize) {
    MAX_RUNS.store(n as u64, Ordering::SeqCst);
}

/// A workspace's transport: where signals between members go when the members
/// do not share a process.
#[derive(Clone)]
pub struct Remote {
    pub transport: Arc<dyn Transport>,
    pub workspace: String,
}

/// The program a run is played on: the newest, which the server holds, or
/// the earlier version the run began on.
enum On<'a> {
    Newest(&'a Program),
    Earlier(Arc<Program>),
}

impl std::ops::Deref for On<'_> {
    type Target = Program;
    fn deref(&self) -> &Program {
        match self {
            On::Newest(p) => p,
            On::Earlier(p) => p,
        }
    }
}

/// The version the run in this journal is on. A run goes on, hooks and all,
/// on the version it began on; only a run that is on none the server can read
/// is given the newest (the engine then says why it cannot be played).
fn on_version<'a>(server: &'a Server, journal: &str) -> Result<On<'a>, String> {
    Ok(
        match crate::versions::on_shared(&server.program, journal)? {
            Some(p) => On::Earlier(p),
            None => On::Newest(&server.program),
        },
    )
}

/// What a path of the server is, before the request at it is read.
#[derive(Clone, Copy, PartialEq)]
enum Door {
    /// The operator's own routes.
    Own,
    /// A workflow exposed there.
    Endpoint,
    /// Where another service says that something happened.
    Webhook,
    /// A `route`: a form or a body of any kind, read as it came.
    Route,
}

fn door_of(file: &crate::ast::File, path: &str) -> Door {
    if endpoint::find(file, path).is_some() {
        Door::Endpoint
    } else if webhook::find(file, path).is_some() {
        Door::Webhook
    } else if !endpoint::routed(file, path).is_empty() {
        Door::Route
    } else {
        Door::Own
    }
}

#[derive(Clone)]
struct Request {
    method: String,
    path: String,
    /// What the path was under, taken off on the way to the program it is
    /// for: `/members/desk`, `/tenants/acme`.
    under: String,
    query: String,
    token: Option<String>,
    /// Every header, its name in small letters.
    headers: std::collections::HashMap<String, String>,
    /// The address the request came from.
    peer: Option<std::net::IpAddr>,
    body: Value,
    /// The body as it came, of a call at a `webhook`: what is signed.
    raw: Vec<u8>,
    /// The body was there and was not JSON.
    garbled: bool,
    /// The caller would keep the connection for another request.
    keep: bool,
    /// The tenant whose token the caller presented, once the router has
    /// checked it against the tenant the call is for (`access.rs`). Set by
    /// the server only, never read from the request.
    granted: Option<String>,
}

pub fn serve(program: Program, runs: &str, addr: &str) -> Result<(), String> {
    serve_streaming(program, runs, addr, false)
}

/// The same, with the models' answers streamed: the owner's feed of a run
/// sends each piece as a `token` event as it comes.
pub fn serve_streaming(
    program: Program,
    runs: &str,
    addr: &str,
    stream: bool,
) -> Result<(), String> {
    let (token, loopback) = guard(addr, &[&program])?;
    let view = has_view(&program)?;
    let mut program = program;
    crate::footprint::slim(&mut program);
    let listener = crate::serve_ops::listen(addr)?;
    let server = build(
        Arc::new(program),
        runs,
        stream,
        token,
        loopback,
        String::new(),
        Arc::new(std::sync::OnceLock::new()),
        None,
        runs,
    )?;
    let scheme = crate::serve_tls::scheme();
    println!(
        "leash: serving {} workflow(s) on {scheme}://{addr}  plan {}  runs in {runs}{}",
        server.program.file.workflows.len(),
        &server.program.plan[..12],
        if server.token.is_some() || endpoint::has_door(&server.program.file) {
            ""
        } else {
            "  (no LEASH_TOKEN: open to anyone who can reach it)"
        }
    );
    if view {
        println!("leash: its runs, in a browser: {scheme}://{addr}/view");
    }
    start_member(&server, addr);
    crate::serve_ops::accept(
        listener,
        Arc::new(move |stream| {
            let _ = handle(&server, stream);
        }),
    );
    Ok(())
}

/// The longest message read from an assistant, as of a request's body.
const LONGEST: u64 = 16 << 20;

/// The program's workflows as the tools of an assistant on this machine
/// (`mcp: yes`), which began this process and speaks to it on its standard
/// input and output: the Model Context Protocol, a message a line. Whoever
/// began the process is let in, with no key: they could as well run the
/// program. It is a server like `leash serve` in all else, until its input
/// ends: runs that wait go on, schedules begin, and another process may have
/// the same folder of runs.
pub fn serve_assistant(
    mut program: Program,
    runs: &str,
    messages: crate::stdio::Messages,
    drain: Duration,
) -> Result<(), String> {
    use std::io::BufRead;
    crate::sent::from_here();
    // The doors are for those who come from elsewhere.
    for w in &mut Arc::make_mut(&mut program.file).workflows {
        for e in &mut w.body.exposes {
            (e.key, e.open, e.signed_in) = (None, false, None);
        }
    }
    let server = build(
        Arc::new(program),
        runs,
        false,
        None,
        true,
        String::new(),
        Arc::new(std::sync::OnceLock::new()),
        None,
        runs,
    )?;
    let names: Vec<String> = tools_of(&server).iter().map(|(_, e)| e.name()).collect();
    if names.is_empty() {
        return Err("no workflow of this program is a tool: say in one `expose \"/quote\" as visitor { describe: \"...\"  key: QUOTE_KEY  mcp: yes }`".into());
    }
    eprintln!(
        "leash: {} tool(s) on standard input and output ({})  plan {}  runs in {runs}",
        names.len(),
        names.join(", "),
        &server.program.plan[..12],
    );
    crate::serve_ops::keep_marks();
    start_member(&server, "");
    let desk = Arc::new(Desk {
        server,
        output: Mutex::new(messages.output),
        asked: Default::default(),
    });
    let (mut client, mut batches) = (String::new(), 0);
    let mut input = std::io::BufReader::new(messages.input);
    loop {
        let mut line = vec![];
        match (&mut input).take(LONGEST).read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if line.trim_ascii().is_empty() {
            continue;
        }
        let Ok(body) = serde_json::from_slice::<Value>(&line) else {
            desk.send(&mcp::Fault::new(400, -32700, "the line is not JSON").answer(&Value::Null));
            // The rest of one too long is no message either.
            while !line.ends_with(b"\n") {
                line.clear();
                match (&mut input).take(LONGEST).read_until(b'\n', &mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            continue;
        };
        // What was given up is answered no more. A run it began goes on: it
        // is stopped with `run_cancel`, and looked at with its `id`.
        if body["method"] == "notifications/cancelled" {
            let id = body["params"]["requestId"].to_string();
            if let Some(wanted) = lock(&desk.asked).get_mut(&id) {
                *wanted = false;
            }
            continue;
        }
        // Several messages at once: only 2025-03-26 has it. They are
        // answered together, so none of them is given up alone.
        if let Value::Array(all) = body {
            batches += 1;
            let of = format!("batch {batches}");
            lock(&desk.asked).insert(of.clone(), true);
            let (desk, client) = (desk.clone(), client.clone());
            std::thread::spawn(move || {
                let said: Vec<Value> = all.iter().filter_map(|b| desk.told(b, &client)).collect();
                if !said.is_empty() {
                    desk.send(&json!(said));
                }
                lock(&desk.asked).remove(&of);
            });
            continue;
        }
        let call = match mcp::read(&body, None) {
            Ok(None) => continue,
            Ok(Some(call)) => call,
            Err((_, fault)) => {
                desk.send(&fault);
                continue;
            }
        };
        if let Some(name) = mcp::greeting_of(&call) {
            client = name;
        }
        // A call may take its time: the next message is read meanwhile.
        let id = call.id.to_string();
        lock(&desk.asked).insert(id.clone(), true);
        let (desk, client) = (desk.clone(), client.clone());
        std::thread::spawn(move || {
            let said = desk.told(&body, &client);
            // Given up or not is settled as the answer goes out, and it is
            // under way until it has.
            let wanted = lock(&desk.asked).get(&id) != Some(&false);
            if let Some(said) = said.filter(|_| wanted) {
                desk.send(&said);
            }
            lock(&desk.asked).remove(&id);
        });
    }
    // Whoever asked is gone, or has asked all it had to: what is under way
    // has a moment to end, and a run cut is picked up at the next start.
    let until = std::time::Instant::now() + drain;
    while !lock(&desk.asked).is_empty() && std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
    }
    let cut = crate::serve_ops::wind_up(until);
    if cut > 0 {
        eprintln!("leash: {cut} run(s) still under way are left in their journals, and go on at the next start");
    }
    Ok(())
}

/// Where the messages of an assistant are answered.
struct Desk {
    server: Arc<Server>,
    output: Mutex<Box<dyn Write + Send>>,
    /// What is being answered, by its id, and whether it is still wanted.
    asked: Mutex<std::collections::HashMap<String, bool>>,
}

impl Desk {
    /// The answer to one message, if it wants one.
    fn told(&self, body: &Value, client: &str) -> Option<Value> {
        let mut call = match mcp::read(body, None) {
            Ok(call) => call?,
            Err((_, fault)) => return Some(fault),
        };
        if call.client.is_empty() {
            call.client = client.to_string();
        }
        let asked = Request {
            method: "POST".into(),
            path: mcp::PATH.into(),
            under: String::new(),
            query: String::new(),
            token: None,
            headers: Default::default(),
            peer: None,
            body: Value::Null,
            raw: vec![],
            garbled: false,
            keep: true,
            granted: None,
        };
        Some(tool_answer(&self.server, &asked, &tools_of(&self.server), &call).1)
    }

    /// One message, on a line of its own.
    fn send(&self, message: &Value) {
        let mut out = lock(&self.output);
        let _ = out.write_all(format!("{message}\n").as_bytes());
        let _ = out.flush();
    }
}

/// The workflows an assistant is given as tools (`mcp: yes`).
fn tools_of(server: &Server) -> Vec<(&Workflow, &Expose)> {
    endpoint::all(&server.program.file)
        .into_iter()
        .filter(|(_, e)| e.mcp)
        .collect()
}

/// Whether the page to look at runs is served, and has its address to itself.
fn has_view(program: &Program) -> Result<bool, String> {
    let on = crate::serve_ops::settings().view;
    if on {
        crate::page::free(&program.file)?;
    }
    Ok(on)
}

/// One member of a workspace, served alone, in a process of its own (a
/// machine, a container): what it says reaches the others through the
/// transport, and what they say reaches it the same way. Its runs, journals,
/// inbox and board are what they are for a program served alone.
pub fn serve_member(
    program: Program,
    runs: &str,
    addr: &str,
    stream: bool,
    member: &str,
    remote: Remote,
) -> Result<(), String> {
    let (token, loopback) = guard(addr, &[&program])?;
    let view = has_view(&program)?;
    let mut program = program;
    crate::footprint::slim(&mut program);
    let listener = crate::serve_ops::listen(addr)?;
    let server = build(
        Arc::new(program),
        runs,
        stream,
        token,
        loopback,
        member.to_string(),
        Arc::new(std::sync::OnceLock::new()),
        Some(remote),
        runs,
    )?;
    let scheme = crate::serve_tls::scheme();
    println!(
        "leash: serving member `{member}` of workspace {} on {scheme}://{addr}  plan {}  runs in {runs}  signals over {}{}",
        server.remote.as_ref().map(|r| r.workspace.as_str()).unwrap_or(""),
        &server.program.plan[..12],
        server.remote.as_ref().map(|r| r.transport.describe()).unwrap_or_default(),
        if server.token.is_some() || endpoint::has_door(&server.program.file) {
            ""
        } else {
            "  (no LEASH_TOKEN: open to anyone who can reach it)"
        }
    );
    if view {
        println!("leash: its runs, in a browser: {scheme}://{addr}/view");
    }
    start_member(&server, addr);
    crate::serve_ops::accept(
        listener,
        Arc::new(move |stream| {
            let _ = handle(&server, stream);
        }),
    );
    Ok(())
}

/// A workspace, served: every member in this process, each with its own
/// folder of runs, `<runs>/<member>`, its own journals, inbox, board and
/// versions, and so its own replay and audit. A signal one member's run emits
/// is handed to the members that hear it, the way a run's `emit` reaches the
/// workflows of its own program: kept, begun under ids made from the emitting
/// step, never twice. Each member answers at `/members/<name>/...` with the
/// routes a program has; the organization answers at `/org`, `/members` and
/// `/signals` (a signal from outside, told to every member that hears it).
pub fn serve_workspace(
    ws: crate::workspace::Workspace,
    runs: &str,
    addr: &str,
    stream: bool,
) -> Result<(), String> {
    serve_workspace_over(ws, runs, addr, stream, None)
}

/// The same, with the members talking through a transport and not by a call
/// (every member still in this process: to try the way several would talk).
pub fn serve_workspace_over(
    ws: crate::workspace::Workspace,
    runs: &str,
    addr: &str,
    stream: bool,
    transport: Option<Arc<dyn Transport>>,
) -> Result<(), String> {
    let (token, loopback) = {
        let programs: Vec<&Program> = ws.members.iter().map(|m| &m.program).collect();
        guard(addr, &programs)?
    };
    let org = crate::org::json(&ws);
    let name = ws.name().to_string();
    let listener = crate::serve_ops::listen(addr)?;
    let peers = Arc::new(std::sync::OnceLock::new());
    let mut built: Vec<(String, Arc<Server>)> = vec![];
    for m in ws.members {
        // A member that only holds what the others share has nothing to run.
        if m.program.file.workflows.is_empty() {
            continue;
        }
        let mut program = m.program;
        crate::footprint::slim(&mut program);
        let server = build(
            Arc::new(program),
            &format!("{runs}/{}", m.name),
            stream,
            token.clone(),
            loopback,
            m.name.clone(),
            peers.clone(),
            transport.as_ref().map(|t| Remote {
                transport: t.clone(),
                workspace: name.clone(),
            }),
            runs,
        )?;
        built.push((m.name, server));
    }
    if built.is_empty() {
        return Err(format!(
            "workspace {name}: no member has a workflow to serve"
        ));
    }
    let _ = peers.set(built.clone());
    let scheme = crate::serve_tls::scheme();
    println!(
        "leash: serving workspace {name}: {} member(s) on {scheme}://{addr}  runs in {runs}/<member>{}",
        built.len(),
        if token.is_some()
            || built
                .iter()
                .any(|(_, s)| endpoint::has_door(&s.program.file))
        {
            ""
        } else {
            "  (no LEASH_TOKEN: open to anyone who can reach it)"
        }
    );
    if crate::serve_ops::settings().view {
        println!("leash: its runs, in a browser: {scheme}://{addr}/view");
    }
    for (n, server) in &built {
        let scheme = crate::serve_tls::scheme();
        println!(
            "leash: member `{n}`: {} workflow(s)  plan {}  {scheme}://{addr}/members/{n}/",
            server.program.file.workflows.len(),
            &server.program.plan[..12]
        );
        start_member(server, addr);
    }
    let exposes = built
        .iter()
        .any(|(_, s)| endpoint::has_door(&s.program.file));
    let front = Arc::new(Front {
        members: built,
        org,
        exposes,
    });
    crate::serve_ops::accept(
        listener,
        Arc::new(move |stream| {
            let _ = handle_front(&front, stream);
        }),
    );
    Ok(())
}

/// The server of a tenant of this program, made when it is first needed. A
/// tenant that has no folder yet is made only when something is to begin in
/// it (`create`): looking at one that does not exist is a 404, and creates
/// nothing. Where the program asks for a profile kept in a file, a tenant
/// with none is not made.
fn tenant_server(
    server: &Arc<Server>,
    id: &str,
    create: bool,
) -> Result<Arc<Server>, (u16, String)> {
    crate::tenant::check(id).map_err(|m| (400, m))?;
    let Some(root) = server.tenants.root.get().cloned() else {
        return Err((500, "the server is not ready".into()));
    };
    if id == "default" {
        return Ok(root);
    }
    // Shared out among processes: a tenant of another shard is not served
    // here, and nothing of it is made (421: the proxy sent it to the wrong
    // one).
    if let Err((theirs, n)) = shard_for(id) {
        return Err((
            421,
            format!("tenant `{id}` is served by shard {theirs} of {n}, not this one"),
        ));
    }
    let mut map = lock(&server.tenants.map);
    if let Some(s) = map.get(id) {
        return Ok(s.clone());
    }
    let dir = crate::tenant::dir_of(std::path::Path::new(&root.runs), id).map_err(|m| (400, m))?;
    if !create && !dir.is_dir() {
        return Err((404, format!("no tenant `{id}`")));
    }
    let file = &root.program.file;
    if let (true, Some(decl)) = (create, &file.tenant) {
        if decl.tool.is_none() {
            crate::tenant::from_file(file, id).map_err(|m| (422, m))?;
        }
    }
    let made = build_for(
        root.program.clone(),
        &dir.to_string_lossy(),
        root.stream,
        root.token.clone(),
        root.loopback,
        root.me.clone(),
        root.peers.clone(),
        root.remote.as_ref().map(|r| Remote {
            transport: r.transport.clone(),
            workspace: r.workspace.clone(),
        }),
        id,
        root.tenants.clone(),
        root.secret.clone(),
    )
    .map_err(|m| (500, m))?;
    map.insert(id.to_string(), made.clone());
    drop(map);
    let addr = lock(&server.tenants.addr).clone();
    start_member(&made, &addr);
    Ok(made)
}

/// Makes the server of every tenant the folder of the runs (or the profiles
/// of the program) says exists, so that what is waiting in them is picked up
/// and their schedules run.
fn start_tenants(server: &Arc<Server>) {
    let mut ids = crate::tenant::ids(std::path::Path::new(&server.runs));
    if server.program.file.tenant.is_some() {
        ids.extend(crate::tenant::profile_ids(&server.program.file));
    }
    ids.sort();
    ids.dedup();
    for id in ids
        .into_iter()
        .filter(|i| i != "default" && shard_for(i).is_ok())
    {
        if let Err((_, m)) = tenant_server(server, &id, true) {
            eprintln!("leash: tenant `{id}` is not served: {m}");
        }
    }
}

/// `/tenants/{id}/...` and the header `X-Leash-Tenant`: which tenant a call
/// is for, and the path left once the prefix is taken off. A call that says
/// two tenants is refused.
fn tenant_of_request(req: &Request) -> Result<Option<(String, String)>, String> {
    let by_header = req
        .headers
        .get("x-leash-tenant")
        .map(|h| h.trim().to_string());
    let segs: Vec<&str> = req.path.trim_matches('/').split('/').collect();
    let by_path = match segs.as_slice() {
        ["tenants", id, rest @ ..] if !rest.is_empty() => {
            Some((id.to_string(), format!("/{}", rest.join("/"))))
        }
        _ => None,
    };
    match (by_path, by_header) {
        (Some((a, _)), Some(b)) if a != b => Err(format!(
            "the path is for tenant `{a}` and the header X-Leash-Tenant for `{b}`: one call, one tenant"
        )),
        (Some(x), _) => Ok(Some(x)),
        (None, Some(h)) if segs.first() != Some(&"tenants") => Ok(Some((h, req.path.clone()))),
        (None, Some(_)) => Err("X-Leash-Tenant goes with a path of the program, not with /tenants".into()),
        (None, None) => Ok(None),
    }
}

/// Whether a call at a door of the program may make the tenant it names, where
/// none is there yet. Who a tenant is, the operator says, and never a
/// stranger: at a door open to anyone, one who makes names up would have a
/// folder, a record and a new count of its limits for each.
fn knows_tenant(server: &Server, req: &Request, id: &str, path: &str) -> bool {
    let file = &server.program.file;
    // Held to the profile the operator wrote for it (`tenant_server`).
    let listed = file.tenant.as_ref().is_some_and(|d| d.tool.is_none());
    if listed || own_ok(server, req) {
        return true;
    }
    let token = req.token.as_deref();
    let under = format!("{}/tenants/{id}", req.under);
    let opens = |e: &Expose| match (&e.key, &e.signed_in) {
        _ if e.open => false,
        (_, Some(_)) => {
            let session = session_of(req, &e.found_under(&under));
            let_in_at(server, id, e, token.or(session.as_deref())).is_ok()
        }
        (Some(name), _) => endpoint_key_var(name, id, &server.runs)
            .and_then(|var| std::env::var(var).ok())
            .filter(|key| !key.is_empty())
            .is_some_and(|key| token.is_some_and(|t| endpoint::same_token(t, &key))),
        _ => false,
    };
    if let Some((_, e, _)) = endpoint::find(file, path) {
        return opens(e);
    }
    if let Some(hook) = webhook::find(file, path) {
        let dir = crate::tenant::dir_of(std::path::Path::new(&server.runs), id).ok();
        return hook_keys(hook, dir.as_deref(), id).is_ok_and(|keys| !keys.is_empty());
    }
    endpoint::routed(file, path)
        .iter()
        .any(|(_, r, _)| opens(&r.door))
}

/// The path without `/tenants/{id}`, for telling whether it is an endpoint's.
fn strip_tenant_prefix(path: &str) -> String {
    let segs: Vec<&str> = path.trim_matches('/').split('/').collect();
    match segs.as_slice() {
        ["tenants", _, rest @ ..] if !rest.is_empty() => format!("/{}", rest.join("/")),
        _ => path.to_string(),
    }
}

/// What a tenant is, for `GET /tenants` and `GET /tenants/{id}`: its
/// profile, its runs by state, its quota used.
fn tenant_json(root: &Arc<Server>, id: &str) -> Value {
    let (runs_dir, in_map) = match crate::tenant::dir_of(std::path::Path::new(&root.runs), id) {
        Ok(d) => (
            d,
            id == "default" || lock(&root.tenants.map).contains_key(id),
        ),
        Err(m) => return json!({"id": id, "error": m}),
    };
    let mut v = crate::tenant::summary(
        &root.program.file,
        id,
        &runs_dir,
        crate::inbox::now_ms(),
        in_map,
    );
    // The names of the keys it has of its own, never their values.
    if let Value::Object(m) = &mut v {
        m.insert("keys".into(), json!(crate::tenant::key_names(&runs_dir)));
    }
    v
}

/// What answers on a workspace's address: the members, and the organization.
struct Front {
    members: Vec<(String, Arc<Server>)>,
    org: Value,
    /// Some member has a door to the outside: with no token, the organization's
    /// own routes then answer only on this machine.
    exposes: bool,
}

impl Front {
    fn member(&self, name: &str) -> Option<&Arc<Server>> {
        self.members.iter().find(|(n, _)| n == name).map(|(_, s)| s)
    }

    /// What a path is of a member.
    fn door(&self, path: &str) -> Door {
        let segs: Vec<&str> = path.trim_matches('/').split('/').collect();
        match segs.as_slice() {
            ["members", name, rest @ ..] => self.member(name).map_or(Door::Own, |s| {
                door_of(
                    &s.program.file,
                    &strip_tenant_prefix(&format!("/{}", rest.join("/"))),
                )
            }),
            _ => Door::Own,
        }
    }
}

fn handle_front(front: &Arc<Front>, stream: Conn) -> std::io::Result<()> {
    connection(stream, &|p| front.door(p), &|stream, req| {
        front_request(front, stream, req)
    })
}

fn front_request(front: &Arc<Front>, stream: Conn, mut req: Request) -> std::io::Result<()> {
    let first = front.members[0].1.clone();
    let all: Vec<Arc<Server>> = front.members.iter().map(|(_, s)| s.clone()).collect();
    let member = |name: &str| front.member(name).cloned();
    if let Some(done) = accounts::door(&all, &member, &stream, &req) {
        return done;
    }
    if let Some(done) = operations(&stream, &req, &|r| own_ok(&first, r)) {
        return done;
    }
    let state: Vec<(String, u8)> = front
        .members
        .iter()
        .map(|(n, s)| (n.clone(), s.up.load(Ordering::SeqCst)))
        .collect();
    if let Some(done) = probe(&stream, &req, Some(&state)).or_else(|| page(&stream, &req, true)) {
        return done;
    }
    let path = req.path.trim_matches('/').to_string();
    let segments: Vec<&str> = path.split('/').collect();
    if let ["members", name, rest @ ..] = segments.as_slice() {
        let Some(server) = front.member(name) else {
            return respond(
                &stream,
                404,
                &json!({"error": format!("no member `{name}`"),
                        "members": front.members.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>()}),
            );
        };
        req.under = format!("/members/{name}");
        req.path = format!("/{}", rest.join("/"));
        return handle_request(server, stream, req);
    }
    let first = &front.members[0].1;
    // The endpoints of every member, each at its own place.
    if req.method == "GET" && path == ".well-known/leash.json" {
        let mut list: Vec<Value> = vec![];
        for (n, s) in &front.members {
            for (w, e) in endpoint::all(&s.program.file) {
                if allowed(s, e, req.token.as_deref()) {
                    list.push(json!({"member": n, "name": e.name(),
                        "path": format!("/members/{n}{}", e.path),
                        "auth": if e.open { "none" } else { "bearer" },
                        "describe": endpoint::described(w, e)}));
                }
            }
        }
        return respond(
            &stream,
            200,
            &json!({"contract": endpoint::CONTRACT, "endpoints": list}),
        );
    }
    if req.method == "GET" && path == a2a::CARD {
        let agents: Vec<_> = front
            .members
            .iter()
            .flat_map(|(n, s)| {
                endpoint::all(&s.program.file)
                    .into_iter()
                    .filter(|(_, e)| e.a2a)
                    .map(move |(w, e)| (s, w, e, format!("/members/{n}")))
            })
            .collect();
        if !agents.is_empty() {
            return the_card(&stream, &req, &agents);
        }
    }
    let own = match &first.token {
        Some(t) => req.token.as_deref().is_some_and(|x| server_token(x, t)),
        None if !front.exposes => open_route_ok(first, &req),
        None => from_here(&req),
    };
    // A tenant's token: its own tenant's signals, and nothing else here.
    let tenant_signal = match (own, tenant_token(first, &req)) {
        (false, Some(t)) => {
            let its = matches!(segments.as_slice(), ["tenants", id, "signals"] if *id == t)
                && !req.headers.contains_key("x-leash-tenant");
            if !its {
                return refuse_tenant_token(
                    &stream,
                    &t,
                    &format!("of the workspace's routes it opens /tenants/{t}/signals and /members/<name>/tenants/{t}/..."),
                );
            }
            true
        }
        _ => false,
    };
    let own = own || tenant_signal;
    if !own {
        let why = if first.token.is_some() {
            "missing or wrong bearer token"
        } else {
            "this server has no LEASH_TOKEN: its own routes answer only on its machine"
        };
        return respond(&stream, 401, &json!({"error": why}));
    }
    if let Some(done) = over_rate(&stream, &req) {
        return done;
    }
    // A signal of one tenant: `/tenants/{id}/signals`, or the header.
    let (tenant, segments): (String, Vec<&str>) = match segments.as_slice() {
        ["tenants", id, rest @ ..] if !rest.is_empty() => (id.to_string(), rest.to_vec()),
        _ => (
            req.headers
                .get("x-leash-tenant")
                .map(|t| t.trim().to_string())
                .unwrap_or_else(|| "default".to_string()),
            segments.clone(),
        ),
    };
    if let Err(m) = crate::tenant::check(&tenant) {
        return respond(&stream, 400, &json!({"error": m}));
    }
    match (req.method.as_str(), segments.as_slice()) {
        ("GET", ["org"]) | ("GET", [""]) => respond(&stream, 200, &front.org),
        ("GET", ["members"]) => {
            let list: Vec<Value> = front
                .members
                .iter()
                .map(|(n, s)| {
                    json!({"name": n, "plan": s.program.plan,
                           "workflows": s.program.file.workflows.iter().map(|w| w.name.clone()).collect::<Vec<_>>(),
                           "runs": format!("/members/{n}/runs")})
                })
                .collect();
            respond(&stream, 200, &json!({"members": list}))
        }
        (_, ["pause" | "resume"]) => {
            let all: Vec<Arc<Server>> = front.members.iter().map(|(_, s)| s.clone()).collect();
            // The folder the members' own are in: it holds them all.
            let runs = std::path::Path::new(&first.runs);
            brake(&stream, &req, &all, runs.parent().unwrap_or(runs))
        }
        // Something happened outside: every member that hears it is told.
        ("POST", ["signals"]) => {
            let b = &req.body;
            let (Some(signal), by) = (b["signal"].as_str(), b["as"].as_str().unwrap_or("")) else {
                return respond(
                    &stream,
                    400,
                    &json!({"error": "the body must be {signal, value, as}"}),
                );
            };
            let hearers: Vec<&(String, Arc<Server>)> = front
                .members
                .iter()
                .filter(|(_, s)| {
                    s.hears.contains(signal) && s.program.file.signal(signal).is_some()
                })
                .collect();
            if hearers.is_empty() {
                return respond(
                    &stream,
                    404,
                    &json!({"error": format!("no member hears a signal `{signal}`")}),
                );
            }
            if !hearers
                .iter()
                .any(|(_, s)| s.program.file.roles.iter().any(|r| r == by))
            {
                return respond(
                    &stream,
                    403,
                    &json!({"error": format!("role `{by}` is not one of the roles of a member that hears `{signal}`")}),
                );
            }
            // One id for every member: a retry is one signal in each.
            let id = b["id"]
                .as_str()
                .or_else(|| req.headers.get("idempotency-key").map(String::as_str))
                .map(String::from)
                .unwrap_or_else(|| crate::inbox::fresh_id(signal));
            let about = match About::said(b, crate::inbox::now_ms()) {
                Ok(about) => about,
                Err(m) => return respond(&stream, 400, &json!({"error": m})),
            };
            let mut told = serde_json::Map::new();
            let mut code = 200;
            for (n, s) in hearers {
                let s = &match tenant_server(s, &tenant, true) {
                    Ok(t) => t,
                    Err((c, m)) => {
                        code = code.max(c);
                        told.insert(n.clone(), json!({"error": m}));
                        continue;
                    }
                };
                let (c, body) = post_signal(
                    s,
                    signal,
                    &b["value"],
                    by,
                    Some(&id),
                    about.clone(),
                    &Value::Null,
                );
                code = code.max(c);
                told.insert(n.clone(), body);
            }
            respond(
                &stream,
                code,
                &json!({"signal": signal, "id": id, "members": told}),
            )
        }
        ("GET", ["view"]) => respond(
            &stream,
            404,
            &json!({"error": "no page here: `leash serve --view yes` serves one, to look at the runs in a browser"}),
        ),
        _ => respond(&stream, 404, &json!({"error": "no such route"})),
    }
}

/// The token being retired (`LEASH_TOKEN_PREVIOUS`), still let in beside
/// `LEASH_TOKEN` while the callers move to the new one.
static PREVIOUS_TOKEN: Mutex<Option<String>> = Mutex::new(None);

/// Whether a token a caller presents is the server's: `LEASH_TOKEN`, or the
/// one it replaces.
fn server_token(given: &str, token: &str) -> bool {
    let previous = lock(&PREVIOUS_TOKEN).clone();
    // Both compared, whichever matches: the time says nothing of which.
    let now = endpoint::same_token(given, token);
    let before = previous.is_some_and(|p| endpoint::same_token(given, &p));
    now | before
}

/// The token the server's own routes ask for, and whether it listens on this
/// machine only; and the refusal to listen beyond it with no way to tell who
/// is calling.
fn guard(addr: &str, programs: &[&Program]) -> Result<(Option<String>, bool), String> {
    let token = std::env::var("LEASH_TOKEN").ok().filter(|t| !t.is_empty());
    let previous = std::env::var("LEASH_TOKEN_PREVIOUS")
        .ok()
        .filter(|t| !t.is_empty());
    if previous.is_some() && token.is_none() {
        return Err("`LEASH_TOKEN_PREVIOUS` is the token being replaced, and there is no `LEASH_TOKEN` replacing it: set `LEASH_TOKEN` to the new one".into());
    }
    *lock(&PREVIOUS_TOKEN) = previous;
    if programs.iter().any(|p| accounts::has(&p.file)) {
        crate::accounts::can_keep()?;
        accounts::apart(programs)?;
    }
    let loopback = {
        let host = addr.rsplit_once(':').map_or(addr, |(h, _)| h);
        let host = host.trim_matches(['[', ']']);
        host.eq_ignore_ascii_case("localhost")
            || host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    };
    // The server's own routes start runs and answer what runs ask of people:
    // beyond this machine they are reached with a token or not at all.
    if !loopback
        && token.is_none()
        && !programs.iter().any(|p| endpoint::has_door(&p.file))
        && !std::env::var("LEASH_OPEN").is_ok_and(|v| matches!(v.as_str(), "yes" | "1" | "true"))
    {
        return Err(format!(
            "{addr} is beyond this machine, and the server has no `LEASH_TOKEN`: anyone who can reach it could start runs and answer what they ask of people. Set `LEASH_TOKEN` (callers present it as a bearer token), or say it is meant with `--open yes`"
        ));
    }
    Ok((token, loopback))
}

/// One program, ready to be served: its endpoints' keys read, its folder of
/// runs made.
#[allow(clippy::too_many_arguments)]
fn build(
    program: Arc<Program>,
    runs: &str,
    stream: bool,
    token: Option<String>,
    loopback: bool,
    me: String,
    peers: Peers,
    remote: Option<Remote>,
    access: &str,
) -> Result<Arc<Server>, String> {
    let here = crate::tenant::of_dir(
        &crate::real::path(runs).unwrap_or_else(|_| std::path::PathBuf::from(runs)),
    );
    if here != "default" {
        return Err(format!(
            "{runs} is the folder of tenant `{here}`: `leash serve` serves every tenant from the runs folder above it (`--runs {}`)",
            crate::tenant::root_of(
                &crate::real::path(runs).unwrap_or_else(|_| std::path::PathBuf::from(runs))
            )
            .display()
        ));
    }
    let tenants = Arc::new(Tenants {
        root: std::sync::OnceLock::new(),
        map: Mutex::new(Default::default()),
        gate: crate::tenant::Gate::new(match MAX_RUNS.load(Ordering::SeqCst) {
            0 => None,
            n => Some(n as usize),
        }),
        alarms: Default::default(),
        addr: Mutex::new(String::new()),
        access: std::path::PathBuf::from(access),
    });
    let server = build_for(
        program,
        runs,
        stream,
        token,
        loopback,
        me,
        peers,
        remote,
        "default",
        tenants.clone(),
        Arc::new(Secret {
            runs: runs.to_string(),
            cell: std::sync::OnceLock::new(),
        }),
    )?;
    let _ = tenants.root.set(server.clone());
    Ok(server)
}

/// The key an endpoint's callers present for a tenant: the variable
/// `<NAME>__<TENANT>` (the tenant in capitals, `-` as `_`) where the tenant
/// has one of its own. A tenant other than `default` has no door the shared
/// key opens: a caller of one tenant's endpoint must not be able to name
/// another's.
///
/// None: another tenant's id names the same variable (`acme-corp`,
/// `acme_corp`), and a caller holding one's key would open the other's door.
fn endpoint_key_var(name: &str, tenant: &str, runs: &str) -> Option<String> {
    if tenant == "default" {
        Some(name.to_string())
    } else {
        let root = crate::tenant::root_of(std::path::Path::new(runs));
        crate::tenant::key_var(Some(&root), tenant, name)
    }
}

/// Where the members of the workspace meet over the locks they share, for the
/// runs of one tenant of this one.
fn meeting(
    program: &Program,
    runs: &str,
    me: &str,
    remote: Option<&Remote>,
    root: &std::path::Path,
    tenant: &str,
) -> Result<Option<crate::meet::Meet>, String> {
    use crate::meet::Meet;
    Ok(match remote {
        Some(r) => Some(Meet::over(r.transport.clone(), &r.workspace, tenant, me)),
        None if !me.is_empty() => Some(Meet::beside(root, tenant, me)),
        // A program served alone, which may be a member all the same.
        None => {
            if program.file.locks.iter().all(|l| l.of.is_none()) {
                return Ok(None);
            }
            let listed = crate::workspace::membership(&program.root.to_string_lossy())?;
            let runs = std::path::Path::new(runs);
            let meet = Meet::of(&program.file, listed, None, runs, tenant)?;
            if let (Some(m), "default") = (&meet, tenant) {
                println!("leash: the locks it shares with its workspace are held at {}: members whose runs are not kept beside its own are held apart only over a transport (--transport)", m.describe());
            }
            meet
        }
    })
}

#[allow(clippy::too_many_arguments)]
fn build_for(
    program: Arc<Program>,
    runs: &str,
    stream: bool,
    token: Option<String>,
    loopback: bool,
    me: String,
    peers: Peers,
    remote: Option<Remote>,
    tenant: &str,
    tenants: Arc<Tenants>,
    secret: Arc<Secret>,
) -> Result<Arc<Server>, String> {
    crate::private::create_dir_all(runs).map_err(|e| format!("{runs}: {e}"))?;
    crate::sent::a_server(&program.file);
    crate::pass::a_server(&secret.runs);
    // An endpoint's key is read once, here: a server that cannot check its
    // callers does not open the door.
    let mut keys = std::collections::HashMap::new();
    let routes = endpoint::routes(&program.file);
    let routes = routes.into_iter().map(|(w, r)| (w, &r.door));
    for (w, e) in endpoint::all(&program.file).into_iter().chain(routes) {
        if let Some(s) = &e.signed_in {
            let told = [("sign in at", &s.issuer), ("sign in for", &s.audience)];
            let page = e.opens.client.iter().map(|c| ("sign in to the page as", c));
            for (what, t) in told.into_iter().chain(page) {
                if let (Some(var), None) = (t.var(), t.now()) {
                    return Err(format!(
                        "endpoint \"{}\" (`{}`): its callers {what} what `{var}` says, and `{var}` is not set",
                        e.path, w.name
                    ));
                }
            }
            if let Some(var) = &e.opens.secret {
                if !std::env::var(var).is_ok_and(|v| !v.trim().is_empty()) {
                    return Err(format!(
                        "endpoint \"{}\" (`{}`): the secret of its page, where people sign in, is what `{var}` holds, and `{var}` is not set",
                        e.path, w.name
                    ));
                }
            }
            for var in s.introspect.iter().flat_map(|i| i.vars()) {
                if !std::env::var(var).is_ok_and(|v| !v.trim().is_empty()) {
                    return Err(format!(
                        "endpoint \"{}\" (`{}`): it asks about its callers' tokens with what `{var}` says (`introspect`), and `{var}` is not set",
                        e.path, w.name
                    ));
                }
            }
            let at = s.issuer.now().unwrap_or_default();
            if !(at.starts_with("https://")
                || at.starts_with("http://") && crate::net::is_local(&at))
            {
                return Err(format!(
                    "endpoint \"{}\" (`{}`): its callers sign in at \"{}\", which is no address on https://",
                    e.path, w.name, crate::net::hide(&at)
                ));
            }
        }
        if let Some(name) = &e.key {
            let Some(name) = &endpoint_key_var(name, tenant, runs) else {
                // Two tenants, one variable: neither has a door by it.
                continue;
            };
            match std::env::var(name).ok().filter(|v| !v.is_empty()) {
                Some(v) => {
                    keys.insert(e.path.clone(), v);
                }
                // A tenant with no key of its own has no door: the shared
                // key is not the key of a tenant.
                None if tenant != "default" => {}
                None => {
                    return Err(format!(
                        "endpoint \"{}\" (`{}`): its callers present the token `{name}` holds, and `{name}` is not set",
                        e.path, w.name
                    ))
                }
            }
        }
    }
    // The keys other services sign with, the same way.
    let mut hooks = std::collections::HashMap::new();
    for h in program.file.webhooks.iter().filter(|h| h.heard.is_none()) {
        if tenant != "default" {
            break;
        }
        let its = hook_keys(h, None, tenant).map_err(|m| format!("webhook \"{}\": {m}", h.path))?;
        if its.is_empty() {
            return Err(format!(
                "webhook \"{}\": the calls of {} are held to the key that `{}` holds, and `{}` is not set",
                h.path,
                if matches!(h.from.as_str(), "header" | "token") {
                    "the service"
                } else {
                    &h.from
                },
                h.key,
                h.key,
            ));
        }
        hooks.insert(h.path.clone(), its);
    }
    // Where its signals go: a server that could not send them says so now.
    if let Some(why) = program
        .file
        .events
        .iter()
        .find_map(|d| crate::bus::lacks(&program.file, d))
    {
        return Err(why);
    }
    let meet = meeting(
        &program,
        runs,
        &me,
        remote.as_ref(),
        &tenants.access,
        tenant,
    )?;
    let hears = crate::workspace::facts(&program.file)
        .hears
        .into_iter()
        .map(|h| h.signal)
        .collect();
    let server = Arc::new(Server {
        program,
        runs: runs.to_string(),
        tenant: tenant.to_string(),
        tenants,
        profiles: Mutex::new(Default::default()),
        starting: Mutex::new(Default::default()),
        starters: Mutex::new(Default::default()),
        active: Mutex::new(HashSet::new()),
        ahead: Mutex::new(HashSet::new()),
        unbegun: Mutex::new(Default::default()),
        held_up: Default::default(),
        watch: Mutex::new(HashSet::new()),
        for_locks: Mutex::new(Default::default()),
        for_data: Mutex::new(Default::default()),
        meet,
        unsaid: AtomicBool::new(true),
        own_ids: Mutex::new(Default::default()),
        token,
        counter: AtomicU64::new(0),
        keys,
        hooks,
        shifts: Mutex::new(TenantShifts::load(std::path::Path::new(runs))),
        limiter: Mutex::new(endpoint::Limiter::default()),
        secret,
        stream,
        loopback,
        me,
        peers,
        hears,
        up: AtomicU8::new(0),
        remote: remote.map(|r| RemoteState {
            transport: r.transport,
            workspace: r.workspace,
            records: transport::Records::open_for(std::path::Path::new(runs), tenant),
            publish_now: Mutex::new(None),
            taken: AtomicU64::new(0),
        }),
        events_now: Mutex::new(vec![]),
    });
    server.send_events()?;
    Ok(server)
}

/// Starts what a served program does by itself: says what it exposes, picks
/// up the runs that were under way, and begins the sweep of waiting runs,
/// the clock of its schedules and the look at carried work.
fn start_member(server: &Arc<Server>, addr: &str) {
    let tag = match (server.me.is_empty(), server.tenant.as_str()) {
        (true, "default") => String::new(),
        (false, "default") => format!("[{}] ", server.me),
        (true, t) => format!("[tenant {t}] "),
        (false, t) => format!("[{} tenant {t}] ", server.me),
    };
    let is_default = server.tenant == "default";
    if is_default {
        *lock(&server.tenants.addr) = addr.to_string();
        if let Some(team) = &server.program.file.team {
            let board = std::path::Path::new(&server.runs).join("board.json");
            crate::serve_ops::show_figures(&server.me, board, team);
        }
    }
    if !addr.is_empty() {
        accounts::known(server, addr);
        let calls = |e: &crate::ast::Endpoint| {
            let back = e.a2a.as_ref().and_then(|a| a.call_back.as_ref());
            back.is_some()
        };
        let file = &server.program.file;
        if let Some(root) = file.root.as_ref().filter(|_| file.tools.iter().any(calls)) {
            let under = match server.me.as_str() {
                "" => String::new(),
                me => format!("/members/{me}"),
            };
            crate::a2a::calls::served(root, format!("{}{under}", base_at(addr)));
        }
    }
    // With no address, it is spoken to by the one who started it.
    let heard = is_default && !addr.is_empty();
    if heard {
        server.hear_events();
    }
    let doors = server.program.file.webhooks.iter();
    for h in doors.filter(|h| heard && h.heard.is_none()) {
        let scheme = crate::serve_tls::scheme();
        println!(
            "leash: {tag}webhook at {scheme}://{addr}{}{} for {}, whose calls {} `{}`",
            if server.me.is_empty() || server.peers.get().is_none() {
                String::new()
            } else {
                format!("/members/{}", server.me)
            },
            h.path,
            if matches!(h.from.as_str(), "header" | "token") {
                "a service"
            } else {
                &h.from
            },
            match h.from == webhook::EVENTS {
                true => "show the key in",
                false => "are signed with the key in",
            },
            h.key,
        );
    }
    for (w, e) in endpoint::all(&server.program.file)
        .into_iter()
        .filter(|_| heard)
    {
        let scheme = crate::serve_tls::scheme();
        println!(
            "leash: {tag}`{}` is exposed at {scheme}://{addr}{}{} as {}{}",
            w.name,
            if server.me.is_empty() || server.peers.get().is_none() {
                String::new()
            } else {
                format!("/members/{}", server.me)
            },
            e.path,
            e.role,
            match (e.open, e.page) {
                (_, true) if e.signed_in.is_some() =>
                    "  (a page in a browser, where people sign in)",
                _ if e.signed_in.is_some() => "  (to those who signed in)",
                (true, true) => "  (a page in a browser, open to anyone who can reach it)",
                (true, false) => "  (open to anyone who can reach it)",
                (false, true) => "  (a page in a browser, which asks for the key)",
                (false, false) => "",
            }
        );
        if e.page && e.signed_in.is_some() {
            let told = std::env::var("LEASH_PUBLIC_URL").unwrap_or_default();
            let base = match told.trim().trim_end_matches('/') {
                "" => format!("{scheme}://{addr}"),
                url => url.to_string(),
            };
            let me = match server.me.is_empty() || server.peers.get().is_none() {
                true => String::new(),
                false => format!("/members/{}", server.me),
            };
            println!(
                "leash: {tag}where people sign in, the page is to be known by the address they come back to: {base}{me}{}/{SIGNED_IN}",
                e.path
            );
        }
    }
    for (w, r) in endpoint::routes(&server.program.file)
        .into_iter()
        .filter(|_| heard)
    {
        let scheme = crate::serve_tls::scheme();
        println!(
            "leash: {tag}`{}` answers {} {scheme}://{addr}{}{} as {}{}",
            w.name,
            r.method.to_uppercase(),
            if server.me.is_empty() || server.peers.get().is_none() {
                String::new()
            } else {
                format!("/members/{}", server.me)
            },
            r.path,
            r.door.role,
            if r.door.open {
                "  (open to anyone who can reach it)"
            } else if r.door.signed_in.is_some() {
                "  (to those who signed in)"
            } else {
                ""
            }
        );
    }
    if heard {
        try_the_sign_ins(server, &tag);
    }
    if heard && server.token.is_none() && endpoint::has_door(&server.program.file) {
        println!(
            "leash: {tag}no LEASH_TOKEN: the server's own routes (/runs, /workflows, ...) answer only to programs of this machine. Behind a proxy, set one"
        );
    }
    // A new version: the runs that wait are looked at before any is played,
    // and those the policy and the compiler allow move to it (§11).
    let deployed = deploy_start(server, &tag);
    server.up.fetch_or(1, Ordering::SeqCst);
    let of = Arc::downgrade(server);
    crate::hearing::tells(std::path::Path::new(&server.runs), move |journal| {
        let run = journal.file_stem().and_then(|s| s.to_str());
        if let (Some(server), Some(run)) = (of.upgrade(), run) {
            spawn_run(&server, run.to_string(), None);
        }
    });
    resume_unfinished(server);
    if server.remote.is_some() {
        start_remote(server);
    } else {
        server.up.fetch_or(2, Ordering::SeqCst);
    }
    if let Some(a) = deployed {
        announce(server, a);
    }
    // Runs that go on under an earlier version of the program: said once.
    for row in crate::versions::list(
        std::path::Path::new(&server.runs),
        Some(&server.program.plan),
    ) {
        if !row.newest && !row.live.is_empty() {
            println!(
                "leash: {tag}{} run(s) are still on the earlier version {}{}: they finish on it; new runs begin on {}",
                row.live.len(),
                &row.plan[..12],
                if row.kept() { "" } else { " (not kept: it began on a Leash that kept none)" },
                &server.program.plan[..12]
            );
        }
    }
    // The sweep of waiting runs, the clock of the schedules and the look at
    // carried work: one loop each for this program and all its tenants,
    // started by the default tenant's server; then the tenants whose
    // folders, or profiles, are there.
    if is_default {
        start_loops(server, &tag);
        start_tenants(server);
    }
}

/// What the sweeper remembers of one tenant between its looks.
#[derive(Default)]
struct SweepState {
    sweeps: u32,
    scorer: Option<crate::live::LiveHost>,
    scoring_said: Option<String>,
    last_full: Option<std::time::Instant>,
    reported: usize,
    /// The runs that stand on a question or on a moment to come, each with how
    /// its journal and the board were when it was last looked at. Played
    /// again, it would only wait again: it is left until one of them changes,
    /// or its moment comes (`Alarms`).
    /// So is one left under way by a process that is gone, which has been
    /// taken up from there once already.
    still: std::collections::HashMap<String, Still>,
    /// The journals this server did not write and has looked at once since
    /// its last full look: a new name in the folder is another server's run.
    met: std::collections::HashSet<String>,
}

/// When a journal was last written and how long it was, and when the board
/// it reads was last written.
type Still = (std::time::SystemTime, u64, Option<std::time::SystemTime>);

/// Whether a run waits for people, or for a moment that is known (`at`, for
/// which an alarm is set), and for nothing else: no signal, lock or other run
/// is waited for.
fn stands_still(s: &Value, now: u64) -> bool {
    let none =
        |v: &Value| v.is_null() || v == &json!(false) || v.as_array().is_some_and(|a| a.is_empty());
    // A question says its limit, `null` where it has none; one put by an
    // earlier version of Leash says nothing, and is looked at.
    let known = |d: &Value| d.get("timeout").is_some();
    let asks = s["pending"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let wakes = s["wakes_at"].as_u64();
    let other = ["waits_for", "waits_lock", "waits_until", "queued", "calls"];
    let more = ["paused", "cancelling", "follows"];
    s["state"] == "waiting"
        && (!asks.is_empty() || wakes.is_some())
        && asks.iter().all(known)
        && wakes.is_none_or(|t| t > now)
        && other.iter().chain(&more).all(|k| none(&s[*k]))
}

/// One look of the sweeper at one tenant's runs: time passes for the runs
/// that wait, each is looked at again now and then, so a question's
/// `timeout` does what it says without a visitor.
fn sweep_once(sweeper: &Arc<Server>, st: &mut SweepState, full_every: Duration, hourly: u32) {
    if crate::secrets::any(&sweeper.program.file) {
        crate::secrets::sweep(std::path::Path::new(&sweeper.runs));
    }
    // What the policy says of how long journals live (`keep journals`,
    // `redact`): carried out at the start and then every hour.
    if st.sweeps.is_multiple_of(hourly) {
        let rules = crate::retention::Rules::of(&sweeper.program.file);
        let done = crate::retention::sweep(std::path::Path::new(&sweeper.runs), &rules, false);
        for p in &done.deleted {
            eprintln!("leash: kept long enough: deleted {}", p.display());
        }
        for p in &done.redacted {
            eprintln!("leash: personal data taken out of {}", p.display());
        }
        // Runs that reached a place they can be moved from since the
        // server began are moved too, where the policy says `auto`.
        if sweeper
            .program
            .file
            .policy
            .iter()
            .any(|p| matches!(p, crate::ast::Policy::Migrate(..)))
        {
            let opts = crate::deploy::Options {
                auto: true,
                by: "auto".into(),
                deployment: Some(sweeper.program.plan.clone()),
                ..Default::default()
            };
            let done =
                crate::deploy::pass(&sweeper.program, std::path::Path::new(&sweeper.runs), &opts);
            for (run, p) in &done.moved {
                eprintln!(
                    "leash: run {run} moved to version {}: {}",
                    &sweeper.program.plan[..12],
                    p.summary()
                );
            }
        }
        // The versions no journal is on any more go with the journals.
        let gone = crate::versions::prune(
            std::path::Path::new(&sweeper.runs),
            Some(&sweeper.program.plan),
            false,
            false,
        );
        for plan in &gone.removed {
            eprintln!(
                "leash: no run is on version {} any more: removed",
                &plan[..12.min(plan.len())]
            );
        }
        let board = crate::board::FileBoard(std::path::Path::new(&sweeper.runs).join("board.json"));
        let now = chrono::Utc::now().timestamp_millis().max(0) as u64;
        if let Ok(r) = crate::keep::sweep(&board, &rules, now, false) {
            if r["dropped"].as_u64().unwrap_or(0) + r["scrubbed"].as_u64().unwrap_or(0) > 0 {
                eprintln!("leash: kept notes and carried work swept: {r}");
            }
        }
    }
    st.sweeps = st.sweeps.wrapping_add(1);
    // Containers kept for a while (`cleanup: after 2h`), once it is over.
    if (sweeper.program.file.tools.iter()).any(|e| e.image.is_some()) {
        if let Ok(runner) = crate::contained::runner() {
            crate::contained::tidy_beside(&runner);
        }
    }
    // `eval live`: a judge reads the share of finished runs the program
    // names. A judge that cannot be reached is said once, not every tick.
    if !sweeper.program.file.live_evals.is_empty() {
        let judge = st
            .scorer
            .get_or_insert_with(|| crate::live::LiveHost::new(&sweeper.program.file));
        match crate::scoring::sweep(
            &sweeper.program,
            std::path::Path::new(&sweeper.runs),
            judge,
            None,
        ) {
            Ok(done) => {
                st.scoring_said = None;
                for (eval, run, passed, of) in &done.scored {
                    eprintln!("leash: eval live \"{eval}\": {run}: {passed} of {of} held");
                }
            }
            Err(m) if st.scoring_said.as_deref() != Some(m.as_str()) => {
                eprintln!("leash: eval live: {m}");
                st.scoring_said = Some(m);
            }
            Err(_) => {}
        }
    }
    // Signals no run took are not kept for ever either.
    crate::inbox::FileInbox(std::path::Path::new(&sweeper.runs).join("signals")).forget_old();
    // The runs looked at: those not known to have ended (see `watch`),
    // and, at the start and every ten minutes, every journal of the
    // folder, for what this process did not see begin (another replica's
    // runs, a journal put there by hand).
    let full = st.last_full.is_none_or(|t| t.elapsed() >= full_every);
    if full {
        sweeper.unsaid.store(true, Ordering::SeqCst);
    }
    crate::read_once::tidy(&sweeper.runs);
    let ids: Vec<String> = if full {
        crate::hearing::tidy(std::path::Path::new(&sweeper.runs));
        let Ok(dir) = std::fs::read_dir(&sweeper.runs) else {
            return;
        };
        st.last_full = Some(std::time::Instant::now());
        find_unbegun(sweeper);
        // The runs watched are looked at too: one whose journal has gone
        // (kept long enough, a tenant removed) leaves the list.
        let mut ids: Vec<String> = lock(&sweeper.watch).iter().cloned().collect();
        ids.extend(dir.flatten().filter_map(|entry| {
            let path = entry.path();
            // Journals only: the directory also holds the team's
            // board, the marks of the runs being played and their
            // output.
            if path.extension().is_none_or(|x| x != "jsonl") {
                return None;
            }
            path.file_stem().and_then(|s| s.to_str()).map(String::from)
        }));
        ids.sort();
        ids.dedup();
        st.met.clear();
        ids
    } else {
        // The names in the folder that this server knows nothing of: runs
        // that another one has begun since. Were it to die, they are looked
        // after from here. The names alone are read, and each such journal
        // once.
        let mut ids: Vec<String> = lock(&sweeper.watch).iter().cloned().collect();
        let names = std::fs::read_dir(&sweeper.runs).into_iter().flatten();
        let found: Vec<String> = (names.flatten())
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
            .map(|p| p.to_string_lossy().to_string())
            .collect();
        for path in crate::serve_ops::unknown(found) {
            let id = std::path::Path::new(&path).file_stem();
            let Some(id) = id.and_then(|s| s.to_str()).map(String::from) else {
                continue;
            };
            if st.met.insert(id.clone()) {
                ids.push(id);
            }
        }
        ids.sort();
        ids.dedup();
        ids
    };
    let written = |p: &std::path::Path| p.metadata().and_then(|m| Ok((m.modified()?, m.len())));
    let board = std::path::Path::new(&sweeper.runs).join("board.json");
    let board = written(&board).ok().map(|(at, _)| at);
    if full {
        st.still.clear();
    }
    for id in ids {
        let path = std::path::Path::new(&sweeper.runs).join(format!("{id}.jsonl"));
        let journal = path.to_string_lossy().to_string();
        let Ok((at, len)) = written(&path) else {
            lock(&sweeper.watch).remove(&id);
            st.still.remove(&id);
            continue;
        };
        if st.still.get(&id) == Some(&(at, len, board)) {
            continue;
        }
        // A run held back by a changed tool is looked at again too: it
        // goes on by itself once a person has locked the tools again.
        // One parked on a `wait` is looked at when its moment comes.
        let now = chrono::Utc::now().timestamp_millis().max(0) as u64;
        let status = crate::status(&journal);
        let ended = status
            .as_ref()
            .is_ok_and(|s| matches!(s["state"].as_str(), Some("done" | "failed" | "cancelled")));
        if ended {
            lock(&sweeper.watch).remove(&id);
        } else {
            lock(&sweeper.watch).insert(id.clone());
        }
        // Those that wait for a lock are looked at together, below: each on
        // its own, most would be played to go on waiting.
        if let Ok(s) = &status {
            parked_on_locks(sweeper, &id, s);
            parked_on_data(sweeper, &id, s);
        }
        // Where a workspace keeps its board elsewhere, nothing here says it
        // has changed.
        let cut_off = crate::journal::cut_off(&journal);
        if let Some(s) = status.as_ref().ok().filter(|_| !ended) {
            wake_at(sweeper, &id, s);
        }
        if sweeper.meet.is_none()
            && !std::path::Path::new(&format!("{journal}.playing")).exists()
            && status.as_ref().is_ok_and(|s| stands_still(s, now))
        {
            st.still.insert(id.clone(), (at, len, board));
        } else {
            st.still.remove(&id);
        }
        // Accepted by a server that stopped before it could begin it.
        if len == 0 {
            if lock(&sweeper.active).contains(&id) {
                still_begins(&journal);
            } else if !lock(&sweeper.unbegun).contains_key(&id)
                && sweeper.held_up.why(&id).is_none()
                && nobody_begins(&journal)
            {
                println!("leash: run {id} was accepted by a server that is gone: beginning it");
                spawn_run(sweeper, id, None);
            }
            continue;
        }
        // Under way, and nobody plays it: whoever did is gone (another
        // server of this folder), or left it to be gone on with (answered
        // from the command line). Taken up where its journal ends. So is one
        // that waits for something and was cut off: beside what it waits for,
        // an agent may have been at work.
        let left = status.as_ref().is_ok_and(|s| {
            let waits = s["state"] == "waiting" && (s["cancelling"] == true || cut_off);
            (s["state"] == "running" || waits) && s["paused"].is_null()
        });
        if left
            && sweeper.held_up.why(&id).is_none()
            && !lock(&sweeper.active).contains(&id)
            && crate::journal::playing(&journal).is_none()
        {
            println!("leash: run {id} was left under way: going on with it");
            st.still.insert(id.clone(), (at, len, board));
            spawn_run(sweeper, id, None);
            continue;
        }
        let waiting = status.is_ok_and(|s| {
            if let Some(state) = s["state"].as_str() {
                crate::serve_ops::run_state(&journal, state);
            }
            // Paused: what its time or its signals would do waits with it.
            if !s["paused"].is_null() && s["cancelling"] != true {
                return false;
            }
            let open = s["pending"].as_array().is_some_and(|p| !p.is_empty());
            // A signal that came while the run was not being played (the
            // server was down, the delivery was cut short) is taken now.
            let signalled = s["waits_for"].as_array().is_some_and(|w| !w.is_empty())
                && crate::signal_ready(&journal);
            (s["state"] == "waiting"
                && (open || signalled || s["wakes_at"].as_u64().is_none_or(|t| t <= now)))
                || matches!(s["state"].as_str(), Some("held" | "paused"))
        });
        if waiting {
            spawn_run(sweeper, id, None);
        }
    }
    begin_unbegun(sweeper);
    if !crate::serve_ops::draining() {
        for id in sweeper.held_up.due(std::path::Path::new(&sweeper.runs)) {
            spawn_run(sweeper, id, None);
        }
    }
    look_at_locks(sweeper);
    look_at_data(sweeper);
    let watched = lock(&sweeper.watch).len();
    crate::serve_ops::swept(st.reported, watched, full);
    st.reported = watched;
}

/// The moments parked runs go on at (`wait`, the limit of a question or of a
/// signal): each is played when its own comes, and not at the next look of
/// the sweeper, half a minute later at worst.
#[derive(Default)]
struct Alarms {
    set: Mutex<AlarmsSet>,
    bell: std::sync::Condvar,
}

#[derive(Default)]
struct AlarmsSet {
    /// By moment, then by run: its folder and its id.
    due: std::collections::BTreeMap<(u64, String, String), std::sync::Weak<Server>>,
    of: std::collections::HashMap<(String, String), u64>,
    /// The last moment each run was played for. One that is played and still
    /// waits for the same moment is left to the sweeper, not played in a loop.
    rung: std::collections::HashMap<(String, String), u64>,
}

/// Sets the alarm of a parked run to the moment its journal says it goes on.
fn wake_at(server: &Arc<Server>, id: &str, status: &Value) {
    let run = (server.runs.clone(), id.to_string());
    let at = status["wakes_at"]
        .as_u64()
        .filter(|_| status["state"] == "waiting" && status["paused"].is_null());
    let mut set = lock(&server.tenants.alarms.set);
    if let Some(old) = set.of.remove(&run) {
        set.due.remove(&(old, run.0.clone(), run.1.clone()));
    }
    let Some(at) = at else {
        set.rung.remove(&run);
        return;
    };
    if set.rung.get(&run) == Some(&at) {
        return;
    }
    let first = set.due.keys().next().is_none_or(|k| at < k.0);
    let due = (at, run.0.clone(), run.1.clone());
    set.due.insert(due, Arc::downgrade(server));
    set.of.insert(run, at);
    drop(set);
    if first {
        server.tenants.alarms.bell.notify_one();
    }
}

/// Plays each parked run when its moment comes.
fn ring(alarms: &Alarms) {
    let mut set = lock(&alarms.set);
    loop {
        let now = chrono::Utc::now().timestamp_millis().max(0) as u64;
        let next = set.due.keys().next().map(|k| k.0);
        match next {
            Some(at) if at <= now && !crate::serve_ops::draining() => {
                let Some(((at, runs, id), server)) = set.due.pop_first() else {
                    continue;
                };
                let run = (runs, id);
                set.of.remove(&run);
                set.rung.insert(run.clone(), at);
                drop(set);
                if let Some(server) = server.upgrade() {
                    // Another server of this folder may have been first.
                    let journal = format!("{}/{}.jsonl", run.0, run.1);
                    if crate::journal::playing(&journal).is_none() {
                        spawn_run(&server, run.1, None);
                    }
                }
                set = lock(&alarms.set);
            }
            _ => {
                // A minute at most: the clock of the machine may be set.
                let left = next.map_or(60_000, |at| at.saturating_sub(now));
                let nap = Duration::from_millis(left.clamp(10, 60_000));
                let woken = alarms.bell.wait_timeout(set, nap);
                set = woken.unwrap_or_else(|e| e.into_inner()).0;
            }
        }
    }
}

/// Which run waits for a lock under each name, whether that lock is one of
/// the workspace; and the names of each run. Thousands may stand parked, and
/// each of them comes and goes on its own.
#[derive(Default)]
struct ForLocks {
    steps: std::collections::BTreeMap<String, (String, bool)>,
    of_run: std::collections::HashMap<String, Vec<String>>,
}

impl ForLocks {
    fn put(&mut self, hold: &str, run: &str, shared: bool) {
        let its = self.of_run.entry(run.to_string()).or_default();
        its.push(hold.to_string());
        let its = (run.to_string(), shared);
        self.steps.insert(hold.to_string(), its);
    }

    fn leaves(&mut self, run: &str) {
        for hold in self.of_run.remove(run).into_iter().flatten() {
            self.steps.remove(&hold);
        }
    }
}

/// Notes which locks a run that is not being played waits for.
fn parked_on_locks(server: &Arc<Server>, id: &str, status: &Value) {
    let mut parked = lock(&server.for_locks);
    parked.leaves(id);
    if lock(&server.active).contains(id) {
        return;
    }
    let holds = status["waits_lock"].as_array().into_iter().flatten();
    let holds = holds.filter_map(|w| Some((w["hold"].as_str()?, w["workspace"] == true)));
    let mut came = vec![];
    for (hold, shared) in holds {
        came.push(hold.to_string());
        parked.put(hold, id, shared);
    }
    drop(parked);
    if !came.is_empty() {
        crate::bell::came_to_park(came);
    }
}

/// What a run waits to see change (`until::open_waits`), and how it stood when
/// the run was last played here.
struct ForData {
    waits: Vec<Value>,
    stood: Value,
}

/// Notes what a run that is not being played waits to see change.
fn parked_on_data(server: &Arc<Server>, id: &str, status: &Value) {
    let waits = status["waits_until"].as_array().cloned();
    let waits = waits.filter(|w| !w.is_empty() && status["state"] == "waiting");
    let mut parked = lock(&server.for_data);
    match waits {
        Some(waits) => {
            let stood = match parked.remove(id) {
                Some(was) => was.stood,
                None => crate::until::stood(&waits),
            };
            parked.insert(id.to_string(), ForData { waits, stood });
            drop(parked);
            crate::bell::parked();
            // What changed while it was played is looked at now.
            crate::bell::written();
        }
        None => {
            parked.remove(id);
        }
    }
}

/// Whether one of those waits for how another run stands.
fn waits_for_runs(server: &Arc<Server>) -> bool {
    let parked = lock(&server.for_data);
    let reads = |one: &ForData| {
        let reads = one.waits.iter().map(|w| &w["reads"]);
        crate::until::runs_read(reads).next().is_some()
    };
    parked.values().any(reads)
}

/// Plays the runs that wait until something holds, each once for every
/// change of what it reads: the notes and the figures are looked at for all
/// of them at once, and one for which nothing has changed is left alone.
fn look_at_data(server: &Arc<Server>) {
    if lock(&server.for_data).is_empty() || crate::serve_ops::draining() {
        return;
    }
    let now = chrono::Utc::now().timestamp_millis().max(0) as u64;
    let board = crate::board::FileBoard(std::path::Path::new(&server.runs).join("board.json"));
    let mut go = vec![];
    // Those that read the same are looked up once.
    let mut read: std::collections::HashMap<String, Value> = Default::default();
    for (id, one) in lock(&server.for_data).iter_mut() {
        if lock(&server.active).contains(id) {
            continue;
        }
        let what: Vec<&Value> = one.waits.iter().map(|w| &w["reads"]).collect();
        let stands = read
            .entry(serde_json::json!(what).to_string())
            .or_insert_with(|| crate::until::stands(&board, what.clone(), now));
        if one.stood != *stands {
            one.stood = stands.clone();
            go.push(id.clone());
        }
    }
    for id in go {
        spawn_run(server, id, None);
    }
}

/// Of the runs parked on a lock, plays those whose turn it is by what was
/// said since (`bell.rs`), and looks at those of which it is not known.
fn whose_turn(server: &Arc<Server>, news: &crate::bell::News) {
    if crate::serve_ops::draining() {
        return;
    }
    let mut look = std::collections::BTreeMap::new();
    let mut go = vec![];
    {
        let parked = &lock(&server.for_locks).steps;
        let its = |id: &String| parked.get(id).map(|(run, _)| run.clone());
        go.extend(news.turns.iter().filter_map(its));
        if !news.all {
            let its = news.look.iter().filter_map(|id| parked.get_key_value(id));
            look.extend(its.map(|(id, run)| (id.clone(), run.clone())));
        }
    }
    for run in go {
        spawn_run(server, run, None);
    }
    match news.all {
        true => look_at_locks(server),
        false => look_at_these(server, look),
    }
}

/// Of the runs parked on a lock, plays those that would have it now, in one
/// look at the board for all of them. The others keep their place in line.
fn look_at_locks(server: &Arc<Server>) {
    let parked = lock(&server.for_locks).steps.clone();
    look_at_these(server, parked);
}

fn look_at_these(server: &Arc<Server>, parked: std::collections::BTreeMap<String, (String, bool)>) {
    if parked.is_empty() || crate::serve_ops::draining() {
        return;
    }
    let now = chrono::Utc::now().timestamp_millis().max(0) as u64;
    for shared in [false, true] {
        let ids = parked.iter().filter(|(_, (_, ws))| *ws == shared);
        let op = crate::lock::Lop::Ready {
            ids: ids.map(|(hold, _)| hold.clone()).collect(),
            next: now + crate::lock::PARKED,
        };
        if matches!(&op, crate::lock::Lop::Ready { ids, .. } if ids.is_empty()) {
            continue;
        }
        let go = match (&server.meet, shared) {
            // One that does not answer is asked again at the next look, and
            // said by the runs that wait.
            (Some(m), true) => m.op(&op, now).unwrap_or_default(),
            (None, true) => continue,
            (_, false) => {
                let board =
                    crate::board::FileBoard(std::path::Path::new(&server.runs).join("board.json"));
                match crate::board::kept(&board, "", &crate::keep::Op::Lock(op), now) {
                    Ok(go) => go,
                    Err(m) => {
                        eprintln!("leash: the runs that wait for a lock were not looked at: {m}");
                        continue;
                    }
                }
            }
        };
        let go = go.as_array().into_iter().flatten();
        for hold in go.filter_map(Value::as_str) {
            if let Some((run, _)) = parked.get(hold) {
                spawn_run(server, run.clone(), None);
            }
        }
    }
}

/// The first line of a journal, and nothing more of it.
fn first_event(path: &std::path::Path) -> Option<Value> {
    use std::io::BufRead;
    let mut line = String::new();
    let file = std::fs::File::open(path).ok()?;
    std::io::BufReader::new(file).read_line(&mut line).ok()?;
    serde_json::from_str(&line).ok()
}

/// Lets go of what this member's runs hold of the workspace's locks and are
/// done with: a step whose block ended while the locks could not be asked
/// for (`unsaid` on its journal), a run that is over. The journals say so;
/// what a run is still in the middle of is left to it.
fn settle_locks(server: &Arc<Server>) {
    let Some(meet) = &server.meet else {
        return;
    };
    let shares = |l: &crate::ast::LockDecl| l.of.is_some();
    if !server.program.file.locks.iter().any(shares) || !server.unsaid.swap(false, Ordering::SeqCst)
    {
        return;
    }
    let now = || chrono::Utc::now().timestamp_millis().max(0) as u64;
    let settle = || -> Result<(), String> {
        let of = meet.run("");
        let held = meet.op(&crate::lock::Lop::Held { of }, now())?;
        let held = held.as_array().map(Vec::as_slice).unwrap_or(&[]);
        // A run holds under the name its first line gives it, which is not
        // that of its file.
        let mut journals = std::collections::HashMap::new();
        if !held.is_empty() {
            for e in std::fs::read_dir(&server.runs)
                .into_iter()
                .flatten()
                .flatten()
            {
                let path = e.path();
                if path.extension().is_some_and(|x| x == "jsonl") {
                    if let Some(first) = first_event(&path) {
                        journals.insert(crate::scoring::run_id(&first), path);
                    }
                }
            }
        }
        for h in held {
            let (Some(name), Some(id)) = (h["run"].as_str(), h["id"].as_str()) else {
                continue;
            };
            let path = meet.run_of(name).and_then(|run| journals.get(run));
            let Some(text) = path.and_then(|p| crate::journal::text(p).ok()) else {
                // Not a run of this folder.
                continue;
            };
            let events: Vec<Value> = text
                .lines()
                .filter_map(|l| serde_json::from_str(l).ok())
                .collect();
            // The last thing the journal says of this hold, or of the run as
            // a whole: a run played again may have taken it once more.
            let over = |e: &Value| {
                let kind = e["kind"].as_str();
                matches!(kind, Some("run.done" | "run.failed" | "run.cancelled"))
            };
            let last = events
                .iter()
                .rev()
                .find(|e| over(e) || e["data"]["hold"] == id);
            let done = |e: &Value| {
                over(e) || e["kind"] == "lock.released" || e["data"]["unsaid"].is_string()
            };
            let Some(last) = last.filter(|e| done(e)) else {
                continue;
            };
            let (id, at) = (id.to_string(), last["ts"].as_u64().unwrap_or(0));
            let gone = meet.op(&crate::lock::Lop::Done { id, at }, now())?;
            if gone["released"] != 0 {
                eprintln!(
                    "leash: run {name} was done with a lock of the workspace, and now lets go of it"
                );
            }
        }
        Ok(())
    };
    if settle().is_err() {
        server.unsaid.store(true, Ordering::SeqCst);
    }
}

/// What the clock remembers of one tenant between its ticks.
struct ClockState {
    /// Until when the moments have been looked at.
    looked: i64,
    /// The next moment of each schedule, by workflow and schedule, with the
    /// version of the tenant's shifts it was worked out from: a tick reads a
    /// number for each, not a cron.
    due: std::collections::HashMap<(String, usize), (u64, Option<crate::shift::Moment>)>,
    /// The soonest of them, with that version: until then a tick of this
    /// tenant is one comparison, however many schedules the program has.
    soonest: Option<(u64, i64)>,
    /// Until when the tenant's profile, which could not be read, is not asked
    /// for again: its moments wait, they are not passed over.
    asks_again: i64,
    /// The first of the moments that wait for it: a process that takes over
    /// meanwhile looks from there.
    waits: Option<i64>,
    /// The moments the tenant's quota refused, each with when the full window
    /// turns: they stay due until then, for the next process too
    /// (`keep_held`).
    refused: std::collections::HashMap<(String, usize), (i64, crate::shift::Moment)>,
    /// The schedules of which a moment was listed as missed, each with when
    /// the full window turns: those that follow until then are only logged.
    told: std::collections::HashMap<(String, usize), i64>,
    /// The two as last written.
    held_file: String,
    /// The run each schedule last began: whether it has ended is read from
    /// that one journal, not from every journal the schedule ever made.
    previous: std::collections::HashMap<(String, usize), String>,
    /// `after 10m`: when this process first looked at the schedule, which is
    /// when its first run is due if it never began one.
    first: std::collections::HashMap<(String, usize), i64>,
    /// The run a schedule of seconds was last said to wait for: once, not at
    /// each of its moments.
    held_by: std::collections::HashMap<(String, usize), String>,
    /// Why the tenant's schedules cannot run (no profile where the program
    /// asks for one in a file): said once, and the tenant is passed over.
    unserved: Option<String>,
    /// The schedules whose `when` could not be read, by the reason: said
    /// once until the reason changes.
    when_said: std::collections::HashMap<(String, usize), String>,
    /// The schedules whose run cannot be begun for what the machine says no
    /// to (a full disk), each with what it says: told once.
    begin_said: std::collections::HashMap<(String, usize), String>,
    /// Why the tenant's profile could not be read, as last said: one line for
    /// the tenant, not one for each of its schedules that reads the profile,
    /// said again only when the reason changes, and once when it is read again.
    profile_said: Option<String>,
    /// How the tenant is named in what its clock says (`[tenant acme] `).
    tag: String,
}

impl ClockState {
    /// `from`: the moments after it are looked at.
    fn new(server: &Arc<Server>, tag: &str, from: i64) -> ClockState {
        let unserved = server
            .program
            .file
            .tenant
            .as_ref()
            .filter(|d| d.tool.is_none())
            .and_then(|_| crate::tenant::from_file(&server.program.file, &server.tenant).err());
        if let Some(why) = &unserved {
            if server
                .program
                .file
                .workflows
                .iter()
                .any(|w| !w.body.schedules.is_empty())
            {
                eprintln!("leash: {tag}its schedules do not run: {why}");
            }
        }
        if let Some(why) = &lock(&server.shifts).unread {
            eprintln!("leash: {tag}what it set of its shifts cannot be read, so the schedules of a shift do not run until it is set again: {why}");
        }
        let (refused, told, held_file) = held_before(server, tag);
        ClockState {
            looked: from,
            due: Default::default(),
            soonest: None,
            asks_again: 0,
            waits: None,
            refused,
            told,
            held_file,
            previous: Default::default(),
            first: Default::default(),
            held_by: Default::default(),
            unserved,
            when_said: Default::default(),
            begin_said: Default::default(),
            profile_said: None,
            tag: tag.to_string(),
        }
    }
}

/// How many moments the clocks passed over because their `when` did not
/// hold, since the server began: counted, not said one by one, since with
/// many tenants most moments of most schedules are passed over.
static PASSED_OVER: AtomicU64 = AtomicU64::new(0);

/// How many scheduled moments were passed over by `when` (for `/metrics`).
pub fn passed_over() -> u64 {
    PASSED_OVER.load(Ordering::Relaxed)
}

/// How long after a moment its run is still begun: a quarter of an hour
/// (`LEASH_SCHEDULE_GRACE_SECS`). A server replaced by its next version, or a
/// clock kept waiting by a slow profile, loses no run; one down for the night
/// does not begin the night's.
fn schedule_grace_ms() -> i64 {
    std::env::var("LEASH_SCHEDULE_GRACE_SECS")
        .ok()
        .and_then(|v| v.parse::<i64>().ok())
        .filter(|n| *n >= 0)
        .unwrap_or(900)
        * 1000
}

/// How late a run of this schedule may begin: what it says itself (`late 12h`),
/// or the server's grace.
fn grace_of(s: &crate::ast::Schedule) -> i64 {
    // Counted from the end of a run: whenever it comes, it is not too late.
    if matches!(s.when, crate::ast::When::After(_)) {
        return i64::MAX / 4;
    }
    crate::schedule::late_ms(s).unwrap_or_else(schedule_grace_ms)
}

/// The longest of the program's: from how far back a server that starts looks.
fn longest_grace(file: &crate::ast::File) -> i64 {
    let all = file.workflows.iter().flat_map(|w| &w.body.schedules);
    all.filter(|s| !matches!(s.when, crate::ast::When::After(_)))
        .map(grace_of)
        .max()
        .unwrap_or(0)
}

/// The last moment after `from` and before `until`.
fn last_moment(
    hours: &crate::shift::Hours,
    mut from: i64,
    until: i64,
) -> Option<crate::shift::Moment> {
    const MOST: usize = 2_000;
    let mut last = None;
    loop {
        let mut some = hours.following(from, until, MOST);
        let more = some.len() == MOST;
        last = some.pop().or(last);
        match (&last, more) {
            (Some(m), true) => from = m.at,
            _ => return last,
        }
    }
}

/// How much longer than the grace a moment refused by the tenant's quota
/// waits for the full window to turn: an hour, so that no hourly window loses
/// a scheduled run.
const QUOTA_WAIT_MS: i64 = 3_600_000;

/// How long a profile that could not be read is left before it is asked for
/// again.
const PROFILE_AGAIN_MS: i64 = 30_000;

/// How long a scheduled run that could not be begun because the machine takes
/// no files (a full disk) waits for the next try.
const MACHINE_AGAIN_MS: i64 = 10_000;

/// Where the clock keeps until when it has looked, so that the next process
/// goes on from there. One for each shard, which share a runs folder.
fn clock_file(runs: &str) -> std::path::PathBuf {
    let (i, n) = *lock(&SHARD);
    let name = if n == 1 {
        ".clock".to_string()
    } else {
        format!(".clock-{i}-of-{n}")
    };
    std::path::Path::new(runs).join(name)
}

/// Where a tenant's clock keeps the moments its quota refused.
const HELD_FILE: &str = ".schedules.json";

type Held = std::collections::HashMap<(String, usize), (i64, crate::shift::Moment)>;

/// What the process before this one held back for the tenant's quota, and what
/// it told of. Each is looked at again at once: the window may have turned, or
/// this version's quota be another.
fn held_before(
    server: &Arc<Server>,
    tag: &str,
) -> (
    Held,
    std::collections::HashMap<(String, usize), i64>,
    String,
) {
    let (mut held, mut told) = (Held::new(), std::collections::HashMap::new());
    let path = std::path::Path::new(&server.runs).join(HELD_FILE);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return (held, told, String::new());
    };
    let v: Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("leash: {tag}the scheduled moments its quota held back cannot be read, and are lost: {e}");
            return (held, told, text);
        }
    };
    // The same schedule of the same workflow, wherever it is written now.
    let key = |m: &Value| {
        let name = m["workflow"].as_str()?;
        let w = server
            .program
            .file
            .workflows
            .iter()
            .find(|w| w.name == name)?;
        let i = w
            .body
            .schedules
            .iter()
            .position(|s| m["schedule"] == s.src())?;
        Some((name.to_string(), i))
    };
    for m in v["held"].as_array().into_iter().flatten() {
        let (Some(at), Some(run)) = (m["at"].as_i64(), m["run"].as_str()) else {
            continue;
        };
        match key(m) {
            Some(k) => {
                let run = run.to_string();
                held.insert(k, (0, crate::shift::Moment { at, run }));
            }
            None => eprintln!(
                "leash: {tag}the scheduled moment {run}, refused by the quota, is missed: the program no longer has its schedule"
            ),
        }
    }
    for m in v["told"].as_array().into_iter().flatten() {
        if let (Some(k), Some(until)) = (key(m), m["until"].as_i64()) {
            told.insert(k, until);
        }
    }
    (held, told, text)
}

/// Keeps them beside the tenant's runs, when they changed.
fn keep_held(clock: &Arc<Server>, st: &mut ClockState, now: i64) {
    st.told.retain(|_, until| *until > now);
    let src = |(name, i): &(String, usize)| {
        let file = &clock.program.file;
        let w = file.workflows.iter().find(|w| &w.name == name);
        w.and_then(|w| w.body.schedules.get(*i)).map(|s| s.src())
    };
    let mut held: Vec<_> = st.refused.iter().collect();
    held.sort_by(|a, b| a.0.cmp(b.0));
    let mut told: Vec<_> = st.told.iter().collect();
    told.sort();
    let text = if held.is_empty() && told.is_empty() {
        String::new()
    } else {
        json!({
            "held": held.iter().map(|(k, (_, m))| json!({"workflow": k.0, "schedule": src(k), "at": m.at, "run": m.run})).collect::<Vec<_>>(),
            "told": told.iter().map(|(k, until)| json!({"workflow": k.0, "schedule": src(k), "until": until})).collect::<Vec<_>>(),
        })
        .to_string()
    };
    if text == st.held_file {
        return;
    }
    let path = std::path::Path::new(&clock.runs).join(HELD_FILE);
    let tmp = path.with_extension("tmp");
    let kept = if text.is_empty() {
        std::fs::remove_file(&path)
    } else {
        crate::private::write(&tmp, &text).and_then(|_| crate::durable::rename(&tmp, &path))
    };
    if let Err(e) = kept {
        eprintln!(
            "leash: {}the scheduled moments its quota holds back cannot be kept: {e}",
            st.tag
        );
    }
    st.held_file = text;
}

/// A scheduled moment that will never begin, put on the tenant's record: its
/// run is there, failed, with why, and `missed` in what began it. Nothing of
/// it is played, and the quota does not count it. The caller may hold
/// `shifts`, and has seen that the tenant did not skip the moment.
fn journal_missed(
    server: &Arc<Server>,
    id: &str,
    workflow: &str,
    s: &crate::ast::Schedule,
    mut origin: Value,
    why: &str,
) {
    let file = &server.program.file;
    let inputs = file
        .workflows
        .iter()
        .find(|w| w.name == workflow)
        .and_then(|w| crate::runtime::plain_inputs(file, w, &s.inputs).ok())
        .unwrap_or_else(|| json!({}));
    origin["missed"] = json!(true);
    let path = format!("{}/{id}.jsonl", server.runs);
    if std::path::Path::new(&path).exists() {
        return;
    }
    let launch = json!({
        "workflow": workflow, "inputs": inputs, "context": {}, "as": s.role, "origin": origin,
        "since": crate::inbox::now_ms(), "missed": format!("missed: {why}"),
    });
    if keep_launch(&path, launch).is_ok() {
        spawn_run(server, id.to_string(), None);
    }
}

/// Signals that are gathered: the runs whose window is over begin, and those
/// for which there is enough, or one that is urgent.
fn gather(server: &Arc<Server>, now: u64) {
    if crate::events::gatherers(&server.program.file).is_empty() {
        return;
    }
    let again = server.clone();
    let tick = crate::events::tick(
        &server.program,
        std::path::Path::new(&server.runs),
        now,
        &move |req| {
            begin(
                &again,
                &req.id,
                &req.workflow,
                req.inputs.clone(),
                json!({}),
                &req.role,
                req.origin.clone(),
            )
        },
    );
    if let Err(m) = tick {
        eprintln!("leash: gathering signals: {m}");
    }
}

/// One tick of one tenant's clock: every scheduled workflow begins at its
/// moments, from the moment the clock last looked, in this process or the one
/// before. A moment missed by less than the grace is made up for, the last one
/// of each schedule; a moment it has already begun (same id) is not begun
/// twice. A schedule with a `spread` begins at the moment
/// written plus this tenant's own share of it; one with a `when` begins
/// only if it holds, read before anything else is made.
fn clock_tick(
    clock: &Arc<Server>,
    st: &mut ClockState,
    host: &mut Option<crate::live::LiveHost>,
    now: i64,
) {
    if st.unserved.is_some() {
        return;
    }
    gather(clock, now.max(0) as u64);
    // The tenant's profile, read once in a tick and only if a schedule due
    // now asks for it.
    let mut profile: Option<Result<Value, String>> = None;
    if now < st.asks_again {
        return;
    }
    // From the first moment that waited for the profile, where one did.
    let looked = st.waits.take().map_or(st.looked, |t| st.looked.min(t - 1));
    st.looked = now;
    let (version, unread) = {
        let t = lock(&clock.shifts);
        (t.version, t.unread.is_some())
    };
    if matches!(st.soonest, Some((v, at)) if v == version && at > now) {
        return;
    }
    for w in &clock.program.file.workflows {
        for (i, s) in w.body.schedules.iter().enumerate() {
            if unread && s.shift.is_some() {
                continue;
            }
            let key = (w.name.clone(), i);
            // Refused by the quota: due again once the window has turned.
            if st.refused.get(&key).is_some_and(|(turns, _)| *turns > now) {
                continue;
            }
            let held = st.refused.remove(&key).map(|(_, m)| m);
            let was_held = held.is_some();
            let known = st.due.get(&key).filter(|(v, _)| *v == version);
            if held.is_none()
                && matches!(known, Some((_, m)) if m.as_ref().is_none_or(|m| m.at > now))
            {
                continue;
            }
            let known = known.and_then(|(_, m)| m.clone());
            let mut hours = crate::shift::hours(
                &clock.program.file,
                w,
                i,
                s,
                &lock(&clock.shifts).set,
                &clock.tenant,
            );
            // `after 10m`: from how its last run stands now. One that goes on
            // has no moment before that long from now.
            let after = matches!(s.when, crate::ast::When::After(_));
            if let crate::ast::When::After(d) = &s.when {
                let step = crate::schedule::duration(d).unwrap_or(60_000);
                let runs = std::path::Path::new(&clock.runs);
                let last = crate::schedule::last_run(runs, &w.name, i, st.previous.get(&key));
                let since = *st.first.entry(key.clone()).or_insert(now);
                if let Some(id) = hours.from_last(last, since) {
                    st.previous.insert(key.clone(), id);
                    let again = crate::shift::Moment {
                        at: now + step,
                        run: String::new(),
                    };
                    st.due.insert(key, (version, Some(again)));
                    continue;
                }
            }
            let first = held
                .clone()
                .or(known.filter(|_| !after))
                .or_else(|| hours.next(if after { i64::MIN / 4 } else { looked }));
            // What the quota held back is late by no fault of its own.
            let grace = grace_of(s) + if held.is_some() { QUOTA_WAIT_MS } else { 0 };
            let Some(first) = first.filter(|m| m.at <= now) else {
                st.due.insert(key, (version, hours.next(now.max(looked))));
                continue;
            };
            st.due.insert(key.clone(), (version, hours.next(now)));
            // A moment long past (the machine slept, the process was
            // stopped) is not made up for; of several missed, the last is.
            if now - first.at > grace {
                eprintln!(
                    "leash: {}schedule of `{}`: the moment of {} is past, it is not made up for{}",
                    st.tag,
                    w.name,
                    hours.show(first.at),
                    match s.late {
                        Some(_) => "",
                        None => " (`late 12h` in the schedule says how late its run may begin)",
                    }
                );
            }
            // The zone of a tenant's own shift is its day.
            let day_in = hours.own_zone.then(|| hours.zone.name().to_string());
            let origin_of = |at: i64| {
                let mut origin = json!({"schedule": s.src(), "at": hours.show(at)});
                if let Some(z) = &day_in {
                    origin["zone"] = json!(z);
                }
                origin
            };
            let late = held.as_ref().filter(|h| now - h.at > grace);
            if let Some(h) = late.filter(|h| !lock(&clock.shifts).set.skipped.contains_key(&h.run))
            {
                journal_missed(
                    clock,
                    &h.run,
                    &w.name,
                    s,
                    origin_of(h.at),
                    &format!(
                        "the moment of {} was refused by the quota, and nothing could begin it in time",
                        hours.show(h.at)
                    ),
                );
            }
            let last = last_moment(&hours, (first.at - 1).max(now - grace - 1), now + 1);
            // One held back gives way to a later one of the same schedule,
            // as moments missed for any other reason do.
            if let (Some(h), Some(l)) = (&held, &last) {
                if l.at > h.at {
                    eprintln!(
                        "leash: {}schedule of `{}`: the moment of {}, refused by the quota, is missed: that of {} has come",
                        st.tag,
                        w.name,
                        hours.show(h.at),
                        hours.show(l.at)
                    );
                }
            }
            let Some(moment) = last.or(held.filter(|h| now - h.at <= grace)) else {
                continue;
            };
            let moment = lock(&clock.shifts).set.run(moment);
            let at = moment.at;
            // Begun already: before the hours were changed the same day, or
            // by the process before this one.
            let journal = std::path::Path::new(&clock.runs).join(format!("{}.jsonl", moment.run));
            if crate::journal::begun(&journal) {
                continue;
            }
            // Paused: the moment is passed over, as one whose `when` does not
            // hold is. A day of them would all begin at once.
            // (Where that cannot be read, the run is begun and finds out.)
            let held = crate::pause::holds_workflow(std::path::Path::new(&clock.runs), &w.name);
            if held.is_ok_and(|h| h.is_some()) {
                PASSED_OVER.fetch_add(1, Ordering::Relaxed);
                continue;
            }
            // `when`: read before the run is made, so that a moment it
            // passes over leaves nothing behind (no journal, no profile
            // fetched for a run, no tokens).
            if s.cond.is_some() {
                let p = profile.get_or_insert_with(|| {
                    let file = &clock.program.file;
                    match file.tenant.as_ref().map(|d| d.tool.is_some()) {
                        Some(true) => {
                            let h = host.get_or_insert_with(|| crate::live::LiveHost::new(file));
                            // One host for every tenant's profile: each asked
                            // with that tenant's own key where the set says so.
                            crate::host::Host::act_for(
                                h,
                                &clock.tenant,
                                Some(std::path::Path::new(&clock.runs)),
                            );
                            crate::tenant::fetch(file, &clock.tenant, h)
                        }
                        Some(false) => crate::tenant::from_file(file, &clock.tenant),
                        None => Ok(Value::Null),
                    }
                });
                let board =
                    crate::board::FileBoard(std::path::Path::new(&clock.runs).join("board.json"));
                // A profile that cannot be read is the tenant's: said once for
                // it, and every schedule whose `when` reads it is passed over.
                match p {
                    Err(m) => {
                        if st.profile_said.as_ref() != Some(m) {
                            eprintln!(
                                "leash: {}its profile cannot be read, so its schedules with a `when` wait for it until it is too late to begin (said once): {m}",
                                st.tag
                            );
                            st.profile_said = Some(m.clone());
                        }
                        // The application that serves it may be restarting:
                        // asked again until the moment is too old to begin.
                        if now - at + PROFILE_AGAIN_MS <= grace {
                            if was_held {
                                st.refused.insert(key, (now + PROFILE_AGAIN_MS, moment));
                            } else {
                                st.due.insert(key, (version, Some(moment)));
                            }
                            st.asks_again = now + PROFILE_AGAIN_MS;
                            st.waits = Some(st.waits.map_or(at, |t| t.min(at)));
                        } else {
                            PASSED_OVER.fetch_add(1, Ordering::Relaxed);
                        }
                        continue;
                    }
                    Ok(_) => {
                        if st.profile_said.take().is_some() {
                            eprintln!(
                                "leash: {}its profile is read again: its schedules' `when` are read again",
                                st.tag
                            );
                        }
                    }
                }
                let held = p.clone().and_then(|p| {
                    let file = &clock.program.file;
                    let zone = day_in.clone().or_else(|| crate::zone::of_run(file, &p));
                    crate::schedule::Asked::new(file, w, s, &p, Some(&board), now)?
                        .at(at, zone.as_deref())
                });
                match held {
                    Ok(true) => {
                        st.when_said.remove(&key);
                    }
                    Ok(false) => {
                        st.when_said.remove(&key);
                        PASSED_OVER.fetch_add(1, Ordering::Relaxed);
                        continue;
                    }
                    Err(m) => {
                        if st.when_said.get(&key) != Some(&m) {
                            eprintln!(
                                "leash: schedule of `{}`: its `when` cannot be read, the moment of {} is passed over: {m}",
                                w.name,
                                hours.show(at)
                            );
                            st.when_said.insert(key.clone(), m);
                        }
                        continue;
                    }
                }
            }
            let held_moment = moment.clone();
            let id = moment.run;
            // Whether the last run has ended is read from its journal, not
            // from memory; a clock that has not begun one yet (the server
            // started again) looks for it among the schedule's journals once.
            if !s.overlap {
                let runs = std::path::Path::new(&clock.runs);
                let going = match st.previous.get(&key) {
                    Some(prev) => crate::schedule::going(runs, prev).then(|| prev.clone()),
                    None => crate::schedule::busy_run(runs, &w.name, i),
                };
                if let Some(prev) = going {
                    st.previous.insert(key.clone(), prev.clone());
                    let said = st.held_by.insert(key.clone(), prev.clone());
                    if crate::schedule::fine(s) && said == Some(prev) {
                        continue;
                    }
                    eprintln!(
                        "leash: schedule of `{}` skipped at {}: its last run has not ended",
                        w.name,
                        hours.show(at)
                    );
                    continue;
                }
            }
            let origin = origin_of(at);
            // What the schedule gives the run, since nobody is there to.
            let inputs = match crate::runtime::plain_inputs(&clock.program.file, w, &s.inputs) {
                Ok(inputs) => inputs,
                Err(m) => {
                    eprintln!("leash: schedule of `{}`: {m}", w.name);
                    continue;
                }
            };
            // Held until the run has its journal: a moment is skipped or
            // begun, never both.
            let its = lock(&clock.shifts);
            if its.set.skipped.contains_key(&id) {
                eprintln!(
                    "leash: {}schedule of `{}`: the moment of {} is skipped, as asked",
                    st.tag,
                    w.name,
                    hours.show(at)
                );
                continue;
            }
            // A profile a tool served for the `when` is the run's own: it is
            // not asked for a second time as the run begins.
            if let (Some(Ok(p)), Some(true)) = (
                &profile,
                clock.program.file.tenant.as_ref().map(|d| d.tool.is_some()),
            ) {
                lock(&clock.profiles).insert(id.clone(), p.clone());
            }
            match begin(clock, &id, &w.name, inputs, json!({}), &s.role, origin) {
                Ok(()) => {
                    eprintln!("leash: schedule began `{}` as run {id}", w.name);
                    st.begin_said.remove(&key);
                    st.previous.insert(key, id);
                }
                // Nothing of it was begun, and nothing is wrong with it: the
                // moment stays due until it is too old to begin.
                Err(m) if crate::held_up::of_a_file(&m) => {
                    lock(&clock.profiles).remove(&id);
                    let why = m.rsplit(": ").next().unwrap_or(&m).to_string();
                    if st.begin_said.get(&key) != Some(&why) {
                        eprintln!(
                            "leash: {}schedule of `{}`: {m}; the moment of {} waits until files can be written (said once)",
                            st.tag,
                            w.name,
                            hours.show(at)
                        );
                        st.begin_said.insert(key.clone(), why);
                    }
                    if was_held {
                        st.refused
                            .insert(key, (now + MACHINE_AGAIN_MS, held_moment));
                    } else {
                        st.due.insert(key, (version, Some(held_moment)));
                    }
                    st.asks_again = now + MACHINE_AGAIN_MS;
                    st.waits = Some(st.waits.map_or(at, |t| t.min(at)));
                }
                Err(m) => {
                    lock(&clock.profiles).remove(&id);
                    let turns = crate::tenant::full_until(
                        &clock.program.file,
                        std::path::Path::new(&clock.runs),
                        now.max(0) as u64,
                    )
                    .map(|t| t as i64);
                    match turns {
                        Some(t) if t <= at + QUOTA_WAIT_MS + grace_of(s) => {
                            eprintln!(
                                "leash: {}schedule of `{}`: {m}; the moment of {} waits until then",
                                st.tag,
                                w.name,
                                hours.show(at)
                            );
                            st.refused.insert(key, (t, held_moment));
                        }
                        Some(t) => {
                            let when = hours.show(at);
                            eprintln!(
                                "leash: {}schedule of `{}`: the moment of {when} is missed: {m}",
                                st.tag, w.name
                            );
                            // One line for the schedule until the window
                            // turns: not a failed run a minute.
                            if st.told.get(&key).is_none_or(|until| *until <= now) {
                                journal_missed(
                                    clock,
                                    &id,
                                    &w.name,
                                    s,
                                    origin_of(at),
                                    &format!("the moment of {when}: {m}"),
                                );
                                st.told.insert(key, t);
                            }
                        }
                        None => eprintln!("leash: schedule of `{}`: {m}", w.name),
                    }
                }
            }
        }
    }
    st.soonest = Some((
        version,
        st.due
            .values()
            .filter_map(|(_, m)| m.as_ref().map(|m| m.at))
            .chain(st.refused.values().map(|(turns, _)| *turns))
            .min()
            .unwrap_or(i64::MAX),
    ));
    keep_held(clock, st, now);
}

/// How far ahead a moment is looked for, to be told or skipped.
const AHEAD_MS: i64 = 93 * 86_400_000;

/// What `GET /shifts` answers: the program's shifts, each with what the
/// tenant set of it, and the names it set that the program does not declare
/// (kept: the next version may).
fn shifts_json(server: &Arc<Server>) -> Value {
    let t = lock(&server.shifts);
    let own = t.set.json();
    let own = &own["shifts"];
    let file = &server.program.file;
    let list: Vec<Value> = file
        .shifts
        .iter()
        .map(|d| {
            json!({"name": d.name, "written": d.when.src(),
                "zone": d.zone.clone().or(file.zone.as_ref().map(|(z, _)| z.clone())),
                "own": own.get(&d.name)})
        })
        .collect();
    let unknown: Vec<&String> = t
        .set
        .own
        .keys()
        .filter(|n| !file.shifts.iter().any(|d| &d.name == *n))
        .collect();
    let mut v = json!({"shifts": list, "unknown": unknown, "skipped": t.set.skipped});
    if let Some(why) = &t.unread {
        v["error"] = json!(why);
    }
    v
}

/// Whether the run of a moment has begun: a moment that has is not one to
/// come, whatever the hours were changed to since.
fn has_begun(server: &Server, run: &str) -> bool {
    std::path::Path::new(&server.runs)
        .join(format!("{run}.jsonl"))
        .exists()
}

/// `GET /schedules`: when each schedule begins next for this tenant, as things
/// stand now: its own hours, the moments it skips left out, and its `when`
/// asked of each moment to come with the profile and the notes of now.
/// `?from=&to=` (milliseconds) lists the moments of that window too.
fn schedules(server: &Arc<Server>, query: &str) -> (u16, Value) {
    let now = chrono::Utc::now().timestamp_millis();
    let window = match (query_value(query, "from"), query_value(query, "to")) {
        (None, None) => None,
        (Some(from), Some(to)) => match (from.parse::<i64>(), to.parse::<i64>()) {
            (Ok(from), Ok(to)) if from < to && to - from <= AHEAD_MS => Some((from.max(now), to)),
            _ => {
                return (
                    400,
                    json!({"error": "`from` and `to` are milliseconds since 1970, 93 days apart at most"}),
                )
            }
        },
        _ => return (400, json!({"error": "a window has a `from` and a `to`"})),
    };
    let file = &server.program.file;
    let (set, unread) = {
        let t = lock(&server.shifts);
        (t.set.clone(), t.unread.clone())
    };
    let all = file.workflows.iter().flat_map(|w| &w.body.schedules);
    // The profile, read once for the call, and only if a `when` may ask.
    let profile = match &file.tenant {
        Some(d) if all.clone().any(|s| s.cond.is_some()) => {
            if d.tool.is_some() {
                let mut h = crate::live::LiveHost::new(file);
                crate::host::Host::act_for(
                    &mut h,
                    &server.tenant,
                    Some(std::path::Path::new(&server.runs)),
                );
                crate::tenant::fetch(file, &server.tenant, &mut h)
            } else {
                crate::tenant::from_file(file, &server.tenant)
            }
        }
        _ => Ok(Value::Null),
    };
    let board = crate::board::FileBoard(std::path::Path::new(&server.runs).join("board.json"));
    let mut list = vec![];
    for w in &file.workflows {
        for (i, s) in w.body.schedules.iter().enumerate() {
            let mut hours = crate::shift::hours(file, w, i, s, &set, &server.tenant);
            let mut waits_for = None;
            if matches!(s.when, crate::ast::When::After(_)) {
                let runs = std::path::Path::new(&server.runs);
                let last = crate::schedule::last_run(runs, &w.name, i, None);
                waits_for = hours.from_last(last, now + 1);
            }
            let stopped = unread.is_some() && s.shift.is_some();
            let zone = if hours.own_zone {
                Some(hours.zone.name().to_string())
            } else {
                profile
                    .as_ref()
                    .ok()
                    .and_then(|p| crate::zone::of_run(file, p))
            };
            let mut asked = profile
                .clone()
                .and_then(|p| crate::schedule::Asked::new(file, w, s, &p, Some(&board), now));
            let mut why = asked.as_ref().err().filter(|_| s.cond.is_some()).cloned();
            let mut comes = |m: &crate::shift::Moment| {
                if set.skipped.contains_key(&m.run) || has_begun(server, &m.run) {
                    return false;
                }
                match asked.as_mut().map(|a| a.at(m.at, zone.as_deref())) {
                    Ok(Ok(holds)) => holds,
                    Ok(Err(m)) => {
                        why = Some(m);
                        true
                    }
                    // Said below: the moments are then those of its hours.
                    Err(_) => true,
                }
            };
            let mut next = None;
            let mut moments = vec![];
            if !stopped {
                next = hours
                    .following(now, i64::MAX, 1)
                    .into_iter()
                    .chain(hours.following(now, now + AHEAD_MS, 2_400))
                    .map(|m| set.run(m))
                    .find(&mut comes);
                if let Some((from, to)) = window {
                    moments = hours
                        .following(from - 1, to, 2_400)
                        .into_iter()
                        .map(|m| set.run(m))
                        .filter(&mut comes)
                        .map(|m| json!({"at": m.at, "run": m.run}))
                        .collect();
                }
            }
            let mut v = json!({
                "workflow": w.name, "schedule": s.src(), "as": s.role, "overlap": s.overlap,
                "next": next.as_ref().map(|m| hours.show(m.at)), "next_ms": next.as_ref().map(|m| m.at),
                "next_run": next.map(|m| m.run),
                "offset_ms": crate::schedule::offset_ms(s, &server.tenant),
                "when": (!s.cond_src.is_empty()).then(|| s.cond_src.clone()),
            });
            if let Some(name) = &s.shift {
                v["shift"] = json!(name);
                v["at_shift"] = json!(s.at_shift);
                v["zone"] = json!(hours.zone.name());
            }
            if window.is_some() {
                v["moments"] = json!(moments);
            }
            // There is no next until that run has ended.
            if let Some(id) = waits_for {
                v["after_run"] = json!(id);
            }
            if let Some(why) = unread.clone().filter(|_| stopped).or(why) {
                v["unread"] = json!(why);
            }
            list.push(v);
        }
    }
    (200, json!({"schedules": list}))
}

/// `POST /schedules/skip` `{"run": "<next_run>"}`: that moment begins no run,
/// wherever its hours are moved to; `"skip": false` takes it back. The same
/// call again changes nothing.
fn skip(server: &Arc<Server>, body: &Value) -> (u16, Value) {
    let Some(run) = body["run"].as_str() else {
        return (
            400,
            json!({"error": "the body is {\"run\": \"sched-...\"}: the `next_run` of a schedule"}),
        );
    };
    let undo = body["skip"] == json!(false);
    let now = chrono::Utc::now().timestamp_millis();
    let file = &server.program.file;
    // Held to the end: the clock begins no run meanwhile.
    let mut t = lock(&server.shifts);
    let already = t.set.skipped.contains_key(run);
    if undo != already {
        return (200, json!({"run": run, "skipped": !undo, "changed": false}));
    }
    let mut set = t.set.clone();
    if undo {
        set.skipped.remove(run);
    } else {
        let coming = file.workflows.iter().find_map(|w| {
            w.body.schedules.iter().enumerate().find_map(|(i, s)| {
                // The ids of a schedule begin with its workflow and place.
                let prefix = crate::schedule::run_id(&w.name, i, 0);
                let (prefix, _) = prefix.rsplit_once('-')?;
                if !run.starts_with(&format!("{prefix}-")) {
                    return None;
                }
                let mut hours = crate::shift::hours(file, w, i, s, &t.set, &server.tenant);
                if matches!(s.when, crate::ast::When::After(_)) {
                    let runs = std::path::Path::new(&server.runs);
                    let last = crate::schedule::last_run(runs, &w.name, i, None);
                    hours.from_last(last, now + 1);
                }
                hours
                    .following(now, now + AHEAD_MS, 2_400)
                    .into_iter()
                    .map(|m| t.set.run(m))
                    .find(|m| m.run == run)
            })
        });
        if has_begun(server, run) {
            return (
                409,
                json!({"error": format!("the run `{run}` has begun: it can be cancelled, not skipped")}),
            );
        }
        let Some(m) = coming else {
            return (
                404,
                json!({"error": format!("no schedule of this tenant has a moment to come for `{run}`")}),
            );
        };
        set.skipped.insert(run.to_string(), m.at);
    }
    match set.keep(std::path::Path::new(&server.runs), now) {
        Ok(()) => {
            t.set = set;
            t.version += 1;
            (200, json!({"run": run, "skipped": !undo, "changed": true}))
        }
        Err(m) => (500, json!({"error": m})),
    }
}

/// What the look at carried work remembers of one tenant.
#[derive(Default)]
struct ReadyState {
    /// When the team's board was last seen changed, and when it was last
    /// looked at.
    board_changed: Option<crate::board::Moved>,
    looked: Option<std::time::Instant>,
    /// When an item that is put off is ready, or a listener held back is let
    /// go of: the first of them, in milliseconds.
    next: Option<u64>,
    /// The run each `on ready` workflow last began, by workflow.
    previous: std::collections::HashMap<String, String>,
    /// For each listener held back, how many runs in a row had failed when
    /// that was last said: said again only when it changes.
    held_said: std::collections::HashMap<String, u32>,
}

/// How often the queues of a tenant whose board has not changed are looked
/// at all the same (for a handoff whose time has passed, a run that ended):
/// a minute (`LEASH_READY_SECS` changes it).
fn ready_every() -> Duration {
    Duration::from_secs(
        std::env::var("LEASH_READY_SECS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|n| *n >= 1)
            .unwrap_or(60),
    )
}

/// One look at one tenant's carried work, if there can be something new:
/// its board changed, a run it began has ended, the moment of an item that
/// was put off has come, or it was last looked at a while ago. With many
/// tenants most boards have not moved since the last look, and reading them
/// all every ten seconds is most of the work. `sure`: a run that ended is
/// told by all of its journal, not by its last line.
fn ready_tick(server: &Arc<Server>, st: &mut ReadyState, every: Duration, sure: bool) {
    if !crate::tenant::from_file_ok(&server.program.file, &server.tenant) {
        return;
    }
    let changed = crate::board::moved_at(&std::path::Path::new(&server.runs).join("board.json"));
    let runs = std::path::Path::new(&server.runs);
    let ended = st.previous.values().any(|id| match sure {
        true => !crate::schedule::going(runs, id),
        false => crate::schedule::seen_over(runs, id),
    });
    let now = chrono::Utc::now().timestamp_millis().max(0) as u64;
    let due = st.looked.is_none_or(|t| t.elapsed() >= every) || st.next.is_some_and(|t| t <= now);
    if changed == st.board_changed && !ended && !due {
        return;
    }
    st.board_changed = changed;
    st.looked = Some(std::time::Instant::now());
    st.next = begin_ready(server, &mut st.previous, &mut st.held_said);
}

/// Shard `i` of `n` (`leash serve --shard i/n`): this process serves the
/// tenants whose number is `i` (`tenant::shard_of`), and the default tenant
/// only on shard 0. 0 of 1 by default: every tenant.
static SHARD: Mutex<(u64, u64)> = Mutex::new((0, 1));

/// Sets the shard of this process, for the servers made after.
pub fn shard(i: u64, n: u64) {
    *lock(&SHARD) = (i, n.max(1));
}

/// Whether this process serves the tenant, and if not, which shard does.
fn shard_for(id: &str) -> Result<(), (u64, u64)> {
    let (i, n) = *lock(&SHARD);
    let theirs = crate::tenant::shard_of(id, n);
    if theirs == i {
        Ok(())
    } else {
        Err((theirs, n))
    }
}

/// The servers whose schedules, sweeps and carried work this process looks
/// after: the default tenant's (on shard 0) and every tenant made since.
fn looked_after(root: &Arc<Server>) -> Vec<Arc<Server>> {
    let mut all: Vec<Arc<Server>> = lock(&root.tenants.map).values().cloned().collect();
    all.sort_by(|a, b| a.tenant.cmp(&b.tenant));
    if shard_for("default").is_ok() {
        all.insert(0, root.clone());
    }
    all
}

/// `schedule at start`: a run each time a server starts with the program. One
/// whose last run has not ended is left to it, as any schedule is. Those that
/// could not be begun because the machine takes no files are answered: they
/// are tried again (`only` these).
fn begin_at_start(
    server: &Arc<Server>,
    tag: &str,
    only: Option<&[(String, usize)]>,
) -> Vec<(String, usize)> {
    let mut left = vec![];
    let file = &server.program.file;
    let runs = std::path::Path::new(&server.runs);
    let now = chrono::Utc::now().timestamp_millis();
    for w in &file.workflows {
        for (i, s) in w.body.schedules.iter().enumerate() {
            let key = (w.name.clone(), i);
            if !matches!(s.when, crate::ast::When::Start)
                || only.is_some_and(|these| !these.contains(&key))
            {
                continue;
            }
            let of = format!("leash: {tag}`{}`, scheduled at start", w.name);
            if !s.overlap && crate::schedule::busy_run(runs, &w.name, i).is_some() {
                eprintln!("{of}: its last run has not ended, and goes on");
                continue;
            }
            // To the second: a server that falls and starts again at once
            // begins no second run in that second.
            let id = format!(
                "{}{:02}",
                crate::schedule::run_id(&w.name, i, now),
                now / 1000 % 60
            );
            let origin = json!({"schedule": s.src(), "at": crate::schedule::show(s, now)});
            let begun = crate::runtime::plain_inputs(file, w, &s.inputs)
                .and_then(|given| begin(server, &id, &w.name, given, json!({}), &s.role, origin));
            match begun {
                Ok(()) => eprintln!("{of}: run {id}"),
                Err(m) if crate::held_up::of_a_file(&m) => {
                    if only.is_none() {
                        eprintln!("{of}: {m}; it begins once files can be written (said once)");
                    }
                    left.push(key);
                }
                Err(m) => eprintln!("{of}: {m}"),
            }
        }
    }
    left
}

/// The three loops of a served program, one each for all its tenants (not
/// one each per tenant: a hundred thousand tenants are not three hundred
/// thousand threads). Each keeps what it remembers of a tenant by id, and
/// drops it when the tenant is no longer served.
fn start_loops(root: &Arc<Server>, tag: &str) {
    // Before the runs of a server that was killed are taken up again.
    crate::code::stop_left_running();
    let file = &root.program.file;
    let (every, full_every) = sweep_times();
    let hourly = (3600 / every.as_secs().max(1)).max(1) as u32;
    let ringer = root.clone();
    std::thread::spawn(move || ring(&ringer.tenants.alarms));
    let sweeper = root.clone();
    std::thread::spawn(move || {
        let mut states: std::collections::HashMap<String, SweepState> = Default::default();
        let mut heard = 0;
        loop {
            // A lock that a run here lets go of is not left for the next
            // look: the first of the runs parked on it has it at once.
            let next = std::time::Instant::now() + every;
            loop {
                let left = next.saturating_duration_since(std::time::Instant::now());
                if left.is_zero() {
                    break;
                }
                let Some(news) = crate::bell::news_within(left, &mut heard) else {
                    break;
                };
                for server in &looked_after(&sweeper) {
                    whose_turn(server, &news);
                    if news.data {
                        look_at_data(server);
                    }
                }
            }
            crate::footprint::give_back();
            // A server that stops begins nothing more: the next one looks.
            if crate::serve_ops::draining() {
                continue;
            }
            let all = looked_after(&sweeper);
            states.retain(|id, _| all.iter().any(|s| &s.tenant == id));
            for server in &all {
                let st = states.entry(server.tenant.clone()).or_default();
                sweep_once(server, st, full_every, hourly);
            }
            let said = crate::bell::said();
            let waits = |s: &Arc<Server>| {
                !lock(&s.for_locks).steps.is_empty() || !lock(&s.for_data).is_empty()
            };
            match all.iter().any(waits) {
                true => crate::bell::parked(),
                false => crate::bell::none_parked(said),
            }
        }
    });
    let clock = root.clone();
    let tag = tag.to_string();
    // The tenants there before this process: their clocks go on from where
    // the last one stopped. One made since begins from now: a client hired at
    // 7:35 is not given the run of 7:30.
    let before: HashSet<String> = crate::tenant::ids(std::path::Path::new(&root.runs))
        .into_iter()
        .collect();
    let mark = clock_file(&root.runs);
    // One that cannot be read is not one that was never written: from as long
    // ago as a moment may be late, and none is begun twice.
    let stopped: Option<i64> = match crate::journal::text_if_any(&mark) {
        Ok(t) => t.and_then(|t| t.trim().parse().ok()),
        Err(_) => Some(0),
    };
    // Each second where a schedule counts in them.
    let mut all = file.workflows.iter().flat_map(|w| &w.body.schedules);
    let look = if all.any(crate::schedule::fine) { 1 } else { 5 };
    std::thread::spawn(move || {
        let mut states: std::collections::HashMap<String, ClockState> = Default::default();
        let mut host: Option<crate::live::LiveHost> = None;
        let mut left = match shard_for("default").is_ok() {
            true => begin_at_start(&clock, &tag, None),
            false => vec![],
        };
        let mut tried = std::time::Instant::now();
        let again = Duration::from_millis(MACHINE_AGAIN_MS as u64);
        loop {
            std::thread::sleep(Duration::from_secs(look));
            if crate::serve_ops::draining() {
                continue;
            }
            if !left.is_empty() && tried.elapsed() >= again {
                tried = std::time::Instant::now();
                left = begin_at_start(&clock, &tag, Some(&left));
            }
            let all = looked_after(&clock);
            let began = chrono::Utc::now().timestamp_millis();
            let ids: HashSet<&str> = all.iter().map(|s| s.tenant.as_str()).collect();
            states.retain(|id, _| ids.contains(id.as_str()));
            for server in &all {
                let now = chrono::Utc::now().timestamp_millis();
                let st = states.entry(server.tenant.clone()).or_insert_with(|| {
                    let tag = if server.tenant == "default" {
                        tag.clone()
                    } else {
                        format!("{tag}[tenant {}] ", server.tenant)
                    };
                    let from = stopped
                        .filter(|_| before.contains(&server.tenant))
                        .map_or(now, |t| {
                            t.clamp(now - longest_grace(&server.program.file), now)
                        });
                    ClockState::new(server, &tag, from)
                });
                clock_tick(server, st, &mut host, now);
            }
            // Written once every tenant has been looked at: a process stopped
            // before that leaves the next one the same moments to look at.
            let until = states
                .values()
                .filter_map(|st| st.waits.map(|t| t - 1))
                .fold(began, i64::min);
            let tmp = mark.with_extension("tmp");
            // (Lost with the power, the moments are looked at from further back.)
            if crate::private::note(&tmp, until.to_string()).is_ok() {
                let _ = crate::durable::moved(&tmp, &mark);
            }
        }
    });
    // What is enough for a run, or urgent, does not wait for the clock where
    // it was said here.
    if crate::events::hurries(file) {
        let gatherer = root.clone();
        std::thread::spawn(move || {
            let mut heard = 0;
            loop {
                std::thread::sleep(Duration::from_millis(500));
                let rang = crate::inbox::rang();
                if rang == heard || crate::serve_ops::draining() {
                    continue;
                }
                heard = rang;
                let all = looked_after(&gatherer);
                if all.len() <= FEW_TENANTS {
                    all.iter().for_each(|s| gather(s, crate::inbox::now_ms()));
                }
            }
        });
    }
    // What another process lets go of (`leash run`, another replica on the
    // same folder) says nothing here: the board does.
    if !file.locks.is_empty() {
        let locks = root.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(1));
            for server in looked_after(&locks) {
                settle_locks(&server);
                look_at_locks(&server);
            }
        });
    }
    // So it is with what `leash notes ... set` or another replica writes, for
    // the runs that wait until it is as they say.
    if crate::until::waited_for(file) {
        let data = root.clone();
        std::thread::spawn(move || {
            // Somebody signs in with `leash connect`, or at another server.
            let people = accounts::has(&data.program.file);
            let mut seen: std::collections::HashMap<String, _> = Default::default();
            loop {
                std::thread::sleep(Duration::from_secs(1));
                let all = looked_after(&data);
                let some = |s: &&Arc<Server>| !lock(&s.for_data).is_empty();
                let mut now: std::collections::HashMap<String, _> = Default::default();
                for server in all.iter().filter(some) {
                    let board = std::path::Path::new(&server.runs).join("board.json");
                    let moved = crate::board::moved_at(&board);
                    let runs = std::path::Path::new(&server.runs);
                    let who = people.then(|| crate::accounts::moved_at(runs)).flatten();
                    let moved = (moved, who);
                    // A run that is waited for says nothing here when another
                    // process plays it: its own journal does.
                    if seen.get(&server.tenant) != Some(&moved) || waits_for_runs(server) {
                        look_at_data(server);
                    }
                    now.insert(server.tenant.clone(), moved);
                }
                seen = now;
            }
        });
    }
    if !file.queues.is_empty() || crate::when::lines(file).next().is_some() {
        let ready = root.clone();
        let every = ready_every();
        std::thread::spawn(move || {
            let mut states: std::collections::HashMap<String, ReadyState> = Default::default();
            for look in 0u64.. {
                std::thread::sleep(Duration::from_secs(1));
                if crate::serve_ops::draining() {
                    continue;
                }
                let all = looked_after(&ready);
                states.retain(|id, _| all.iter().any(|s| &s.tenant == id));
                // Every tenant every ten seconds, and each second as long as
                // there are few of them, or where a moment has come.
                let now = chrono::Utc::now().timestamp_millis().max(0) as u64;
                let whole = look % 10 == 0;
                for server in &all {
                    let st = states.entry(server.tenant.clone()).or_default();
                    if whole || all.len() <= FEW_TENANTS || st.next.is_some_and(|t| t <= now) {
                        ready_tick(server, st, every, whole);
                    }
                }
            }
        });
    }
}

/// As many tenants as have their boards looked at each second.
const FEW_TENANTS: usize = 64;

/// How often the sweeper looks at the runs that are not over, and how often
/// at every journal of the folder: 30 seconds and 10 minutes
/// (`LEASH_SWEEP_SECS` and `LEASH_RESCAN_SECS` change them, for tests).
fn sweep_times() -> (Duration, Duration) {
    let secs = |var: &str, default: u64| {
        std::env::var(var)
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|n| *n >= 1)
            .unwrap_or(default)
    };
    (
        Duration::from_secs(secs("LEASH_SWEEP_SECS", 30)),
        Duration::from_secs(secs("LEASH_RESCAN_SECS", 600)),
    )
}

/// What holds a ready-listener back: the runs it began for its queue that
/// failed one after another, newest first.
#[derive(Debug, Clone, PartialEq)]
pub struct ReadyHold {
    /// How many failed in a row (counted up to 8: the wait is at its most by then).
    pub failed: u32,
    /// When the newest of them began, in ms.
    pub began: u64,
    /// Until when no run is begun for the queue, in ms.
    pub until: u64,
    /// Why the newest failed.
    pub why: String,
    /// The ids of those runs, as the queues know them.
    pub runs: Vec<String>,
}

/// The first wait after a failed run: a minute (`LEASH_READY_HOLD_SECS`
/// changes it). It doubles with each failure after, to an hour at most.
fn ready_hold_first_ms() -> u64 {
    std::env::var("LEASH_READY_HOLD_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|n| *n >= 1)
        .unwrap_or(60)
        * 1000
}

/// The longest a ready-listener is held back: an hour.
pub const READY_HOLD_MOST_MS: u64 = 3_600_000;

/// The wait after `failed` runs failed in a row.
pub fn ready_wait_ms(failed: u32, first_ms: u64) -> u64 {
    if failed == 0 {
        return 0;
    }
    first_ms
        .saturating_mul(1u64 << (failed - 1).min(20))
        .min(READY_HOLD_MOST_MS.max(first_ms))
}

/// The hold on `wf`, read from the journals of the runs it began for ready
/// work (`ready-<workflow>-<ms>`) alone: a server started again holds back
/// as the one before did, and reads at most the eight newest.
pub fn ready_hold(runs: &std::path::Path, wf: &str) -> Option<ReadyHold> {
    let name: String = wf
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let prefix = format!("ready-{name}-");
    let mut began: Vec<(u64, std::path::PathBuf)> = std::fs::read_dir(runs)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            let ms = n
                .strip_prefix(&prefix)?
                .strip_suffix(".jsonl")?
                .parse()
                .ok()?;
            Some((ms, e.path()))
        })
        .collect();
    began.sort_by_key(|b| std::cmp::Reverse(b.0));
    let mut failed = 0u32;
    let mut newest: Option<(u64, u64, String)> = None;
    let mut ids = vec![];
    for (ms, path) in began.iter().take(8) {
        let Ok(st) = crate::status(&path.to_string_lossy()) else {
            break;
        };
        if st["state"] != "failed" {
            break;
        }
        failed += 1;
        ids.extend(run_id_of(path));
        if newest.is_none() {
            let ended = st["ended_at"].as_u64().unwrap_or(*ms);
            let why = st["reason"]
                .as_str()
                .map(crate::expr::one_line)
                .unwrap_or_default();
            newest = Some((*ms, ended, why));
        }
    }
    let (began, ended, why) = newest?;
    Some(ReadyHold {
        failed,
        began,
        until: ended.max(began) + ready_wait_ms(failed, ready_hold_first_ms()),
        why: if why.is_empty() {
            "no reason given".into()
        } else {
            why
        },
        runs: ids,
    })
}

/// The id a run's first line gives it: the name the queues know it by.
fn run_id_of(path: &std::path::Path) -> Option<String> {
    let mut line = String::new();
    BufReader::new(std::fs::File::open(path).ok()?)
        .read_line(&mut line)
        .ok()?;
    let first: Value = serde_json::from_str(&line).ok()?;
    first["data"]["id"].as_str().map(String::from)
}

/// The ids of the runs in this folder that begin with these words.
fn begun_as(runs: &std::path::Path, prefix: &str) -> Vec<String> {
    let all = std::fs::read_dir(runs).into_iter().flatten().flatten();
    let names = all.map(|e| e.file_name().to_string_lossy().to_string());
    names
        .filter(|n| n.starts_with(prefix))
        .filter_map(|n| n.strip_suffix(".jsonl").map(String::from))
        .collect()
}

/// The workflows that begin when what is kept is so (`when desk.free < 3 as
/// owner`), or has changed: what a run wrote it has looked at itself, and this
/// is for what a person, or another program, wrote.
fn begin_when(server: &Arc<Server>, board: &crate::board::FileBoard, now: u64) {
    let due = match crate::when::look(
        &server.program.file,
        board,
        crate::when::Wrote::Any,
        now,
        false,
    ) {
        Ok(due) => due,
        Err(m) => return eprintln!("leash: {m}"),
    };
    for d in due {
        let origin = json!({"when": d.src});
        let (inputs, wf) = (d.inputs.clone(), &d.workflow);
        match begin(server, &d.run, wf, inputs, json!({}), &d.role, origin) {
            Ok(()) => eprintln!("leash: `{}` began `{wf}` as run {}", d.src, d.run),
            Err(m) => eprintln!("leash: `{}`: `{wf}` does not begin: {m}", d.src),
        }
        let _ = crate::when::begun(board, &d);
    }
}

/// One look at the queues: each workflow with ready work and no run of its
/// own under way begins one, as the role it says, with the inputs it has by
/// default. Gives back when there is something to look at again, if that is
/// known: an item put off is ready, a listener held back is let go of.
fn begin_ready(
    server: &Arc<Server>,
    previous: &mut std::collections::HashMap<String, String>,
    held_said: &mut std::collections::HashMap<String, u32>,
) -> Option<u64> {
    let board = crate::board::FileBoard(std::path::Path::new(&server.runs).join("board.json"));
    let now = chrono::Utc::now().timestamp_millis().max(0) as u64;
    // A handoff whose time has passed escalates, once, at the first look.
    if !server.program.file.queues.is_empty() {
        for e in crate::keep::escalate_now(&board, now).unwrap_or_default() {
            eprintln!("{}", crate::keep::escalation_line(&e));
        }
        // The signal such a time says is kept with the item until it has gone
        // out: it is said once, also where a server stops in between.
        let _ = crate::keep::say_late(&board, now, |s| {
            let of = |k: &str| s[k].as_str().unwrap_or("");
            let (signal, id, by) = (of("signal"), of("id"), of("by"));
            let through = json!({"queue": s["queue"], "item": s["item"], "late": s["late"], "closed": s["closed"]});
            let about = crate::keep::comes_with(s);
            let told = Signal::told(signal, &s["value"], id, now, &about);
            if let Err(m) = say_to_others(server, &told, &through) {
                eprintln!("leash: signal `{signal}` of `{}`: {m}", of("queue"));
                return false;
            }
            let (code, said) =
                post_signal(server, signal, &s["value"], by, Some(id), about, &through);
            if code >= 400 {
                let why = said["error"].as_str().unwrap_or("");
                eprintln!("leash: signal `{signal}` of `{}`: {why}", of("queue"));
            }
            code < 500
        });
    }
    begin_when(server, &board, now);
    let (ready, mut next) = crate::keep::ready_and_next(&server.program.file, &board, now);
    next = next
        .into_iter()
        .chain(crate::keep::next_term_of(&board, now))
        .min();
    for (wf, role, queue) in ready {
        let name: String = wf
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        let prefix = format!("ready-{name}-");
        // The run this workflow last began, if this server began one; else
        // its journals, once (a server started again).
        let runs = std::path::Path::new(&server.runs);
        let busy = match previous.get(&wf) {
            Some(id) => crate::schedule::going(runs, id),
            None => {
                let its = begun_as(runs, &prefix);
                if let Some(last) = its.iter().max() {
                    previous.insert(wf.clone(), last.clone());
                }
                its.iter().any(|id| crate::schedule::going(runs, id))
            }
        };
        if busy {
            continue;
        }
        // Let go of, it begins at once: nothing on the board will say so.
        if !matches!(crate::pause::holds_workflow(runs, &wf), Ok(None)) {
            next = Some(next.map_or(now + 2_000, |n| n.min(now + 2_000)));
            continue;
        }
        let tag = if server.tenant == "default" {
            String::new()
        } else {
            format!("[tenant {}] ", server.tenant)
        };
        // Runs it began for this queue that failed one after another hold it
        // back, longer each time, unless work came that they never saw.
        if let Some(h) = ready_hold(runs, &wf) {
            let file = &server.program.file;
            let its = file.workflow(&wf).map(|w| &w.body.ready_listens);
            let its = its.into_iter().flatten().find(|l| l.queue == queue);
            let begins = |i: &Value| its.is_none_or(|l| crate::keep::begins_for(file, l, i, now));
            let fresh = crate::keep::ready_changed(&board, &queue, now, &h.runs, &begins) > h.began;
            if !fresh && now < h.until {
                if held_said.get(&wf) != Some(&h.failed) {
                    eprintln!(
                        "leash: {tag}work ready in `{queue}`: the last {} run(s) of `{wf}` begun for it failed ({}); the next is begun at {} UTC, or at once when work is added or changed",
                        h.failed,
                        h.why,
                        crate::keep::stamp(h.until)
                    );
                    held_said.insert(wf.clone(), h.failed);
                }
                next = Some(next.map_or(h.until, |n| n.min(h.until)));
                continue;
            }
        }
        held_said.remove(&wf);
        // One server at a time, of those that share this folder: the run
        // another has just begun is the one that takes the work.
        let turn = runs.join(format!(".{prefix}begins"));
        let Ok(_turn) = crate::journal::take_turn(&turn.to_string_lossy()) else {
            continue;
        };
        if let Some(last) = begun_as(runs, &prefix).into_iter().max() {
            if previous.get(&wf).is_none_or(|id| *id < last) {
                previous.insert(wf.clone(), last);
                continue;
            }
        }
        // Named for the moment it begins, and not for the moment this look
        // did: work added while the queues were read is work this run sees,
        // and must not count as newer than it (`ready_hold`).
        let begins = chrono::Utc::now().timestamp_millis().max(0) as u64;
        let id = format!("{prefix}{}", begins.max(now));
        let origin = json!({"ready": queue});
        let ahead = server.program.file.workflow(&wf).is_some_and(|w| {
            w.body
                .ready_listens
                .iter()
                .any(|l| l.queue == queue && l.ahead)
        });
        let begin = if ahead { begin_asked } else { begin };
        match begin(server, &id, &wf, json!({}), json!({}), &role, origin) {
            Ok(()) => {
                eprintln!("leash: work ready in `{queue}` began `{wf}` as run {id}");
                previous.insert(wf.clone(), id);
            }
            Err(m) => eprintln!("leash: work ready in `{queue}`: {m}"),
        }
    }
    next
}

/// The secret the ids of runs begun from outside are made from, kept in the
/// runs folder (`.server-secret`): the same after a restart, and for every
/// replica that shares the folder, so that a call asked again under the same
/// key finds the run it began, whichever process answers it.
/// The server's secret, read or made the first time it is needed: a server
/// that begins nothing from outside leaves nothing in the folder.
struct Secret {
    runs: String,
    cell: std::sync::OnceLock<Vec<u8>>,
}

impl Secret {
    fn get(&self) -> Result<&[u8], String> {
        if self.cell.get().is_none() {
            let kept = kept_secret(&self.runs)?;
            let _ = self.cell.set(kept);
        }
        Ok(self.cell.get().map_or(&[], |s| s))
    }
}

/// Never one that is not kept: under a secret of this process alone, a call
/// asked again under its key after a restart would begin a second run.
pub(crate) fn kept_secret(runs: &str) -> Result<Vec<u8>, String> {
    let path = std::path::Path::new(runs).join(".server-secret");
    let said = |e: std::io::Error| format!("{}: {e}", path.display());
    // One that was cut off as it was written (by a full disk) is none:
    // nothing was made from it.
    let read = || match std::fs::read(&path) {
        Ok(t) => {
            let t = t.trim_ascii();
            let whole = t.len() == 64 && t.iter().all(u8::is_ascii_hexdigit);
            Ok(whole.then(|| t.to_vec()))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(said(e)),
    };
    if let Some(s) = read()? {
        return Ok(s);
    }
    crate::durable::create_dir_all(runs).map_err(|e| format!("{runs}: {e}"))?;
    // Made once: of two processes that start together, the first one's is
    // the one both keep.
    let _turn = crate::journal::take_turn(&path.to_string_lossy())?;
    if let Some(s) = read()? {
        return Ok(s);
    }
    let fresh: String = secret().iter().map(|b| format!("{b:02x}")).collect();
    crate::durable::replace(&path, fresh.as_bytes()).map_err(said)?;
    Ok(fresh.into_bytes())
}

/// Bytes nobody else could have: what run ids are made from.
fn secret() -> Vec<u8> {
    let mut bytes = vec![0u8; 32];
    // A server whose ids could be guessed does not go on.
    getrandom::fill(&mut bytes).expect("this system gives no random bytes");
    bytes
}

/// Reads a stream with a deadline for all of it, not only for each read: a
/// caller that sends a byte now and then does not hold a thread for ever.
struct Timed<'a> {
    stream: &'a Conn,
    until: std::time::Instant,
    /// Bytes already taken from the connection and not yet read: the start
    /// of a request sent before the answer to the one before it.
    early: Vec<u8>,
}

impl Read for Timed<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if !self.early.is_empty() {
            let n = buf.len().min(self.early.len());
            buf[..n].copy_from_slice(&self.early[..n]);
            self.early.drain(..n);
            return Ok(n);
        }
        let left = self
            .until
            .saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "too slow",
            ));
        }
        self.stream.set_read_timeout(Some(left))?;
        let mut s = self.stream;
        s.read(buf)
    }
}

/// Why a request could not be read: what to answer, or nothing (the caller
/// went away, or sent nothing at all).
type Unread = Option<(u16, &'static str)>;

fn read_request(
    stream: &Conn,
    early: &mut Vec<u8>,
    door: &dyn Fn(&str) -> Door,
) -> Result<Request, Unread> {
    let head = Timed {
        stream,
        until: std::time::Instant::now() + crate::serve_ops::HEAD_WITHIN,
        early: std::mem::take(early),
    };
    let mut reader = BufReader::new(head);
    let mut line = String::new();
    let too_slow = |e: std::io::Error| -> Unread {
        matches!(
            e.kind(),
            std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
        )
        .then_some((408, "the request did not arrive in time"))
    };
    // A first line or a header of more than 16 KiB is not a request.
    let read_line = |reader: &mut BufReader<Timed>, into: &mut String| -> Result<usize, Unread> {
        let n = reader
            .by_ref()
            .take(16 * 1024)
            .read_line(into)
            .map_err(too_slow)?;
        if n >= 16 * 1024 {
            return Err(Some((431, "a line of the request is longer than 16 KiB")));
        }
        Ok(n)
    };
    if read_line(&mut reader, &mut line)? == 0 {
        return Err(None);
    }
    let mut parts = line.split_whitespace();
    let (Some(method), Some(target)) = (parts.next(), parts.next()) else {
        return Err(Some((400, "this is not an HTTP request")));
    };
    let version = parts.next().unwrap_or("HTTP/1.0").to_string();
    let (method, target) = (method.to_string(), target.to_string());
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let mut headers = std::collections::HashMap::new();
    let mut ended = false;
    for _ in 0..200 {
        let mut h = String::new();
        if read_line(&mut reader, &mut h)? == 0 {
            return Err(None);
        }
        let h = h.trim_end();
        if h.is_empty() {
            ended = true;
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    if !ended {
        return Err(Some((431, "the request has more than 200 headers")));
    }
    let chunked = headers
        .get("transfer-encoding")
        .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"));
    let length: usize = match headers.get("content-length") {
        Some(v) => v
            .parse()
            .map_err(|_| Some((400, "the content-length is not a number")))?,
        None => 0,
    };
    let token = headers
        .get("authorization")
        .and_then(|v| v.strip_prefix("Bearer ").or(v.strip_prefix("bearer ")))
        .map(|t| t.trim().to_string());
    // What a stranger sends is smaller than what the application does, or
    // another service, which says all it knows of what happened.
    let door = door(path);
    let outside = matches!(door, Door::Route | Door::Endpoint);
    let most = if outside && !crate::sent::are_taken() {
        1024 * 1024
    } else {
        16 * 1024 * 1024
    };
    if length > most {
        return Err(Some((413, "the body is too large")));
    }
    // The body has a deadline of its own, from the end of the head.
    reader.get_mut().until = std::time::Instant::now() + crate::serve_ops::BODY_WITHIN;
    if headers
        .get("expect")
        .is_some_and(|v| v.eq_ignore_ascii_case("100-continue"))
        && (length > 0 || chunked)
    {
        let mut s = stream;
        let _ = s.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
    }
    let mut raw = vec![];
    if chunked {
        // A body sent in pieces, each said by its size in hex, the last of
        // size 0, then the trailers.
        loop {
            let mut size = String::new();
            if read_line(&mut reader, &mut size)? == 0 {
                return Err(None);
            }
            let hex = size.trim().split(';').next().unwrap_or("").trim();
            let n = usize::from_str_radix(hex, 16)
                .map_err(|_| Some((400, "a chunk of the body has no size")))?;
            if n == 0 {
                loop {
                    let mut t = String::new();
                    if read_line(&mut reader, &mut t)? == 0 || t.trim().is_empty() {
                        break;
                    }
                }
                break;
            }
            if raw.len() + n > most {
                return Err(Some((413, "the body is too large")));
            }
            let before = raw.len();
            reader
                .by_ref()
                .take(n as u64)
                .read_to_end(&mut raw)
                .map_err(too_slow)?;
            if raw.len() - before < n {
                return Err(None);
            }
            let mut end = String::new();
            read_line(&mut reader, &mut end)?;
        }
    } else {
        reader
            .by_ref()
            .take(length as u64)
            .read_to_end(&mut raw)
            .map_err(too_slow)?;
        if raw.len() < length {
            return Err(None);
        }
    }
    // What was read past this request is the next one's.
    let timed = reader.get_ref();
    let mut rest = reader.buffer().to_vec();
    rest.extend_from_slice(&timed.early);
    *early = rest;
    // HTTP/1.1 keeps the connection unless the caller says `close`; 1.0
    // closes it unless the caller says `keep-alive`.
    let said = |w: &str| {
        headers
            .get("connection")
            .is_some_and(|v| v.split(',').any(|t| t.trim().eq_ignore_ascii_case(w)))
    };
    // A call to open a socket that is refused ends there too.
    let keep = !headers.contains_key("upgrade")
        && if version.eq_ignore_ascii_case("HTTP/1.1") {
            !said("close")
        } else {
            said("keep-alive")
        };
    // What follows (a socket's frames) is read with the timeouts of its own.
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let body = serde_json::from_slice(&raw).unwrap_or(Value::Null);
    let garbled = body.is_null() && raw.iter().any(|b| !b.is_ascii_whitespace());
    // The bytes themselves are what the caller of a webhook signed, and what a
    // route reads.
    if !matches!(door, Door::Webhook | Door::Route) {
        raw = vec![];
    }
    Ok(Request {
        raw,
        method,
        path: path.to_string(),
        query: query.to_string(),
        token,
        headers,
        peer: stream.peer_addr().ok().map(|a| a.ip()),
        body,
        garbled,
        keep,
        granted: None,
        under: String::new(),
    })
}

/// Answers a request that could not be read, if there is anyone to answer.
fn refuse_unread(stream: &Conn, why: Unread) -> std::io::Result<()> {
    match why {
        Some((code, m)) => {
            crate::serve_ops::unread(code);
            respond(stream, code, &json!({"error": m}))
        }
        None => Ok(()),
    }
}

/// The words that go with a status, on the first line of an answer.
fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        204 => "No Content",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        402 => "Payment Required",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        409 => "Conflict",
        410 => "Gone",
        413 => "Content Too Large",
        421 => "Misdirected Request",
        422 => "Unprocessable Content",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        502 => "Bad Gateway",
        504 => "Gateway Timeout",
        _ if status < 300 => "OK",
        _ => "Error",
    }
}

fn respond(stream: &Conn, status: u16, body: &Value) -> std::io::Result<()> {
    respond_with(stream, status, body, &[])
}

fn respond_with(
    mut stream: &Conn,
    status: u16,
    body: &Value,
    headers: &[(&str, String)],
) -> std::io::Result<()> {
    // No fault of the asker's, nor for good, whatever the route made of it:
    // the machine could not write or open a file. Which one is the
    // operator's to read.
    let said = (body["error"].as_str()).filter(|m| status >= 400 && by_the_machine(m));
    if let Some(m) = said {
        crate::held_up::told(m);
        let body = json!({"error": crate::held_up::LATER});
        let later = [("retry-after", "30".to_string())];
        return respond_with(stream, 503, &body, &later);
    }
    let text = if status == 204 || (status == 202 && body.is_null()) {
        String::new()
    } else {
        body.to_string()
    };
    let reason = reason(status);
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n{}",
        text.len(),
        crate::serve_ops::connection_headers()
    );
    if let Some(id) = crate::serve_ops::request_id() {
        head.push_str(&format!("x-request-id: {id}\r\n"));
    }
    for (k, v) in headers {
        // One header, one line, whatever a value holds.
        let v: String = v.chars().filter(|c| !c.is_control()).collect();
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    if status == 503 && !headers.iter().any(|(k, _)| *k == "retry-after") {
        head.push_str("retry-after: 1\r\n");
    }
    // One write: a connection kept open is not left waiting on a piece.
    head.push_str("\r\n");
    head.push_str(&text);
    crate::serve_ops::answered(status);
    let wrote = stream.write_all(head.as_bytes());
    if wrote.is_err() {
        crate::serve_ops::close_after();
    }
    wrote
}

pub(crate) fn query_value<'q>(query: &'q str, key: &str) -> Option<&'q str> {
    query
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v)
}

fn handle(server: &Arc<Server>, stream: Conn) -> std::io::Result<()> {
    let file = &server.program.file;
    connection(
        stream,
        &|p| door_of(file, &strip_tenant_prefix(p)),
        &|stream, req| {
            if let Some(done) = operations(&stream, &req, &|r| own_ok(server, r)) {
                return done;
            }
            let member = |_: &str| Some(server.clone());
            if let Some(done) = accounts::door(std::slice::from_ref(server), &member, &stream, &req)
            {
                return done;
            }
            handle_request(server, stream, req)
        },
    )
}

/// Serves the requests of one connection, one after the other, for as long
/// as it is kept open (see `serve_ops`): each is read whole, answered, and
/// the next one waited for, at most `--keep-alive`. A feed or a socket ends
/// the connection with it; so does a request that could not be read, an
/// answer that could not be written, or a caller that says `close`.
fn connection(
    stream: Conn,
    door: &dyn Fn(&str) -> Door,
    one: &dyn Fn(Conn, Request) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let mut early = Vec::new();
    let mut served = 0usize;
    loop {
        let req = match read_request(&stream, &mut early, door) {
            Ok(req) => req,
            Err(why) => {
                crate::serve_ops::close_after();
                let said = why.is_some();
                refuse_unread(&stream, why)?;
                if said {
                    stream.shutdown_write();
                    crate::serve_ops::see_out(stream.tcp().try_clone()?);
                }
                return Ok(());
            }
        };
        served += 1;
        crate::serve_ops::may_keep(req.keep, served);
        let answering = crate::serve_ops::answering(&req.method, &req.path, &req.headers);
        let done = stream.try_clone().and_then(|s| one(s, req));
        drop(answering);
        if done.is_err() || !crate::serve_ops::goes_on() {
            return done;
        }
        if early.is_empty() && !crate::serve_ops::next_request(&stream) {
            return Ok(());
        }
    }
}

/// What every server answers before its routes: `/metrics`, and the refusal
/// of what would begin or change something while it stops.
fn operations(
    stream: &Conn,
    req: &Request,
    own: &dyn Fn(&Request) -> bool,
) -> Option<std::io::Result<()>> {
    if req.method == "GET" && req.path.trim_end_matches('/') == "/metrics" {
        use crate::serve_ops::MetricsAccess;
        let access = crate::serve_ops::settings().metrics;
        return Some(match access {
            MetricsAccess::Off => respond(stream, 404, &json!({"error": "no such route"})),
            MetricsAccess::Token if !own(req) => respond(
                stream,
                401,
                &json!({"error": "missing or wrong bearer token"}),
            ),
            _ => respond_text(
                stream,
                200,
                "text/plain; version=0.0.4; charset=utf-8",
                &crate::serve_ops::metrics_text(),
                &[],
            ),
        });
    }
    let reads = matches!(req.method.as_str(), "GET" | "HEAD" | "OPTIONS");
    if crate::serve_ops::draining() && !reads {
        crate::serve_ops::refused_draining();
        return Some(respond_with(
            stream,
            503,
            &json!({"error": "the server is stopping: try again in a moment (another replica, or this one once it is back)"}),
            &[("retry-after", "5".into())],
        ));
    }
    None
}

/// An answer that is not JSON (`/metrics`, the files of `/view`).
/// A file, to be saved: what somebody sent is not opened as a page of this
/// server's.
fn respond_file(
    mut stream: &Conn,
    mime: &str,
    bytes: &[u8],
    headers: &[(&str, String)],
) -> std::io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: {mime}\r\ncontent-length: {}\r\ncontent-disposition: attachment\r\nx-content-type-options: nosniff\r\ncontent-security-policy: default-src 'none'; sandbox\r\ncache-control: private, no-store\r\n{}",
        bytes.len(),
        crate::serve_ops::connection_headers()
    );
    if let Some(id) = crate::serve_ops::request_id() {
        head.push_str(&format!("x-request-id: {id}\r\n"));
    }
    for (k, v) in headers {
        let v: String = v.chars().filter(|c| !c.is_control()).collect();
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    crate::serve_ops::answered(200);
    let wrote = stream
        .write_all(head.as_bytes())
        .and_then(|_| stream.write_all(bytes));
    if wrote.is_err() {
        crate::serve_ops::close_after();
    }
    wrote
}

fn respond_text(
    stream: &Conn,
    status: u16,
    kind: &str,
    text: &str,
    headers: &[(&str, &str)],
) -> std::io::Result<()> {
    respond_bytes(stream, status, kind, text.as_bytes(), headers)
}

fn respond_bytes(
    mut stream: &Conn,
    status: u16,
    kind: &str,
    body: &[u8],
    headers: &[(&str, &str)],
) -> std::io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {status} {}\r\ncontent-type: {kind}\r\ncontent-length: {}\r\n{}",
        reason(status),
        body.len(),
        crate::serve_ops::connection_headers()
    );
    if let Some(id) = crate::serve_ops::request_id() {
        head.push_str(&format!("x-request-id: {id}\r\n"));
    }
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    let mut all = head.into_bytes();
    all.extend_from_slice(body);
    crate::serve_ops::answered(status);
    let wrote = stream.write_all(&all);
    if wrote.is_err() {
        crate::serve_ops::close_after();
    }
    wrote
}

/// The tenant whose token the caller presents, if it presents one the store
/// holds (`access.rs`). Says nothing of the tenant the call is for.
fn tenant_token(server: &Server, req: &Request) -> Option<String> {
    let token = req.token.as_deref()?;
    crate::access::tenant_of(&server.tenants.access, token)
}

/// `/tenants/<id>/tokens`: issue (`POST {label?}`), list (`GET`), take one
/// back (`DELETE /tokens/<token id>`) or all of them (`DELETE /tokens`).
fn tokens(
    server: &Server,
    stream: &Conn,
    req: &Request,
    method: &str,
    rest: &[&str],
) -> std::io::Result<()> {
    let root = &server.tenants.access;
    let t = server.tenant.as_str();
    let answer = |r: Result<Value, String>, ok: u16| match r {
        Ok(v) => respond(stream, ok, &v),
        Err(m) => respond(stream, 400, &json!({"error": m})),
    };
    match (method, rest) {
        ("POST", []) => answer(
            crate::access::issue(root, t, req.body["label"].as_str(), crate::inbox::now_ms()),
            201,
        ),
        ("GET", []) => answer(
            crate::access::list(root, t).map(|l| json!({"tenant": t, "tokens": l})),
            200,
        ),
        ("DELETE", []) => answer(
            crate::access::revoke(root, t, None).map(|n| json!({"tenant": t, "revoked": n})),
            200,
        ),
        ("DELETE", [id]) => match crate::access::revoke(root, t, Some(id)) {
            Ok(0) => respond(stream, 404, &json!({"error": format!("no token `{id}`")})),
            r => answer(r.map(|n| json!({"tenant": t, "revoked": n})), 200),
        },
        _ => respond(stream, 404, &json!({"error": "no such route"})),
    }
}

/// The refusal of a tenant's token where it does not open the route.
fn refuse_tenant_token(stream: &Conn, holder: &str, why: &str) -> std::io::Result<()> {
    respond(
        stream,
        403,
        &json!({"error": format!("this token is tenant `{holder}`'s: {why}")}),
    )
}

/// Whether a caller of the server's own routes is let in as the operator: it
/// holds `LEASH_TOKEN`, or, with none set, it is a program of this machine.
/// A tenant's token is never the operator's (`tenant_token`).
fn own_ok(server: &Server, req: &Request) -> bool {
    let exposes = endpoint::has_door(&server.program.file);
    match &server.token {
        Some(t) => req.token.as_deref().is_some_and(|x| server_token(x, t)),
        // A server with a door to the outside and no token of its own keeps
        // its own routes to the machine it runs on.
        None if !exposes => open_route_ok(server, req),
        None => from_here(req),
    }
}

/// The page to look at runs, when it is served (`--view yes`). It asks for no
/// token: it holds nothing of the runs, and what it calls does ask.
fn page(stream: &Conn, req: &Request, workspace: bool) -> Option<std::io::Result<()>> {
    if req.method != "GET" || !crate::serve_ops::settings().view {
        return None;
    }
    // Its files are found from `/view`, whatever a proxy puts before it.
    if req.path == "/view/" {
        return Some(respond_with(
            stream,
            308,
            &json!({"at": "/view"}),
            &[("location", "../view".into())],
        ));
    }
    let (kind, text) = crate::page::file(&req.path, workspace)?;
    Some(respond_text(stream, 200, kind, &text, crate::page::HEADERS))
}

/// What a probe says: `/health` that the process answers, `/ready` that the
/// program is loaded, the transport (if any) is connected and the migration
/// pass is done. No token: an orchestrator's probe carries none, and what is
/// said holds nothing of the runs.
fn probe(
    stream: &Conn,
    req: &Request,
    ready: Option<&[(String, u8)]>,
) -> Option<std::io::Result<()>> {
    if req.method != "GET" {
        return None;
    }
    match req.path.trim_matches('/') {
        "health" => Some(respond(stream, 200, &json!({"status": "ok"}))),
        "ready" if crate::serve_ops::draining() => {
            Some(respond(stream, 503, &json!({"status": "draining"})))
        }
        "ready" => {
            let waiting: Vec<String> = ready
                .unwrap_or(&[])
                .iter()
                .filter(|(_, up)| up & 3 != 3)
                .map(|(n, up)| {
                    let what = if up & 1 == 0 {
                        "migration pass"
                    } else {
                        "transport"
                    };
                    format!("{n}: {what}")
                })
                .collect();
            if waiting.is_empty() {
                Some(respond(stream, 200, &json!({"status": "ready"})))
            } else {
                Some(respond(
                    stream,
                    503,
                    &json!({"status": "starting", "waiting_for": waiting}),
                ))
            }
        }
        _ => None,
    }
}

fn handle_request(server: &Arc<Server>, stream: Conn, mut req: Request) -> std::io::Result<()> {
    let file = &server.program.file;
    if server.tenant == "default" && server.peers.get().is_none() {
        let name = if server.me.is_empty() {
            "program".to_string()
        } else {
            server.me.clone()
        };
        let state = [(name, server.up.load(Ordering::SeqCst))];
        if let Some(done) =
            probe(&stream, &req, Some(&state)).or_else(|| page(&stream, &req, false))
        {
            return done;
        }
    }
    // Which tenant the call is for: its own server answers, over its own
    // folder. Only the default tenant's server routes; a tenant's server
    // knows no other tenant.
    if server.tenant == "default" {
        match tenant_of_request(&req) {
            Err(m) => return respond(&stream, 400, &json!({"error": m})),
            Ok(Some((id, rest))) => {
                let door = door_of(file, &rest);
                let is_door = door != Door::Own;
                if !is_door && !own_ok(server, &req) {
                    // A tenant's own token opens its own routes, and not
                    // the ones by which the operator gives tokens out.
                    let tokens = rest.trim_matches('/').split('/').next() == Some("tokens");
                    match tenant_token(server, &req) {
                        Some(t) if t == id && !tokens => req.granted = Some(t),
                        Some(t) if t == id => {
                            return refuse_tenant_token(
                                &stream,
                                &t,
                                "tokens are given and taken back by the operator (`LEASH_TOKEN`)",
                            )
                        }
                        Some(t) => {
                            return refuse_tenant_token(
                                &stream,
                                &t,
                                "it opens no other tenant's routes",
                            )
                        }
                        None => {
                            return respond(
                                &stream,
                                401,
                                &json!({"error": "missing or wrong bearer token"}),
                            )
                        }
                    }
                }
                // Only a call that begins something makes a tenant: a run,
                // a signal, or a call at one of its doors. An answer, a
                // cancel or a look at a tenant that is not there is a 404.
                let begins = door == Door::Route && req.method != "HEAD"
                    || req.method == "POST"
                        && (is_door || matches!(rest.trim_matches('/'), "runs" | "signals"));
                let create = begins && (!is_door || knows_tenant(server, &req, &id, &rest));
                let made = tenant_server(server, &id, create);
                return match made {
                    Ok(ts) => {
                        if req.path != rest {
                            req.under.push_str(&format!("/tenants/{id}"));
                        }
                        req.path = rest;
                        req.headers.remove("x-leash-tenant");
                        handle_request(&ts, stream, req)
                    }
                    Err((_, _)) if is_door => {
                        respond(&stream, 404, &json!({"error": "no such endpoint"}))
                    }
                    Err((code, m)) => respond(&stream, code, &json!({"error": m})),
                };
            }
            Ok(None) => {}
        }
    }
    // The endpoints of the program, for whoever looks for them: each is
    // listed to those it would let in.
    if req.method == "GET" && req.path.trim_end_matches('/') == "/.well-known/leash.json" {
        let list: Vec<Value> = endpoint::all(file)
            .into_iter()
            .filter(|(_, e)| allowed(server, e, req.token.as_deref()))
            .map(|(w, e)| {
                json!({"name": e.name(), "path": e.path, "auth": if e.open { "none" } else { "bearer" },
                    "describe": endpoint::described(w, e)})
            })
            .collect();
        return respond(
            &stream,
            200,
            &json!({"contract": endpoint::CONTRACT, "plan": server.program.plan, "endpoints": list}),
        );
    }
    if req.method == "GET" {
        if let Some(card) = resource_card(server, &req) {
            // For anyone, a page of any site among them: it says where to
            // sign in, and nothing else.
            let any = [("access-control-allow-origin", "*".to_string())];
            return respond_with(&stream, 200, &card, &any);
        }
    }
    if req.method == "GET" && req.path.trim_matches('/') == a2a::CARD {
        let agents: Vec<_> = endpoint::all(file)
            .into_iter()
            .filter(|(_, e)| e.a2a)
            .map(|(w, e)| (server, w, e, req.under.clone()))
            .collect();
        if !agents.is_empty() {
            return the_card(&stream, &req, &agents);
        }
    }
    let stream_of_tools = req.path.trim_end_matches('/') == mcp_sse::PATH;
    if stream_of_tools || req.path.trim_end_matches('/') == mcp::PATH {
        let tools = tools_of(server);
        if !tools.is_empty() {
            let tools: Vec<_> = tools
                .into_iter()
                .map(|(w, e)| (w, e.found_under(&req.under)))
                .collect();
            let tools = tools.iter().map(|(w, e)| (*w, e)).collect();
            return toolbox(server, &stream, &req, tools, stream_of_tools);
        }
    }
    if let Some((wf, e, rest)) = endpoint::find(file, &req.path) {
        let e = e.found_under(&req.under);
        return exposed(server, &stream, &req, wf, &e, &rest);
    }
    if let Some(hook) = webhook::find(file, &req.path) {
        return called(server, &stream, &req, hook);
    }
    let routes = endpoint::routed(file, &req.path);
    if !routes.is_empty() {
        return routed(server, &stream, &req, &routes);
    }
    // A tenant's server is reached through the router above only, which
    // grants the tenant's own token to its own tenant.
    let own = own_ok(server, &req)
        || (server.tenant != "default" && req.granted.as_deref() == Some(server.tenant.as_str()));
    if !own {
        if let Some(t) = tenant_token(server, &req) {
            return refuse_tenant_token(
                &stream,
                &t,
                &format!("its calls go under /tenants/{t}/, and it opens nothing else"),
            );
        }
        let why = if server.token.is_some() {
            "missing or wrong bearer token"
        } else {
            "this server exposes endpoints and has no LEASH_TOKEN: its own routes answer only on its machine"
        };
        return respond(&stream, 401, &json!({"error": why}));
    }
    if let Some(done) = over_rate(&stream, &req) {
        return done;
    }
    let mut segments: Vec<&str> = req.path.trim_matches('/').split('/').collect();
    // `/runs/account("ana")`: the run of `account` that is ana's.
    let of_one;
    if let ["runs", which, ..] = segments.as_slice() {
        let which = decoded(&which.replace('+', "%2B"));
        if which.contains('(') {
            of_one = match run_of(server, &which) {
                Ok(id) => id,
                Err((code, why)) => return respond(&stream, code, &json!({"error": why})),
            };
            segments[1] = &of_one;
        }
        // Somebody who says who they are does it as one of the role they
        // name: `ana` does not stop a run as an `owner` she is not.
        let does = matches!(
            (req.method.as_str(), segments.last().copied()),
            ("DELETE", _)
                | (
                    "POST",
                    Some("pause" | "resume" | "tell" | "cancel" | "fork")
                )
        );
        let named = |name: &str| {
            let said = req.body[name].as_str().map(String::from);
            said.or_else(|| query_value(&req.query, name).map(decoded))
        };
        if let (true, Some(who)) = (does, named("who")) {
            let role = named("as").unwrap_or_default();
            if let Err(why) = crate::staff::known(file, &role, &who) {
                return respond(&stream, 403, &json!({"error": why}));
            }
        }
    }
    match (req.method.as_str(), segments.as_slice()) {
        ("GET", ["runs"]) => {
            // Every run this caller may watch, the newest last, optionally
            // only those in one state.
            let wanted = query_value(&req.query, "state");
            // `?called=make_banner`: only the runs in which an agent started
            // that workflow as a tool, each with its calls.
            let called = query_value(&req.query, "called");
            // `?tag=eu`: only those whose program or workflow has the tag.
            let tag = query_value(&req.query, "tag");
            // `?last=50`: only so many, those written to last. The journals
            // of the others are not opened, however many there are.
            let last = match query_value(&req.query, "last").map(str::parse::<usize>) {
                None => usize::MAX,
                Some(Ok(n)) if n > 0 => n,
                Some(_) => {
                    return respond(
                        &stream,
                        400,
                        &json!({"error": "`last` takes a number of runs, 1 or more"}),
                    )
                }
            };
            let all = match std::fs::read_dir(&server.runs) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    let m = format!("{}: {e}", server.runs);
                    return respond(&stream, 503, &json!({"error": m}));
                }
                all => all,
            };
            let mut ids: Vec<(Option<std::time::SystemTime>, String)> = all
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|e| {
                    let p = e.path();
                    let id = (p.extension().is_some_and(|x| x == "jsonl"))
                        .then(|| p.file_stem().and_then(|s| s.to_str()).map(String::from))
                        .flatten()?;
                    let written = (last != usize::MAX)
                        .then(|| e.path().metadata().and_then(|m| m.modified()).ok())
                        .flatten();
                    Some((written, id))
                })
                .collect();
            let there: Vec<String> = ids.iter().map(|(_, id)| format!("{id}.jsonl")).collect();
            crate::read_once::only(&server.runs, &there.iter().map(String::as_str).collect());
            if last == usize::MAX {
                ids.sort();
            } else {
                ids.sort_by(|a, b| b.cmp(a));
            }
            if last == usize::MAX {
                let all = ids.iter().filter(|(_, id)| safe_id(id));
                let all = all.map(|(_, id)| format!("{}/{id}.jsonl", server.runs));
                crate::read_once::ahead(&all.collect::<Vec<_>>());
            }
            let mut list = vec![];
            for (_, id) in ids {
                if list.len() == last {
                    break;
                }
                let path = match readable(server, &id, &req) {
                    Ok(path) => path,
                    Err((503, m)) => return respond(&stream, 503, &json!({"error": m})),
                    Err(_) => continue,
                };
                let Some(page) = crate::read_once::page(&path) else {
                    continue;
                };
                if wanted.is_some_and(|w| page.state != w)
                    || (tag.as_ref()).is_some_and(|t| !crate::marks::tagged(&page.marks(), t))
                {
                    continue;
                }
                let mut calls = Value::Null;
                if let Some(name) = &called {
                    let its: Vec<Value> = crate::trace::read(&path)
                        .map(|evs| crate::offered::calls(&evs))
                        .unwrap_or_default()
                        .iter()
                        .filter(|c| crate::offered::is_of(c, name))
                        .map(|c| c.json())
                        .collect();
                    if its.is_empty() {
                        continue;
                    }
                    calls = json!(its);
                }
                let newest = page.is_on(&server.program.plan);
                let calls = (!calls.is_null()).then_some(("calls", &calls));
                let line = page.line(&id, newest, calls);
                list.push((id, line));
            }
            // In the order they have without `last`.
            list.sort();
            let lines: Vec<String> = list.into_iter().map(|(_, line)| line).collect();
            let text = format!("{{\"runs\":[{}]}}", lines.join(","));
            respond_text(&stream, 200, "application/json", &text, &[])
        }
        // What waits for people: the questions that are open, and the items
        // of the queues people work.
        ("GET", ["worklist"]) => worklist(server, &stream, &req, false),
        // The first of it, and theirs from now on.
        ("POST", ["worklist", "next"]) => worklist(server, &stream, &req, true),
        ("GET" | "POST", ["worklist", "away"]) | ("POST", ["worklist", "back"]) => {
            let (status, body) = away(server, &req, segments[1] == "back");
            respond(&stream, status, &body)
        }
        (_, ["locks", ..]) => {
            let board =
                crate::board::FileBoard(std::path::Path::new(&server.runs).join("board.json"));
            let (status, body) = crate::keep_admin::locks_route(
                &server.program.file,
                &board,
                server.meet.as_ref(),
                &req.method,
                &segments,
                &req.body,
            );
            respond(&stream, status, &body)
        }
        (_, ["notes", ..] | ["carried", ..]) => {
            let board =
                crate::board::FileBoard(std::path::Path::new(&server.runs).join("board.json"));
            let whole = as_named(&segments);
            let segments: Vec<&str> = whole.iter().map(String::as_str).collect();
            // An item closed, and what they go on with.
            let of = |k: &str| req.body[k].as_str().unwrap_or("");
            let goes_on = match segments.as_slice() {
                ["carried", q, _, "close"] if !req.body["then"].is_null() => {
                    let done = crate::worklist::Finished::Item(q);
                    match crate::worklist::then(of("then"), of("as"), of("who"), &done) {
                        Ok(look) => Some(look),
                        Err(m) => return respond(&stream, 400, &json!({"error": m})),
                    }
                }
                _ => None,
            };
            let (status, mut body) = crate::keep_admin::route(
                &server.program.file,
                &board,
                Some(std::path::Path::new(&server.runs)),
                &req.method,
                &segments,
                &req.query,
                &req.body,
            );
            if let (Some(look), 200) = (goes_on, status) {
                body["next"] = goes_on_with(server, &req, &look, None);
            }
            respond(&stream, status, &body)
        }
        (_, ["accounts", ..]) if accounts::has(&server.program.file) => {
            let (status, body) = accounts::route(server, &req, &segments);
            respond(&stream, status, &body)
        }
        (_, ["once", ..]) => {
            let board =
                crate::board::FileBoard(std::path::Path::new(&server.runs).join("board.json"));
            let whole = as_named(&segments);
            let segments: Vec<&str> = whole.iter().map(String::as_str).collect();
            let (status, body) =
                crate::once::route(&server.program.file, &board, &req.method, &segments);
            respond(&stream, status, &body)
        }
        (_, ["memory", ..]) => {
            let board =
                crate::board::FileBoard(std::path::Path::new(&server.runs).join("board.json"));
            // Somebody is asked for, and forgotten, by the name they have: `ana%40shop.com`.
            let whole = as_named(&segments);
            let segments: Vec<&str> = whole.iter().map(String::as_str).collect();
            let (status, body) = crate::memory::route(
                &server.program.file,
                &board,
                std::path::Path::new(&server.runs),
                &req.method,
                &segments,
                "the server",
            );
            respond(&stream, status, &body)
        }
        (_, ["rules", ..]) => {
            let board =
                crate::board::FileBoard(std::path::Path::new(&server.runs).join("board.json"));
            let (status, body) = crate::autonomy::route(
                &server.program.file,
                &board,
                &req.method,
                &segments,
                &req.body,
            );
            respond(&stream, status, &body)
        }
        ("GET", ["team"]) => {
            let board = format!("{}/board.json", server.runs);
            match crate::team_status(&server.program, Some(&board), Some(&server.runs)) {
                Ok(s) => respond(&stream, 200, &s),
                Err(m) => respond(&stream, 404, &json!({"error": m})),
            }
        }
        ("GET", ["schedules"]) => {
            let (status, body) = schedules(server, &req.query);
            respond(&stream, status, &body)
        }
        // One moment of a schedule that begins no run, or does after all.
        ("POST", ["schedules", "skip"]) => {
            let (status, body) = skip(server, &req.body);
            respond(&stream, status, &body)
        }
        // What the tenant chose for the program's agents.
        ("GET", ["agents"]) => respond(
            &stream,
            200,
            &crate::choice::shown(file, std::path::Path::new(&server.runs)),
        ),
        ("PUT", ["agents"]) => {
            let chosen = match crate::choice::read(&req.body) {
                Ok(c) => c,
                Err(m) => return respond(&stream, 400, &json!({"error": m})),
            };
            let folder = std::path::Path::new(&server.runs);
            let same = crate::choice::given(folder).is_ok_and(|g| g == chosen);
            // One at a time, as the shifts are: two at once would write the
            // same file.
            let its = lock(&server.shifts);
            let kept = if same {
                Ok(())
            } else {
                crate::choice::keep(folder, &chosen)
            };
            drop(its);
            match kept {
                Ok(()) => respond(&stream, 200, &crate::choice::shown(file, folder)),
                Err(m) => respond(&stream, 500, &json!({"error": m})),
            }
        }
        // The hours the tenant set for the program's shifts.
        ("GET", ["shifts"]) => respond(&stream, 200, &shifts_json(server)),
        ("PUT", ["shifts"]) => {
            let own = match crate::shift::Shifts::read(&req.body) {
                Ok(own) => own,
                Err(m) => return respond(&stream, 400, &json!({"error": m})),
            };
            let kept = {
                let mut t = lock(&server.shifts);
                if t.set.own == own && t.unread.is_none() {
                    Ok(())
                } else {
                    let mut set = t.set.clone();
                    let now = chrono::Utc::now().timestamp_millis();
                    if req.body["again"] == json!(true) {
                        set.moved(own, file, &server.tenant, now, |run| has_begun(server, run));
                    } else {
                        set.own = own;
                    }
                    set.keep(std::path::Path::new(&server.runs), now).map(|_| {
                        t.set = set;
                        t.version += 1;
                        t.unread = None;
                    })
                }
            };
            match kept {
                Ok(()) => respond(&stream, 200, &shifts_json(server)),
                Err(m) => respond(&stream, 500, &json!({"error": m})),
            }
        }
        // The workflows that begin when work is ready in a queue: whether there
        // is some now, and whether runs that failed in a row hold it back.
        ("GET", ["listeners"]) => {
            let now = chrono::Utc::now().timestamp_millis().max(0) as u64;
            let board =
                crate::board::FileBoard(std::path::Path::new(&server.runs).join("board.json"));
            let ready: Vec<(String, String, String)> =
                crate::keep::ready_listeners(&server.program.file, &board, now);
            let mut list = vec![];
            for w in &server.program.file.workflows {
                for l in &w.body.ready_listens {
                    let begins =
                        |i: &Value| crate::keep::begins_for(&server.program.file, l, i, now);
                    let changed = |runs: &[String]| {
                        crate::keep::ready_changed(&board, &l.queue, now, runs, &begins)
                    };
                    let hold = ready_hold(std::path::Path::new(&server.runs), &w.name)
                        .filter(|h| now < h.until && changed(&h.runs) <= h.began);
                    list.push(json!({
                        "workflow": w.name, "queue": l.queue, "as": l.role, "ahead": l.ahead,
                        "ready": ready.iter().any(|(wf, _, q)| wf == &w.name && q == &l.queue),
                        "failed_in_a_row": hold.as_ref().map_or(0, |h| h.failed),
                        "held_until": hold.as_ref().map(|h| crate::keep::stamp(h.until)),
                        "held_until_ms": hold.as_ref().map(|h| h.until),
                        "why": hold.as_ref().map(|h| h.why.clone()),
                    }));
                }
            }
            // Those that begin when what is kept is so, or changes.
            let of = server.program.file.workflows.iter();
            let changes: Vec<Value> = of
                .flat_map(|w| w.body.when_listens.iter().map(move |l| (w, l)))
                .map(|(w, l)| {
                    json!({"workflow": w.name, "on": format!("{} {}", l.word(), l.src), "as": l.role})
                })
                .collect();
            respond(
                &stream,
                200,
                &json!({"listeners": list, "changes": changes}),
            )
        }
        // Over a transport: where it stands (`leash org --transport` reads who is up).
        ("GET", ["transport"]) => match &server.remote {
            None => respond(
                &stream,
                200,
                &json!({"transport": null, "note": "this member hands signals over in its own process"}),
            ),
            Some(r) => respond(
                &stream,
                200,
                &json!({
                    "transport": r.transport.describe(), "workspace": r.workspace,
                    "member": server.me, "version": transport::VERSION,
                    "published": r.records.published(), "taken": r.taken.load(Ordering::SeqCst),
                    "dead_letters": r.records.dead(),
                    "hears": heard(&server.program).into_iter().map(|(s, how)| json!({"signal": s, "how": how})).collect::<Vec<_>>(),
                }),
            ),
        },
        ("GET", ["workflows"]) => {
            let list: Vec<Value> = server
                .program
                .file
                .workflows
                .iter()
                .map(|w| {
                    let marks = &w.body.marks;
                    let mut said = json!({
                        "name": w.name, "label": w.body.label,
                        "inputs": w.params.iter().map(|p| json!({
                            "name": p.name, "type": crate::expr::type_name(&p.ty), "required": p.default.is_none(),
                        })).collect::<Vec<_>>(),
                        "output": crate::expr::type_name(&w.out_type),
                        "access": w.body.access.as_ref().map(|a| json!({"run": a.run, "watch": a.watch, "decide": a.decide})),
                    });
                    if let Some(v) = &marks.version {
                        said["version"] = json!(v);
                    }
                    if !marks.tags.is_empty() {
                        said["tags"] = json!(marks.tags);
                    }
                    if !marks.metadata.is_empty() {
                        said["metadata"] = Value::Object(marks.facts());
                    }
                    said
                })
                .collect();
            let mut all = json!({"plan": server.program.plan, "workflows": list, "roles": server.program.file.roles_written});
            let whole = crate::marks::program(&server.program.file);
            if !whole.is_null() {
                all["program"] = whole;
            }
            respond(&stream, 200, &all)
        }
        ("POST", ["runs"]) => start(server, &stream, &req),
        // The tenants: who is served, what each has, what each has used.
        ("GET", ["tenants"]) if server.tenant == "default" => {
            let mut ids = crate::tenant::ids(std::path::Path::new(&server.runs));
            ids.extend(crate::tenant::profile_ids(&server.program.file));
            ids.sort();
            ids.dedup();
            let list: Vec<Value> = ids.iter().map(|i| tenant_json(server, i)).collect();
            respond(&stream, 200, &json!({"tenants": list}))
        }
        // A tenant served from now on: its folder is made and its schedules
        // run, before it has begun anything. A profile a tool serves gives
        // no list of tenants to start from, so whoever hires says so.
        // `{"keys": {"NOOTICR_TOKEN": "..."}}` keeps the tenant's own keys in its
        // folder, for the sets that take a key per tenant (never shown back).
        ("PUT", ["tenants", id]) if server.tenant == "default" => {
            let keys = match &req.body {
                Value::Null => None,
                Value::Object(b) => match b.get("keys") {
                    None | Some(Value::Null) => None,
                    Some(Value::Object(k)) => Some(k.clone()),
                    Some(_) => {
                        return respond(
                            &stream,
                            400,
                            &json!({"error": "keys is an object: {\"NOOTICR_TOKEN\": \"...\"}"}),
                        )
                    }
                },
                _ => {
                    return respond(
                        &stream,
                        400,
                        &json!({"error": "the body is {\"keys\": {...}}, or nothing"}),
                    )
                }
            };
            match tenant_server(server, id, true) {
                Ok(t) => {
                    if let Some(k) = keys {
                        if let Err(m) = crate::tenant::set_keys(std::path::Path::new(&t.runs), &k) {
                            return respond(&stream, 400, &json!({"error": m}));
                        }
                        // What it was asked before its key came begins now.
                        begin_unbegun(&t);
                    }
                    respond(&stream, 200, &tenant_json(server, id))
                }
                Err((code, m)) => respond(&stream, code, &json!({"error": m})),
            }
        }
        ("GET", ["tenants", id]) if server.tenant == "default" => match crate::tenant::check(id) {
            Err(m) => respond(&stream, 400, &json!({"error": m})),
            Ok(()) => {
                let known = *id == "default"
                    || std::path::Path::new(&server.runs)
                        .join(crate::tenant::FOLDER)
                        .join(id)
                        .is_dir()
                    || crate::tenant::profile_ids(&server.program.file)
                        .iter()
                        .any(|p| p == id);
                if known {
                    respond(&stream, 200, &tenant_json(server, id))
                } else {
                    respond(&stream, 404, &json!({"error": format!("no tenant `{id}`")}))
                }
            }
        },
        // The tenant's tokens, given and taken back by the operator only.
        (m, ["tokens", ..]) if server.tenant != "default" => {
            if !own_ok(server, &req) {
                return respond(
                    &stream,
                    403,
                    &json!({"error": "tokens are given and taken back by the operator (`LEASH_TOKEN`)"}),
                );
            }
            tokens(server, &stream, &req, m, &segments[1..])
        }
        // Something happened outside: the application says so, and every
        // workflow that listens to that signal begins a run.
        ("POST", ["signals"]) => {
            let b = &req.body;
            let (Some(signal), by) = (b["signal"].as_str(), b["as"].as_str().unwrap_or("")) else {
                return respond(
                    &stream,
                    400,
                    &json!({"error": "the body must be {signal, value, as}"}),
                );
            };
            if !server.program.file.roles.iter().any(|r| r == by) {
                return respond(
                    &stream,
                    403,
                    &json!({"error": format!("role `{by}` is not one of this program's")}),
                );
            }
            // The sender's own name for the event: a retry of the same
            // webhook says the same id, in the body or as `Idempotency-Key`.
            let id = b["id"]
                .as_str()
                .or_else(|| req.headers.get("idempotency-key").map(String::as_str));
            let about = match About::said(b, crate::inbox::now_ms()) {
                Ok(about) => about,
                Err(m) => return respond(&stream, 400, &json!({"error": m})),
            };
            let (code, body) =
                post_signal(server, signal, &b["value"], by, id, about, &Value::Null);
            respond(&stream, code, &body)
        }
        // Those that are kept, and those taken back.
        ("GET", ["signals"]) | ("DELETE", ["signals", _] | ["signals", _, _]) => {
            let said = |k| query_value(&req.query, k).map(decoded);
            let (name, only) = (said("name"), said("where"));
            let path: Vec<String> = segments[1..].iter().map(|s| decoded(s)).collect();
            let which = crate::kept_signals::Which {
                name: path.first().or(name.as_ref()).map(String::as_str),
                id: path.get(1).map(String::as_str),
                only: only.as_deref(),
            };
            let (file, runs) = (&server.program.file, std::path::Path::new(&server.runs));
            let done = match req.method.as_str() {
                "GET" => crate::kept_signals::list(file, runs, &which),
                _ => crate::kept_signals::drop(file, runs, &which),
            };
            match done {
                Ok(v) => respond(&stream, 200, &v),
                Err(m) => respond(&stream, 400, &json!({"error": m})),
            }
        }
        // What the runs are following, and what the gathering listeners hold.
        ("GET", ["follows"]) => {
            let mut list = vec![];
            if let Ok(dir) = std::fs::read_dir(&server.runs) {
                let mut paths: Vec<_> = dir.flatten().map(|e| e.path()).collect();
                paths.sort();
                for path in paths {
                    if path.extension().is_none_or(|x| x != "jsonl") {
                        continue;
                    }
                    let Ok(text) = crate::journal::text(&path) else {
                        continue;
                    };
                    if !text.contains("\"follow.started\"") {
                        continue;
                    }
                    if let Ok(s) = crate::status(&path.to_string_lossy()) {
                        for f in s["follows"].as_array().into_iter().flatten() {
                            let mut f = f.clone();
                            f["run"] = json!(path.file_stem().and_then(|s| s.to_str()));
                            list.push(f);
                        }
                    }
                }
            }
            respond(
                &stream,
                200,
                &json!({"follows": list,
                        "gathering": crate::events::held(&server.program, std::path::Path::new(&server.runs), crate::inbox::now_ms())}),
            )
        }
        ("GET", ["runs", id]) => match readable(server, id, &req) {
            Ok(path) => match match query_value(&req.query, "values") {
                Some("yes" | "true") => crate::status_with_values(&path),
                _ => crate::status(&path),
            } {
                Ok(mut s) => {
                    // The name it is listed by, whichever of its two it was asked
                    // for by: an application told its own id back took the two for
                    // two runs.
                    let listed = std::path::Path::new(&path)
                        .file_stem()
                        .map(|n| n.to_string_lossy().to_string());
                    s["id"] = json!(listed.as_deref().unwrap_or(id));
                    // On which version it is: the newest, or an earlier one
                    // it finishes on unless a person moves it.
                    s["newest"] = json!(s["plan"] == server.program.plan);
                    s["newest_plan"] = json!(server.program.plan);
                    // Left where it is, as nothing could be written.
                    if let Some(why) = listed.and_then(|id| server.held_up.why(&id)) {
                        s["held_up"] = json!(why);
                    }
                    accounts::links(server, &mut s);
                    respond(&stream, 200, &s)
                }
                Err(m) => respond(&stream, 404, &json!({"error": m})),
            },
            Err((code, m)) => respond(&stream, code, &json!({"error": m})),
        },
        ("GET", ["versions"]) => {
            let rows: Vec<Value> = crate::versions::list(
                std::path::Path::new(&server.runs),
                Some(&server.program.plan),
            )
            .iter()
            .map(|r| r.json())
            .collect();
            respond(
                &stream,
                200,
                &json!({"newest": server.program.plan, "versions": rows}),
            )
        }
        // A run moved to the newest version, when the compiler can show it
        // can go on there. `dry_run: true` only says whether it can.
        ("POST", ["runs", id, "migrate"]) => {
            let Some(path) = journal_path(server, id) else {
                return respond(&stream, 404, &json!({"error": "no such run"}));
            };
            let by = req.body["as"].as_str().unwrap_or("");
            if by.is_empty() {
                return respond(
                    &stream,
                    400,
                    &json!({"error": "say who moves the run: {\"as\": role}"}),
                );
            }
            let dry = req.body["dry_run"] == true;
            let held = || lock(&server.active).contains(*id).then_some(());
            if crate::journal::still(&path, held).is_some() {
                return respond(
                    &stream,
                    409,
                    &json!({"error": "the run is being played right now: move it when it waits"}),
                );
            }
            match crate::migrate::migrate_by(&server.program, &path, by, dry) {
                Ok(summary) => {
                    if !dry {
                        spawn_run(server, id.to_string(), None);
                    }
                    respond(
                        &stream,
                        200,
                        &json!({"id": id, "moved": !dry, "plan": server.program.plan, "summary": summary}),
                    )
                }
                Err(problems) => {
                    let code = if problems.iter().any(|p| p.contains("may not")) {
                        403
                    } else {
                        409
                    };
                    respond(
                        &stream,
                        code,
                        &json!({"error": "this run cannot be carried over to the newest version", "problems": problems}),
                    )
                }
            }
        }
        ("GET", ["runs", id, "events"]) => match readable(server, id, &req) {
            Ok(path) => {
                // A reader that lost its line goes on from the last event it
                // had: `Last-Event-ID` (or `?after=N`).
                let after = req
                    .headers
                    .get("last-event-id")
                    .map(String::as_str)
                    .or(query_value(&req.query, "after"))
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                // A feed opened with a tenant's token closes once the token
                // is taken back: looked at again every second.
                let held = req.granted.clone().zip(req.token.clone());
                let access = server.tenants.access.clone();
                let still = move || {
                    held.as_ref().is_none_or(|(t, token)| {
                        crate::access::tenant_of(&access, token).as_deref() == Some(t.as_str())
                    })
                };
                events(&stream, &path, after, &still)
            }
            Err((code, m)) => respond(&stream, code, &json!({"error": m})),
        },
        ("POST", ["runs", id, "answers"]) => {
            let Some(path) = journal_path(server, id) else {
                return respond(&stream, 404, &json!({"error": "no such run"}));
            };
            let b = &req.body;
            let (ask, answer, role) = (
                b["ask"].as_str().unwrap_or(""),
                b["answer"].as_str().unwrap_or(""),
                b["as"].as_str().unwrap_or(""),
            );
            if let Some(lacks) = ["ask", "answer"].iter().find(|k| !b[**k].is_string()) {
                return respond(
                    &stream,
                    400,
                    &json!({"error": format!("this says no `{lacks}`: an answer is {{\"ask\": \"1.2\", \"answer\": \"approve\", \"value\": ..., \"as\": \"owner\"}}, the question by its `id` and one of its `choices`")}),
                );
            }
            let file = &server.program.file;
            if let Err(m) = crate::staff::says(file, role, b["who"].as_str().unwrap_or("")) {
                return respond(&stream, 403, &json!({"error": m}));
            }
            // An answer nothing can act on is not taken: written down and said to be
            // recorded, it left its giver waiting for what would never be done.
            if let Some(why) = crate::versions::stuck(&server.program, &path) {
                return respond(
                    &stream,
                    410,
                    &json!({"error": format!("this run can no longer go on, so the answer was not taken: {why}")}),
                );
            }
            // What is done with a question besides answering it.
            if crate::people::HANDS.contains(&answer) {
                let me = crate::people::Person::new(role, b["who"].as_str());
                let with = crate::people::Doing {
                    to: b["to"].as_str(),
                    note: b["note"].as_str(),
                    value: b.get("value"),
                    at: None,
                    fresh: b["fresh"] == true,
                    file: Some(file),
                };
                return match crate::hand(&path, ask, answer, &me, &with) {
                    Ok(()) => respond(&stream, 200, &json!({"recorded": true})),
                    Err(m) => respond(&stream, 400, &json!({"error": m})),
                };
            }
            // `then`: what they go on with, looked up while the question is
            // still open.
            let goes_on = match b["then"].as_str() {
                None if b["then"].is_null() => None,
                how => {
                    let (how, who) = (how.unwrap_or("?"), b["who"].as_str().unwrap_or(""));
                    match crate::worklist::after_answer(how, role, who, id, &path, ask) {
                        Ok(look) => Some(look),
                        Err(m) => return respond(&stream, 400, &json!({"error": m})),
                    }
                }
            };
            let value = given_with(b, answer);
            // Which asking of the question this answers (`n`, as the run's status lists it):
            // a loop asks one question again, and an answer late for its asking must never
            // answer the next one.
            if let Some(n) = b["n"].as_u64() {
                if let Some((code, body)) = asking_mismatch(
                    &path,
                    ask,
                    n,
                    answer,
                    &json!(given_with(b, answer)),
                    &b["edits"],
                    (role, b["who"].as_str()),
                ) {
                    return respond(&stream, code, &body);
                }
            }
            let (said, this_run) = (&b["always"], b["always"] == "run");
            if !said.is_null() && !said.is_boolean() && !this_run {
                return respond(
                    &stream,
                    400,
                    &json!({"error": "`always` is `true` (from now on, in every run) or `\"run\"` (for the rest of this one)"}),
                );
            }
            let always = this_run || said == true;
            let done = if always && !b["edits"].is_null() {
                Err("`edits` changes this one call, and `always` speaks of calls like it: give one or the other".into())
            } else if always {
                let board =
                    crate::board::FileBoard(std::path::Path::new(&server.runs).join("board.json"));
                crate::autonomy::answer_always_as(
                    &server.program.file,
                    &board,
                    &path,
                    ask,
                    answer,
                    b["when"].as_str(),
                    role,
                    this_run,
                    b["who"].as_str(),
                    value.as_ref().and_then(Value::as_str),
                )
                .map(|_| ())
            } else if !b["edits"].is_null() {
                // The call let through with some of its inputs changed.
                crate::answer_edited(
                    &server.program,
                    &path,
                    ask,
                    answer,
                    &b["edits"],
                    role,
                    b["who"].as_str(),
                )
            } else {
                let who = b["who"].as_str();
                crate::answer_to(
                    &server.program,
                    &path,
                    ask,
                    answer,
                    value.clone(),
                    role,
                    who,
                )
            };
            match done {
                Ok(()) => {
                    go_ahead(server, id);
                    spawn_run(server, id.to_string(), None);
                    let mut said = json!({"recorded": true});
                    if let Some(look) = goes_on {
                        said["next"] = goes_on_with(server, &req, &look, Some(&path));
                    }
                    respond(&stream, 200, &said)
                }
                // The same answer sent again (a retry after a lost response):
                // it is recorded already, and that is what is said. Another
                // answer to a question already answered is a conflict.
                Err(m) => match answered_before(&path, ask) {
                    Some(Before {
                        answer: a,
                        value: v,
                        edits: e,
                        by,
                    }) if a == answer
                        && e == b["edits"]
                        && same_person(&by, role, b["who"].as_str())
                        && match always {
                            // What it set is kept beside its words.
                            true => v[0]["always"] == *said && v[0]["reason"] == json!(value),
                            false => v.contains(&json!(value)),
                        } =>
                    {
                        respond(&stream, 200, &json!({"recorded": true, "again": true}))
                    }
                    Some(b) => respond(
                        &stream,
                        409,
                        &json!({"error": format!(
                            "question `{ask}` was already answered `{}` by {}",
                            b.answer,
                            crate::people::Person::of(&b.by).said()
                        )}),
                    ),
                    None => respond(&stream, 400, &json!({"error": m})),
                },
            }
        }
        (_, ["pause" | "resume"]) => brake(
            &stream,
            &req,
            std::slice::from_ref(server),
            std::path::Path::new(&server.runs),
        ),
        ("POST", ["runs", id, word @ ("pause" | "resume")]) => {
            let Some(path) = journal_path(server, id) else {
                return respond(&stream, 404, &json!({"error": "no such run"}));
            };
            let role = req.body["as"].as_str().unwrap_or("");
            let done = if *word == "pause" {
                let reason = req.body["reason"].as_str().unwrap_or("");
                crate::pause_run(&server.program, &path, role, reason)
            } else {
                crate::resume_run(&server.program, &path, role)
            };
            match done {
                Ok(mut s) => {
                    if let_go(&path) {
                        spawn_run(server, id.to_string(), None);
                    }
                    s["id"] = json!(id);
                    respond(&stream, 200, &s)
                }
                Err(m) => respond(&stream, refusal_code(&m), &json!({"error": m})),
            }
        }
        // The points one can go back to, and a new run from one of them.
        ("GET", ["runs", id, "history"]) => match readable(server, id, &req) {
            Ok(path) => match crate::travel::history(&path) {
                Ok(points) => {
                    let points: Vec<Value> = points.iter().map(|p| p.json()).collect();
                    respond(&stream, 200, &json!({"id": id, "points": points}))
                }
                Err(m) => respond(&stream, 404, &json!({"error": m})),
            },
            Err((code, m)) => respond(&stream, code, &json!({"error": m})),
        },
        ("POST", ["runs", id, "fork"]) => {
            let Some(path) = journal_path(server, id) else {
                return respond(&stream, 404, &json!({"error": "no such run"}));
            };
            match forked(server, id, &path, &req.body) {
                Ok(v) => respond(&stream, 201, &v),
                Err((code, m)) => respond(&stream, code, &json!({"error": m})),
            }
        }
        // Something said to the agents at work in it.
        ("POST", ["runs", id, "tell"]) => {
            let Some(path) = journal_path(server, id) else {
                return respond(&stream, 404, &json!({"error": "no such run"}));
            };
            let b = &req.body;
            let Some(text) = b["text"].as_str() else {
                return respond(
                    &stream,
                    400,
                    &json!({"error": "the body must be {text, as, step?, who?}"}),
                );
            };
            let role = b["as"].as_str().unwrap_or("");
            let who = b["who"].as_str();
            match crate::tell(&server.program, &path, role, who, b["step"].as_str(), text) {
                Ok(mut s) => {
                    s["id"] = json!(id);
                    respond(&stream, 200, &s)
                }
                Err(m) => respond(&stream, refusal_code(&m), &json!({"error": m})),
            }
        }
        // Every run of one workflow that has not ended.
        ("POST", ["runs", "cancel"]) => {
            let b = &req.body;
            let name = b["workflow"].as_str().unwrap_or("");
            let Some(w) = server.program.file.workflow(name) else {
                return respond(
                    &stream,
                    400,
                    &json!({"error": "`workflow` says which: every run of it that has not ended is stopped. One run is stopped at /runs/{id}/cancel"}),
                );
            };
            let role = b["as"].as_str().unwrap_or("");
            let reason = b["reason"].as_str().unwrap_or("");
            let (code, said) = cancel_every(server, &w.name, role, reason, b["spawned"] == true);
            respond(&stream, code, &said)
        }
        // Told to stop: by whoever began the run, runs its workflow or
        // decides in it. `DELETE /runs/{id}?as=role` says the same.
        ("POST", ["runs", id, "cancel"]) | ("DELETE", ["runs", id]) => {
            let Some(path) = journal_path(server, id) else {
                return respond(&stream, 404, &json!({"error": "no such run"}));
            };
            let b = &req.body;
            let role = b["as"]
                .as_str()
                .or(query_value(&req.query, "as"))
                .unwrap_or("");
            let reason = match b["reason"].as_str() {
                Some(r) => r.to_string(),
                None => decoded(query_value(&req.query, "reason").unwrap_or("")),
            };
            let with_spawned =
                b["spawned"] == true || query_value(&req.query, "spawned") == Some("true");
            match cancel_run(server, id, &path, role, &reason, with_spawned) {
                Ok((mut s, also)) => {
                    s["id"] = json!(id);
                    if with_spawned {
                        s["spawned"] = json!(also);
                    }
                    let code = if s["state"] == "cancelled" { 200 } else { 202 };
                    respond(&stream, code, &s)
                }
                Err(m) => respond(&stream, refusal_code(&m), &json!({"error": m})),
            }
        }
        ("GET", ["view"]) => respond(
            &stream,
            404,
            &json!({"error": "no page here: `leash serve --view yes` serves one, to look at the runs in a browser"}),
        ),
        _ => respond(&stream, 404, &json!({"error": "no such route"})),
    }
}

/// A signal that came from outside, told to one program: kept before anything
/// else is done, the runs that wait for it played now, and one that cannot be
/// played yet takes it when it is (the sweep looks too); each workflow that
/// listens begins a run.
///
/// `about` is what it says beside its value. `through` is what brought it,
/// kept with what began the run: the webhook and the event, when it was
/// another service.
fn post_signal(
    server: &Arc<Server>,
    signal: &str,
    value: &Value,
    by: &str,
    id: Option<&str>,
    about: crate::inbox::About,
    through: &Value,
) -> (u16, Value) {
    match crate::receive_signal_with(
        &server.program,
        std::path::Path::new(&server.runs),
        signal,
        value,
        by,
        id,
        about,
    ) {
        Err(m) => (asked_code(&m), json!({"error": m})),
        // The one workflow it was for cannot take it.
        Ok(received) if received.nobody() && !received.refused.is_empty() => {
            let (w, why) = &received.refused[0];
            (
                asked_code(why),
                json!({"error": format!("`{w}` does not begin: {why}")}),
            )
        }
        Ok(received) => {
            let mut woke = vec![];
            for path in &received.waiting {
                if let Some(run) = path.file_stem().and_then(|s| s.to_str()) {
                    spawn_run(server, run.to_string(), None);
                    woke.push(run.to_string());
                }
            }
            let mut begun = vec![];
            for r in &received.begun {
                let mut origin = r.origin.clone();
                for (k, v) in through.as_object().into_iter().flatten() {
                    origin[k.as_str()] = v.clone();
                }
                if let Err(m) = begin(
                    server,
                    &r.id,
                    &r.workflow,
                    r.inputs.clone(),
                    json!({}),
                    &r.role,
                    origin,
                ) {
                    return (begin_code(&m), json!({"error": m, "begun": begun}));
                }
                begun.push(json!({"workflow": r.workflow, "id": r.id}));
            }
            let mut said = json!({"signal": signal, "id": received.signal.id, "at": crate::keep::stamp(received.signal.at),
                        "duplicate": received.duplicate, "begun": begun, "woke": woke,
                        "skipped": received.skipped, "gathered": received.gathered, "urgent": received.urgent});
            if received.expired {
                said["expired"] = json!(true);
            }
            if !received.lives.is_empty() {
                let of = |(w, run): &(String, String)| json!({"workflow": w, "id": run});
                said["lives"] = received.lives.iter().map(of).collect();
            }
            if !received.refused.is_empty() {
                let of = |(w, why): &(String, String)| json!({"workflow": w, "why": why});
                said["refused"] = received.refused.iter().map(of).collect();
            }
            (if received.duplicate { 200 } else { 201 }, said)
        }
    }
}

/// What the calls at a `webhook` are signed with: the key in use, and the one
/// it replaces (`<KEY>_PREVIOUS`) while the service is moved to the new one.
/// A tenant's are its own, those kept in its folder first.
fn hook_keys(
    hook: &crate::ast::Webhook,
    folder: Option<&std::path::Path>,
    tenant: &str,
) -> Result<Vec<String>, String> {
    let mut its = vec![];
    for name in [hook.key.clone(), format!("{}_PREVIOUS", hook.key)] {
        let key = if tenant == "default" {
            std::env::var(&name).ok()
        } else {
            crate::tenant::key(folder, tenant, &name)
        };
        let Some(key) = key.filter(|k| !k.trim().is_empty()) else {
            continue;
        };
        webhook::key_ok(&hook.from, &key).map_err(|m| format!("`{name}`: {m}"))?;
        its.push(key);
    }
    Ok(its)
}

/// A call of another service at a `webhook`: held to its signature, read, and
/// said as a signal to this program and to the members of its workspace that
/// hear it. It is answered at once, before any run it begins has done
/// anything: a service waits a few seconds, then sends the call again.
/// Whoever sends CloudEvents may ask first whether it may (`OPTIONS`), and
/// may send several in one call.
fn called(
    server: &Arc<Server>,
    stream: &Conn,
    req: &Request,
    hook: &crate::ast::Webhook,
) -> std::io::Result<()> {
    let keys = match server.hooks.get(&hook.path) {
        Some(keys) => keys.clone(),
        None => match hook_keys(
            hook,
            Some(std::path::Path::new(&server.runs)),
            &server.tenant,
        ) {
            Ok(keys) => keys,
            Err(m) => {
                eprintln!(
                    "leash: webhook \"{}\" of tenant {}: {m}",
                    hook.path, server.tenant
                );
                vec![]
            }
        },
    };
    // A tenant with no key of its own has no door here.
    if keys.is_empty() {
        return respond(stream, 404, &json!({"error": "no such endpoint"}));
    }
    // A service that looks whether the address is ours, before it sends
    // anything there.
    if let ("GET", Some(var)) = (req.method.as_str(), &hook.verify) {
        let word = std::env::var(var).unwrap_or_default();
        return match webhook::proof(word.trim(), &req.query) {
            Some(Ok(text)) => respond_text(stream, 200, "text/plain; charset=utf-8", &text, &[]),
            Some(Err(m)) => respond(stream, 403, &json!({"error": m})),
            None => respond(
                stream,
                400,
                &json!({"error": "a GET here asks for the proof of the address: `?hub.mode=subscribe&hub.verify_token=...&hub.challenge=...`"}),
            ),
        };
    }
    let of_events = hook.from == webhook::EVENTS;
    if let (true, "OPTIONS", Some(who)) = (
        of_events,
        req.method.as_str(),
        req.headers.get("webhook-request-origin"),
    ) {
        // Yes to whoever asks: what is sent then is held to the key.
        let mut more = vec![("webhook-allowed-origin", who.trim().to_string())];
        if req.headers.contains_key("webhook-request-rate") {
            more.push(("webhook-allowed-rate", "*".into()));
        }
        more.push(("allow", "POST".into()));
        return respond_with(stream, 200, &json!({"webhook": hook.path}), &more);
    }
    if req.method != "POST" {
        return respond_with(
            stream,
            405,
            &json!({"error": "a webhook is called with a POST"}),
            &[("allow", "POST".into())],
        );
    }
    let now = (crate::inbox::now_ms() / 1000) as i64;
    let mut headers = std::borrow::Cow::Borrowed(&req.headers);
    if of_events && !req.headers.contains_key("authorization") {
        let all = endpoint::fields(&req.query);
        let token = all.into_iter().find(|(k, _)| k == "access_token");
        if let Some((_, t)) = token {
            let its = headers.to_mut();
            its.insert("authorization".into(), format!("Bearer {t}"));
        }
    }
    if let Err(m) = webhook::verify(hook, &keys, &headers, &req.raw, now) {
        return respond(stream, 401, &json!({"error": m}));
    }
    let events = match webhook::events(hook, &headers, &req.raw) {
        Ok(all) => all,
        Err(m) => return respond(stream, 400, &json!({"error": m})),
    };
    if let [one] = events.as_slice() {
        if let Some(text) = webhook::challenge(hook, one) {
            return respond_text(stream, 200, "text/plain; charset=utf-8", text, &[]);
        }
        let (code, body) = hears(server, hook, one);
        // What a command answers in Slack is shown to whoever typed it.
        if hook.from == "slack" && code == 200 && body["heard"] != false {
            return respond_text(stream, 200, "text/plain; charset=utf-8", "", &[]);
        }
        return respond(stream, code, &body);
    }
    // Several at once: each is taken, and where one is not, the call is to be
    // sent again. Those that were taken are known by their ids then.
    let all: Vec<(u16, Value)> = events.iter().map(|e| hears(server, hook, e)).collect();
    let code = all.iter().map(|(c, _)| *c).max().unwrap_or(200);
    let said: Vec<Value> = all.into_iter().map(|(_, b)| b).collect();
    respond(stream, code, &json!({ "events": said }))
}

/// One event of a call at a webhook, said as the signal its line says.
fn hears(server: &Arc<Server>, hook: &crate::ast::Webhook, event: &webhook::Event) -> (u16, Value) {
    let file = &server.program.file;
    let now = crate::inbox::now_ms();
    let (line, told) = match webhook::outcome(file, hook, event, now) {
        Ok(webhook::Outcome::Says(line, told)) => (line, told),
        Ok(webhook::Outcome::Unheard) => {
            return (200, json!({"event": event.name, "heard": false}))
        }
        Err(m) => {
            // The program's to mend, so it is said here too and not only to
            // the service.
            // (What a broker brought, the listener writes down.)
            if hook.heard.is_none() {
                eprintln!("leash: webhook \"{}\": {m}", hook.path);
            }
            return (422, json!({"error": m}));
        }
    };
    let id = told
        .id
        .unwrap_or_else(|| crate::inbox::fresh_id(&line.signal));
    let through = match &hook.heard {
        None => json!({"webhook": hook.path, "event": event.name}),
        Some(h) => json!({"events": h.block, "event": event.name}),
    };
    let sig = Signal::told(&line.signal, &told.value, &id, now, &told.about);
    if let Err(m) = say_to_others(server, &sig, &through) {
        return (503, json!({"error": m}));
    }
    let (code, body) = post_signal(
        server,
        &line.signal,
        &sig.value,
        &hook.role,
        Some(&id),
        sig.about,
        &through,
    );
    if code >= 400 {
        if hook.heard.is_none() {
            eprintln!(
                "leash: webhook \"{}\": {}",
                hook.path,
                body["error"].as_str().unwrap_or("")
            );
        }
        return (code, body);
    }
    (200, body)
}

/// A signal another service said to this member, passed on to the others of
/// its workspace that hear it, under the same id.
fn say_to_others(server: &Arc<Server>, sig: &Signal, through: &Value) -> Result<(), String> {
    let from = through["webhook"].as_str().unwrap_or("");
    let step = through["event"].as_str().unwrap_or("");
    let (signal, id) = (sig.name.as_str(), sig.id.as_str());
    if let Some(r) = &server.remote {
        if !for_others(&server.program, signal) {
            return Ok(());
        }
        let env = transport::Envelope {
            id: id.to_string(),
            signal: signal.to_string(),
            value: sig.value.clone(),
            at: sig.at,
            member: server.me.clone(),
            run: format!("webhook {from}"),
            step: step.to_string(),
            about: sig.about.clone(),
        };
        // Two tenants may be sent the same delivery: the log's own dedup is
        // not to take one for the other.
        let once = match server.tenant.as_str() {
            "default" => id.to_string(),
            t => format!("{t}~{id}"),
        };
        return r.transport.publish(
            &transport::subject_for(&r.workspace, &server.tenant, signal),
            &once,
            &env.to_bytes(),
        );
    }
    for (name, other) in server.peers.get().into_iter().flatten() {
        if *name == server.me || !other.hears.contains(signal) {
            continue;
        }
        let other = &tenant_server(other, &server.tenant, true)
            .map_err(|(_, m)| format!("member `{name}`: {m}"))?;
        deliver(other, &server.me, sig, &format!("webhook {from}"), step)?;
    }
    Ok(())
}

/// The answer to give an answer that names the `n`th asking of `ask`, when that asking is not
/// the one waiting: the same answer again to an asking already answered so (200, `again`),
/// another answer to it (409), or an asking that is not open (409). `None` when the `n`th
/// asking is the one waiting, and the answer goes on to be recorded.
fn asking_mismatch(
    journal: &str,
    ask: &str,
    n: u64,
    answer: &str,
    value: &Value,
    edits: &Value,
    (role, who): (&str, Option<&str>),
) -> Option<(u16, Value)> {
    if open_asking(journal, ask)? == Some(n) {
        return None;
    }
    let text = crate::journal::text(journal).ok()?;
    let given = text
        .lines()
        .filter(|l| l.contains("\"ask.answered\""))
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|e| e["kind"] == "ask.answered" && e["data"]["id"] == ask)
        .nth(n as usize);
    Some(match given {
        Some(e)
            if e["data"]["answer"] == answer
                && its_values(&e["data"]).contains(value)
                && e["data"]["edits"] == *edits
                && same_person(&e["data"], role, who) =>
        {
            (200, json!({"recorded": true, "again": true}))
        }
        Some(e) => (
            409,
            json!({"error": format!("asking {n} of `{ask}` was already answered `{}`", e["data"]["answer"].as_str().unwrap_or(""))}),
        ),
        None => (
            409,
            json!({"error": format!("asking {n} of `{ask}` is not waiting")}),
        ),
    })
}

/// What an answer on record says, and what was given of it where the rest is
/// the question's own draft: either, sent again, is the same answer.
fn its_values(answered: &Value) -> Vec<Value> {
    let given = answered.get("given");
    std::iter::once(&answered["value"])
        .chain(given)
        .cloned()
        .collect()
}

/// Which asking of this question waits for an answer now, if one does. None
/// where the journal cannot be read.
fn open_asking(journal: &str, ask: &str) -> Option<Option<u64>> {
    let open = crate::pending(journal).ok()?;
    let its = open.iter().find(|p| p["data"]["id"] == ask);
    Some(its.map(|p| p["data"]["n"].as_u64().unwrap_or(0)))
}

/// The last answer recorded to a question no longer open.
struct Before {
    answer: String,
    value: Vec<Value>,
    edits: Value,
    /// `{"by": role, "who": name}`.
    by: Value,
}

/// Whether an answer on record is of this person: the same sent again, and
/// not that of another who said the same.
fn same_person(on_record: &Value, role: &str, who: Option<&str>) -> bool {
    let first = crate::people::Person::of(on_record);
    let me = crate::people::Person::new(role, who);
    first.role == me.role && crate::people::one_name(first.who, me.who)
}

fn answered_before(journal: &str, ask: &str) -> Option<Before> {
    if ask.is_empty() || open_asking(journal, ask)?.is_some() {
        return None;
    }
    let text = crate::journal::text(journal).ok()?;
    text.lines()
        .filter(|l| l.contains("\"ask.answered\""))
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .rfind(|e| e["kind"] == "ask.answered" && e["data"]["id"] == ask)
        .map(|e| Before {
            answer: e["data"]["answer"].as_str().unwrap_or("").to_string(),
            value: its_values(&e["data"]),
            edits: e["data"]["edits"].clone(),
            by: json!({"by": e["data"]["by"], "who": e["data"]["who"]}),
        })
}

/// What a refusal to stop a run is, as a status: not allowed, too late, or
/// not understood.
fn refusal_code(why: &str) -> u16 {
    let may_not = [
        "may not stop",
        "may not pause",
        "may not speak",
        "may not go back",
    ];
    let not_now = [
        "already ended",
        "at work in this run",
        "being played right now",
    ];
    if may_not.iter().any(|m| why.contains(m)) {
        403
    } else if not_now.iter().any(|m| why.contains(m)) {
        409
    } else {
        400
    }
}

/// The names in a path, as they are: `/notes/account(%22ana%22)`, `/memory/customer/ana%40shop.com`.
/// A `+` in a path is a `+`.
fn as_named(segments: &[&str]) -> Vec<String> {
    segments
        .iter()
        .map(|s| decoded(&s.replace('+', "%2B")))
        .collect()
}

/// `no%20longer+needed` as it was written.
pub(crate) fn decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(b) => {
                        out.push(b);
                        i += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// Tells a run of this server to stop and sees that it is wound up: its
/// player hears the word before its next step, and a run nobody plays (it
/// waits on a person) is played now, only to be wound up. With `spawned`,
/// the runs it began with `spawn` are told too, and theirs. Returns the
/// run's status, and the ids of the others that were told.
fn cancel_run(
    server: &Arc<Server>,
    id: &str,
    path: &str,
    role: &str,
    reason: &str,
    with_spawned: bool,
) -> Result<(Value, Vec<String>), String> {
    crate::cancel(&server.program, path, role, reason)?;
    spawn_run(server, id.to_string(), None);
    let mut also = vec![];
    if with_spawned {
        let mut at = vec![path.to_string()];
        while let Some(parent) = at.pop() {
            for child in crate::spawned(&parent).unwrap_or_default() {
                let Some(p) = journal_path(server, &child) else {
                    continue;
                };
                if also.contains(&child) {
                    continue;
                }
                // One that has ended has ended: nothing to tell it.
                if crate::cancel(&server.program, &p, role, reason).is_ok() {
                    spawn_run(server, child.clone(), None);
                    also.push(child);
                }
                at.push(p);
            }
        }
    }
    // A run that only waited is wound up in a moment: say so when it is.
    let until = std::time::Instant::now() + Duration::from_millis(1500);
    loop {
        let s = crate::status(path)?;
        if s["cancelling"] != true || std::time::Instant::now() >= until {
            return Ok((s, also));
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Tells every run of a workflow that has not ended to stop, each as
/// `cancel_run` does, and all at once: which are wound up, which are being
/// played and stop before their next step, and which this role may not stop.
fn cancel_every(
    server: &Arc<Server>,
    workflow: &str,
    role: &str,
    reason: &str,
    with_spawned: bool,
) -> (u16, Value) {
    let runs = crate::runs::under_way(std::path::Path::new(&server.runs), workflow);
    let mut told: Vec<(String, String)> = vec![];
    let mut refused = vec![];
    let mut at: Vec<String> = runs.iter().map(|p| p.to_string_lossy().into()).collect();
    at.reverse();
    let id_of = |path: &str| {
        let stem = std::path::Path::new(path).file_stem();
        stem.map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default()
    };
    let mut seen: HashSet<String> = HashSet::new();
    while let Some(path) = at.pop() {
        let id = id_of(&path);
        if !seen.insert(id.clone()) {
            continue;
        }
        if with_spawned {
            let begun = crate::spawned(&path).unwrap_or_default();
            at.extend(begun.iter().filter_map(|c| journal_path(server, c)));
        }
        match crate::cancel(&server.program, &path, role, reason) {
            Ok(_) => {
                spawn_run(server, id.clone(), None);
                told.push((id, path));
            }
            // It ended as it was looked at: nothing to stop.
            Err(m) if m.contains("already ended") => {}
            Err(m) => refused.push(json!({"id": id, "error": m})),
        }
    }
    let until = std::time::Instant::now() + Duration::from_millis(1500);
    let going = |told: &[(String, String)]| -> Vec<String> {
        let on = told.iter().filter(|(_, p)| crate::cancelling(p));
        on.map(|(id, _)| id.clone()).collect()
    };
    let mut left = going(&told);
    while !left.is_empty() && std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(25));
        left = going(&told);
    }
    let done: Vec<&String> = told.iter().map(|(id, _)| id).collect();
    let done: Vec<&&String> = done.iter().filter(|id| !left.contains(id)).collect();
    let code = match (told.is_empty(), refused.first()) {
        (true, Some(r)) => refusal_code(r["error"].as_str().unwrap_or("")),
        _ if left.is_empty() => 200,
        _ => 202,
    };
    let mut said = json!({"workflow": workflow, "cancelled": done, "cancelling": left});
    if !refused.is_empty() {
        if told.is_empty() {
            said["error"] = refused[0]["error"].clone();
        }
        said["refused"] = json!(refused);
    }
    (code, said)
}

/// Whether a run stands still at a pause that has been lifted.
fn let_go(path: &str) -> bool {
    crate::pause::ever(path)
        && crate::status(path).is_ok_and(|s| s["state"] == "paused" && s["paused"].is_null())
}

/// Plays the runs that a pause held and holds no more: those of this server,
/// and of its tenants when it is the program's own.
fn go_on(server: &Arc<Server>) {
    let watched: Vec<String> = lock(&server.watch).iter().cloned().collect();
    for id in watched {
        if let_go(&format!("{}/{id}.jsonl", server.runs)) {
            spawn_run(server, id, None);
        }
    }
    if server.tenant == "default" {
        let tenants: Vec<Arc<Server>> = lock(&server.tenants.map).values().cloned().collect();
        tenants
            .iter()
            .filter(|t| t.tenant != "default")
            .for_each(go_on);
    }
}

/// `/pause` and `/resume`: every run of the program, or of one workflow, or of
/// the whole workspace (`over`: its members, and the folder theirs are in).
fn brake(
    stream: &Conn,
    req: &Request,
    of: &[Arc<Server>],
    runs: &std::path::Path,
) -> std::io::Result<()> {
    let list = || match crate::pause::in_force(runs) {
        Ok(on) => (200, json!({ "paused": on })),
        Err(m) => (503, json!({ "error": m })),
    };
    let on = match (req.method.as_str(), req.path.trim_matches('/')) {
        ("GET", _) => {
            let (code, on) = list();
            return respond(stream, code, &on);
        }
        ("POST", p) => !p.ends_with("resume"),
        _ => return respond(stream, 405, &json!({"error": "use GET or POST"})),
    };
    let b = &req.body;
    let Some(role) = b["as"].as_str() else {
        return respond(
            stream,
            400,
            &json!({"error": "the body must be {as, reason, workflow}: `as` says who"}),
        );
    };
    // Of a workspace, one member may have the workflow: the others are asked
    // nothing of it.
    let workflow = b["workflow"].as_str();
    let has = |s: &&Arc<Server>| {
        workflow.is_none_or(|w| s.program.file.workflows.iter().any(|x| x.name == w))
    };
    let asked: Vec<&Arc<Server>> = of.iter().filter(has).collect();
    let mut what = Err(format!("no workflow `{}`", workflow.unwrap_or("")));
    for s in &asked {
        what = crate::may_pause_all(&s.program, workflow, role);
        if what.is_err() {
            break;
        }
    }
    let done = what.and_then(|what| {
        if on {
            crate::pause::pause(runs, &what, role, b["reason"].as_str().unwrap_or(""))
        } else {
            crate::pause::resume(runs, &what, role)
        }
    });
    match done {
        Ok(changed) => {
            if !on {
                asked.iter().for_each(|s| go_on(s));
            }
            let mut said = list().1;
            said["changed"] = json!(changed);
            respond(stream, 200, &said)
        }
        Err(m) => respond(stream, refusal_code(&m), &json!({"error": m})),
    }
}

/// Whether a run id can name a file of the runs directory and nothing else.
/// The ids the server makes for scheduled and spawned runs hold `-` and `_`:
/// found on a real run, which the server had begun and then could not show.
pub fn safe_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The run a workflow that is `one per` something has, or last had, for this
/// one: `account("ana")`.
fn run_of(server: &Server, which: &str) -> Result<String, (u16, String)> {
    let named = crate::others::holder_of(&server.program.file, which).map_err(|m| (400, m))?;
    let none = || (404, format!("there is no run of `{which}`"));
    let (wf, of) = named.ok_or_else(none)?;
    let place = crate::others::place_of(wf, &of, std::path::Path::new(&server.runs));
    place.run().map_err(|m| (503, m))?.ok_or_else(none)
}

fn journal_path(server: &Server, id: &str) -> Option<String> {
    if !safe_id(id) {
        return None;
    }
    let path = format!("{}/{id}.jsonl", server.runs);
    if std::path::Path::new(&path).exists() {
        return Some(path);
    }
    listed_as(server, id).map(|name| format!("{}/{name}.jsonl", server.runs))
}

/// The first event of a journal, reading no more of it than that line.
fn first_line(path: &str) -> Option<Value> {
    use std::io::BufRead;
    let file = std::fs::File::open(path).ok()?;
    let mut line = String::new();
    std::io::BufReader::new(file).read_line(&mut line).ok()?;
    serde_json::from_str(line.trim()).ok()
}

/// The listed name of a run that is going, for the id it began with: a run
/// is listed by its journal (`gather-…`, `sig-…`, `sched-…`), and names
/// itself by the id on its first line in the calls it makes. An application
/// that is asked whose a call is (`_meta.leash.run`) reads the run by that
/// id; without this it was told "no such run" until it had learned the
/// listed name some other way, and a call made in the run's first seconds was
/// nobody's. Only the runs this server is playing or watching are looked at,
/// each by its first line.
fn listed_as(server: &Server, id: &str) -> Option<String> {
    if let Some(name) = lock(&server.own_ids).get(id) {
        return Some(name.clone());
    }
    let mut going: Vec<String> = lock(&server.active).iter().cloned().collect();
    going.extend(lock(&server.watch).iter().cloned());
    let found = going.into_iter().find(|name| {
        safe_id(name)
            && first_line(&format!("{}/{name}.jsonl", server.runs))
                .is_some_and(|first| first["data"]["id"].as_str() == Some(id))
    })?;
    let mut known = lock(&server.own_ids);
    if known.len() > 10_000 {
        known.clear();
    }
    known.insert(id.to_string(), found.clone());
    Some(found)
}

/// The run's journal, if this caller's role may watch its workflow.
fn readable(server: &Server, id: &str, req: &Request) -> Result<String, (u16, String)> {
    let path = journal_path(server, id).ok_or((404, "no such run".to_string()))?;
    let whose = crate::read_once::whose(&path).map_err(|e| (503, format!("{path}: {e}")))?;
    let whose = whose.unwrap_or_default();
    // A run just accepted has written nothing yet: the server remembers
    // which workflow it is. A file with no workflow to its name is not a run
    // anyone may be shown, whatever role they give.
    let name = match &whose.workflow {
        Some(n) => Some(n.clone()),
        None => lock(&server.starting).get(id).cloned(),
    };
    // The run's own version says what the workflow is and who may watch it.
    let own = whose.plan.clone().map(|plan| {
        let on = crate::versions::on_plan(&server.program, &path, plan);
        on.ok().flatten()
    });
    let own = own.flatten();
    let program: &Program = own.as_deref().unwrap_or(&server.program);
    let wf = name.as_deref().and_then(|n| program.file.workflow(n));
    if wf.is_none() {
        return Err((404, "no such run".to_string()));
    }
    if let Some(acc) = wf.and_then(|w| w.body.access.as_ref()) {
        let role = query_value(&req.query, "as").unwrap_or("");
        let allowed = acc
            .watch
            .iter()
            .chain(&acc.run)
            .chain(&acc.decide)
            .any(|r| r == role);
        if !acc.watch.is_empty() && !allowed {
            return Err((
                403,
                format!("role `{role}` may not watch this run (pass ?as=role)"),
            ));
        }
    }
    Ok(path)
}

/// `GET /worklist?as=&who=...` and `POST /worklist/next` `{as, who, ...}`.
fn worklist(server: &Arc<Server>, stream: &Conn, req: &Request, next: bool) -> std::io::Result<()> {
    let file = &server.program.file;
    let said: Vec<(String, String)> = match req.body.as_object() {
        Some(b) if next => (b.iter())
            .map(|(k, v)| (k.clone(), crate::expr::text(v)))
            .collect(),
        _ => (req.query.split('&').filter(|kv| !kv.is_empty()))
            .map(|kv| kv.split_once('=').unwrap_or((kv, "")))
            .map(|(k, v)| (k.to_string(), decoded(&v.replace('+', " "))))
            .filter(|(k, _)| k != "tenant" && k != "token")
            .collect(),
    };
    let look = match crate::worklist::Look::of(file, &said, next) {
        Ok(look) => look,
        Err(m) => return respond(stream, 400, &json!({"error": m})),
    };
    if let (true, Some(role)) = (next, &look.role) {
        let who = look.who.as_deref().unwrap_or("");
        if let Err(m) = crate::staff::says(file, role, who) {
            return respond(stream, 403, &json!({"error": m}));
        }
    }
    let runs = match runs_looked_at(server, req, &look) {
        Ok(runs) => runs,
        Err(m) => return respond(stream, 503, &json!({"error": m})),
    };
    let board = crate::board::FileBoard(std::path::Path::new(&server.runs).join("board.json"));
    let answer = match next {
        false => {
            crate::worklist::waiting(file, &board, &runs, &look).map(crate::worklist::as_lists)
        }
        true => crate::worklist::next(file, &board, &runs, &look).map(|n| json!({ "next": n })),
    };
    match answer {
        Ok(v) => respond(stream, 200, &v),
        Err(m) => respond(stream, 400, &json!({"error": m})),
    }
}

/// `GET /worklist/away`: who is away. `POST /worklist/away` `{name, until,
/// for, cover, fresh, as, who}`, `POST /worklist/back` `{name, as, who}`.
fn away(server: &Arc<Server>, req: &Request, back: bool) -> (u16, Value) {
    let file = &server.program.file;
    let board = crate::board::FileBoard(std::path::Path::new(&server.runs).join("board.json"));
    let now = crate::inbox::now_ms();
    if req.method == "GET" {
        let all = crate::away::all(&board, now);
        let all: Vec<Value> = all.iter().map(crate::away::Mark::shown).collect();
        return (200, json!({ "away": all }));
    }
    let b = &req.body;
    let of = |k: &str| b[k].as_str().map(str::trim).filter(|t| !t.is_empty());
    let Some(who) = of("name") else {
        return (400, json!({"error": "say who is meant: `name`"}));
    };
    let me = of("as").map(|role| crate::people::Person::new(role, of("who")));
    if me.is_none() {
        let why = "say who says so: `as`, their role, and `who`, their name";
        return (400, json!({ "error": why }));
    }
    if back {
        return match crate::away::returns(file, &board, who, &me, now) {
            Ok(was) => (200, json!({"who": who, "was_away": was})),
            Err(m) => (400, json!({ "error": m })),
        };
    }
    let done = crate::away::back_at(file, of("until"), of("for"), now).and_then(|until| {
        let leave = crate::away::Leave {
            who,
            until,
            cover: of("cover"),
            fresh: b["fresh"] == true,
            me,
        };
        // In every run, whoever says so: the questions of one they may not
        // watch are handed on, and not told of.
        let runs = journals(server)?;
        let mut done = crate::away::goes(file, &board, &runs, &leave, now)?;
        for k in ["moved", "left"] {
            if let Some(all) = done[k].as_array_mut() {
                all.retain(|one| match one["run"].as_str() {
                    Some(run) => readable(server, run, req).is_ok(),
                    None => true,
                });
            }
        }
        Ok(done)
    });
    match done {
        Ok(done) => (200, done),
        Err(m) => (400, json!({ "error": m })),
    }
}

/// The id and the journal of every run.
fn journals(server: &Arc<Server>) -> Result<Vec<(String, String)>, String> {
    let all = match std::fs::read_dir(&server.runs) {
        // No list is not an empty one.
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            return Err(format!("{}: {e}", server.runs));
        }
        all => all.into_iter().flatten(),
    };
    let mut ids: Vec<String> = all
        .flatten()
        .filter_map(|e| Some(e.file_name().to_str()?.strip_suffix(".jsonl")?.to_string()))
        .collect();
    ids.sort();
    ids.retain(|id| safe_id(id));
    let of = |id: String| {
        let path = format!("{}/{id}.jsonl", server.runs);
        (id, path)
    };
    Ok(ids.into_iter().map(of).collect())
}

/// The runs a worklist goes through: the id and the journal of each.
fn runs_looked_at(
    server: &Arc<Server>,
    req: &Request,
    look: &crate::worklist::Look,
) -> Result<Vec<(String, String)>, String> {
    // Whoever is asked sees the question, whether they may watch the rest of
    // the run or not.
    let may = |(id, path): (String, String)| match readable(server, &id, req) {
        Ok(path) => Some(Ok((id, path))),
        Err((403, _)) if look.role.is_some() => Some(Ok((id, path))),
        Err((503, m)) => Some(Err(m)),
        Err(_) => None,
    };
    let all = journals(server)?;
    let paths: Vec<String> = all.iter().map(|(_, path)| path.clone()).collect();
    crate::read_once::ahead(&paths);
    all.into_iter().filter_map(may).collect()
}

/// How long whoever has answered waits for the next question of their case:
/// the run has to come to it first.
const NEXT_OF_CASE: Duration = Duration::from_secs(10);

/// The next piece of work, taken and begun for whoever has just finished
/// one; nothing where nothing is. `case`: the run that was answered, which
/// goes on meanwhile, looked at until it has a question for them, is over,
/// or stands waiting for something else.
fn goes_on_with(
    server: &Arc<Server>,
    req: &Request,
    look: &crate::worklist::Look,
    case: Option<&str>,
) -> Value {
    let file = &server.program.file;
    let board = crate::board::FileBoard(std::path::Path::new(&server.runs).join("board.json"));
    let next = || {
        let runs = runs_looked_at(server, req, look).unwrap_or_default();
        let one = crate::worklist::next(file, &board, &runs, look);
        one.unwrap_or_default().unwrap_or(Value::Null)
    };
    let Some(path) = case.filter(|_| look.run.is_some()) else {
        return next();
    };
    let began = std::time::Instant::now();
    let (mut size, mut still) = (0, std::time::Instant::now());
    loop {
        let written = std::fs::metadata(path).map_or(0, |m| m.len());
        if written != size {
            (size, still) = (written, std::time::Instant::now());
            let one = next();
            if !one.is_null() {
                return one;
            }
        }
        let quiet = still.elapsed() > Duration::from_secs(1);
        let j = crate::journal::Journal::existing(path);
        let rests = j.is_ok_and(|j| j.ended().is_some() || quiet && !j.pending().is_empty());
        if rests || began.elapsed() > NEXT_OF_CASE {
            return next();
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The runs that hold a lock, or an item of a queue.
fn holders(server: &Server, board: &crate::board::FileBoard) -> HashSet<String> {
    let file = &server.program.file;
    let ask = |op| crate::board::kept(board, "", &op, crate::inbox::now_ms()).unwrap_or_default();
    let mut out = HashSet::new();
    if (file.queues.is_empty() && file.locks.is_empty()) || !board.0.exists() {
        return out;
    }
    for q in &file.queues {
        let queue = q.name.clone();
        let all = ask(crate::keep::Op::Items { queue });
        let taken = all.as_array().into_iter().flatten();
        let taken = taken.filter(|i| i["state"] == "taken");
        out.extend(taken.filter_map(|i| i["taken_by"].as_str().map(String::from)));
    }
    let held = ask(crate::keep::Op::Lock(crate::lock::Lop::Held {
        of: String::new(),
    }));
    let held = held.as_array().into_iter().flatten();
    out.extend(held.filter_map(|h| h["run"].as_str().map(String::from)));
    out
}

/// What a run that has ended holds all the same is let go of. A run lets go
/// before it writes its last line; up to version 2.8.0 it did so after it, and
/// a process that died in between left an item taken, or a lock held, by a run
/// nobody would ever play again.
fn free_of_ended(
    holders: &HashSet<String>,
    board: &crate::board::FileBoard,
    journal: &str,
    state: &str,
) {
    if holders.is_empty() || !matches!(state, "done" | "failed" | "cancelled") {
        return;
    }
    let first = std::fs::File::open(journal).ok().and_then(|f| {
        let mut line = String::new();
        std::io::BufReader::new(f).read_line(&mut line).ok()?;
        serde_json::from_str::<Value>(&line).ok()
    });
    let run = first.and_then(|e| e["data"]["id"].as_str().map(String::from));
    let Some(run) = run.filter(|r| holders.contains(r)) else {
        return;
    };
    let over = crate::keep::Op::Release {
        run: run.clone(),
        why: "the run ended without closing it".into(),
        idle: state == "done",
        to: None,
    };
    match crate::board::kept(board, "", &over, crate::inbox::now_ms()) {
        Ok(_) => println!("leash: run {run} has ended, and what it still held is let go of"),
        Err(m) => eprintln!("leash: run {run} has ended, and still holds something: {m}"),
    }
}

/// A server that stopped mid-run left runs with no one working on them.
/// Each is picked up where its journal ends.
fn resume_unfinished(server: &Arc<Server>) {
    find_unbegun(server);
    begin_unbegun(server);
    let board = crate::board::FileBoard(std::path::Path::new(&server.runs).join("board.json"));
    let holders = holders(server, &board);
    let Ok(dir) = std::fs::read_dir(&server.runs) else {
        return;
    };
    for entry in dir.flatten() {
        let path = entry.path();
        let Some(id) = path.file_stem().and_then(|s| s.to_str()).map(String::from) else {
            continue;
        };
        if path.extension().is_none_or(|x| x != "jsonl") {
            continue;
        }
        // Accepted and never begun (the server stopped while it waited for a
        // place): begun now, with what it was begun with.
        if !crate::journal::begun(&path) {
            if std::path::Path::new(&launch_file(&path.to_string_lossy())).exists() {
                println!("leash: beginning run {id}, accepted before the server stopped");
                spawn_run(server, id, None);
            }
            continue;
        }
        let journal = path.to_string_lossy();
        let Ok(s) = crate::status(&journal) else {
            continue;
        };
        if let Some(st) = s["state"].as_str() {
            crate::serve_ops::run_state(&journal, st);
        }
        // Another server of this folder has it in hand.
        if let Some(who) = crate::journal::playing(&journal) {
            println!("leash: run {id} is left to {who}, which plays it");
            continue;
        }
        free_of_ended(
            &holders,
            &board,
            &journal,
            s["state"].as_str().unwrap_or(""),
        );
        // Under way, or told to stop while the server was down: wound up now.
        // One that waits for something and was cut off had an agent at work
        // beside it, maybe.
        let cut_off = s["state"] == "waiting" && crate::journal::cut_off(&journal);
        if matches!(s["state"].as_str(), Some("running" | "held"))
            || ((s["state"] == "paused" || cut_off) && s["paused"].is_null())
            || s["cancelling"] == true
        {
            println!("leash: resuming run {id}");
            spawn_run(server, id, None);
        } else {
            // What it waits for may have come while no server was there.
            wake_at(server, &id, &s);
            parked_on_locks(server, &id, &s);
            parked_on_data(server, &id, &s);
        }
    }
}

/// What a call that begins a run says and nobody reads: passed over, the run
/// would begin with what its inputs are when they are not given.
fn beside_inputs(body: &Value, known: &[&str]) -> Option<String> {
    let k = (body.as_object()?.keys()).find(|k| !known.contains(&k.as_str()))?;
    Some(format!("`{k}` is read from nowhere here: a workflow's inputs are sent under `inputs`, {{\"inputs\": {{\"{k}\": ...}}}}"))
}

fn start(server: &Arc<Server>, stream: &Conn, req: &Request) -> std::io::Result<()> {
    let b = &req.body;
    if !b.is_object() {
        return respond(
            stream,
            400,
            &json!({"error": "the body must be a JSON object: {workflow, inputs, context, as}"}),
        );
    }
    let known = ["workflow", "inputs", "context", "as", "who", "key"];
    if let Some(m) = beside_inputs(b, &known) {
        return respond(stream, 400, &json!({"error": m}));
    }
    let wf = match server.program.to_begin(b["workflow"].as_str()) {
        Ok(w) => w,
        Err(m) => return respond(stream, 400, &json!({"error": m})),
    };
    let role = b["as"].as_str().unwrap_or("").to_string();
    let inputs = if b["inputs"].is_null() {
        json!({})
    } else {
        b["inputs"].clone()
    };
    let context = if b["context"].is_null() {
        json!({})
    } else {
        b["context"].clone()
    };
    // Whoever begins it, where they are said to be somebody.
    if let Some(who) = b["who"]
        .as_str()
        .filter(|w| !w.trim().is_empty() && *w != role)
    {
        if let Err(m) = crate::staff::known(&server.program.file, &role, who) {
            return respond(stream, 403, &json!({"error": m}));
        }
    }
    // Refused here, while the caller is still listening, not inside the run.
    if let Err(m) = crate::runtime::may_begin(
        &server.program.file,
        wf,
        &inputs,
        &context,
        &role,
        crate::inbox::now_ms(),
    )
    .and_then(|()| crate::secrets::may_be(&server.program.file, wf, &inputs))
    {
        let code = if crate::runtime::not_for_role(&m) {
            403
        } else {
            400
        };
        return respond(stream, code, &json!({"error": m}));
    }
    // `Idempotency-Key` (or `"key"` in the body): a start sent again, after
    // a response that was lost, finds the run the first one began, after a
    // restart and on any replica over the same folder. The id is made from
    // the key and the server's kept secret, so a key does not say the id.
    let key = req
        .headers
        .get("idempotency-key")
        .map(String::as_str)
        .or(b["key"].as_str())
        .map(str::trim)
        .filter(|k| !k.is_empty());
    if let Some(key) = key {
        if key.len() > 256 {
            return respond(
                stream,
                400,
                &json!({"error": "an idempotency key is at most 256 characters"}),
            );
        }
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        match server.secret.get() {
            Ok(secret) => h.update(secret),
            Err(m) => return respond(stream, 500, &json!({"error": m})),
        }
        h.update(b"\0runs\0");
        h.update(key.as_bytes());
        let id: String = h
            .finalize()
            .iter()
            .take(12)
            .map(|b| format!("{b:02x}"))
            .collect();
        let id = format!("k{id}");
        let path = format!("{}/{id}.jsonl", server.runs);
        // Two calls under one key at the same moment: one begins the run,
        // the other waits for it to be begun and is told it was. Across
        // processes, the journal created only once (`create_new`) decides.
        let _one_at_a_time = key_lock(&id);
        let mut take_over = false;
        if std::path::Path::new(&path).exists() {
            let first = crate::journal::text(&path)
                .ok()
                .and_then(|t| {
                    t.lines()
                        .next()
                        .and_then(|l| serde_json::from_str::<Value>(l).ok())
                })
                .map(|e| e["data"]["workflow"].clone())
                .or_else(|| {
                    std::fs::read_to_string(launch_file(&path))
                        .ok()
                        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                        .map(|l| l["workflow"].clone())
                })
                .or_else(|| lock(&server.starting).get(&id).map(|w| json!(w)));
            // Made for this key by a server that stopped before it wrote down
            // what the run begins with: nobody was told of that run, and
            // whoever asks again begins it.
            take_over = first.is_none() && !being_begun(&path);
            let done = match first {
                _ if take_over => None,
                Some(w) if w == json!(wf.name) => Some(respond(
                    stream,
                    200,
                    &json!({"id": id, "workflow": wf.name, "plan": server.program.plan, "new": false}),
                )),
                Some(w) => Some(respond(
                    stream,
                    409,
                    &json!({"error": format!("this idempotency key began a run of `{}`, not of `{}`", w.as_str().unwrap_or("?"), wf.name), "id": id}),
                )),
                None => Some(respond(
                    stream,
                    409,
                    &json!({"error": "this idempotency key is beginning a run: ask again in a moment", "id": id}),
                )),
            };
            if let Some(done) = done {
                return done;
            }
        }
        if let Some(done) = answer_living(stream, server, wf, &inputs, &id) {
            return done;
        }
        if let Some(who) = b["who"].as_str().filter(|w| !w.is_empty()) {
            lock(&server.starters).insert(id.clone(), who.to_string());
        }
        let begun = begin_as(
            server,
            &id,
            &wf.name,
            inputs,
            context,
            &role,
            Value::Null,
            take_over,
            true,
            false,
        );
        return match begun {
            Err(e) => respond(stream, begin_code(&e), &json!({"error": e})),
            Ok(true) => respond(
                stream,
                201,
                &json!({"id": id, "workflow": wf.name, "plan": server.program.plan, "new": true}),
            ),
            // Another process created the journal first: it is beginning it.
            Ok(false) => respond(
                stream,
                200,
                &json!({"id": id, "workflow": wf.name, "plan": server.program.plan, "new": false}),
            ),
        };
    }
    let id = new_id(server);
    if let Some(done) = answer_living(stream, server, wf, &inputs, &id) {
        return done;
    }
    if let Some(who) = b["who"].as_str().filter(|w| !w.is_empty()) {
        lock(&server.starters).insert(id.clone(), who.to_string());
    }
    if let Err(e) = begin_asked(server, &id, &wf.name, inputs, context, &role, Value::Null) {
        return respond(stream, begin_code(&e), &json!({"error": e}));
    }
    respond(
        stream,
        201,
        &json!({"id": id, "workflow": wf.name, "plan": server.program.plan, "new": true}),
    )
}

/// An id no run of this server has.
fn new_id(server: &Server) -> String {
    // One counter for the process, not one per tenant's server: the first
    // runs of two tenants begun in the same millisecond had the same id.
    static NEXT_RUN: AtomicU64 = AtomicU64::new(0);
    loop {
        // And a part that is this process's own: two replicas over one folder
        // that begin a run in the same millisecond do not make the same id.
        let id = format!(
            "r{:x}{:03x}{}",
            crate::inbox::now_ms(),
            NEXT_RUN.fetch_add(1, Ordering::SeqCst) % 4096,
            process_tag()
        );
        if !std::path::Path::new(&format!("{}/{id}.jsonl", server.runs)).exists() {
            return id;
        }
    }
}

/// Begins a run from a point of another one: `{before | at, set?, as}`. It is
/// held to what the run it comes from is: the version of the program it was
/// on, and who may go back in it. It counts as a start.
fn forked(server: &Arc<Server>, from: &str, path: &str, b: &Value) -> Result<Value, (u16, String)> {
    let wrong = |m: &str| Err((400, m.to_string()));
    let mut back =
        crate::travel::Back {
            of: None,
            at: match &b["at"] {
                Value::Null => None,
                n => match n.as_u64() {
                    Some(n) => Some(n as usize),
                    None => return wrong(
                        "`at` is the number of an event, as `GET /runs/{id}/history` lists them",
                    ),
                },
            },
            before: match &b["before"] {
                Value::Null => None,
                Value::String(s) => Some(s.clone()),
                _ => return wrong("`before` is the name of a step, its path or its address"),
            },
            failed: match &b["failed"] {
                Value::Null => false,
                Value::Bool(b) => *b,
                _ => return wrong("`failed` is true: the run goes on from what failed in it"),
            },
            set: match &b["set"] {
                Value::Null => vec![],
                Value::Object(m) => m.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
                _ => return wrong("`set` is an object: {\"draft\": \"another text\"}"),
            },
        };
    // It ends the run it comes from, and goes on in its place.
    let instead = match &b["instead"] {
        Value::Null => false,
        Value::Bool(b) => *b,
        _ => {
            return wrong("`instead` is true: this run ends, and the new one goes on in its place")
        }
    };
    let role = b["as"].as_str().unwrap_or("");
    let own = on_version(server, path).map_err(|m| (400, m))?;
    let events = crate::journal::Journal::existing(path).map_err(|m| (400, m))?;
    let first = events.events.first().cloned().unwrap_or(Value::Null);
    let wf = (first["data"]["workflow"].as_str())
        .and_then(|n| own.file.workflow(n))
        .ok_or((404, "no such run".to_string()))?;
    crate::runtime::may_fork(wf, role, !back.set.is_empty()).map_err(|m| (403, m))?;
    // Asked again, after a server that was cut short on the way: the same run.
    let mut told = None;
    if instead {
        let began = first["data"]["by"].as_str().unwrap_or("");
        crate::runtime::may_cancel(wf, role, began).map_err(|m| (403, m))?;
        told = crate::travel::told(path).map_err(|m| (409, m))?;
        back.of = told.as_ref().map(|t| t.of);
    }
    let old = std::path::Path::new(path).file_stem();
    let old = old.map_or_else(|| from.to_string(), |s| s.to_string_lossy().into());
    let id = (told.as_ref()).map_or_else(|| new_id(server), |n| n.run.clone());
    let to = format!("{}/{id}.jsonl", server.runs);
    // Asked last, when all else is right: a call that is refused is no start.
    let mut code = None;
    let mut may = |kept: &[Value], at: usize| {
        code = Some(400);
        let inputs = &kept[0]["data"]["inputs"];
        let (file, runs) = (&server.program.file, std::path::Path::new(&server.runs));
        let theirs = match instead {
            true => crate::others::held_by(file, &wf.name, inputs, runs, &old)?,
            false => None,
        };
        if theirs.is_none() {
            let living = one_lives(server, &wf.name, inputs, &id);
            if let Some(run) = living.inspect_err(|m| code = Some(asked_code(m)))? {
                code = Some(409);
                return Err(crate::others::taken(wf, &run));
            }
        }
        let now = crate::inbox::now_ms();
        crate::tenant::admit_for(file, &server.tenant, runs, now, 0, true)
            .inspect_err(|m| code = Some(begin_code(m)))?;
        if instead {
            code = Some(409);
            if let Some(was) = told.as_ref().filter(|t| t.at != at) {
                return Err(format!(
                    "this run ended for another to go on from event {} of it, and that one was not begun: ask for that again",
                    was.at
                ));
            }
            let next = crate::travel::next(&id, kept, at);
            let said = crate::host::Stopped {
                by: role.to_string(),
                reason: b["reason"]
                    .as_str()
                    .unwrap_or(crate::travel::GOES_ON)
                    .to_string(),
                next: Some(next),
                from: None,
            };
            wound_up(server, &old, path, &said).inspect_err(|m| {
                if m.ends_with(ASK_AGAIN) {
                    code = Some(503);
                }
            })?;
            if let Some(place) = theirs {
                place.hand_over(&old, &id, crate::inbox::now_ms())?;
            }
        }
        code = Some(500);
        crate::versions::carry(path, &to)
    };
    let done = crate::travel::fork_if(&own.file, path, &to, &back, role, Some(&id), &mut may);
    let done = done.map_err(|m| (code.unwrap_or_else(|| refusal_code(&m)), m))?;
    crate::serve_ops::run_started();
    go_ahead(server, &id);
    spawn_run(server, id.clone(), None);
    let changed: Vec<Value> = (done.changed.iter())
        .map(|(step, was)| json!({"step": step, "was": was}))
        .collect();
    let mut said = json!({"id": id, "from": from, "workflow": wf.name, "kept": done.kept,
        "dropped": done.dropped, "changed": changed, "again": done.again});
    if instead {
        said["instead"] = json!(true);
        said["not_undone"] = json!([done.stands, crate::travel::not_undone(path)].concat());
    }
    Ok(said)
}

const ASK_AGAIN: &str = "still putting right what it did: ask again in a moment";

/// Ends a run that another goes on in the place of, and comes back once it
/// has: what it did since is put right before any of it is done again.
fn wound_up(
    server: &Arc<Server>,
    id: &str,
    path: &str,
    said: &crate::host::Stopped,
) -> Result<(), String> {
    if crate::journal::Journal::existing(path)?
        .cancelled()
        .is_some()
    {
        return Ok(());
    }
    crate::stop_for(&server.program, path, said)?;
    let until = std::time::Instant::now() + Duration::from_secs(30);
    for look in 0u32.. {
        // Now and again: whoever plays it may just have let go of it.
        if look % 40 == 0 {
            spawn_run(server, id.to_string(), None);
        }
        std::thread::sleep(Duration::from_millis(25));
        let s = crate::status(path)?;
        match s["state"].as_str() {
            Some("cancelled") => return Ok(()),
            // It came to its end before it heard the word.
            Some(state @ ("done" | "failed")) => return Err(format!("the run has ended: {state}")),
            _ if std::time::Instant::now() >= until => {
                return Err(format!("run `{id}` is {ASK_AGAIN}"))
            }
            _ => {}
        }
    }
    Ok(())
}

/// Answers a start with the run that lives already for what it would be of
/// (`one per`), or with why it is of nothing; `None`: it may begin.
fn answer_living(
    stream: &Conn,
    server: &Arc<Server>,
    wf: &Workflow,
    inputs: &Value,
    id: &str,
) -> Option<std::io::Result<()>> {
    match one_lives(server, &wf.name, inputs, id) {
        Ok(None) => None,
        Ok(Some(run)) => Some(respond(
            stream,
            200,
            &json!({"id": run, "workflow": wf.name, "plan": server.program.plan, "new": false, "lives": true}),
        )),
        Err(m) => Some(respond(stream, asked_code(&m), &json!({"error": m}))),
    }
}

/// The lock of one idempotency key in this process: calls under the same
/// key are answered one after the other. A fixed set of locks, each key
/// on one of them by its id: the memory does not grow with the keys.
fn key_lock(id: &str) -> std::sync::MutexGuard<'static, ()> {
    static LOCKS: [Mutex<()>; 64] = [const { Mutex::new(()) }; 64];
    let n = id
        .bytes()
        .fold(0usize, |h, b| h.wrapping_mul(31).wrapping_add(b as usize));
    lock(&LOCKS[n % LOCKS.len()])
}

/// Begins a run under a given id: asked for over HTTP, by a `spawn` step or
/// by a schedule. An id that already has a journal is a run already begun:
/// it is picked up where it is, never begun twice.
fn begin(
    server: &Arc<Server>,
    id: &str,
    workflow: &str,
    inputs: Value,
    context: Value,
    role: &str,
    origin: Value,
) -> Result<(), String> {
    begin_as(
        server, id, workflow, inputs, context, role, origin, true, false, false,
    )
    .map(|_| ())
}

/// As `begin`, for a run somebody asked for and waits for: it is counted
/// against the tenant's quota, a window shorter than a day does not refuse
/// it, and it goes before the tenant's other runs that wait for a place.
fn begin_asked(
    server: &Arc<Server>,
    id: &str,
    workflow: &str,
    inputs: Value,
    context: Value,
    role: &str,
    origin: Value,
) -> Result<(), String> {
    begin_as(
        server, id, workflow, inputs, context, role, origin, true, true, false,
    )
    .map(|_| ())
}

/// Somebody waits for this run: it goes before the tenant's others, also if
/// it stands in line already.
fn go_ahead(server: &Arc<Server>, id: &str) {
    lock(&server.ahead).insert(id.to_string());
    server.tenants.gate.hurry(&server.tenant, id);
}

/// Whether another server of the folder has just made this journal and is about
/// to write down what the run begins with: that takes it a moment, no more.
fn being_begun(path: &str) -> bool {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_none_or(|age| age < Duration::from_secs(3))
}

/// `take_empty`: a journal that is there and still empty is this call's to
/// begin. Without it (a start under an idempotency key) it is that of the call
/// that has just created it. Whether this call began the run.
#[allow(clippy::too_many_arguments)]
fn begin_as(
    server: &Arc<Server>,
    id: &str,
    workflow: &str,
    inputs: Value,
    context: Value,
    role: &str,
    origin: Value,
    take_empty: bool,
    asked: bool,
    ours: bool,
) -> Result<bool, String> {
    // Begun by a call that is part of a trace, it goes on with that trace.
    let mut origin = origin;
    if let (Some(t), true) = (
        crate::serve_ops::trace_parent(),
        origin.is_null() || origin.is_object(),
    ) {
        origin["trace"] = json!(t);
    }
    // A run begins on the newest version only.
    if server.program.file.workflow(workflow).is_none() {
        return Err(format!(
            "the newest version of the program has no workflow `{workflow}`: a run begins on the newest version"
        ));
    }
    let path = format!("{}/{id}.jsonl", server.runs);
    // Begun for good once its first line is written; a journal created and
    // still empty is a run that was about to begin, and begins now.
    if crate::journal::begun(&path) {
        spawn_run(server, id.to_string(), None);
        return Ok(false);
    }
    // Accepted before, and waiting: for a place, or for what it could not
    // begin without (`begin_unbegun`). It begins with what it was accepted
    // with, and is not another start.
    if std::path::Path::new(&launch_file(&path)).exists() {
        if !lock(&server.unbegun).contains_key(id) {
            spawn_run(server, id.to_string(), None);
        }
        return Ok(false);
    }
    // One lives already for what it is of: this one takes no place.
    let living = one_lives(server, workflow, &inputs, id)?;
    if let Some(run) = living {
        let wf = server.program.file.workflow(workflow);
        return Err(wf.map_or(String::new(), |w| crate::others::taken(w, &run)));
    }
    // Whose run it is: the tenant's profile, where the program asks for one
    // that is kept in a file, read now so that a tenant with none (or a
    // wrong one) is refused before there is a run; then the tenant's quota.
    // A profile a tool serves is read by the engine as the run begins.
    if let Some(decl) = &server.program.file.tenant {
        if decl.tool.is_none() {
            let p = crate::tenant::from_file(&server.program.file, &server.tenant)?;
            lock(&server.profiles).insert(id.to_string(), p);
        }
    }
    // Its runs in a window are counted here, and one over is refused.
    // Its runs at once (`concurrent`) are not: one past it is accepted
    // and waits its turn (`spawn_run`), so a burst (a dozen mails, six
    // hires) is played a few at a time instead of refused and sent again.
    // A run whose journal is there, still empty, was counted when it was
    // accepted: whoever begins it again while it waits for its place (the
    // clock does at every tick, for a batch of gathered signals) is not
    // another start.
    if !std::path::Path::new(&path).exists() {
        if let Err(m) = crate::tenant::admit_for(
            &server.program.file,
            &server.tenant,
            std::path::Path::new(&server.runs),
            crate::inbox::now_ms(),
            0,
            asked,
        ) {
            lock(&server.profiles).remove(id);
            return Err(m);
        }
    }
    // A secret it is given is put away before anything of the run is written.
    let wf = server.program.file.workflow(workflow).expect("seen above");
    let runs = std::path::Path::new(&server.runs);
    let file = &server.program.file;
    let inputs = match crate::secrets::inputs(file, wf, &inputs, Some(runs), id, ours) {
        Ok(inputs) => inputs,
        Err(m) => {
            lock(&server.profiles).remove(id);
            return Err(m);
        }
    };
    lock(&server.starting).insert(id.to_string(), workflow.to_string());
    // The journal exists from this moment: the run can be read at once.
    // Created, never emptied: if another call got there first, the run is
    // already begun and this call adds nothing.
    match crate::private::create_new(&path) {
        Ok(_) => crate::serve_ops::run_started(),
        // Created by an earlier call. If it holds its first line, the run
        // is begun and is picked up; if it is still empty (the server died
        // right after creating it), it begins now, with what it is given.
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            if crate::journal::begun(&path) {
                spawn_run(server, id.to_string(), None);
                return Ok(false);
            }
            if !take_empty {
                lock(&server.starting).remove(id);
                lock(&server.profiles).remove(id);
                return Ok(false);
            }
        }
        Err(e) => return Err(format!("cannot create the run's journal: {e}")),
    }
    // What it is begun with, beside the journal until its first line is
    // written: a run accepted and still waiting for a place when the server
    // stops is begun by the next one, not lost.
    let launch = json!({
        "workflow": workflow, "inputs": inputs, "context": context, "as": role, "origin": origin,
        "who": lock(&server.starters).get(id).cloned(), "asked": asked,
        "since": crate::inbox::now_ms(),
    });
    if asked {
        go_ahead(server, id);
    }
    // Accepted only once that is on file: whoever was told so will not send
    // it again.
    if let Err(m) = keep_launch(&path, launch) {
        let _ = std::fs::remove_file(&path);
        lock(&server.starting).remove(id);
        lock(&server.profiles).remove(id);
        lock(&server.ahead).remove(id);
        return Err(format!("the run cannot be accepted: {m}"));
    }
    spawn_run(
        server,
        id.to_string(),
        Some((
            workflow.to_string(),
            inputs,
            context,
            role.to_string(),
            origin,
        )),
    );
    Ok(true)
}

/// The run that lives for what a run with these inputs would be of, for a
/// workflow that is `one per` something. With none, the place is `id`'s.
fn one_lives(
    server: &Server,
    workflow: &str,
    inputs: &Value,
    id: &str,
) -> Result<Option<String>, String> {
    crate::others::begins(
        &server.program.file,
        workflow,
        inputs,
        std::path::Path::new(&server.runs),
        id,
        crate::inbox::now_ms(),
    )
}

/// The status of a refusal of what was asked: the asker's to put right (400),
/// but for a place that stayed busy, or that takes no file (a full disk): 503,
/// where the same thing sent again later is taken.
fn asked_code(m: &str) -> u16 {
    match crate::durable::busy(m) || by_the_machine(m) {
        true => 503,
        false => 400,
    }
}

/// The status a refusal to begin a run is answered with: a tenant over its
/// quota is told to wait (429), one with no usable profile cannot be served
/// (422), anything else is the server's.
fn begin_code(m: &str) -> u16 {
    if m.starts_with("tenant `") {
        if m.contains("the quota is") {
            429
        } else {
            422
        }
    } else if crate::durable::busy(m) || by_the_machine(m) {
        503
    } else {
        500
    }
}

/// The workflow, its inputs, its context, who starts it, and what began it.
type Launch = (String, Value, Value, String, Value);

/// Where what a run is begun with waits for its first line.
fn launch_file(journal: &str) -> String {
    format!("{journal}.launch")
}

/// This server, as a file says who has a run to begin.
fn this_server() -> Value {
    let (pid, host, began) = crate::journal::here();
    json!({"pid": pid, "host": host, "began": began})
}

/// Keeps what an accepted run is begun with, and which server will begin it.
fn keep_launch(journal: &str, mut with: Value) -> Result<(), String> {
    with["by"] = this_server();
    let file = launch_file(journal);
    let tmp = format!("{file}.tmp");
    crate::private::write(&tmp, with.to_string())
        .and_then(|_| crate::durable::rename(&tmp, &file))
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("{file}: {e}")
        })
}

/// How long ago a server last said that it has a run to begin.
fn begins_since(file: &std::path::Path) -> Option<Duration> {
    let at = std::fs::metadata(file).and_then(|m| m.modified()).ok()?;
    at.elapsed().ok()
}

/// A run this server accepted still waits for a place: said each minute, for
/// a server of another machine, which cannot see whether this one is there.
fn still_begins(journal: &str) {
    let file = launch_file(journal);
    let file = std::path::Path::new(&file);
    if begins_since(file).is_some_and(|a| a >= Duration::from_secs(60)) {
        if let Ok(f) = std::fs::File::options().append(true).open(file) {
            let _ = f.set_modified(std::time::SystemTime::now());
        }
    }
}

/// Whether the server that accepted a run is gone, and the run not begun: no
/// place was free yet, and no other server knows of it.
fn nobody_begins(journal: &str) -> bool {
    let file = launch_file(journal);
    let file = std::path::Path::new(&file);
    let Some(l) = std::fs::read_to_string(file)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
    else {
        return false;
    };
    let by = &l["by"];
    let (Some(pid), Some(host)) = (by["pid"].as_u64(), by["host"].as_str()) else {
        // Accepted by a version that did not say who.
        return begins_since(file).is_some_and(|a| a >= crate::journal::ABANDONED);
    };
    // An earlier process may have had this one's number.
    let began = by["began"].as_str().unwrap_or("");
    *by == this_server() || crate::journal::there(pid as u32, host, began, file).is_none()
}

/// How long a run that was accepted and cannot begin (its tenant has no key
/// yet, its profile cannot be read) is tried again before it is given up and
/// ends as failed, with why: a quarter of an hour (`LEASH_BEGIN_WITHIN_SECS`).
fn begin_within_ms() -> u64 {
    std::env::var("LEASH_BEGIN_WITHIN_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(900)
        * 1000
}

/// Since when the run of this journal has been accepted and not begun, if it
/// is: what it was begun with is there, and no first line.
fn accepted_since(journal: &str) -> Option<u64> {
    if crate::journal::begun(journal) {
        return None;
    }
    let file = launch_file(journal);
    let l: Value = serde_json::from_str(&std::fs::read_to_string(&file).ok()?).ok()?;
    l["since"].as_u64().or_else(|| {
        // One kept by a version that did not write it.
        let at = std::fs::metadata(&file).ok()?.modified().ok()?;
        Some(at.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as u64)
    })
}

/// Tries again to begin the runs that were accepted and could not.
fn begin_unbegun(server: &Arc<Server>) {
    if crate::serve_ops::draining() {
        return;
    }
    let ids: Vec<String> = lock(&server.unbegun).keys().cloned().collect();
    for id in ids {
        spawn_run(server, id, None);
    }
}

/// Finds the runs of the folder that were accepted and have no journal: a
/// server stopped, or an older one gave them up without a word. They begin
/// like the others that could not yet.
fn find_unbegun(server: &Arc<Server>) {
    for e in std::fs::read_dir(&server.runs)
        .into_iter()
        .flatten()
        .flatten()
    {
        let name = e.file_name().to_string_lossy().to_string();
        let Some(id) = name.strip_suffix(".jsonl.launch") else {
            continue;
        };
        if !std::path::Path::new(&format!("{}/{id}.jsonl", server.runs)).exists() {
            lock(&server.unbegun).entry(id.to_string()).or_default();
        }
    }
}

/// Four hex digits of this process's own, for the ids it makes.
fn process_tag() -> &'static str {
    static TAG: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    TAG.get_or_init(|| {
        let s = secret();
        format!("{:02x}{:02x}", s[0], s[1])
    })
}

/// A walk ended: measured, from the lines it wrote.
fn walked(journal: &str, from: u64, run: &Result<crate::Run, String>) {
    use std::io::Seek;
    let outcome = match run {
        Ok(r) if r.held.is_some() => "held",
        Ok(r) => match &r.outcome {
            Outcome::Done(_) => "done",
            Outcome::Waiting => "waiting",
            Outcome::Failed(_) => "failed",
            Outcome::Cancelled(_) => "cancelled",
        },
        Err(_) => "error",
    };
    let mut written = String::new();
    if let Ok(mut f) = std::fs::File::open(journal) {
        if f.seek(std::io::SeekFrom::Start(from)).is_ok() {
            let _ = f.read_to_string(&mut written);
        }
    }
    let began = matches!(outcome, "done" | "failed" | "cancelled")
        .then(|| {
            let f = std::fs::File::open(journal).ok()?;
            let mut first = String::new();
            BufReader::new(f).read_line(&mut first).ok()?;
            serde_json::from_str::<Value>(&first).ok()?["ts"].as_u64()
        })
        .flatten();
    if let Ok(crate::Run {
        outcome: Outcome::Failed(why),
        ..
    }) = run
    {
        crate::serve_ops::fell(journal, &written, why);
    }
    crate::serve_ops::walked(journal, outcome, &written, began);
}

/// A length of time, for a reader.
fn minutes(ms: u64) -> String {
    match ms / 60_000 {
        0 => format!("{} seconds", ms / 1000),
        1 => "a minute".into(),
        n => format!("{n} minutes"),
    }
}

/// Works on a run until it ends or waits for a human. A resumed run reads
/// what it was started with from its own journal.
fn spawn_run(server: &Arc<Server>, id: String, launch: Option<Launch>) {
    // Walked, so possibly parked on a question, a `wait` or a signal: the
    // sweeper looks at it from now until it has ended.
    lock(&server.watch).insert(id.clone());
    if !lock(&server.active).insert(id.clone()) {
        return;
    }
    lock(&server.for_locks).leaves(&id);
    let server = server.clone();
    std::thread::spawn(move || {
        let path = format!("{}/{id}.jsonl", server.runs);
        // Accepted long ago, with no journal at all: nobody waits for it any
        // more, and it is not begun hours late.
        let mut give_up = (!std::path::Path::new(&path).exists())
            .then(|| accepted_since(&path))
            .flatten()
            .filter(|t| crate::inbox::now_ms().saturating_sub(*t) >= begin_within_ms())
            .map(|_| "it was accepted and could not begin in time".to_string());
        let launch = launch.or_else(|| {
            // Accepted, and not begun yet, or not before the server stopped.
            if !crate::journal::begun(&path) {
                let l: Value =
                    serde_json::from_str(&std::fs::read_to_string(launch_file(&path)).ok()?)
                        .ok()?;
                if let Some(why) = l["missed"].as_str() {
                    give_up = Some(why.to_string());
                }
                if l["asked"] == true {
                    lock(&server.ahead).insert(id.clone());
                }
                if let Some(wf) = l["workflow"].as_str() {
                    lock(&server.starting).insert(id.clone(), wf.to_string());
                }
                let _ = crate::private::create_new(&path);
                // This server's to begin from now on.
                if l["by"] != this_server() {
                    let _ = keep_launch(&path, l.clone());
                }
                if let Some(who) = l["who"].as_str() {
                    lock(&server.starters).insert(id.clone(), who.to_string());
                }
                if let Some(decl) = &server.program.file.tenant {
                    if decl.tool.is_none() {
                        if let Ok(p) =
                            crate::tenant::from_file(&server.program.file, &server.tenant)
                        {
                            lock(&server.profiles).insert(id.clone(), p);
                        }
                    }
                }
                return Some((
                    l["workflow"].as_str()?.to_string(),
                    l["inputs"].clone(),
                    l["context"].clone(),
                    l["as"].as_str().unwrap_or("").to_string(),
                    l["origin"].clone(),
                ));
            }
            let text = crate::journal::text(&path).ok()?;
            let first: Value = serde_json::from_str(text.lines().next()?).ok()?;
            let d = &first["data"];
            Some((
                d["workflow"].as_str()?.to_string(),
                d["inputs"].clone(),
                d["context"].clone(),
                d["by"].as_str()?.to_string(),
                // Already on its first line: nothing to add.
                Value::Null,
            ))
        });
        if let Some((wf, inputs, context, role, origin)) = launch {
            // The signals it was last played for.
            let mut heard = vec![];
            // And the answers that no step had read when it was last played.
            let mut unread: Vec<String> = vec![];
            loop {
                // A `spawn` step begins another run on this same server.
                let again = server.clone();
                let freed = server.clone();
                let parent = id.clone();
                // The version it began on: a run is played where it began,
                // and its hooks with it.
                let program = match on_version(&server, &path) {
                    Ok(p) => p,
                    Err(m) => {
                        // Said once: it is looked at again and again.
                        static SAID: Mutex<Vec<(String, String)>> = Mutex::new(vec![]);
                        let mut said = lock(&SAID);
                        let this = (path.clone(), m.clone());
                        if !said.contains(&this) {
                            said.push(this);
                            eprintln!("leash: run {id} stays where it is: {m}");
                        }
                        break;
                    }
                };
                let told = server.clone();
                let stopped = server.clone();
                let elsewhere = server.clone();
                let mut engine = Engine::live(&program);
                let traced = crate::trace_out::pieces();
                if server.stream || traced || crate::aloud::any(&program.file) {
                    let sink = crate::aloud::kept(&path, &program.file, server.stream);
                    engine = engine.stream(sink);
                }
                let who = lock(&server.starters).get(&id).cloned();
                engine = engine.tenant(&server.tenant).member(&server.me);
                if let Some(p) = lock(&server.profiles).remove(&id) {
                    engine = engine.tenant_profile(p);
                }
                // The fair queue: where the server plays fewer runs at once
                // than there are ready, the next place goes to the tenant
                // that has had the least for its weight.
                let queued = crate::serve_ops::Walk::queued();
                // And no more of the tenant's runs at once than its quota's
                // `concurrent`: one past it waits here for one of its own.
                let quota = server.program.file.quota.as_ref();
                let _place = server.tenants.gate.take_for(
                    &server.tenant,
                    crate::tenant::share(&server.program.file, &server.tenant),
                    quota.and_then(|q| q.concurrent).map(|c| c.max(1) as usize),
                    &id,
                    || lock(&server.ahead).contains(&id),
                );
                // A server that stops walks no run it can leave as it is:
                // the next one picks it up from its journal, or, for one
                // accepted that has no first line yet, from what it was
                // begun with, kept beside it.
                let begun = crate::journal::begun(&path);
                let kept = begun || std::path::Path::new(&launch_file(&path)).exists();
                if crate::serve_ops::draining() && kept {
                    break;
                }
                let _walk = queued.walks();
                crate::trace_out::walks(&path);
                let written_from = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                let wanted = || server.tenants.gate.wanted(&server.tenant);
                let says = crate::serve_ops::settings().says.then(|| id.clone());
                let run = engine
                    .starter(who.as_deref())
                    // One that waits long for a lock, or whose place another
                    // run waits for, leaves it: the sweeper comes back to it.
                    .parked_after(5_000)
                    .parked_when(&wanted)
                    // A lock it is done with and could not say so of is looked
                    // at again.
                    .on_event(move |ev| {
                        if let Some(id) = says.as_ref().filter(|_| ev["kind"] == "said") {
                            crate::serve_ops::said(id, ev);
                        }
                        if ev["data"]["unsaid"].is_string() {
                            freed.unsaid.store(true, Ordering::SeqCst);
                        }
                    })
                    .journal(&path)
                    .board(crate::board::FileBoard(
                        std::path::Path::new(&server.runs).join("board.json"),
                    ))
                    .meet(server.meet.clone())
                    // What a run somebody waits for begins, they wait for too.
                    .on_spawn(move |req| {
                        let asked = lock(&again.ahead).contains(&parent);
                        begin_as(
                            &again,
                            &req.id,
                            &req.workflow,
                            req.inputs.clone(),
                            req.context.clone(),
                            &req.role,
                            req.origin.clone(),
                            true,
                            asked,
                            true,
                        )
                        .map(|_| ())
                    })
                    // A run it told to stop is played now, only to be wound up.
                    .on_stopped(move |run| spawn_run(&stopped, run.to_string(), None))
                    // What this run emits wakes the runs that wait for it.
                    .on_signal(move |sig| {
                        told.said_one();
                        for p in crate::hearing::waiting_for(std::path::Path::new(&told.runs), sig)
                        {
                            if let Some(run) = p.file_stem().and_then(|s| s.to_str()) {
                                spawn_run(&told, run.to_string(), None);
                            }
                        }
                    })
                    // And, in a workspace, the other members that listen.
                    .beyond(move |sig| hand_over(&elsewhere, sig))
                    .origin(origin.clone())
                    .give_up(give_up.clone())
                    .run(Some(&wf), &inputs, &context, &role);
                walked(&path, written_from, &run);
                crate::trace_out::stands(&path);
                // The machine failed it, not its program: gone on with, or
                // begun, at a later look (`sweep_once`).
                let held = match &run {
                    Ok(r) => r.held.clone(),
                    Err(m) => Some(m.clone()).filter(|m| by_the_machine(m)),
                };
                if let Some(why) = held {
                    if server.held_up.left(&id, &why, sweep_times().0) {
                        eprintln!("leash: run {id} is held: {why} (nothing was done past what is on its record; it goes on once that is over)");
                    }
                    break;
                }
                if server.held_up.went_on(&id) {
                    eprintln!("leash: run {id} went on: what held it is over");
                }
                // Refused before its first line, in either way.
                let run = match run {
                    Ok(r) if !crate::journal::begun(&path) => match r.outcome {
                        Outcome::Failed(m) => Err(m),
                        _ => Ok(r),
                    },
                    r => r,
                };
                // Accepted, so it is not dropped: it is tried again, and
                // given up only after a while, on its record.
                if let (Err(m), None, Some(since)) = (&run, &give_up, accepted_since(&path)) {
                    // What a workflow requires of its inputs is no more met in
                    // an hour: that is on its record at once.
                    let now = crate::inbox::now_ms();
                    let of = program.file.workflow(&wf);
                    let held =
                        of.and_then(|w| crate::required::refuses(&program.file, w, &inputs, now));
                    if held.as_ref() == Some(m) {
                        give_up = held;
                        continue;
                    }
                    if crate::inbox::now_ms().saturating_sub(since) >= begin_within_ms() {
                        give_up = Some(format!(
                            "it could not begin for {}: {m}",
                            minutes(begin_within_ms())
                        ));
                        continue;
                    }
                    // The engine leaves no empty journal of a run it refused:
                    // this one is there, as accepted, for whoever asks.
                    let _ = crate::private::create_new(&path);
                    let was = lock(&server.unbegun).insert(id.clone(), m.clone());
                    if was.as_ref() != Some(m) {
                        eprintln!("leash: run {id}: {m} (it is accepted, and tried again)");
                    }
                    break;
                }
                lock(&server.unbegun).remove(&id);
                if crate::journal::begun(&path) {
                    let _ = std::fs::remove_file(launch_file(&path));
                }
                let waiting_on = match run {
                    Ok(r) if matches!(r.outcome, Outcome::Waiting) => r.pending.len(),
                    Ok(_) => break,
                    Err(m) => {
                        eprintln!("leash: run {id}: {m}");
                        // One that cannot even be written down as failed.
                        if !crate::journal::begun(&path) {
                            let _ = std::fs::remove_file(&path);
                            let _ = std::fs::remove_file(launch_file(&path));
                            lock(&server.starting).remove(&id);
                        }
                        break;
                    }
                };
                // An answer can land while the run is still walking. It is in
                // the file, not in this walk's memory: read the file, and let
                // go of the run only under the lock the answerer also takes.
                let mut active = lock(&server.active);
                let open = crate::pending(&path).map(|p| p.len()).unwrap_or(waiting_on);
                // The same for the word to stop: left while the run walked
                // to where it waits, it is heard on the next walk.
                if open < waiting_on || crate::cancelling(&path) || let_go(&path) {
                    continue;
                }
                // One that landed after its own step was looked at, and
                // before the others beside it were, is known to this walk
                // and read by nobody: it is played once more for it.
                let left = crate::answers_unread(&path);
                if !left.is_empty() && left != unread {
                    unread = left;
                    continue;
                }
                active.remove(&id);
                lock(&server.ahead).remove(&id);
                drop(active);
                crate::footprint::walked();
                if let Ok(s) = crate::status(&path) {
                    if !server.program.file.locks.is_empty() {
                        parked_on_locks(&server, &id, &s);
                    }
                    parked_on_data(&server, &id, &s);
                    wake_at(&server, &id, &s);
                    // One may wait until this one asks, or is parked.
                    crate::bell::written();
                    // A signal that came while it was being played, for a
                    // wait it had already passed by: it is played once more.
                    if s["waits_for"].as_array().is_some_and(|w| !w.is_empty()) {
                        let came = crate::signals_to_hear(&path);
                        if !came.is_empty()
                            && came != heard
                            && lock(&server.active).insert(id.clone())
                        {
                            heard = came;
                            continue;
                        }
                    }
                }
                return;
            }
        }
        // It ended: it goes on at no moment.
        wake_at(&server, &id, &Value::Null);
        if accepted_since(&path).is_none() {
            lock(&server.unbegun).remove(&id);
        }
        {
            let mut active = lock(&server.active);
            active.remove(&id);
            lock(&server.ahead).remove(&id);
        }
        crate::footprint::walked();
        // One may wait until this one is over (`wait until !archive.status(id)
        // .alive`).
        crate::bell::written();
    });
}

/// A signal a run of this member emitted, handed to the other members of its
/// workspace that hear it: kept in each one's own inbox, under an id made from
/// this member and the emitting step, so that a step played again begins
/// nobody twice; each workflow that listens there begins a run, and the runs
/// that wait for it are played now. Answers what it began or woke, for the
/// journal.
fn hand_over(server: &Arc<Server>, sig: &crate::inbox::Signal) -> Result<Vec<Value>, String> {
    let mut out = vec![];
    // Over a transport the signal is published from the journal, later.
    if server.remote.is_some() {
        return Ok(out);
    }
    let Some(peers) = server.peers.get() else {
        return Ok(out);
    };
    let step = sig
        .id
        .strip_prefix(&format!("{}-", sig.by))
        .unwrap_or(&sig.id)
        .to_string();
    for (name, other) in peers {
        if *name == server.me || !other.hears.contains(&sig.name) {
            continue;
        }
        // The member's server for the same tenant: a signal of one tenant
        // is never handed to another's.
        let other = &tenant_server(other, &server.tenant, true)
            .map_err(|(_, m)| format!("member `{name}`: {m}"))?;
        let id = format!("{}:{}", server.me, sig.id);
        let told = Signal::told(&sig.name, &sig.value, &id, sig.at, &sig.about);
        out.extend(deliver(other, &server.me, &told, &sig.by, &step)?);
    }
    Ok(out)
}

/// A signal another member said, taken by this one: kept in its inbox under
/// `id`, each workflow that listens begins a run under an id made from it,
/// and the runs that wait for it are played. Done twice for one id, it does
/// nothing the second time that the first did not already do. Answers what it
/// began or woke.
fn deliver(
    to: &Arc<Server>,
    from: &str,
    sig: &Signal,
    run: &str,
    step: &str,
) -> Result<Vec<Value>, String> {
    let mut out = vec![];
    let name = &to.me;
    let got = crate::received(
        &to.program,
        std::path::Path::new(&to.runs),
        &sig.name,
        &sig.value,
        &format!("{from}:{run}"),
        Some(&sig.id),
        sig.at,
        sig.about.clone(),
    )
    .map_err(|m| format!("member `{name}`: {m}"))?;
    for path in &got.waiting {
        if let Some(run) = path.file_stem().and_then(|s| s.to_str()) {
            spawn_run(to, run.to_string(), None);
            out.push(json!({"member": name, "woke": run}));
        }
    }
    for r in &got.begun {
        // (One of several signals says each of them itself.)
        let origin = match r.origin["from"] == "outside" {
            false => r.origin.clone(),
            true => json!({"signal": sig.name, "member": from, "run": run, "step": step,
                            "signals": [got.signal.brief()]}),
        };
        begin(
            to,
            &r.id,
            &r.workflow,
            r.inputs.clone(),
            json!({}),
            &r.role,
            origin,
        )
        .map_err(|m| format!("member `{name}`: {m}"))?;
        out.push(json!({"member": name, "workflow": r.workflow, "run": r.id}));
    }
    for (w, run) in &got.lives {
        out.push(json!({"member": name, "workflow": w, "run": run, "lives": true}));
    }
    for w in &got.gathered {
        out.push(json!({"member": name, "workflow": w, "gathered": true}));
    }
    Ok(out)
}

/// The server starts on this version: waiting runs on earlier ones move as
/// the policy says (`migrate waiting runs`), what was found is said, and the
/// versions no run is on any more are removed. Answers the signal to say
/// when this is a deployment not announced yet.
fn deploy_start(server: &Arc<Server>, tag: &str) -> Option<crate::deploy::Announce> {
    let runs = std::path::Path::new(&server.runs);
    let opts = crate::deploy::Options {
        auto: true,
        by: "auto".into(),
        ..Default::default()
    };
    match crate::deploy::deploy(&server.program, runs, &server.me, &opts) {
        Err(m) => {
            eprintln!("leash: {tag}deployment: {m}");
            None
        }
        Ok(out) => {
            for line in crate::deploy::summary(&server.program, &out) {
                println!("leash: {tag}{line}");
            }
            if !out.pass.moved.is_empty() {
                for plan in
                    crate::versions::prune(runs, Some(&server.program.plan), false, false).removed
                {
                    println!(
                        "leash: {tag}no run is on version {} any more: removed",
                        &plan[..12.min(plan.len())]
                    );
                }
            }
            out.announce
        }
    }
}

/// Says `version_deployed`: to this member, to the members of its process
/// that hear it, and, over a transport, to the workspace. Tried again until
/// it is handed over; the same id each time, so it is taken once.
fn announce(server: &Arc<Server>, a: crate::deploy::Announce) {
    let server = server.clone();
    std::thread::spawn(move || loop {
        match say_deployed(&server, &a) {
            Ok(()) => {
                let _ = crate::deploy::delivered(std::path::Path::new(&server.runs), &a.plan);
                return;
            }
            Err(m) => {
                eprintln!("leash: version deployed: {m}; it is tried again");
                std::thread::sleep(Duration::from_secs(2));
            }
        }
    });
}

fn say_deployed(server: &Arc<Server>, a: &crate::deploy::Announce) -> Result<(), String> {
    let member = a.value["member"].as_str().unwrap_or("server").to_string();
    let signal = crate::deploy::SIGNAL;
    let told = Signal::told(signal, &a.value, &a.id, a.at, &Default::default());
    if server.program.file.signal(signal).is_some() {
        deliver(server, &member, &told, "deploy", "deploy")?;
    }
    if let Some(r) = &server.remote {
        let env = transport::Envelope {
            id: a.id.clone(),
            signal: signal.to_string(),
            value: a.value.clone(),
            at: a.at,
            member,
            run: "deploy".into(),
            step: "deploy".into(),
            about: Default::default(),
        };
        r.transport.publish(
            &transport::subject_of(&r.workspace, signal),
            &a.id,
            &env.to_bytes(),
        )?;
    } else if let Some(peers) = server.peers.get() {
        for (name, other) in peers {
            if *name == server.me || !other.hears.contains(signal) {
                continue;
            }
            deliver(other, &member, &told, "deploy", "deploy")?;
        }
    }
    Ok(())
}

/// What a member that talks over a transport does besides what a member
/// does: publishes what its journals say, takes what the others say, and
/// says it is up. Each of the three goes on after a failure of the wire: the
/// journals and the inbox are what is kept, the wire is retried.
fn start_remote(server: &Arc<Server>) {
    let me = server.me.clone();
    let boot = server.clone();
    std::thread::spawn(move || {
        let r = boot.remote.as_ref().unwrap();
        let mut said = String::new();
        // The stream is made by whichever member is first: all ask for the same.
        while let Err(m) = r.transport.prepare(&r.workspace) {
            if m != said {
                eprintln!("leash: [{me}] the transport is not ready: {m}");
                said = m;
            }
            std::thread::sleep(Duration::from_secs(2));
        }
        boot.up.fetch_or(2, Ordering::SeqCst);
        eprintln!(
            "leash: [{me}] on {} as a member of {}",
            r.transport.describe(),
            r.workspace
        );
        // Taking: one durable consumer for each signal this member hears.
        for (signal, _) in heard(&boot.program) {
            let server = boot.clone();
            std::thread::spawn(move || consume(&server, &signal));
        }
        // Publishing.
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        *lock(&r.publish_now) = Some(tx);
        let server = boot.clone();
        std::thread::spawn(move || publish(&server, rx));
        // Saying it is up: the member does, once, not each of its tenants.
        if boot.tenant == "default" {
            let server = boot.clone();
            std::thread::spawn(move || beats(&server));
        }
    });
}

/// The signals a program hears that it has a declaration for, with how.
fn heard(program: &Program) -> Vec<(String, &'static str)> {
    let mut seen = HashSet::new();
    crate::workspace::facts(&program.file)
        .hears
        .into_iter()
        .filter(|h| program.file.signal(&h.signal).is_some())
        .filter(|h| seen.insert(h.signal.clone()))
        .map(|h| (h.signal, h.how))
        .collect()
}

/// Whether what this member says of a signal is for others to hear: it is
/// `public`, or one it took from another member.
fn for_others(program: &Program, signal: &str) -> bool {
    program.file.public.iter().any(|p| p == signal)
        || program
            .file
            .borrowed
            .iter()
            .any(|b| b.signal && b.name == signal)
}

fn publish(server: &Arc<Server>, wake: std::sync::mpsc::Receiver<()>) {
    let r = server.remote.as_ref().unwrap();
    let mut said = String::new();
    loop {
        let wanted = |s: &str| for_others(&server.program, s);
        match r.records.publish_all(
            r.transport.as_ref(),
            &r.workspace,
            &server.me,
            std::path::Path::new(&server.runs),
            &wanted,
        ) {
            Ok(n) => {
                said.clear();
                if n > 0 {
                    eprintln!("leash: [{}] published {n} signal(s)", server.me);
                }
            }
            Err(m) => {
                if m != said {
                    eprintln!("leash: [{}] {m}; it is tried again", server.me);
                    said = m;
                }
                std::thread::sleep(Duration::from_secs(2));
            }
        }
        // At once when a run says something; at the latest in a second, which
        // also finds what a process of another kind (`leash run`) wrote.
        let _ = wake.recv_timeout(Duration::from_secs(1));
    }
}

fn consume(server: &Arc<Server>, signal: &str) {
    let r = server.remote.as_ref().unwrap();
    // A tenant's consumer hears its tenant's subject and no other: the
    // filter is exact, and `pump` refuses what comes by another subject.
    let durable = transport::durable_for(&server.me, signal, &server.tenant);
    let filter = transport::subject_for(&r.workspace, &server.tenant, signal);
    let mut said = String::new();
    loop {
        let mut consumer = match r.transport.consumer(&r.workspace, &durable, &filter) {
            Ok(c) => c,
            Err(m) => {
                if m != said {
                    eprintln!("leash: [{}] cannot listen for `{signal}`: {m}", server.me);
                    said = m;
                }
                std::thread::sleep(Duration::from_secs(2));
                continue;
            }
        };
        loop {
            // A member that stops takes nothing more: what it has not
            // acknowledged is offered again, to it or to the next one.
            if crate::serve_ops::draining() {
                std::thread::sleep(Duration::from_secs(1));
                continue;
            }
            let take = |env: &transport::Envelope| take_remote(server, env);
            match transport::pump(
                consumer.as_mut(),
                Duration::from_secs(1),
                r.transport.as_ref(),
                &r.records,
                &r.workspace,
                &server.me,
                &take,
            ) {
                Ok(true) => {
                    r.taken.fetch_add(1, Ordering::SeqCst);
                }
                Ok(false) => {}
                Err(m) => {
                    eprintln!("leash: [{}] listening for `{signal}`: {m}", server.me);
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
        }
    }
}

/// One signal off the wire, taken: held to the declared type first, then kept,
/// begun and woken (`deliver`), under the id it came with.
fn take_remote(server: &Arc<Server>, env: &transport::Envelope) -> transport::Taken {
    use transport::Refusal;
    let by = format!("{}:{}", env.member, env.run);
    crate::inbox::signal_for(
        &server.program.file,
        &env.signal,
        &env.value,
        &env.id,
        &by,
        env.at,
    )
    .map_err(Refusal::Dead)?;
    let told = Signal::told(&env.signal, &env.value, &env.id, env.at, &env.about);
    deliver(server, &env.member, &told, &env.run, &env.step).map_err(Refusal::Retry)
}

fn beats(server: &Arc<Server>) {
    let r = server.remote.as_ref().unwrap();
    loop {
        let info = transport::presence_info(
            &server.me,
            &server.program.plan,
            server.program.file.workflows.len(),
        );
        if let Err(m) = r.transport.beat(&r.workspace, &server.me, &info) {
            // Who is up is kept in memory there: a transport that started
            // again has nowhere to write it until it is made again.
            let _ = r.transport.prepare(&r.workspace);
            eprintln!("leash: [{}] cannot say it is up: {m}", server.me);
        }
        std::thread::sleep(transport::BEAT_EVERY);
    }
}

/// The `x-request-id` line of a head written by hand, or nothing.
fn request_id_header() -> String {
    crate::serve_ops::request_id()
        .map(|id| format!("x-request-id: {id}\r\n"))
        .unwrap_or_default()
}

/// Streams the journal as it grows, one event per line, until the run ends
/// or the reader leaves. Each event's SSE id is its place in the journal;
/// a reader that comes back with `Last-Event-ID: N` is sent what follows N.
/// The file is read from where the last look ended, and looked at again only
/// when it grew: an open feed costs a `stat` every 200 ms, not a read.
///
/// `still` is asked every second whether the caller may go on reading: a
/// feed opened with a token taken back since is told so and closed.
fn events(
    mut stream: &Conn,
    path: &str,
    after: usize,
    still: &dyn Fn() -> bool,
) -> std::io::Result<()> {
    crate::serve_ops::streaming(200);
    write!(
        stream,
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncache-control: no-cache\r\nconnection: close\r\n{}\r\n",
        request_id_header()
    )?;
    // Said at once: a proxy or a client waiting for its first bytes knows
    // the feed is open.
    write!(stream, ": open\n\n")?;
    stream.flush()?;
    let mut journal = crate::aloud::Tail::new(path);
    // The pieces of the models' answers, where the run is streamed: sent as
    // `token` events with no id, so a reader's place in the run is still
    // counted in its events alone. A reader that resumes is not sent again
    // the pieces that were there before it came back.
    let mut pieces = crate::aloud::Tail::new(&format!("{path}.stream"));
    if after > 0 {
        pieces.skip_all();
    }
    let mut n = 0usize;
    let mut idle = 0u32;
    let mut beat = 0u32;
    loop {
        beat += 1;
        if beat.is_multiple_of(5) && !still() {
            write!(
                stream,
                "event: revoked\ndata: {{\"error\": \"the token this feed was opened with was taken back\"}}\n\n"
            )?;
            stream.flush()?;
            return Ok(());
        }
        let mut wrote = false;
        let mut ended = false;
        // The journal is read first: the words written before an event of it
        // are then there to be sent before it.
        let lines = journal.more();
        for (piece, line) in crate::aloud::together(lines, pieces.more()) {
            if piece {
                write!(stream, "event: token\ndata: {line}\n\n")?;
                wrote = true;
                continue;
            }
            if line.trim().is_empty() {
                continue;
            }
            n += 1;
            if n <= after {
                continue;
            }
            // The id is the event's place in the run: a reader can resume from it.
            write!(stream, "id: {n}\ndata: {line}\n\n")?;
            wrote = true;
            ended |= line.contains("\"kind\":\"run.done\"")
                || line.contains("\"kind\":\"run.failed\"")
                || line.contains("\"kind\":\"run.cancelled\"");
        }
        if ended {
            stream.flush()?;
            return Ok(());
        }
        if wrote {
            idle = 0;
        } else {
            idle += 1;
            // A comment every 5 seconds of quiet: it costs nothing, keeps
            // proxies from closing the line, and finds a reader who left.
            if idle.is_multiple_of(25) {
                write!(stream, ": waiting\n\n")?;
            }
        }
        stream.flush()?;
        std::thread::sleep(Duration::from_millis(200));
    }
}

// ---- a workflow reached from outside: the endpoint contract ----

/// Whether a token opens an endpoint: its own key, or the server's.
fn allowed(server: &Server, e: &Expose, token: Option<&str>) -> bool {
    let_in(server, e, token).is_ok()
}

/// Why a caller is not let in: what it came with is not good, or whether it
/// is cannot be known now.
enum Shut {
    Token(String),
    Away(String),
}

/// The endpoint as the bearer of a token finds it: where its callers sign in,
/// it knows who they are.
fn let_in(server: &Server, e: &Expose, token: Option<&str>) -> Result<Expose, Shut> {
    let_in_at(server, &server.tenant, e, token)
}

/// The same at the address of a tenant, which may have no server yet.
fn let_in_at(
    server: &Server,
    tenant: &str,
    e: &Expose,
    token: Option<&str>,
) -> Result<Expose, Shut> {
    if e.open {
        return Ok(e.clone());
    }
    let no = |m: &str| Shut::Token(m.to_string());
    let Some(s) = &e.signed_in else {
        let token = token.ok_or_else(|| no(""))?;
        let good = server
            .keys
            .get(&e.path)
            .is_some_and(|k| endpoint::same_token(token, k))
            || server
                .token
                .as_deref()
                .is_some_and(|t| server_token(token, t));
        return good.then(|| e.clone()).ok_or_else(|| no(""));
    };
    // The server's own token is nobody's: here somebody signs in.
    let token = token.ok_or_else(|| no(""))?;
    let (Some(issuer), Some(audience)) = (s.issuer.now(), s.audience.now()) else {
        return Err(Shut::Away(
            "this server does not know where its callers sign in".into(),
        ));
    };
    let who = if page_sign_in::is(token) {
        let runs = std::path::Path::new(&server.secret.runs);
        let at = session_at(tenant, e);
        page_sign_in::person(runs, token, &at, &issuer, crate::inbox::now_ms())
            .filter(|_| e.page)
            .ok_or_else(|| no("you are not signed in here any more"))?
    } else {
        use crate::signed::{asked, person, No};
        let certs = crate::tls::Certs::of(&server.program.file);
        let get = |u: &str| crate::signed::get(&certs, u);
        let request =
            |u: &str, h: Option<&str>, f: Option<&str>| crate::signed::request(&certs, u, h, f);
        let who = match s.introspect.as_ref().map(|i| i.now()) {
            None => person(&issuer, &audience, token, &get),
            Some(Some(how)) => asked::person(&issuer, &audience, token, &how, &request),
            Some(None) => Err(No::Away("a variable of `introspect` is not set".into())),
        };
        let who = who.map_err(|why| match why {
            No::Token(m) => Shut::Token(m),
            No::Away(m) => Shut::Away(m),
        })?;
        let bearer = Some(crate::signed::Bearer(token.to_string()));
        crate::signed::Person { bearer, ..who }
    };
    of_this_tenant(tenant, s, &who)?;
    Ok(Expose {
        who: Some(Arc::new(who)),
        ..e.clone()
    })
}

/// The door a session on a page is for.
fn session_at(tenant: &str, e: &Expose) -> String {
    format!("{tenant} {}", e.path)
}

/// The session a page's call comes with: its cookie, where the call says that
/// it is the page's. A cookie goes along with whatever a browser asks of this
/// host, whoever wrote what asks; the header is only the page's to send.
fn session_of(req: &Request, e: &Expose) -> Option<String> {
    if !e.page || e.signed_in.is_none() || !req.headers.contains_key(page_sign_in::FROM_PAGE) {
        return None;
    }
    let https = public_base(req).starts_with("https://");
    let name = page_sign_in::cookie(&e.under, &e.path, https);
    let session = page_sign_in::sent(req.headers.get("cookie"), &name)?;
    page_sign_in::is(session).then(|| session.to_string())
}

/// How a page is known where people sign in to it, now.
fn page_client(req: &Request, e: &Expose) -> Result<page_sign_in::Client, String> {
    let s = e.signed_in.as_ref().ok_or("nobody signs in here")?;
    let unset = || "this server does not know where its callers sign in".to_string();
    let secret = match &e.opens.secret {
        None => None,
        Some(var) => {
            let held = std::env::var(var).ok().map(|v| v.trim().to_string());
            Some(
                held.filter(|v| !v.is_empty())
                    .ok_or_else(|| format!("`{var}` is not set"))?,
            )
        }
    };
    Ok(page_sign_in::Client {
        issuer: s.issuer.now().ok_or_else(unset)?,
        client: (e.opens.client.as_ref().unwrap_or(&s.audience).now()).ok_or_else(unset)?,
        secret,
        scopes: e.opens.scopes.clone(),
        back: format!("{}{}/{SIGNED_IN}", public_base(req), e.at()),
    })
}

/// Where a person goes to sign in, comes back to, and signs out, under the
/// path of the page.
const SIGN_IN: &str = "sign-in";
const SIGNED_IN: &str = "signed-in";
const SIGN_OUT: &str = "sign-out";

/// Signing in to the page of an endpoint, and out: `None` where the call is
/// for something else.
fn signs_in(
    server: &Arc<Server>,
    stream: &Conn,
    req: &Request,
    e: &Expose,
    rest: &[&str],
) -> Option<std::io::Result<()>> {
    let s = e.signed_in.as_ref().filter(|_| e.page)?;
    let https = public_base(req).starts_with("https://");
    let name = page_sign_in::cookie(&e.under, &e.path, https);
    let (begun, at) = (format!("{name}-in"), session_at(&server.tenant, e));
    let now = crate::inbox::now_ms();
    let secret = match server.secret.get() {
        Ok(secret) => secret,
        Err(m) => return Some(respond(stream, 500, &json!({"error": m}))),
    };
    let runs = std::path::Path::new(&server.secret.runs);
    let asked = |k: &str| query_value(&req.query, k).map(decoded);
    let goes = |to: String, cookies: Vec<String>| {
        let mut all = vec![("location", to), ("cache-control", "no-store".to_string())];
        all.extend(cookies.into_iter().map(|c| ("set-cookie", c)));
        respond_with(stream, 303, &json!({}), &all)
    };
    let kept = page_sign_in::sent(req.headers.get("cookie"), &begun);
    let refused = |n: page_sign_in::Not, to: &str| {
        if let Some(why) = &n.logged {
            eprintln!(
                "leash: {}: a person could not sign in on the page: {why}",
                e.path
            );
        }
        let mut all = crate::page::HEADERS.to_vec();
        let gone = page_sign_in::set(&begun, "", 0, true);
        all.push(("set-cookie", &gone));
        let text = crate::page::not_signed_in(&n.told, to);
        respond_text(stream, n.status, "text/html; charset=utf-8", &text, &all)
    };
    let broken = |status: u16, why: String| {
        page_sign_in::Not {
        status,
        told: "Nobody can sign in here now. Whoever runs this page finds the reason in the log of its server.".into(),
        logged: Some(why),
    }
    };
    let certs = crate::tls::Certs::of(&server.program.file);
    let get = |u: &str| crate::signed::get(&certs, u);
    let ask = |u: &str, h: Option<&str>, f: Option<&str>| crate::signed::request(&certs, u, h, f);
    match (req.method.as_str(), rest) {
        ("GET", [SIGN_IN]) => {
            let to = asked("to").unwrap_or_default();
            let anew = asked("anew").is_some();
            let sent = page_client(req, e)
                .map_err(|why| broken(500, why))
                .and_then(|c| {
                    page_sign_in::begin(&c, secret, &at, &to, anew, now, &get)
                        .map_err(|why| broken(503, why))
                });
            Some(match sent {
                Ok((url, kept)) => goes(url, vec![page_sign_in::set(&begun, &kept, 600, true)]),
                Err(n) => refused(n, &to),
            })
        }
        ("GET", [SIGNED_IN]) => {
            let lasts = e.opens.lasts.as_deref().and_then(crate::expr::duration_ms);
            let lasts = lasts.map_or(page_sign_in::LASTS_MS, |ms| ms as u64);
            let done = page_client(req, e)
                .map_err(|why| broken(500, why))
                .and_then(|c| {
                    page_sign_in::finish(&c, s, secret, &at, kept, &asked, now, &get, &ask)
                })
                .and_then(|(who, to)| {
                    of_this_tenant(&server.tenant, s, &who).map_err(|_| page_sign_in::Not {
                        status: 403,
                        told: format!(
                            "{} has no place here: this address is another organization's.",
                            page_sign_in::called(&who)
                        ),
                        logged: None,
                    })?;
                    let session = page_sign_in::open(runs, &at, &who, lasts, now)
                        .map_err(|why| broken(500, why))?;
                    Ok((session, to))
                });
            Some(match done {
                Ok((session, to)) => {
                    let page = e.path.rsplit('/').next().unwrap_or("");
                    let cookies = vec![
                        page_sign_in::set(&name, &session, lasts / 1000, false),
                        page_sign_in::set(&begun, "", 0, true),
                    ];
                    goes(format!("../{page}{to}"), cookies)
                }
                Err(n) => refused(n, &page_sign_in::was_at(kept)),
            })
        }
        ("POST", [SIGN_OUT]) => {
            if let Some(session) = session_of(req, e) {
                page_sign_in::close(runs, &session);
            }
            let gone = page_sign_in::set(&name, "", 0, false);
            Some(respond_with(
                stream,
                200,
                &json!({}),
                &[("set-cookie", gone)],
            ))
        }
        _ => None,
    }
}

/// People of every tenant may sign in at one place: whom a tenant's door is
/// for, their token says, by the claim the program names.
fn of_this_tenant(
    here: &str,
    s: &crate::ast::SignedIn,
    who: &crate::signed::Person,
) -> Result<(), Shut> {
    let Some(claim) = &s.tenant else {
        return match here {
            crate::tenant::DEFAULT => Ok(()),
            _ => Err(Shut::Token(
                "this program does not say which claim names a person's tenant (`signed_in: … for … tenant \"org_id\"`), so a tenant's own address takes nobody".into(),
            )),
        };
    };
    let v = crate::signed::claim(&who.claims, claim);
    let its = |v: &Value| v.as_str() == Some(here);
    let of_it = match v {
        Value::Null => here == crate::tenant::DEFAULT,
        Value::Array(all) => all.iter().any(its),
        one => its(one),
    };
    of_it.then_some(()).ok_or_else(|| {
        Shut::Token(format!(
            "its `{claim}` is not the tenant of this address (/tenants/<tenant>/...)"
        ))
    })
}

/// What a caller that is not let in is told: the status, the words, and the
/// header that says how to be (RFC 6750; RFC 9728, which an MCP client reads
/// to find where its person signs in).
fn shut_out(
    req: &Request,
    e: &Expose,
    at: &str,
    shut: &Shut,
    headers: &mut Vec<(&'static str, String)>,
) -> (u16, String) {
    let Some(s) = &e.signed_in else {
        headers.push(("www-authenticate", "Bearer".into()));
        // Which of the two is no secret: whoever asks knows what it sent.
        let why = match req.token {
            None => "takes a bearer token: `Authorization: Bearer ...`",
            Some(_) => "takes another bearer token than the one it was sent",
        };
        return (401, why.into());
    };
    let issuer = crate::net::hide(&s.issuer.now().unwrap_or_default());
    match shut {
        Shut::Away(why) => {
            eprintln!("leash: {}: a caller could not be let in: {why}", e.path);
            headers.push(("retry-after", "20".into()));
            (
                503,
                format!(
                    "cannot know its callers now: {issuer}, where they sign in, does not answer"
                ),
            )
        }
        Shut::Token(why) => {
            let mut said = format!(
                "Bearer resource_metadata=\"{}{}/{RESOURCE}{at}\"",
                public_base(req),
                req.under
            );
            if !why.is_empty() {
                let plain: String = why.chars().filter(|c| c.is_ascii() && *c != '"').collect();
                said = format!("{said}, error=\"invalid_token\", error_description=\"{plain}\"");
            }
            headers.push(("www-authenticate", said));
            let mut told = format!(
                "takes the token of who signed in at {issuer}: `Authorization: Bearer ...`"
            );
            if !why.is_empty() {
                told = format!("{told}. This one does not do: {why}");
            }
            (401, told)
        }
    }
}

/// Where a server says which sign-in an address of it takes (RFC 9728).
const RESOURCE: &str = ".well-known/oauth-protected-resource";

/// `/.well-known/oauth-protected-resource/desk`: who may sign in for `/desk`.
fn resource_card(server: &Server, req: &Request) -> Option<Value> {
    let at = req.path.trim_start_matches('/').strip_prefix(RESOURCE)?;
    let file = &server.program.file;
    let tools = tools_of(server);
    let its = |e: &Expose| e.signed_in.as_ref()?.issuer.now();
    // Asked for with no path, it is that of the tools.
    let at = match at.trim_end_matches('/') {
        "" => mcp::PATH,
        at => at,
    };
    let mut from: Vec<String> = if at == mcp::PATH {
        tools.iter().filter_map(|(_, e)| its(e)).collect()
    } else {
        let doors = endpoint::all(file).into_iter().map(|(_, e)| e);
        let routes = endpoint::routes(file).into_iter().map(|(_, r)| &r.door);
        doors
            .filter(|e| e.path == at)
            .chain(routes.filter(|e| e.path.split_once(' ').is_some_and(|(_, p)| p == at)))
            .filter_map(its)
            .collect()
    };
    from.sort();
    from.dedup();
    (!from.is_empty()).then(|| {
        json!({
            "resource": format!("{}{}{at}", public_base(req), req.under),
            "authorization_servers": from,
            "bearer_methods_supported": ["header"],
        })
    })
}

/// Reads the keys of the places callers sign in at, beside everything else,
/// and says of one that does not answer: better now than to the first caller.
fn try_the_sign_ins(server: &Arc<Server>, tag: &str) {
    let file = &server.program.file;
    let doors = endpoint::all(file).into_iter().map(|(_, e)| e);
    let routes = endpoint::routes(file).into_iter().map(|(_, r)| &r.door);
    let mut all: Vec<(String, Option<crate::signed::asked::Asking>)> = doors
        .chain(routes)
        .filter_map(|e| e.signed_in.as_ref())
        .filter_map(|s| Some((s.issuer.now()?, s.introspect.as_ref().and_then(|i| i.now()))))
        .collect();
    let of = |a: &(String, Option<crate::signed::asked::Asking>)| {
        let how = a.1.as_ref();
        (a.0.clone(), how.map(|h| (h.client.clone(), h.at.clone())))
    };
    all.sort_by_key(of);
    all.dedup_by_key(|a| of(a));
    let tag = tag.to_string();
    let certs = crate::tls::Certs::of(file);
    if !all.is_empty() {
        std::thread::spawn(move || {
            let get = |u: &str| crate::signed::get(&certs, u);
            let request =
                |u: &str, h: Option<&str>, f: Option<&str>| crate::signed::request(&certs, u, h, f);
            for (at, how) in all {
                use crate::signed::{asked, ready};
                let there = match &how {
                    None => ready(&at, &get),
                    Some(how) => asked::ready(&at, how, &request),
                };
                if let Err(why) = there {
                    eprintln!(
                        "leash: {tag}{}, where callers sign in, cannot be read, and until it can nobody is let in there: {why}",
                        crate::net::hide(&at)
                    );
                }
            }
        });
    }
}

/// Whether a request is one an application makes, and not a page in a
/// browser doing it for someone else. A server with no token is open to
/// whoever can reach it; a browser on this machine reaches `127.0.0.1` as
/// easily as its owner does, so a page of any site could start runs and
/// answer their questions (a form posted as plain text, or another name
/// pointed at this address). A browser says where the page came from
/// (`Origin`, `Sec-Fetch-Site`); the owner's routes serve no page, so what
/// comes with one is refused. On this machine's own address, a name that is
/// not this machine's is refused too.
fn open_route_ok(server: &Server, req: &Request) -> bool {
    let browser = req.headers.contains_key("origin")
        || req
            .headers
            .get("sec-fetch-site")
            .is_some_and(|v| v != "none" && v != "same-origin");
    (!browser || from_own_page(req)) && (!server.loopback || host_is_here(req))
}

/// Whether a call was made by the page this server serves (`--view yes`): the
/// browser says it comes from the very address it was sent to. A site can
/// point a name of its own at this machine, and its page is then from "the
/// same address" too: so only `localhost` or an address in figures will do.
fn from_own_page(req: &Request) -> bool {
    if !crate::serve_ops::settings().view {
        return false;
    }
    let (Some(origin), Some(host)) = (req.headers.get("origin"), req.headers.get("host")) else {
        return false;
    };
    let its_own = origin
        .split_once("://")
        .is_some_and(|(_, at)| at.eq_ignore_ascii_case(host));
    let same_site = req
        .headers
        .get("sec-fetch-site")
        .is_none_or(|v| v == "same-origin");
    let name = host_name(host);
    its_own
        && same_site
        && (name.eq_ignore_ascii_case("localhost") || name.parse::<std::net::IpAddr>().is_ok())
}

/// The name in a `Host` header: no port, and no brackets.
fn host_name(host: &str) -> &str {
    let name = match host.rsplit_once(':') {
        Some((name, port)) if port.chars().all(|c| c.is_ascii_digit()) => name,
        _ => host,
    };
    name.trim_matches(['[', ']'])
}

fn host_is_here(req: &Request) -> bool {
    req.headers.get("host").is_none_or(|h| {
        let name = host_name(h);
        name.eq_ignore_ascii_case("localhost")
            || name
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    })
}

/// Whether a request was made on this machine, by a program of it: it comes
/// from this machine's own address, was not passed on by a proxy, and was
/// not sent by a page in a browser (which reaches `127.0.0.1` as easily as
/// its owner does, and may have been told by another name that it is here).
fn from_here(req: &Request) -> bool {
    let passed_on = ["x-forwarded-for", "forwarded", "x-real-ip", "via"]
        .iter()
        .any(|h| req.headers.contains_key(*h))
        || (req.headers.contains_key("origin") && !from_own_page(req));
    let host_here = host_is_here(req);
    req.peer.is_none_or(|ip| ip.is_loopback()) && !passed_on && host_here
}

/// Who is asking, for the count of what each caller begins: the address the
/// request came from, or, when that is a proxy on this machine, the one the
/// proxy says it came from.
fn caller(req: &Request) -> String {
    let peer = req.peer.map(|ip| ip.to_string()).unwrap_or_default();
    if req.peer.is_some_and(|ip| ip.is_loopback()) {
        if let Some(last) = req
            .headers
            .get("x-forwarded-for")
            .and_then(|v| v.rsplit(',').next())
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
        {
            return last;
        }
    }
    peer
}

/// `--rate-limit`: one more call of the owner's routes by this caller, which
/// is its token and the role it acts as, or, with no token, its address.
/// Over the rate, 429 and when to come back.
fn over_rate(stream: &Conn, req: &Request) -> Option<std::io::Result<()>> {
    let role = query_value(&req.query, "as")
        .map(decoded)
        .or_else(|| req.body["as"].as_str().map(String::from))
        .unwrap_or_default();
    let who = match &req.token {
        Some(t) => {
            use sha2::{Digest, Sha256};
            // Never the token itself in memory longer than the request.
            let h: String = Sha256::digest(t.as_bytes())
                .iter()
                .take(8)
                .map(|b| format!("{b:02x}"))
                .collect();
            format!("token {h} as {role}")
        }
        None => format!("address {}", caller(req)),
    };
    let secs = crate::serve_ops::take_rate(&who).err()?;
    Some(respond_with(
        stream,
        429,
        &json!({"error": format!("too many calls: at most {} a second (--rate-limit); try again in {secs}s", crate::serve_ops::settings().rate.map(|r| r.per_sec).unwrap_or(0.0)), "retry_after": secs}),
        &[("retry-after", secs.to_string())],
    ))
}

/// What a browser is told so that a page of an allowed origin may call.
fn cors(e: &Expose, req: &Request) -> Vec<(&'static str, String)> {
    let Some(origin) = req.headers.get("origin") else {
        return vec![];
    };
    let any = e.origins.iter().any(|o| o == "*");
    if !any && !e.origins.iter().any(|o| o == origin) {
        // Its own page calls it too, and needs no leave to read the answer.
        return match of_its_page(e, req) {
            true => vec![("vary", "origin".into())],
            false => vec![],
        };
    }
    vec![
        (
            "access-control-allow-origin",
            if any { "*".into() } else { origin.clone() },
        ),
        ("vary", "origin".into()),
        (
            "access-control-expose-headers",
            "location, retry-after".into(),
        ),
    ]
}

/// The headers a page that may call may send: those the server reads, and what
/// else its browser asks leave for. The page was let in by the program; what
/// it says beside is no more than any other client can say.
fn may_send(req: &Request, read: &str) -> String {
    let token = |h: &str| {
        !h.is_empty()
            && h.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    };
    let asked = req.headers.get("access-control-request-headers");
    let mut all: Vec<String> = read.split(", ").map(String::from).collect();
    for h in asked.map_or("", |a| a.as_str()).split(',').take(64) {
        let h = h.trim().to_ascii_lowercase();
        if token(&h) && !all.contains(&h) {
            all.push(h);
        }
    }
    all.join(", ")
}

/// Whether a call was made by the page this endpoint is (`page: yes`): the
/// browser says it comes from the very address it was sent to, or from the one
/// `LEASH_PUBLIC_URL` says is this server's. A site can point a name of its
/// own at a machine that only its neighbours can reach, and is then "the same
/// address" too. It has no key: so where there is none to have, only a name
/// the server is known by will do, `localhost`, or an address in figures.
fn of_its_page(e: &Expose, req: &Request) -> bool {
    let page = e.page || e.from_pages;
    let (true, Some(origin)) = (page, req.headers.get("origin")) else {
        return false;
    };
    let from_elsewhere = req
        .headers
        .get("sec-fetch-site")
        .is_some_and(|v| v != "same-origin");
    if from_elsewhere {
        return false;
    }
    let public = std::env::var("LEASH_PUBLIC_URL").unwrap_or_default();
    let known = public
        .trim()
        .split_once("://")
        .map(|(scheme, at)| format!("{scheme}://{}", at.split('/').next().unwrap_or(at)));
    if known.is_some_and(|k| k.eq_ignore_ascii_case(origin)) {
        return true;
    }
    let Some(host) = req.headers.get("host") else {
        return false;
    };
    let name = host_name(host);
    origin
        .split_once("://")
        .is_some_and(|(_, at)| at.eq_ignore_ascii_case(host))
        && (!e.open
            || name.eq_ignore_ascii_case("localhost")
            || name.parse::<std::net::IpAddr>().is_ok())
}

/// Whether what asks is a browser that goes to this address, and not a
/// program that calls it: it says that it reads pages.
fn goes_there(req: &Request) -> bool {
    req.headers
        .get("accept")
        .is_some_and(|a| a.split(',').any(|t| t.trim().starts_with("text/html")))
}

/// The id of a run begun through an endpoint: it says which endpoint, and
/// nothing else that could be guessed.
fn exposed_id(server: &Server, e: &Expose, key: Option<(&str, &str)>) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let hex = |bytes: &[u8], n: usize| -> String {
        bytes.iter().take(n).map(|b| format!("{b:02x}")).collect()
    };
    let mut h = Sha256::new();
    h.update(server.secret.get()?);
    h.update(e.path.as_bytes());
    match key {
        // Asked twice under one key by one caller, a run is begun once.
        Some((key, who)) => {
            h.update(b"\0key\0");
            h.update(who.as_bytes());
            h.update(b"\0");
            h.update(key.as_bytes());
        }
        None => {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            h.update(now.to_le_bytes());
            h.update(server.counter.fetch_add(1, Ordering::SeqCst).to_le_bytes());
        }
    }
    Ok(format!("{}{}", exposed_prefix(e), hex(&h.finalize(), 16)))
}

/// What the id of every run of an endpoint begins with. Where its callers
/// sign in, those of one person: another's is no run at all to them.
fn exposed_prefix(e: &Expose) -> String {
    use sha2::{Digest, Sha256};
    let d = Sha256::digest(e.path.as_bytes());
    let its = format!("e{:02x}{:02x}{:02x}{:02x}-", d[0], d[1], d[2], d[3]);
    match (&e.signed_in, &e.who) {
        (None, _) => its,
        (_, Some(who)) => {
            let mut h = Sha256::new();
            h.update((who.issuer.len() as u64).to_le_bytes());
            h.update(who.issuer.as_bytes());
            h.update(who.subject.as_bytes());
            let d = h.finalize();
            let hex: String = d.iter().take(12).map(|b| format!("{b:02x}")).collect();
            format!("{its}{hex}")
        }
        // Nobody is known: no id has such a letter.
        (Some(_), None) => format!("{its}?"),
    }
}

/// The journal of a run of this endpoint. A run of another endpoint, or one
/// begun by the application, is no run at all here.
fn exposed_run(server: &Server, e: &Expose, id: &str) -> Option<String> {
    // Who made the pass answers for the run being one to look at here.
    if let Some(one) = &e.pass {
        let path = (one == id).then(|| journal_path(server, id)).flatten()?;
        let began = first_line(&path)?;
        let of = began["data"]["workflow"].as_str().unwrap_or("");
        let mut wfs = endpoint::all(&server.program.file).into_iter();
        return wfs
            .any(|(w, x)| w.name == of && x.path == e.path)
            .then_some(path);
    }
    id.starts_with(&exposed_prefix(e))
        .then(|| journal_path(server, id))
        .flatten()
}

/// The runs of an endpoint, each with when it last moved, in no order.
fn runs_of(server: &Server, e: &Expose) -> Vec<(u64, String)> {
    let prefix = exposed_prefix(e);
    std::fs::read_dir(&server.runs)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|f| {
            let name = f.file_name().to_string_lossy().to_string();
            let id = name.strip_suffix(".jsonl")?;
            id.starts_with(&prefix)
                .then(|| (moved_at(&f.path().to_string_lossy()), id.to_string()))
        })
        .collect()
}

/// Where a page of runs left off: when the last one moved, and its id.
fn place(t: &str) -> Option<(u64, String)> {
    let (at, id) = t.split_once(':')?;
    Some((at.parse().ok()?, id.to_string()))
}

/// Why a start was refused: the status, the words, and how long to wait.
type Refusal = (u16, String, Option<u64>);

/// Begins a run for a caller of an endpoint, or finds the one its key
/// already began. Answers the run's id and whether it is new.
#[allow(clippy::too_many_arguments)]
fn start_exposed(
    server: &Arc<Server>,
    wf: &Workflow,
    e: &Expose,
    inputs: &Value,
    key: Option<&str>,
    who: &str,
    token: Option<&str>,
    by: Value,
) -> Result<(String, bool), Refusal> {
    let file = &server.program.file;
    let inputs = match inputs {
        Value::Null => json!({}),
        Value::Object(_) => inputs.clone(),
        _ => {
            return Err((
                400,
                "`inputs` is an object: {\"inputs\": {name: value}}".into(),
                None,
            ))
        }
    };
    // Who works is the program's to say.
    let given: Vec<&str> = inputs
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, _)| k.as_str())
        .collect();
    if let Some(p) = wf
        .params
        .iter()
        .find(|p| given.contains(&p.name.as_str()) && crate::expr::holds_agent(&p.ty, file))
    {
        return Err((
            400,
            format!("`{}` is not a caller's to give: it says who works", p.name),
            None,
        ));
    }
    // Who asks is known, and not a caller's to say.
    if let Some(name) = given.iter().find(|n| e.knows(n)) {
        return Err((
            400,
            format!("`{name}` is not a caller's to give: it is read from what they signed in with"),
            None,
        ));
    }
    let mut inputs = inputs;
    match endpoint::known_inputs(file, wf, e) {
        Ok(known) => {
            if let Some(m) = inputs.as_object_mut() {
                m.extend(known);
            }
        }
        Err(m) => return Err((403, m, None)),
    }
    // One person is one caller, from wherever they ask and whatever token
    // they come with.
    let person = e
        .who
        .as_ref()
        .map(|w| format!("{} {}", w.issuer, w.subject));
    let who = person.as_deref().unwrap_or(who);
    let token = token.filter(|_| person.is_none());
    // A file is sent, never named: what this machine has is not a caller's to
    // read, nor to find out.
    let (inputs, parcel) = crate::sent::inputs(file, wf, &inputs).map_err(|m| (400, m, None))?;
    if let Err(m) = crate::runtime::may_begin(
        file,
        wf,
        &inputs,
        &json!({}),
        &e.role,
        crate::inbox::now_ms(),
    )
    .and_then(|()| crate::secrets::may_be(file, wf, &inputs))
    {
        let code = if crate::runtime::not_for_role(&m) {
            403
        } else {
            400
        };
        return Err((code, m, None));
    }
    if let Some(k) = key {
        if k.is_empty() || k.len() > 200 || k.chars().any(|c| c.is_control()) {
            return Err((
                400,
                "an `Idempotency-Key` is 1 to 200 characters, none of them a control character"
                    .into(),
                None,
            ));
        }
    }
    // Under a key, the caller is whoever holds the token, or the address.
    let id = exposed_id(server, e, key.map(|k| (k, token.unwrap_or(who))))
        .map_err(|m| (500, m, None))?;
    let path = format!("{}/{id}.jsonl", server.runs);
    if key.is_some() && std::path::Path::new(&path).exists() {
        // Begun already: the same question gets the same run; another
        // question under the same key is a mistake, and is said.
        let first = crate::journal::text(&path)
            .ok()
            .and_then(|t| t.lines().next().map(String::from))
            .and_then(|l| serde_json::from_str::<Value>(&l).ok());
        if let Some(first) = first {
            let runs = std::path::Path::new(&server.runs);
            let given = crate::secrets::named_inputs(file, wf, &inputs, Some(runs));
            if !crate::expr::same(&first["data"]["inputs"], &given, file) {
                let why = match key.is_some_and(|k| k.starts_with("ag-ui:")) {
                    true => "this `threadId` and `runId` began a run with other messages: a new message takes a new `runId`",
                    false => "this `Idempotency-Key` began a run with other inputs: a new question takes a new key",
                };
                return Err((409, why.into(), None));
            }
        }
        spawn_run(server, id.clone(), None);
        return Ok((id, false));
    }
    // One lives already for what this one would be of. Its caller is shown it
    // where every caller has the endpoint's key, and it began here.
    match one_lives(server, &wf.name, &inputs, &id) {
        Ok(None) => {}
        Ok(Some(run))
            if (e.key.is_some() || e.who.is_some()) && run.starts_with(&exposed_prefix(e)) =>
        {
            return Ok((run, false))
        }
        Ok(Some(_)) => {
            return Err((
                409,
                format!("a run of `{}` for this is under way already", wf.name),
                None,
            ))
        }
        Err(m) => return Err((asked_code(&m), m, None)),
    }
    // Counted here: looking at a run costs nothing, beginning one does.
    if let Err(secs) = lock(&server.limiter).take(e, who) {
        let (n, per) = e.limit.clone().unwrap_or((0, String::new()));
        return Err((
            429,
            format!(
                "this endpoint begins {n} run(s) per {per} for one caller: ask again in {secs}s"
            ),
            Some(secs),
        ));
    }
    // Only now: a call that is refused leaves no file.
    parcel.keep().map_err(|m| (500, m, None))?;
    let mut origin = json!({"endpoint": e.path});
    for (k, v) in by.as_object().into_iter().flatten() {
        origin[k.as_str()] = v.clone();
    }
    if let Some(who) = &e.who {
        lock(&server.starters).insert(id.clone(), who.subject.clone());
    }
    begin(server, &id, &wf.name, inputs, json!({}), &e.role, origin)
        .map_err(|m| (begin_code(&m), m, None))?;
    Ok((id, true))
}

/// The run as its caller sees it, once it is over or asks the caller
/// something, or the wait is. One that waits for a signal, a moment or
/// somebody else may go on while the caller waits.
fn view_after(file: &crate::ast::File, path: &str, id: &str, e: &Expose, wait: Duration) -> Value {
    let until = std::time::Instant::now() + wait;
    loop {
        let v = endpoint::view(file, path, id, e)
            .unwrap_or_else(|_| json!({"id": id, "state": "running", "asks": [], "said": []}));
        let asks = v["asks"].as_array().is_some_and(|a| !a.is_empty());
        let asks = asks || a2a::signs_in(&v).next().is_some();
        let goes_on = v["state"] == "running" || v["state"] == "waiting" && !asks;
        if !goes_on || std::time::Instant::now() >= until {
            return v;
        }
        // One that waits is looked at less often: each look reads its journal.
        let nap = if v["state"] == "running" { 50 } else { 200 };
        std::thread::sleep(Duration::from_millis(nap));
    }
}

/// How long the caller asks to be kept: `?wait=20`, or `Prefer: wait=20`
/// (RFC 7240), in seconds, and never longer than the endpoint allows.
fn asked_wait(e: &Expose, req: &Request) -> Duration {
    let secs = query_value(&req.query, "wait")
        .map(str::to_string)
        .or_else(|| {
            req.headers.get("prefer").and_then(|p| {
                p.split([',', ';'])
                    .filter_map(|x| x.trim().strip_prefix("wait="))
                    .next()
                    .map(str::to_string)
            })
        })
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(0);
    Duration::from_millis(secs.saturating_mul(1000).min(endpoint::wait_ms(e)))
}

/// What a browser may do with a page a route answers: show it, and send its
/// form back here. It runs nothing: its text may be anybody's.
const PAGE: &str = "default-src 'none'; style-src 'unsafe-inline'; img-src 'self' https: data:; media-src 'self' https: data:; form-action 'self'; base-uri 'none'; frame-ancestors 'none'";

/// An answer of a route, as its `reply` says it: a page, a text, or JSON.
fn reply(
    stream: &Conn,
    status: u16,
    how: Reply,
    text: &str,
    headers: &[(&'static str, String)],
) -> std::io::Result<()> {
    reply_as(stream, status, how, None, &[], text, headers)
}

/// The same, with the type the run gave its answer, and the program's own
/// scripts, which run in its page.
fn reply_as(
    stream: &Conn,
    status: u16,
    how: Reply,
    own: Option<&str>,
    scripts: &[&str],
    text: &str,
    headers: &[(&'static str, String)],
) -> std::io::Result<()> {
    let own = own.map(|t| match t.contains("charset") || !t.starts_with("text/") {
        true => t.to_string(),
        false => format!("{t}; charset=utf-8"),
    });
    let page = own.is_none() && how == Reply::Html;
    let kind = own.as_deref().unwrap_or(match how {
        Reply::Html => "text/html; charset=utf-8",
        Reply::Text => "text/plain; charset=utf-8",
        Reply::Json => "application/json",
    });
    let (whole, more) = match page && !scripts.is_empty() {
        true => endpoint::with_scripts(text, scripts),
        false => (text.to_string(), String::new()),
    };
    let rule = format!("{PAGE}{more}");
    let mut all: Vec<(&str, &str)> = vec![
        ("x-content-type-options", "nosniff"),
        ("cache-control", "no-store"),
    ];
    // Of a type the run named, a browser may make a page too.
    if how == Reply::Html || own.is_some() {
        all.push(("content-security-policy", &rule));
        // `no-referrer` would have its form come from nowhere.
        all.push(("referrer-policy", "same-origin"));
    }
    all.extend(headers.iter().map(|(k, v)| (*k, v.as_str())));
    respond_text(stream, status, kind, &whole, &all)
}

/// What went wrong, in the form the route answers in.
fn reply_no(
    stream: &Conn,
    status: u16,
    how: Reply,
    why: &str,
    headers: &[(&'static str, String)],
) -> std::io::Result<()> {
    let text = match how {
        Reply::Json => json!({ "error": why }).to_string(),
        Reply::Text => why.to_string(),
        Reply::Html => format!(
            "<!doctype html><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"><title>{status}</title><p>{}</p>",
            crate::markup::escaped(why)
        ),
    };
    reply(stream, status, how, &text, headers)
}

/// Where an answer may send a browser: on this server, or to a host the
/// program names in an `egress allow`. An address that came from a stranger
/// would send whoever trusts this one to theirs.
fn may_go_to(file: &crate::ast::File, to: &str) -> bool {
    let plain = !to.chars().any(|c| c.is_control() || c == '\\');
    if to.starts_with('/') {
        return plain && !to.starts_with("//");
    }
    let host = to
        .strip_prefix("https://")
        .and_then(|r| r.split(['/', '?', '#', ':']).next())
        .unwrap_or("");
    plain && !host.is_empty() && !host.contains('@') && {
        let rules = crate::egress::rules(file, None);
        rules.names_host(host, false) && rules.lets(to)
    }
}

/// What a caller is told of a failure the program has no words for: the rest
/// is for whoever follows the run.
const NOT_SAID: &str = "something went wrong here";

/// A request to a `route`: it begins a run, and is answered by what the run
/// returns.
fn routed(
    server: &Arc<Server>,
    stream: &Conn,
    req: &Request,
    routes: &[crate::endpoint::Routed],
) -> std::io::Result<()> {
    let file = &server.program.file;
    let asked = match req.method.as_str() {
        // What a link checker asks is what a `get` would say, without it.
        "HEAD" => "GET",
        m => m,
    };
    // A browser asks first whether it may ask, naming the method it means.
    let meant = match (asked, req.headers.get("access-control-request-method")) {
        ("OPTIONS", Some(m)) => m.as_str(),
        _ => asked,
    };
    let Some((wf, r, given)) = routes
        .iter()
        .find(|(_, r, _)| r.method.eq_ignore_ascii_case(meant))
    else {
        let mut all: Vec<String> = routes
            .iter()
            .map(|(_, r, _)| r.method.to_uppercase())
            .collect();
        all.dedup();
        let how = routes[0].1.reply;
        let why = format!("`{}` is asked with {}", req.path, all.join(" or "));
        return reply_no(stream, 405, how, &why, &[("allow", all.join(", "))]);
    };
    let e = &r.door.found_under(&req.under);
    let how = r.reply;
    let mut headers = cors(e, req);
    if asked == "OPTIONS" {
        if headers.is_empty() {
            return reply_no(stream, 403, how, "this origin may not call this", &[]);
        }
        headers.push(("access-control-allow-methods", r.method.to_uppercase()));
        headers.push((
            "access-control-allow-headers",
            may_send(req, "authorization, content-type, idempotency-key"),
        ));
        return respond_with(stream, 204, &Value::Null, &headers);
    }
    // A form of another site is sent unasked: one that changes something is
    // held to `origins`, and to this server's own pages.
    if let (Some(origin), true) = (req.headers.get("origin"), headers.is_empty()) {
        let own = req
            .headers
            .get("sec-fetch-site")
            .is_some_and(|v| v == "same-origin");
        let why = match own {
            true => format!("this server does not know that it is at {origin}: say so where it is started, `LEASH_PUBLIC_URL={origin}`"),
            false => "this origin may not call this".to_string(),
        };
        return reply_no(stream, 403, how, &why, &[]);
    }
    let e = &match let_in(server, e, req.token.as_deref()) {
        Ok(e) => e,
        Err(shut) => {
            let at = r.path.clone();
            let (code, why) = shut_out(req, e, &at, &shut, &mut headers);
            return reply_no(stream, code, how, &format!("this {why}"), &headers);
        }
    };
    if req.method == "HEAD" {
        return respond_with(stream, 204, &Value::Null, &headers);
    }
    let got = endpoint::route_inputs(file, wf, r, given, &req.query, &req.headers, &req.raw);
    let inputs = match got {
        Ok(v) => v,
        Err(m) => return reply_no(stream, 400, how, &m, &headers),
    };
    let key = req.headers.get("idempotency-key").map(String::as_str);
    let who = caller(req);
    let begun = start_exposed(
        server,
        wf,
        e,
        &inputs,
        key,
        &who,
        req.token.as_deref(),
        Value::Null,
    );
    let (id, _) = match begun {
        Ok(it) => it,
        Err((code, m, retry)) => {
            if let Some(secs) = retry {
                headers.push(("retry-after", secs.to_string()));
            }
            return reply_no(stream, code, how, &m, &headers);
        }
    };
    let path = format!("{}/{id}.jsonl", server.runs);
    let mut wait = Duration::from_millis(endpoint::wait_ms(e));
    if !e.streams.is_empty() {
        let feed = crate::aloud::Feed::new(file, (wf, e), &path, &id, 0);
        let sent = match how {
            // Why it failed, as a route says it: in the program's own words.
            Reply::Json => {
                let why = || {
                    let v = view_after(file, &path, &id, e, Duration::ZERO);
                    let why = v["why"].as_str().unwrap_or(NOT_SAID);
                    why.to_string()
                };
                events_as_they_come(stream, feed, None, &headers, Some(&why))?
            }
            _ => words_as_written(stream, feed, wait, &headers)?,
        };
        if sent {
            return Ok(());
        }
        // Nothing was written that it could be sent: it is answered whole.
        wait = Duration::ZERO;
    }
    let v = view_after(file, &path, &id, e, wait);
    let said = |v: &Value| match v {
        Value::Null => String::new(),
        Value::String(s) if how != Reply::Json => s.clone(),
        v => v.to_string(),
    };
    let scripts: Vec<&str> = r
        .scripts
        .iter()
        .filter_map(|n| file.texts.iter().find(|t| t.name == *n))
        .map(|t| t.content.as_str())
        .collect();
    match v["state"].as_str().unwrap_or("") {
        "done" => {
            let own =
                matches!(wf.out_type.solid(), crate::ast::Type::Named(n) if n == endpoint::REPLY);
            let result = &v["result"];
            if !own || result.is_null() {
                if result.is_null() {
                    return respond_with(stream, 204, &Value::Null, &headers);
                }
                let page = said(result);
                return reply_as(stream, 200, how, None, &scripts, &page, &headers);
            }
            let status = result["status"].as_i64().unwrap_or(0);
            if !(200..=599).contains(&status) {
                eprintln!(
                    "leash: `{}`: a run answered with the status {status}: it is from 200 to 599",
                    e.path
                );
                return reply_no(stream, 500, how, NOT_SAID, &headers);
            }
            if let Some(to) = result["location"].as_str() {
                if !may_go_to(file, to) {
                    eprintln!("leash: `{}`: a run sent its caller to {to:?}: a `location` is a path of this server (`/orders/7`), or an https address of a host an `egress allow` names", e.path);
                    return reply_no(stream, 500, how, NOT_SAID, &headers);
                }
                headers.push(("location", to.to_string()));
            }
            headers.extend(endpoint::sent_on(&result["headers"]));
            let own = result["type"].as_str();
            if own.is_some_and(|t| !endpoint::media_type(t)) {
                eprintln!("leash: `{}`: a run answered with the type {}: it is written as in \"text/xml\" or \"text/plain; version=0.0.4\"", e.path, result["type"]);
                return reply_no(stream, 500, how, NOT_SAID, &headers);
            }
            if let Some(at) = result["file"].as_str() {
                // One that its caller may have, as with any file of a run.
                let named = v["files"].as_array().into_iter().flatten();
                let named = named
                    .filter(|f| f["href"] == at)
                    .find_map(|f| f["name"].as_str());
                let found = named.and_then(|n| {
                    let its = endpoint::files(file, &path, &id, e);
                    let (_, its) = its.into_iter().find(|(x, _)| x == n)?;
                    let bytes = std::fs::read(crate::sent::found(&its, file)).ok()?;
                    let (_, is) = crate::seen::what(n, &bytes);
                    Some((bytes, is))
                });
                let Some((bytes, is)) = found else {
                    eprintln!("leash: `{}`: a run answered with the file {at:?}: a caller is sent one that the engine keeps, as the `file` of a tool's reply is", e.path);
                    return reply_no(stream, 500, how, NOT_SAID, &headers);
                };
                let mut all: Vec<(&str, &str)> = vec![
                    ("x-content-type-options", "nosniff"),
                    ("cache-control", "no-store"),
                    ("content-security-policy", "default-src 'none'; sandbox"),
                ];
                all.extend(headers.iter().map(|(k, v)| (*k, v.as_str())));
                return respond_bytes(stream, status as u16, own.unwrap_or(&is), &bytes, &all);
            }
            // JSON the workflow wrote itself is sent as it is.
            let body = match result["body"].as_str() {
                Some(t) if own.is_some() => t.into(),
                Some(t) if serde_json::from_str::<Value>(t).is_ok() => t.into(),
                _ => said(&result["body"]),
            };
            reply_as(stream, status as u16, how, own, &scripts, &body, &headers)
        }
        "failed" => {
            // In the program's own words, where it has some; the rest is for
            // whoever follows the run.
            let why = v["why"].as_str().unwrap_or(NOT_SAID);
            let status = v["status"].as_u64().unwrap_or(500);
            reply_no(stream, status as u16, how, why, &headers)
        }
        "cancelled" => reply_no(stream, 503, how, "this was stopped", &headers),
        // The run goes on, or waits for somebody: its caller is told it was
        // taken, and no more.
        _ => match how {
            Reply::Json => reply(
                stream,
                202,
                how,
                &json!({"state": "accepted"}).to_string(),
                &headers,
            ),
            _ => reply_no(stream, 202, how, "It is under way.", &headers),
        },
    }
}

fn exposed(
    server: &Arc<Server>,
    stream: &Conn,
    req: &Request,
    wf: &Workflow,
    e: &Expose,
    rest: &[&str],
) -> std::io::Result<()> {
    let file = &server.program.file;
    let mut headers = cors(e, req);
    // A browser asks first whether it may ask.
    if req.method == "OPTIONS" {
        if headers.is_empty() {
            return respond(
                stream,
                403,
                &json!({"error": "this origin may not call this endpoint"}),
            );
        }
        headers.push((
            "access-control-allow-methods",
            "GET, POST, DELETE, OPTIONS".into(),
        ));
        headers.push((
            "access-control-allow-headers",
            may_send(req, "authorization, content-type, idempotency-key, prefer, last-event-id, a2a-version, a2a-extensions"),
        ));
        headers.push(("access-control-max-age", "600".into()));
        return respond_with(stream, 204, &Value::Null, &headers);
    }
    // A page that was not let in is refused whatever it sends: a browser
    // asks first only for some requests, and sends the others unasked.
    if let (Some(origin), true) = (req.headers.get("origin"), headers.is_empty()) {
        // Its own page, at a name nobody told the server of.
        let own = (e.page || e.from_pages)
            && req
                .headers
                .get("sec-fetch-site")
                .is_some_and(|v| v == "same-origin");
        let why = match own {
            true => format!("this server does not know that it is at {origin}: say so where it is started, `LEASH_PUBLIC_URL={origin}`"),
            false => "this origin may not call this endpoint".to_string(),
        };
        return respond(stream, 403, &json!({"error": why}));
    }
    if let Some(done) = signs_in(server, stream, req, e, rest) {
        return done;
    }
    // A person's browser is given the page, which asks for the key itself.
    if e.page && req.method == "GET" && (!rest.is_empty() || goes_there(req)) {
        if rest.is_empty() && req.path.ends_with('/') {
            let name = e.path.rsplit('/').next().unwrap_or("");
            return respond_with(
                stream,
                308,
                &json!({"at": e.path}),
                &[("location", format!("../{name}"))],
            );
        }
        if let Some((kind, text)) = crate::page::form(&e.path, rest) {
            let mut all = crate::page::HEADERS.to_vec();
            all.push(("vary", "accept"));
            return respond_text(stream, 200, kind, &text, &all);
        }
    }
    // The socket lets a browser, which cannot send a header, say its token
    // as its first message.
    if req.method == "GET" && rest == ["socket"] {
        return socket(server, stream, req, wf, e);
    }
    // The card of an agent says how it is let in, so it is for anyone to read.
    if e.a2a && req.method == "GET" && rest.join("/") == a2a::CARD {
        let base = format!("{}{}", public_base(req), req.under);
        let card = a2a::card(file, wf, e, &server.program.plan, &base);
        return respond_with(stream, 200, &card, &headers);
    }
    // A pass, in the address or as the token, opens one run to look at.
    let pass = query_value(&req.query, "pass").map(decoded);
    let pass = pass.or(req.token.clone().filter(|t| crate::pass::is(t)));
    let looks = match (req.method.as_str(), rest) {
        ("GET", ["runs", id] | ["runs", id, "events"] | ["runs", id, "files", _]) => Some(*id),
        _ => None,
    };
    if let (Some(pass), Some(id)) = (&pass, looks) {
        let now = crate::inbox::now_ms();
        let secret = match server.secret.get() {
            Ok(secret) => secret,
            Err(m) => return respond(stream, 500, &json!({"error": m})),
        };
        if !crate::pass::opens(secret, pass, &e.path, id, now) {
            let said = json!({"error": "this pass does not open this run, or its time is over"});
            return respond_with(stream, 401, &said, &headers);
        }
    }
    let by_pass = pass.is_some().then_some(looks).flatten();
    let let_in = match by_pass {
        Some(id) => Ok(Expose {
            pass: Some(id.to_string()),
            ..e.clone()
        }),
        None => {
            let session = session_of(req, e);
            let_in(server, e, req.token.as_deref().or(session.as_deref()))
        }
    };
    let e = &match let_in {
        Ok(e) => e,
        Err(shut) => {
            let (code, why) = shut_out(req, e, &e.path, &shut, &mut headers);
            let mut said = json!({"error": format!("this endpoint {why}")});
            if e.page && e.signed_in.is_some() && code == 401 {
                said["sign_in"] = json!(SIGN_IN);
            }
            return respond_with(stream, code, &said, &headers);
        }
    };
    let no_run = json!({"error": "no such run"});
    match (req.method.as_str(), rest) {
        ("POST", ["a2a"]) if e.a2a => agent(server, stream, req, wf, e, headers),
        ("GET", []) => {
            let mut card = endpoint::card(file, wf, e, &server.program.plan);
            if let Some(who) = e.who.as_ref().filter(|_| e.page) {
                card["you"] = json!(page_sign_in::called(who));
            }
            respond_with(stream, 200, &card, &headers)
        }
        ("GET", ["openapi.json"]) => respond_with(
            stream,
            200,
            &endpoint::openapi(file, wf, e, &server.program.plan),
            &headers,
        ),
        ("POST", []) if e.ag_ui && crate::ag_ui::is(&req.body) => {
            to_page(server, stream, req, wf, e, headers)
        }
        ("POST", []) => {
            if req.garbled || !(req.body.is_object() || req.body.is_null()) {
                return respond_with(
                    stream,
                    400,
                    &json!({"error": "the body is a JSON object: {\"inputs\": {name: value}}"}),
                    &headers,
                );
            }
            // What stands beside `inputs` would be passed over, and the run
            // begin with what its inputs are when nothing is given.
            if let Some(m) = beside_inputs(&req.body, &["inputs"]) {
                return respond_with(stream, 400, &json!({"error": m}), &headers);
            }
            let key = req.headers.get("idempotency-key").map(String::as_str);
            let who = caller(req);
            match start_exposed(
                server,
                wf,
                e,
                &req.body["inputs"],
                key,
                &who,
                req.token.as_deref(),
                Value::Null,
            ) {
                Err((code, m, retry)) => {
                    if let Some(secs) = retry {
                        headers.push(("retry-after", secs.to_string()));
                    }
                    respond_with(stream, code, &json!({"error": m}), &headers)
                }
                Ok((id, new)) => {
                    let path = format!("{}/{id}.jsonl", server.runs);
                    headers.push(("location", format!("{}/runs/{id}", e.at())));
                    // Asked for as events, the run is told in this very answer.
                    let accept = req.headers.get("accept").map(String::as_str);
                    if accept.is_some_and(|a| a.contains("text/event-stream")) {
                        let began = json!({"type": "started", "run": id, "new": new});
                        let (at, began) = ((wf, e), Some(began));
                        let feed = crate::aloud::Feed::new(file, at, &path, &id, 0);
                        return caller_events(stream, feed, began, &headers);
                    }
                    let v = view_after(file, &path, &id, e, asked_wait(e, req));
                    respond_with(stream, if new { 201 } else { 200 }, &v, &headers)
                }
            }
        }
        ("GET", ["runs", id]) => match exposed_run(server, e, id) {
            Some(path) => {
                let v = view_after(file, &path, id, e, asked_wait(e, req));
                respond_with(stream, 200, &v, &headers)
            }
            None => respond_with(stream, 404, &no_run, &headers),
        },
        // A key to this run alone, for whoever is to follow it.
        ("POST", ["runs", id, "pass"]) => {
            if exposed_run(server, e, id).is_none() {
                return respond_with(stream, 404, &no_run, &headers);
            }
            let minutes = req.body["minutes"].as_i64();
            let now = crate::inbox::now_ms();
            let made = (server.secret.get())
                .and_then(|secret| crate::pass::make(secret, &e.path, id, minutes, now));
            match made {
                Ok((pass, until)) => {
                    let said = json!({"pass": pass, "until": crate::keep::stamp(until),
                        "events": format!("{}/runs/{id}/events?pass={pass}", e.at())});
                    respond_with(stream, 201, &said, &headers)
                }
                Err(m) => respond_with(stream, 400, &json!({"error": m}), &headers),
            }
        }
        // A file the run gives: its result, or what it shows.
        ("GET", ["runs", id, "files", name]) => {
            let found = exposed_run(server, e, id).and_then(|path| {
                let name = decoded(name);
                let its = endpoint::files(file, &path, id, e);
                let (_, at) = its.into_iter().find(|(n, _)| *n == name)?;
                std::fs::read(crate::sent::found(&at, file)).ok()
            });
            match found {
                Some(bytes) => {
                    let (_, mime) = crate::seen::what(&decoded(name), &bytes);
                    respond_file(stream, &mime, &bytes, &headers)
                }
                None => respond_with(stream, 404, &json!({"error": "no such file"}), &headers),
            }
        }
        ("GET", ["runs", id, "events"]) => match exposed_run(server, e, id) {
            Some(path) => {
                let after = (req.headers.get("last-event-id").map(String::as_str))
                    .or_else(|| query_value(&req.query, "after"))
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                let feed = crate::aloud::Feed::new(file, (wf, e), &path, id, after);
                caller_events(stream, feed, None, &headers)
            }
            None => respond_with(stream, 404, &no_run, &headers),
        },
        ("POST", ["runs", id, "answers"]) => match exposed_run(server, e, id) {
            Some(path) => {
                let b = match taken(server, &path, e, &req.body) {
                    Ok(b) => b,
                    Err(m) => return respond_with(stream, 400, &json!({"error": m}), &headers),
                };
                let b = &b;
                // `n` is read here as on the owner's route: an answer late for its asking
                // never answers the next one.
                if let Some(n) = b["n"].as_u64() {
                    let (ask, answer) = (
                        b["ask"].as_str().unwrap_or(""),
                        b["answer"].as_str().unwrap_or(""),
                    );
                    if let Some((code, body)) = asking_mismatch(
                        &path,
                        ask,
                        n,
                        answer,
                        &json!(given_with(b, answer)),
                        &b["edits"],
                        (&e.role, by_name(e)),
                    ) {
                        return respond_with(stream, code, &body, &headers);
                    }
                }
                match answer_exposed(server, &path, id, e, b) {
                    Ok(()) => respond_with(stream, 200, &json!({"recorded": true}), &headers),
                    Err(m) if m == GONE => {
                        respond_with(stream, 410, &json!({"error": m}), &headers)
                    }
                    Err(m) => {
                        let ask = b["ask"].as_str().unwrap_or("");
                        let answer = b["answer"].as_str().unwrap_or("");
                        match answered_before(&path, ask) {
                            Some(was)
                                if was.answer == answer
                                    && was.value.contains(&json!(given_with(b, answer)))
                                    && was.edits == b["edits"]
                                    && same_person(&was.by, &e.role, by_name(e)) =>
                            {
                                respond_with(
                                    stream,
                                    200,
                                    &json!({"recorded": true, "again": true}),
                                    &headers,
                                )
                            }
                            Some(was) => respond_with(
                                stream,
                                409,
                                &json!({"error": format!("question `{ask}` was already answered `{}`", was.answer)}),
                                &headers,
                            ),
                            None => respond_with(stream, 400, &json!({"error": m}), &headers),
                        }
                    }
                }
            }
            None => respond_with(stream, 404, &no_run, &headers),
        },
        // The caller stops the run it began. `DELETE` on the run says the
        // same as `POST` on its `cancel`.
        ("POST", ["runs", id, "cancel"]) | ("DELETE", ["runs", id]) => {
            match exposed_run(server, e, id) {
                Some(path) => {
                    let reason = req.body["reason"].as_str().unwrap_or("");
                    match cancel_exposed(server, &path, id, e, reason, asked_wait(e, req)) {
                        Ok(v) => {
                            let code = if v["state"] == "cancelled" { 200 } else { 202 };
                            respond_with(stream, code, &v, &headers)
                        }
                        Err(m) => {
                            let run = endpoint::view(&server.program.file, &path, id, e)
                                .unwrap_or(Value::Null);
                            respond_with(
                                stream,
                                refusal_code(&m),
                                &json!({"error": m, "run": run}),
                                &headers,
                            )
                        }
                    }
                }
                None => respond_with(stream, 404, &no_run, &headers),
            }
        }
        (_, ["a2a"]) if e.a2a => respond_with(
            stream,
            405,
            &json!({"error": "an agent is spoken to with `POST`, in JSON-RPC"}),
            &headers,
        ),
        (
            _,
            []
            | ["openapi.json"]
            | ["runs", _]
            | ["runs", _, "events" | "answers" | "cancel" | "pass"]
            | ["runs", _, "files", _],
        ) => respond_with(
            stream,
            405,
            &json!({"error": format!("`{}` is not asked that way", req.path)}),
            &headers,
        ),
        _ => respond_with(stream, 404, &json!({"error": "no such route"}), &headers),
    }
}

/// What was given with an answer: its `value`, or, with a `reject`, the
/// `reason` it was given for.
fn given_with(b: &Value, answer: &str) -> Option<Value> {
    let v = match &b["value"] {
        Value::Null if answer == "reject" => &b["reason"],
        v => v,
    };
    // `"value": null`, said outright, answers a question that takes it.
    let said = answer == "provide" && b.get("value").is_some();
    (said || !v.is_null()).then(|| v.clone())
}

/// A caller's answer, with the path of each file it sent in its place: before
/// it is compared with one given before, or recorded. The files are kept if it
/// answers a question that is open, and is this caller's.
fn taken(server: &Server, path: &str, e: &Expose, b: &Value) -> Result<Value, String> {
    let (b, parcel) = crate::sent::answer(&server.program.file, path, b)?;
    let open = crate::pending(path)?.into_iter().any(|p| {
        let d = if p["data"].is_object() {
            &p["data"]
        } else {
            &p
        };
        d["id"] == b["ask"]
            && d["roles"]
                .as_array()
                .is_some_and(|r| r.contains(&json!(e.role)))
    });
    if open {
        parcel.keep()?;
    }
    Ok(b)
}

/// The name a caller who signed in answers under.
fn by_name(e: &Expose) -> Option<&str> {
    e.who.as_ref().map(|w| w.subject.as_str())
}

/// What a caller is told whose answer nothing can take up any more. Why is for
/// the owner, who reads it in the run: it may quote the program.
const GONE: &str = "this run can no longer go on, so the answer was not taken";

/// What a run asked of its caller is answered, as the endpoint's role: a
/// question for anyone else is not this caller's to answer.
fn answer_exposed(
    server: &Arc<Server>,
    path: &str,
    id: &str,
    e: &Expose,
    b: &Value,
) -> Result<(), String> {
    let (Some(ask), Some(answer)) = (b["ask"].as_str(), b["answer"].as_str()) else {
        return Err("an answer is {\"ask\": ..., \"answer\": ..., \"value\": ...}".into());
    };
    if crate::versions::stuck(&server.program, path).is_some() {
        return Err(GONE.into());
    }
    let value = given_with(b, answer);
    let who = by_name(e);
    if b["edits"].is_null() {
        crate::answer_to(&server.program, path, ask, answer, value, &e.role, who)?;
    } else {
        crate::answer_edited(
            &server.program,
            path,
            ask,
            answer,
            &b["edits"],
            &e.role,
            who,
        )?;
    }
    go_ahead(server, id);
    spawn_run(server, id.to_string(), None);
    Ok(())
}

/// The caller stops a run it began, as the endpoint's role. The answer is
/// the run as the caller sees it: `cancelled`, or still under way with
/// `cancelling` when what it was doing (a model's turn) is not over within
/// the time the caller is ready to wait.
fn cancel_exposed(
    server: &Arc<Server>,
    path: &str,
    id: &str,
    e: &Expose,
    reason: &str,
    wait: Duration,
) -> Result<Value, String> {
    cancel_run(server, id, path, &e.role, reason, false)?;
    let until = std::time::Instant::now() + wait;
    loop {
        let v = endpoint::view(&server.program.file, path, id, e)?;
        if v["cancelling"] != true || std::time::Instant::now() >= until {
            return Ok(v);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The address this server is told it is reached at, `LEASH_PUBLIC_URL`.
pub(crate) fn public_url() -> Option<String> {
    let url = std::env::var("LEASH_PUBLIC_URL").ok()?;
    let url = url.trim().trim_end_matches('/');
    (url.starts_with("https://") || url.starts_with("http://")).then(|| url.to_string())
}

/// The same for one that was told none: where it listens, as a browser of
/// this machine reaches it.
fn base_at(addr: &str) -> String {
    public_url().unwrap_or_else(|| {
        // Every address of this machine is none that anybody goes to.
        let addr = match addr.rsplit_once(':') {
            Some(("0.0.0.0" | "[::]", port)) => format!("localhost:{port}"),
            _ => addr.to_string(),
        };
        format!("{}://{addr}", crate::serve_tls::scheme())
    })
}

/// The address this server is reached at, as its caller wrote it:
/// `LEASH_PUBLIC_URL` where the server is told it, or the host the request
/// names, over HTTPS when it came so, or when a proxy on this machine says
/// it did.
fn public_base(req: &Request) -> String {
    if let Some(url) = public_url() {
        return url;
    }
    let by_proxy = req.peer.is_some_and(|ip| ip.is_loopback())
        && req
            .headers
            .get("x-forwarded-proto")
            .is_some_and(|p| p.trim().eq_ignore_ascii_case("https"));
    let scheme = if by_proxy {
        "https"
    } else {
        crate::serve_tls::scheme()
    };
    let host = req
        .headers
        .get("host")
        .filter(|h| {
            !h.is_empty()
                && h.chars()
                    .all(|c| c.is_ascii_alphanumeric() || ".:-[]".contains(c))
        })
        .map_or("localhost", String::as_str);
    format!("{scheme}://{host}")
}

/// The card at the root of a server: that of its one agent. Of several, each
/// has its own, under its own path.
fn the_card(
    stream: &Conn,
    req: &Request,
    agents: &[(&Arc<Server>, &Workflow, &Expose, String)],
) -> std::io::Result<()> {
    let base = public_base(req);
    if let [(server, wf, e, under)] = agents {
        let card = a2a::card(
            &server.program.file,
            wf,
            e,
            &server.program.plan,
            &format!("{base}{under}"),
        );
        return respond(stream, 200, &card);
    }
    let cards: Vec<String> = agents
        .iter()
        .map(|(_, _, e, under)| format!("{base}{under}{}/{}", e.path, a2a::CARD))
        .collect();
    respond(
        stream,
        404,
        &json!({"error": "several agents are here, each with a card of its own", "cards": cards}),
    )
}

/// When a run last moved: its journal is written at each thing it does.
fn moved_at(path: &str) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as u64)
}

/// The conversation a task is part of: the one its caller named, or its own.
fn context_of(path: &str, id: &str) -> String {
    first_line(path)
        .and_then(|l| {
            l["data"]["origin"]["a2a"]["context"]
                .as_str()
                .map(String::from)
        })
        .unwrap_or_else(|| id.to_string())
}

/// A run as a task, once there is nothing to wait for or the wait is over.
fn task_after(
    file: &crate::ast::File,
    path: &str,
    id: &str,
    wf: &Workflow,
    e: &Expose,
    wait: Duration,
) -> (Value, Value) {
    let until = std::time::Instant::now() + wait;
    let view = loop {
        let v = endpoint::view(file, path, id, e)
            .unwrap_or_else(|_| json!({"id": id, "state": "running", "asks": [], "said": []}));
        if a2a::at_rest(&v) || std::time::Instant::now() >= until {
            break v;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let whole = given_whole(file, path, id, e, &view);
    let task = task_seen(path, id, wf, &view, &whole);
    (view, task)
}

/// A run as a task, as `view` finds it. With no file in `whole`, the result
/// says where each is fetched.
fn task_seen(
    path: &str,
    id: &str,
    wf: &Workflow,
    view: &Value,
    whole: &[crate::sent::Whole],
) -> Value {
    a2a::task(view, whole, &wf.name, &context_of(path, id), moved_at(path))
}

/// The files of a run that is done, for an answer that carries them.
fn given_whole(
    file: &crate::ast::File,
    path: &str,
    id: &str,
    e: &Expose,
    view: &Value,
) -> Vec<crate::sent::Whole> {
    if view["state"] != "done" || !view["files"].is_array() {
        return vec![];
    }
    crate::sent::whole(&endpoint::files(file, path, id, e), file)
}

/// The program's workflows as the tools of an assistant (`mcp: yes`): the
/// Model Context Protocol, over HTTP. One address for all of them; a caller
/// is shown, and may call, those its key opens. With `events`, as it was
/// first done over HTTP: a stream that is asked for with `GET`, on which the
/// messages sent to the address it names are answered (`mcp_sse.rs`).
fn toolbox(
    server: &Arc<Server>,
    stream: &Conn,
    req: &Request,
    mut tools: Vec<(&Workflow, &Expose)>,
    events: bool,
) -> std::io::Result<()> {
    let takes = match events {
        true => "GET, POST",
        false => "POST",
    };
    let mut headers = vec![];
    if req.headers.contains_key("origin") {
        // To a page in a browser, the tools whose endpoints let it in.
        tools.retain(|(_, e)| !cors(e, req).is_empty());
        let Some((_, e)) = tools.first() else {
            return respond(
                stream,
                403,
                &json!({"error": "this origin may not call these tools"}),
            );
        };
        headers = cors(e, req);
    }
    if req.method == "OPTIONS" {
        headers.push(("access-control-allow-methods", format!("{takes}, OPTIONS")));
        headers.push((
            "access-control-allow-headers",
            may_send(req, "authorization, content-type, accept, mcp-protocol-version, mcp-method, mcp-name, mcp-session-id, last-event-id"),
        ));
        headers.push(("access-control-max-age", "600".into()));
        return respond_with(stream, 204, &Value::Null, &headers);
    }
    let opens = events && req.method == "GET";
    if req.method != "POST" && !opens {
        headers.push(("allow", takes.into()));
        return respond_with(
            stream,
            405,
            &json!({"error": "tools are listed and called with `POST`, in JSON-RPC"}),
            &headers,
        );
    }
    let (mut inside, mut shut) = (vec![], vec![]);
    for (w, e) in tools {
        match let_in(server, e, req.token.as_deref()) {
            Ok(e) => inside.push((w, e)),
            Err(why) => shut.push((e, why)),
        }
    }
    let tools: Vec<(&Workflow, &Expose)> = inside.iter().map(|(w, e)| (*w, e)).collect();
    if tools.is_empty() {
        // Of several, one that says where to sign in helps the most.
        let one = shut.iter().find(|(e, _)| e.signed_in.is_some());
        let (code, why) = match one.or(shut.first()) {
            Some((e, why)) => shut_out(req, e, mcp::PATH, why, &mut headers),
            None => (401, "take a bearer token".to_string()),
        };
        let why = why.replacen("takes", "take", 1);
        let said = json!({"error": format!("these tools {why}")});
        return respond_with(stream, code, &said, &headers);
    }
    if opens {
        return tools_stream(stream, req, &headers);
    }
    if req.garbled {
        let f = mcp::Fault::new(400, -32700, "the body is not JSON");
        return respond_with(stream, 400, &f.answer(&Value::Null), &headers);
    }
    if events {
        let asked = query_value(&req.query, "session").unwrap_or("");
        let Some(to) = mcp_sse::stream_of(asked) else {
            return respond_with(
                stream,
                404,
                &json!({"error": format!("no such conversation here: open one with `GET {}`, and send to the address it names", mcp_sse::PATH)}),
                &headers,
            );
        };
        answer_on(server, req, inside, to)?;
        return respond_with(stream, 202, &Value::Null, &headers);
    }
    // Several messages at once: only 2025-03-26 has it.
    if let Value::Array(all) = &req.body {
        let answers: Vec<Value> = all
            .iter()
            .filter_map(|one| tool_message(server, req, &tools, one))
            .map(|(_, v)| v)
            .collect();
        return match answers.is_empty() {
            true => respond_with(stream, 202, &Value::Null, &headers),
            false => respond_with(stream, 200, &json!(answers), &headers),
        };
    }
    match tool_message(server, req, &tools, &req.body) {
        None => respond_with(stream, 202, &Value::Null, &headers),
        Some((status, v)) => respond_with(stream, status, &v, &headers),
    }
}

/// The stream of a caller that speaks to the tools as in the first version:
/// it begins with the address to send to, and carries what is answered.
fn tools_stream(
    mut stream: &Conn,
    req: &Request,
    headers: &[(&str, String)],
) -> std::io::Result<()> {
    use std::sync::mpsc::RecvTimeoutError;
    let feed = match mcp_sse::Feed::open() {
        Ok(feed) => feed,
        Err(why) => return respond_with(stream, 503, &json!({"error": why}), headers),
    };
    stream.write_all(stream_head(headers).as_bytes())?;
    write!(
        stream,
        "event: endpoint\ndata: {}\n\n",
        feed.address(&req.under)
    )?;
    stream.flush()?;
    let mut quiet = Duration::ZERO;
    let look = Duration::from_secs(1);
    loop {
        match feed.says.recv_timeout(look) {
            Ok(v) => {
                write!(stream, "event: message\ndata: {v}\n\n")?;
                stream.flush()?;
                quiet = Duration::ZERO;
            }
            Err(RecvTimeoutError::Timeout) => quiet += look,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
        if quiet >= mcp_sse::STILL {
            write!(stream, ": still here\n\n")?;
            stream.flush()?;
            quiet = Duration::ZERO;
        }
        // A server that stops takes no other message, and ends the stream
        // with the last answer under way.
        if crate::serve_ops::draining() {
            feed.no_more();
        }
    }
}

/// Answers what was sent on the stream it came with, beside the connection
/// it was sent on: that one is free for the next message while a workflow runs.
fn answer_on(
    server: &Arc<Server>,
    req: &Request,
    inside: Vec<(&Workflow, Expose)>,
    to: std::sync::mpsc::Sender<Value>,
) -> std::io::Result<()> {
    let (server, req) = (server.clone(), req.clone());
    let inside: Vec<(String, Expose)> = (inside.into_iter())
        .map(|(w, e)| (w.name.clone(), e))
        .collect();
    let of = std::thread::Builder::new().name("mcp-answer".into());
    of.spawn(move || {
        let all = tools_of(&server);
        let tools: Vec<(&Workflow, &Expose)> = inside
            .iter()
            .filter_map(|(name, e)| {
                let (w, _) = all
                    .iter()
                    .find(|(w, o)| w.name == *name && o.path == e.path)?;
                Some((*w, e))
            })
            .collect();
        let one = |m: &Value| tool_message(&server, &req, &tools, m).map(|(_, v)| v);
        let answer = match &req.body {
            Value::Array(all) => {
                let answers: Vec<Value> = all.iter().filter_map(one).collect();
                (!answers.is_empty()).then(|| json!(answers))
            }
            alone => one(alone),
        };
        if let Some(v) = answer {
            // Nobody listens any more: the run it began goes on all the same.
            let _ = to.send(v);
        }
    })?;
    Ok(())
}

/// One message to the tools, and its answer if it wants one.
fn tool_message(
    server: &Arc<Server>,
    req: &Request,
    tools: &[(&Workflow, &Expose)],
    body: &Value,
) -> Option<(u16, Value)> {
    match mcp::read(body, Some(&req.headers)) {
        Ok(call) => Some(tool_answer(server, req, tools, &call?)),
        Err(refused) => Some(refused),
    }
}

/// What the program is called outside: the folder that holds it.
fn program_name(server: &Server) -> String {
    let dir = &server.program.root;
    let whole = dir.real().unwrap_or_else(|_| dir.clone());
    let name = whole.file_name().map(|n| n.to_string_lossy().to_string());
    name.unwrap_or_default()
}

fn tool_answer(
    server: &Arc<Server>,
    req: &Request,
    tools: &[(&Workflow, &Expose)],
    call: &mcp::Call,
) -> (u16, Value) {
    let done = match call.method.as_str() {
        "initialize" if !call.now => Ok(mcp::greeted(
            &program_name(server),
            &crate::marks::program(&server.program.file),
            &call.params,
        )),
        "ping" if !call.now => Ok(json!({})),
        "server/discover" if call.now => Ok(mcp::discovered(
            &program_name(server),
            &crate::marks::program(&server.program.file),
        )),
        "tools/list" => Ok(mcp::listed(&server.program.file, tools)),
        "tools/call" => tool_called(server, req, tools, call),
        "prompts/list" => Ok(mcp::prompts(&server.program.file, tools)),
        "prompts/get" => prompt_got(server, tools, call),
        "resources/list" => runs_listed(server, tools, &call.params),
        "resources/templates/list" => Ok(mcp::templates()),
        "resources/read" => run_read(server, tools, call),
        other => Err(mcp::Fault::method(other, call.now)),
    };
    match done {
        Ok(result) => (200, mcp::sent(call, result)),
        Err(f) => (f.status, f.answer(&call.id)),
    }
}

/// A workflow as a prompt, filled with what the person gave.
fn prompt_got(
    server: &Server,
    tools: &[(&Workflow, &Expose)],
    call: &mcp::Call,
) -> Result<Value, mcp::Fault> {
    let name = call.params["name"].as_str().unwrap_or("");
    let (wf, e) = tools
        .iter()
        .find(|(_, e)| e.name() == name)
        .ok_or_else(|| {
            mcp::Fault::params(format!(
                "no prompt `{name}` here: `prompts/list` says which there are"
            ))
        })?;
    mcp::prompt(&server.program.file, wf, e, &call.params["arguments"])
}

/// The runs begun with these tools, those that moved last first, for whoever
/// holds the key. An `open` endpoint's are nobody's to list: who holds the id
/// of one reads it.
fn runs_listed(
    server: &Server,
    tools: &[(&Workflow, &Expose)],
    p: &Value,
) -> Result<Value, mcp::Fault> {
    const PAGE: usize = 50;
    let after = match p["cursor"].as_str() {
        None => None,
        Some(t) => Some(
            place(t).ok_or_else(|| mcp::Fault::params("`cursor` is one an earlier list gave"))?,
        ),
    };
    let mut found: Vec<((u64, String), &Expose)> = vec![];
    for (_, e) in tools.iter().filter(|(_, e)| !e.open) {
        found.extend(runs_of(server, e).into_iter().map(|r| (r, *e)));
    }
    found.sort_by(|a, b| b.0.cmp(&a.0));
    let (mut all, mut next, mut last) = (vec![], None, String::new());
    for ((at, id), e) in found {
        if after.as_ref().is_some_and(|a| (at, id.clone()) >= *a) {
            continue;
        }
        let path = format!("{}/{id}.jsonl", server.runs);
        // One begun another way is not the assistants' to pick from.
        if first_line(&path).is_none_or(|l| l["data"]["origin"]["mcp"].is_null()) {
            continue;
        }
        if all.len() == PAGE {
            next = Some(last);
            break;
        }
        let view = endpoint::view(&server.program.file, &path, &id, e).unwrap_or(json!({"id": id}));
        all.push(mcp::run_listed(e, &view, &crate::keep::stamp(at)));
        last = format!("{at}:{id}");
    }
    Ok(mcp::runs_listed(all, next))
}

/// A run read by its address, by whoever could look at it with `run_look`.
fn run_read(
    server: &Server,
    tools: &[(&Workflow, &Expose)],
    call: &mcp::Call,
) -> Result<Value, mcp::Fault> {
    let uri = call.params["uri"].as_str().unwrap_or("");
    let none = || mcp::not_there(uri, call.now);
    let id = mcp::run_at(uri).ok_or_else(none)?;
    let (path, e) = tools
        .iter()
        .find_map(|(_, e)| Some((exposed_run(server, e, id)?, *e)))
        .ok_or_else(none)?;
    let view = endpoint::view(&server.program.file, &path, id, e).map_err(|_| none())?;
    Ok(mcp::run_read(uri, &view))
}

/// One tool called: a run begun, or one that is there looked at, answered or
/// stopped. What goes wrong with a call is its answer, for the model to put
/// right; only a tool that is not there is a fault of the protocol.
fn tool_called(
    server: &Arc<Server>,
    req: &Request,
    tools: &[(&Workflow, &Expose)],
    call: &mcp::Call,
) -> Result<Value, mcp::Fault> {
    let p = &call.params;
    let name = p["name"].as_str().unwrap_or("");
    let args = match &p["arguments"] {
        Value::Null => json!({}),
        Value::Object(_) => p["arguments"].clone(),
        _ => return Err(mcp::Fault::params("`arguments` is an object")),
    };
    let begins = tools.iter().find(|(_, e)| e.name() == name);
    // A run of this tool, or of any for one that is beside them, by its id;
    // another's is no run at all.
    let run = |id: &Value| {
        let id = id.as_str().unwrap_or("");
        tools
            .iter()
            .map(|(_, e)| *e)
            .filter(|e| begins.is_none_or(|(_, b)| b.path == e.path))
            .find_map(|e| Some((id.to_string(), exposed_run(server, e, id)?, e)))
    };
    let no_run = || mcp::refused("no such run: `id` is the one a workflow's tool answered with");
    let (id, path, e) = match (begins, name) {
        // Made again with what its user said: the run is the one it named.
        (Some(_), _) if p["requestState"].is_string() => match run(&p["requestState"]) {
            Some(found) => found,
            None => return Ok(no_run()),
        },
        (Some((wf, e)), _) => {
            let mut by = json!({"mcp": {}});
            if !call.client.is_empty() {
                by["mcp"]["client"] = json!(call.client);
            }
            let key = p["_meta"]["idempotencyKey"]
                .as_str()
                .map(|k| format!("mcp:{k}"));
            let begun = start_exposed(
                server,
                wf,
                e,
                &args,
                key.as_deref(),
                &caller(req),
                req.token.as_deref(),
                by,
            );
            match begun {
                Ok((id, _)) => {
                    let path = format!("{}/{id}.jsonl", server.runs);
                    (id, path, *e)
                }
                Err((_, why, _)) => return Ok(mcp::refused(&why)),
            }
        }
        (None, mcp::LOOK | mcp::ANSWER | mcp::CANCEL) => {
            let id = match p["requestState"].is_string() {
                true => &p["requestState"],
                false => &args["id"],
            };
            match run(id) {
                Some(found) => found,
                None => return Ok(no_run()),
            }
        }
        _ => {
            return Err(mcp::Fault::params(format!(
                "no tool `{name}` here: `tools/list` says which there are"
            )))
        }
    };
    let mut wait = Duration::from_millis(endpoint::wait_ms(e));
    let mut put_away = false;
    let mut again = None;
    if p["inputResponses"].is_object() {
        let view = endpoint::view(&server.program.file, &path, &id, e).unwrap_or(Value::Null);
        let asks = view["asks"].as_array().cloned().unwrap_or_default();
        for (_, said) in mcp::answers(&asks, &p["inputResponses"]) {
            match said {
                None => put_away = true,
                Some(said) => {
                    let done = taken(server, &path, e, &said)
                        .and_then(|said| answer_exposed(server, &path, &id, e, &said));
                    if let Err(m) = done {
                        again = Some(m);
                    }
                }
            }
        }
    } else if name == mcp::ANSWER {
        if let Err(m) = tool_answers(server, &path, &id, e, &args) {
            return Ok(mcp::refused(&m));
        }
    } else if name == mcp::CANCEL {
        let why = args["reason"].as_str().unwrap_or("");
        let wait = wait.min(Duration::from_secs(5));
        return Ok(match cancel_exposed(server, &path, &id, e, why, wait) {
            Ok(v) => mcp::outcome(&v, &[]),
            Err(m) => mcp::refused(&m),
        });
    } else if let Some(secs) = args["wait"].as_u64().filter(|_| name == mcp::LOOK) {
        wait = wait.min(Duration::from_secs(secs));
    }
    let view = view_after(&server.program.file, &path, &id, e, wait);
    let asks = view["asks"].as_array().cloned().unwrap_or_default();
    // Its user is there to be asked: the question goes to them, and the call
    // is made again with what they say. What they put away is left open.
    if call.asks && !put_away && !asks.is_empty() {
        return Ok(mcp::asked(&id, &asks, again.as_deref()));
    }
    let whole = given_whole(&server.program.file, &path, &id, e, &view);
    Ok(mcp::outcome(&view, &whole))
}

/// `run_answer`: an answer to a question of a run, as the endpoint's own
/// `answers` takes it.
fn tool_answers(
    server: &Arc<Server>,
    path: &str,
    id: &str,
    e: &Expose,
    said: &Value,
) -> Result<(), String> {
    let said = &taken(server, path, e, said)?;
    let (ask, answer) = (
        said["ask"].as_str().unwrap_or(""),
        said["answer"].as_str().unwrap_or(""),
    );
    if let Some(n) = said["n"].as_u64() {
        let me = (e.role.as_str(), by_name(e));
        let late = asking_mismatch(path, ask, n, answer, &said["value"], &Value::Null, me);
        if let Some((_, why)) = late {
            return match why["again"] == true {
                true => Ok(()),
                false => Err(crate::expr::text(&why["error"])),
            };
        }
    }
    answer_exposed(server, path, id, e, said)
}

/// A page written for the Agent User Interaction protocol (`ag_ui: yes`)
/// says something to the workflow, or answers what a run asked, and is told
/// what comes of it as it comes.
fn to_page(
    server: &Arc<Server>,
    mut stream: &Conn,
    req: &Request,
    wf: &Workflow,
    e: &Expose,
    mut headers: Vec<(&'static str, String)>,
) -> std::io::Result<()> {
    use crate::ag_ui::{self, Told};
    let file = &server.program.file;
    let begun = match ag_ui::answers(&req.body) {
        Err(m) => Err((400, m, None)),
        Ok(Some((id, said))) => match exposed_run(server, e, &id) {
            None => Err((404, "no such run".to_string(), None)),
            Some(path) => page_answers(server, req, e, &id, &path, &said)
                .map(|after| (id, path, after))
                .map_err(|m| (400, m, None)),
        },
        Ok(None) => ag_ui::inputs(file, wf, e, &req.body)
            .map_err(|m| (400, m, None))
            .and_then(|inputs| {
                let of = |k: &str| req.body[k].as_str().unwrap_or("").to_string();
                let (thread, run) = (of("threadId"), of("runId"));
                // Sent again, a run of the page's is the same run.
                let key = (!run.is_empty()).then(|| {
                    use sha2::{Digest, Sha256};
                    let name = Sha256::digest(json!([thread, run]).to_string().as_bytes());
                    format!("ag-ui:{name:x}")
                });
                start_exposed(
                    server,
                    wf,
                    e,
                    &inputs,
                    key.as_deref(),
                    &caller(req),
                    req.token.as_deref(),
                    json!({"ag_ui": {"thread": thread, "run": run}}),
                )
            })
            .map(|(id, _)| {
                let path = format!("{}/{id}.jsonl", server.runs);
                (id, path, 0)
            }),
    };
    let send = |mut stream: &Conn, all: Vec<Value>| -> std::io::Result<()> {
        for one in all {
            write!(stream, "data: {one}\n\n")?;
        }
        stream.flush()
    };
    let (id, path, after) = match begun {
        Ok(b) => b,
        // What the page sent cannot be taken: the protocol says so in the
        // run it asked for. Who may not ask, or asks too often, is told so
        // before there is one.
        Err((400 | 404 | 409, why, _)) => {
            let mut told = Told::new(&req.body, "");
            stream.write_all(stream_head(&headers).as_bytes())?;
            send(stream, vec![told.begins()])?;
            return send(stream, told.fails(&why, "refused"));
        }
        Err((code, why, retry)) => {
            if let Some(secs) = retry {
                headers.push(("retry-after", secs.to_string()));
            }
            return respond_with(stream, code, &json!({"error": why}), &headers);
        }
    };
    headers.push(("location", format!("{}/runs/{id}", e.at())));
    let mut told = Told::new(&req.body, &id);
    let mut feed = crate::aloud::Feed::new(file, (wf, e), &path, &id, after);
    stream.write_all(stream_head(&headers).as_bytes())?;
    send(stream, vec![told.begins()])?;
    let mut spoke = std::time::Instant::now();
    let mut looked = spoke;
    loop {
        let all = feed.more();
        let asked = all.iter().any(|(_, ev)| ev["type"] == "ask");
        for (_, ev) in &all {
            send(stream, told.event(ev))?;
            spoke = std::time::Instant::now();
        }
        if told.over {
            return Ok(());
        }
        // Where it waits for its caller, the page's run is over: the answer
        // begins the next.
        if asked || looked.elapsed() > Duration::from_millis(500) {
            looked = std::time::Instant::now();
            let view = endpoint::view(file, &path, &id, e).unwrap_or_default();
            if view["state"] == "waiting" && a2a::at_rest(&view) {
                for (_, ev) in feed.more() {
                    send(stream, told.event(&ev))?;
                }
                if !told.over {
                    let asks = view["asks"].as_array().cloned().unwrap_or_default();
                    send(stream, told.asks(&asks))?;
                }
                return Ok(());
            }
        }
        if spoke.elapsed() > Duration::from_secs(10) {
            write!(stream, ": waiting\n\n")?;
            stream.flush()?;
            spoke = std::time::Instant::now();
        }
        std::thread::sleep(feed.pace());
    }
}

/// What a page answers is put on the run's record. The events up to where it
/// was asked were sent before: how many they are.
fn page_answers(
    server: &Arc<Server>,
    req: &Request,
    e: &Expose,
    id: &str,
    path: &str,
    said: &[crate::ag_ui::Said],
) -> Result<usize, String> {
    use crate::ag_ui::{answer, How, Told};
    let view = endpoint::view(&server.program.file, path, id, e)?;
    let open = view["asks"].as_array().cloned().unwrap_or_default();
    if let Some(left) = Told::new(&req.body, id).unanswered(&open, said) {
        return Err(format!(
            "all that is asked is answered at once, and nothing is said of: {left}"
        ));
    }
    let asked_at = |s: &crate::ag_ui::Said| {
        let lines = crate::journal::text(path).unwrap_or_default();
        let is = |l: &str| {
            serde_json::from_str::<Value>(l).is_ok_and(|l| {
                l["kind"] == "ask.waiting"
                    && l["data"]["id"] == s.ask.as_str()
                    && l["data"]["n"].as_u64().unwrap_or(0) == s.n
            })
        };
        let all = lines.lines().filter(|l| !l.trim().is_empty());
        all.enumerate()
            .filter(|(_, l)| is(l))
            .last()
            .map(|(i, _)| i + 1)
    };
    let mut after = 0;
    for s in said {
        let Some(at) = asked_at(s) else {
            return Err("no such question was asked".into());
        };
        after = after.max(at);
        let is = |a: &&Value| a["ask"] == s.ask.as_str() && a["n"].as_u64().unwrap_or(0) == s.n;
        let Some(ask) = open.iter().find(is) else {
            // Sent again, an answer is the one that was given.
            if answered_before(path, &s.ask).is_some() {
                continue;
            }
            return Err("the question is not open any more".into());
        };
        let Some(b) = answer(ask, &s.how) else {
            let why = match s.how {
                How::Leaves => "the person left the question",
                _ => "the question was not answered",
            };
            cancel_exposed(server, path, id, e, why, Duration::ZERO)?;
            return Ok(after);
        };
        let b = taken(server, path, e, &b)?;
        answer_exposed(server, path, id, e, &b)?;
    }
    Ok(after)
}

/// A call to a workflow as an agent (`a2a: yes`): Agent2Agent, over JSON-RPC.
fn agent(
    server: &Arc<Server>,
    stream: &Conn,
    req: &Request,
    wf: &Workflow,
    e: &Expose,
    mut headers: Vec<(&'static str, String)>,
) -> std::io::Result<()> {
    if req.garbled {
        let f = a2a::Fault::new(-32700, "the body is not JSON");
        return respond_with(stream, 200, &f.answer(&Value::Null), &headers);
    }
    let said = req
        .headers
        .get("a2a-version")
        .map(String::as_str)
        .or_else(|| query_value(&req.query, "A2A-Version"));
    let call = match a2a::call(&req.body, said) {
        Ok(c) => a2a::Call {
            base: public_base(req),
            ..c
        },
        Err((id, f)) => return respond_with(stream, 200, &f.answer(&id), &headers),
    };
    match agent_answers(server, stream, req, wf, e, &call, &headers) {
        Ok(None) => Ok(()),
        Ok(Some(result)) => respond_with(
            stream,
            200,
            &json!({"jsonrpc": "2.0", "id": call.id, "result": result}),
            &headers,
        ),
        Err(Refused::Io(e)) => Err(e),
        Err(Refused::Fault(f)) => respond_with(stream, 200, &f.answer(&call.id), &headers),
        Err(Refused::Busy(f, secs)) => {
            headers.push(("retry-after", secs.to_string()));
            respond_with(stream, 429, &f.answer(&call.id), &headers)
        }
    }
}

/// Why a call to an agent is not answered with a result.
enum Refused {
    Fault(a2a::Fault),
    /// Over the endpoint's `limit`: ask again in so many seconds.
    Busy(a2a::Fault, u64),
    Io(std::io::Error),
}

impl From<a2a::Fault> for Refused {
    fn from(f: a2a::Fault) -> Refused {
        Refused::Fault(f)
    }
}

/// The result of a call, or nothing when it was answered with a stream.
fn agent_answers(
    server: &Arc<Server>,
    stream: &Conn,
    req: &Request,
    wf: &Workflow,
    e: &Expose,
    call: &a2a::Call,
    headers: &[(&'static str, String)],
) -> Result<Option<Value>, Refused> {
    use a2a::{Fault, Method};
    let p = &call.params;
    // A task of this agent, by its id; another's is no task at all here.
    let mine = |id: &Value| -> Result<(String, String), Fault> {
        let id = id
            .as_str()
            .filter(|i| !i.is_empty())
            .ok_or_else(|| Fault::params("`id` is the task's"))?;
        let path = exposed_run(server, e, id).ok_or_else(Fault::no_task)?;
        Ok((id.to_string(), path))
    };
    let whole = Duration::from_millis(endpoint::wait_ms(e));
    match call.method {
        Method::Push => Err(Fault::new(
            -32003,
            "nobody is called back here: ask for the task, or follow it on a stream",
        )
        .into()),
        Method::Extended => Err(Fault::unsupported("the card is the whole of it").into()),
        Method::Get => {
            let (id, path) = mine(&p["id"])?;
            let (_, task) = task_after(&server.program.file, &path, &id, wf, e, Duration::ZERO);
            let task = a2a::reached(task, &call.base);
            Ok(Some(a2a::task_sent(call.version, task)))
        }
        Method::List => {
            let all = tasks_listed(server, wf, e, p)?;
            Ok(Some(a2a::reached(all, &call.base)))
        }
        Method::Cancel => {
            let (id, path) = mine(&p["id"])?;
            let why = p["metadata"]["reason"].as_str().unwrap_or("");
            cancel_exposed(
                server,
                &path,
                &id,
                e,
                why,
                whole.min(Duration::from_secs(5)),
            )
            .map_err(|m| Fault::new(-32002, m))?;
            let (_, task) = task_after(&server.program.file, &path, &id, wf, e, Duration::ZERO);
            Ok(Some(a2a::task_sent(call.version, task)))
        }
        Method::Subscribe => {
            let (id, path) = mine(&p["id"])?;
            let v = endpoint::view(&server.program.file, &path, &id, e).unwrap_or(Value::Null);
            if matches!(v["state"].as_str(), Some("done" | "failed" | "cancelled")) {
                return Err(Fault::unsupported("the task has ended: ask for it").into());
            }
            task_events(
                stream,
                &server.program.file,
                &path,
                &id,
                (wf, e),
                call,
                headers,
            )
            .map_err(Refused::Io)?;
            Ok(None)
        }
        Method::Send | Method::Stream => {
            let m = &p["message"];
            let (id, path) = if m["taskId"].as_str().is_some_and(|t| !t.is_empty()) {
                let (id, path) = mine(&m["taskId"])?;
                answer_task(server, e, m, &id, &path)?;
                (id, path)
            } else {
                begin_task(server, req, wf, e, m)?
            };
            if call.method == Method::Stream {
                task_events(
                    stream,
                    &server.program.file,
                    &path,
                    &id,
                    (wf, e),
                    call,
                    headers,
                )
                .map_err(Refused::Io)?;
                return Ok(None);
            }
            let wait = if p["configuration"]["returnImmediately"] == true {
                Duration::ZERO
            } else {
                whole
            };
            let (_, task) = task_after(&server.program.file, &path, &id, wf, e, wait);
            let task = a2a::reached(json!({"task": task}), &call.base);
            Ok(Some(a2a::sent(call.version, task)))
        }
    }
}

/// A message that begins a task: a run of the workflow, begun once however
/// often the message is sent.
fn begin_task(
    server: &Arc<Server>,
    req: &Request,
    wf: &Workflow,
    e: &Expose,
    m: &Value,
) -> Result<(String, String), Refused> {
    use a2a::Fault;
    let word = |v: &Value| {
        v.as_str()
            .filter(|t| !t.is_empty() && t.len() <= 190 && !t.chars().any(char::is_control))
            .map(String::from)
    };
    let name = word(&m["messageId"]).ok_or_else(|| {
        Fault::params("`message.messageId` is the message's own name, 1 to 190 characters")
    })?;
    let mut origin = json!({"message": name});
    if !m["contextId"].is_null() && m["contextId"] != "" {
        origin["context"] = json!(word(&m["contextId"])
            .ok_or_else(|| Fault::params("`message.contextId` is 1 to 190 characters"))?);
    }
    let inputs = a2a::inputs(&server.program.file, wf, e, m)?;
    let begun = start_exposed(
        server,
        wf,
        e,
        &inputs,
        Some(&format!("a2a:{name}")),
        &caller(req),
        req.token.as_deref(),
        json!({"a2a": origin}),
    );
    match begun {
        Ok((id, _)) => {
            let path = format!("{}/{id}.jsonl", server.runs);
            Ok((id, path))
        }
        Err((429, why, secs)) => Err(Refused::Busy(
            Fault::new(-32603, why),
            secs.unwrap_or(1),
        )),
        Err((409, ..)) => Err(Fault::params(
            "this `messageId` was sent before with something else in it: a new message has a name of its own",
        )
        .into()),
        Err((400 | 403, why, _)) => Err(Fault::params(why).into()),
        Err((_, why, _)) => Err(Fault::new(-32603, why).into()),
    }
}

/// A message to a task that is there: the answer to what it asks.
fn answer_task(
    server: &Arc<Server>,
    e: &Expose,
    m: &Value,
    id: &str,
    path: &str,
) -> Result<(), Refused> {
    use a2a::Fault;
    if m["contextId"]
        .as_str()
        .is_some_and(|c| !c.is_empty() && c != context_of(path, id))
    {
        return Err(Fault::params("the task is part of another `contextId`").into());
    }
    let view =
        endpoint::view(&server.program.file, path, id, e).map_err(|m| Fault::new(-32603, m))?;
    if matches!(
        view["state"].as_str(),
        Some("done" | "failed" | "cancelled")
    ) {
        return Err(Fault::unsupported("the task has ended: a new message begins another").into());
    }
    let asks = view["asks"].as_array().cloned().unwrap_or_default();
    if asks.is_empty() {
        return Err(
            Fault::unsupported("the task is under way, and asks its caller nothing").into(),
        );
    }
    let said = a2a::answered(&asks, m)?;
    let said = taken(server, path, e, &said).map_err(Fault::params)?;
    if let Some(n) = said["n"].as_u64() {
        let (ask, answer) = (
            said["ask"].as_str().unwrap_or(""),
            said["answer"].as_str().unwrap_or(""),
        );
        let me = (e.role.as_str(), by_name(e));
        if let Some((_, why)) =
            asking_mismatch(path, ask, n, answer, &said["value"], &Value::Null, me)
        {
            return match why["again"] == true {
                true => Ok(()),
                false => Err(Fault::params(crate::expr::text(&why["error"])).into()),
            };
        }
    }
    answer_exposed(server, path, id, e, &said).map_err(|m| Fault::params(m).into())
}

/// The tasks of an agent, the last to move first. For who holds its key:
/// where anyone may call, a task is known to who began it and to no other.
fn tasks_listed(
    server: &Server,
    wf: &Workflow,
    e: &Expose,
    p: &Value,
) -> Result<Value, a2a::Fault> {
    use a2a::Fault;
    if e.open {
        return Err(Fault::unsupported(
            "anyone may call this agent, so it lists nobody's tasks: ask for one by its id",
        ));
    }
    let size = match &p["pageSize"] {
        Value::Null => 50,
        n => match n.as_u64() {
            Some(n) if (1..=100).contains(&n) => n as usize,
            _ => return Err(Fault::params("`pageSize` is 1 to 100")),
        },
    };
    let after = match p["pageToken"].as_str().filter(|t| !t.is_empty()) {
        None => None,
        Some(t) => {
            Some(place(t).ok_or_else(|| Fault::params("`pageToken` is one this agent gave"))?)
        }
    };
    let since = match p["statusTimestampAfter"].as_str() {
        None => 0,
        Some(t) => crate::keep::moment(t, None).ok_or_else(|| {
            Fault::params("`statusTimestampAfter` is a moment, 2026-12-20T09:00:00Z")
        })?,
    };
    let mut found = runs_of(server, e);
    found.retain(|(at, _)| *at >= since);
    found.sort_by(|a, b| b.cmp(a));
    let (mut tasks, mut total, mut next) = (vec![], 0usize, String::new());
    for (at, id) in found {
        let path = format!("{}/{id}.jsonl", server.runs);
        // A run begun another way is no task of the protocol.
        if first_line(&path).is_none_or(|l| l["data"]["origin"]["a2a"].is_null()) {
            continue;
        }
        if let Some(c) = p["contextId"].as_str().filter(|c| !c.is_empty()) {
            if context_of(&path, &id) != c {
                continue;
            }
        }
        // In a list, a file is where it is fetched: a hundred runs would
        // hand over the files of a hundred.
        let the_task = || {
            let v = endpoint::view(&server.program.file, &path, &id, e)
                .unwrap_or_else(|_| json!({"id": id, "state": "running", "asks": [], "said": []}));
            task_seen(&path, &id, wf, &v, &[])
        };
        if let Some(s) = p["status"]
            .as_str()
            .filter(|s| *s != "TASK_STATE_UNSPECIFIED")
        {
            if the_task()["status"]["state"] != s {
                continue;
            }
        }
        total += 1;
        if after.as_ref().is_some_and(|a| (at, id.clone()) >= *a) {
            continue;
        }
        if tasks.len() == size {
            if next.is_empty() {
                let last: &(u64, String, Value) = &tasks[size - 1];
                next = format!("{}:{}", last.0, last.1);
            }
            continue;
        }
        let mut task = the_task();
        if p["includeArtifacts"] != true {
            if let Some(t) = task.as_object_mut() {
                t.remove("artifacts");
            }
        }
        tasks.push((at, id, task));
    }
    let shown: Vec<Value> = tasks.into_iter().map(|(_, _, t)| t).collect();
    Ok(json!({"pageSize": shown.len(), "totalSize": total, "nextPageToken": next, "tasks": shown}))
}

/// The head of an answer that is a stream of events.
fn stream_head(headers: &[(&str, String)]) -> String {
    crate::serve_ops::streaming(200);
    let mut head = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncache-control: no-cache\r\nx-accel-buffering: no\r\nconnection: close\r\n{}",
        request_id_header()
    );
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    head
}

/// A task as it happens: the task as it stands, what its workflow says, and
/// how it ends or what it asks, where the stream closes.
fn task_events(
    mut stream: &Conn,
    file: &crate::ast::File,
    path: &str,
    id: &str,
    (wf, e): (&Workflow, &Expose),
    call: &a2a::Call,
    headers: &[(&'static str, String)],
) -> std::io::Result<()> {
    let context = context_of(path, id);
    let send = |mut stream: &Conn, one: Value| -> std::io::Result<()> {
        let one = a2a::sent(call.version, a2a::reached(one, &call.base));
        let one = json!({"jsonrpc": "2.0", "id": call.id, "result": one});
        write!(stream, "data: {one}\n\n")?;
        stream.flush()
    };
    stream.write_all(stream_head(headers).as_bytes())?;
    let (first, task) = task_after(file, path, id, wf, e, Duration::ZERO);
    send(stream, json!({"task": task}))?;
    if a2a::at_rest(&first) {
        return Ok(());
    }
    let count = |v: &Value| v["said"].as_array().map_or(0, Vec::len);
    let mut told = count(&first);
    let mut idle = 0u32;
    // What its tasks write while they write it, for those the program names.
    let mut written =
        (!e.streams.is_empty()).then(|| crate::aloud::Feed::new(file, (wf, e), path, id, 0));
    loop {
        std::thread::sleep(match written.is_some() {
            true => crate::aloud::QUICK,
            false => Duration::from_millis(100),
        });
        for (_, ev) in written.as_mut().map_or(vec![], |f| f.more()) {
            if let Some(one) = a2a::written(&ev, id, &context) {
                send(stream, one)?;
            }
        }
        let Ok(view) = endpoint::view(file, path, id, e) else {
            continue;
        };
        let at = moved_at(path);
        for (n, text) in view["said"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .skip(told)
        {
            send(
                stream,
                a2a::says(id, &context, n + 1, &crate::expr::text(text), at),
            )?;
        }
        told = told.max(count(&view));
        if a2a::at_rest(&view) {
            let whole = given_whole(file, path, id, e, &view);
            for one in a2a::closing(&view, &whole, &wf.name, &context, at) {
                send(stream, one)?;
            }
            return Ok(());
        }
        idle += 1;
        if idle.is_multiple_of(100) {
            write!(stream, ": waiting\n\n")?;
            stream.flush()?;
        }
    }
}

/// What the tasks a route `streams` write, as they write it: a plain text
/// that comes in pieces. False: the run ended, asked somebody, or was waited
/// for long enough, before there was any, and nothing was sent.
///
/// What was sent cannot be taken back. Where a check refuses an answer that
/// was begun, or the run fails, the text is broken off without its end: the
/// caller sees that the request failed, and not an answer that looks whole.
fn words_as_written(
    mut stream: &Conn,
    mut feed: crate::aloud::Feed,
    wait: Duration,
    headers: &[(&str, String)],
) -> std::io::Result<bool> {
    let until = std::time::Instant::now() + wait;
    let mut began = false;
    let mut of = Value::Null;
    loop {
        for (_, ev) in feed.more() {
            match ev["type"].as_str().unwrap_or("") {
                "token" => {
                    let mut text = ev["text"].as_str().unwrap_or("").to_string();
                    if text.is_empty() {
                        continue;
                    }
                    if !began {
                        let head = stream_head(headers)
                            .replacen("text/event-stream", "text/plain; charset=utf-8", 1)
                            .replacen("\r\n\r\n", "\r\nx-content-type-options: nosniff\r\ntransfer-encoding: chunked\r\n\r\n", 1);
                        stream.write_all(head.as_bytes())?;
                    } else if ev["begins"] == true || ev["path"] != of {
                        // Another turn, or another task.
                        text.insert_str(0, "\n\n");
                    }
                    began = true;
                    of = ev["path"].clone();
                    write!(stream, "{:x}\r\n{text}\r\n", text.len())?;
                    stream.flush()?;
                }
                "taken_back" | "failed" | "cancelled" if began => {
                    crate::serve_ops::close_after();
                    return Ok(true);
                }
                "done" | "ask" | "waiting" if began => {
                    stream.write_all(b"0\r\n\r\n")?;
                    stream.flush()?;
                    return Ok(true);
                }
                "ask" => return Ok(false),
                _ => {}
            }
        }
        if feed.over || (!began && std::time::Instant::now() >= until) {
            return Ok(false);
        }
        std::thread::sleep(feed.pace());
    }
}

/// The run as it happens, as its caller is shown it: server-sent events,
/// each numbered by its place in the run, so a reader who lost the line
/// picks up where it was (`Last-Event-ID`, or `?after=`).
fn caller_events(
    stream: &Conn,
    feed: crate::aloud::Feed,
    began: Option<Value>,
    headers: &[(&str, String)],
) -> std::io::Result<()> {
    events_as_they_come(stream, feed, began, headers, None).map(|_| ())
}

/// The same, for a route as well: `why` says there what a run that failed is
/// said to have failed for. A route's answer has a status of its own, so its
/// first event waits until the run has begun a task or said something: one
/// that ends, or asks somebody, before that is answered whole (false).
fn events_as_they_come(
    mut stream: &Conn,
    mut feed: crate::aloud::Feed,
    began: Option<Value>,
    headers: &[(&str, String)],
    why: Option<&dyn Fn() -> String>,
) -> std::io::Result<bool> {
    let mut open = why.is_none();
    if open {
        stream.write_all(stream_head(headers).as_bytes())?;
    }
    if let Some(began) = began {
        write!(stream, "event: started\ndata: {began}\n\n")?;
    }
    stream.flush()?;
    let mut spoke = std::time::Instant::now();
    loop {
        let mut all = feed.more();
        if !open {
            let first = all.first().map(|(_, v)| v["type"].as_str().unwrap_or(""));
            if matches!(first, Some("done" | "failed" | "cancelled" | "ask")) {
                return Ok(false);
            }
            // One that is long about it is told that it was heard.
            if first.is_some() || spoke.elapsed() > Duration::from_secs(10) {
                stream.write_all(stream_head(headers).as_bytes())?;
                open = true;
            }
        }
        if let Some(why) = why {
            for (_, v) in all.iter_mut().filter(|(_, v)| v["type"] == "failed") {
                v["error"] = json!(why());
            }
        }
        if !all.is_empty() {
            spoke = std::time::Instant::now();
        }
        for (n, shown) in all {
            let kind = crate::aloud::event_name(&shown);
            if let Some(n) = n {
                writeln!(stream, "id: {n}")?;
            }
            write!(stream, "event: {kind}\ndata: {shown}\n\n")?;
        }
        if spoke.elapsed() > Duration::from_secs(10) {
            write!(stream, ": waiting\n\n")?;
            spoke = std::time::Instant::now();
        }
        stream.flush()?;
        if feed.over {
            return Ok(true);
        }
        std::thread::sleep(feed.pace());
    }
}

/// One conversation over a WebSocket: the caller begins runs, follows them
/// and answers what they ask, all as JSON messages.
///
///   -> {"type": "auth", "token": "..."}           where the endpoint has a key
///   -> {"type": "start", "inputs": {...}, "key"?}  <- {"type": "started", "run"}
///   -> {"type": "watch", "run", "after"?}
///   -> {"type": "answer", "run", "ask", "answer", "value"?, "edits"?}
///   -> {"type": "cancel", "run", "reason"?}        <- {"type": "cancelling", "run"}
///   -> {"type": "ping"}                            <- {"type": "pong"}
///   <- {"type": "said" | "step" | "ask" | "waiting" | "answered" | "done"
///       | "failed" | "cancelled", "run", "n", ...}
///   <- {"type": "error", "message"}
fn socket(
    server: &Arc<Server>,
    mut stream: &Conn,
    req: &Request,
    wf: &Workflow,
    e: &Expose,
) -> std::io::Result<()> {
    let header = |name: &str| req.headers.get(name).map(String::as_str).unwrap_or("");
    let upgrade = header("upgrade").eq_ignore_ascii_case("websocket")
        && header("connection")
            .to_ascii_lowercase()
            .contains("upgrade");
    let key = header("sec-websocket-key");
    if !upgrade || key.is_empty() || header("sec-websocket-version") != "13" {
        return respond_with(
            stream,
            400,
            &json!({"error": "this is a WebSocket: ask with `Upgrade: websocket`, version 13"}),
            &[("sec-websocket-version", "13".into())],
        );
    }
    // A page of a browser says where it comes from, and a socket is not
    // held by the rule that holds its other requests: it is held here.
    if let Some(origin) = req.headers.get("origin") {
        if !e.origins.iter().any(|o| o == "*" || o == origin) {
            return respond(
                stream,
                403,
                &json!({"error": "this origin may not call this endpoint"}),
            );
        }
    }
    crate::serve_ops::streaming(101);
    write!(
        stream,
        "HTTP/1.1 101 Switching Protocols\r\nupgrade: websocket\r\nconnection: Upgrade\r\nsec-websocket-accept: {}\r\n{}\r\n",
        endpoint::accept_key(key),
        request_id_header()
    )?;
    stream.flush()?;
    let glance = match e.streams.is_empty() {
        true => Duration::from_millis(100),
        false => crate::aloud::QUICK,
    };
    stream.set_read_timeout(Some(glance))?;
    let send = |mut stream: &Conn, v: &Value| -> std::io::Result<()> {
        stream.write_all(&endpoint::frame(0x1, v.to_string().as_bytes()))
    };
    let mut token = req.token.clone();
    let who = caller(req);
    let mut reader = endpoint::Reader::default();
    // The runs this conversation follows.
    let mut watched: Vec<crate::aloud::Feed> = vec![];
    let file = &server.program.file;
    let follow = |path: &str, id: &str, after: usize| {
        crate::aloud::Feed::new(file, (wf, e), path, id, after)
    };
    let mut quiet = std::time::Instant::now();
    let mut buf = [0u8; 8192];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => return Ok(()),
            Ok(n) => reader.push(&buf[..n]),
            Err(err)
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(err) => return Err(err),
        }
        loop {
            let msg = match reader.take() {
                Ok(Some(m)) => m,
                Ok(None) => break,
                Err(why) => {
                    let _ = send(stream, &json!({"type": "error", "message": why}));
                    let _ = stream.write_all(&endpoint::frame(0x8, &1002u16.to_be_bytes()));
                    return Ok(());
                }
            };
            quiet = std::time::Instant::now();
            let text = match msg {
                Incoming::Text(t) => t,
                Incoming::Ping(p) => {
                    stream.write_all(&endpoint::frame(0xA, &p))?;
                    continue;
                }
                Incoming::Pong => continue,
                Incoming::Close => {
                    let _ = stream.write_all(&endpoint::frame(0x8, &1000u16.to_be_bytes()));
                    return Ok(());
                }
            };
            let Ok(m) = serde_json::from_str::<Value>(&text) else {
                send(
                    stream,
                    &json!({"type": "error", "message": "a message is one JSON object"}),
                )?;
                continue;
            };
            let kind = m["type"].as_str().unwrap_or("");
            if kind == "ping" {
                send(stream, &json!({"type": "pong"}))?;
                continue;
            }
            if kind == "auth" {
                token = m["token"].as_str().map(String::from);
                if let Err(shut) = let_in(server, e, token.as_deref()) {
                    let why = match (&shut, e.signed_in.is_some()) {
                        (Shut::Token(why), true) => format!("this token does not do: {why}"),
                        (Shut::Away(_), _) => shut_out(req, e, &e.path, &shut, &mut vec![]).1,
                        _ => "wrong token".to_string(),
                    };
                    send(stream, &json!({"type": "error", "message": why}))?;
                    let _ = stream.write_all(&endpoint::frame(0x8, &1008u16.to_be_bytes()));
                    return Ok(());
                }
                send(stream, &json!({"type": "ready"}))?;
                continue;
            }
            // Held to at each message: a sign-in runs out while a socket is
            // open, and a new token goes on with it.
            let Ok(mine) = let_in(server, e, token.as_deref()) else {
                let why = match (&token, e.signed_in.is_some()) {
                    (Some(_), true) => "this token is no longer good: sign in again, and send {\"type\": \"auth\", \"token\": \"...\"}",
                    _ => "this endpoint takes a token: first send {\"type\": \"auth\", \"token\": \"...\"}",
                };
                send(stream, &json!({"type": "error", "message": why}))?;
                continue;
            };
            let e = &mine;
            match kind {
                "start" => {
                    match start_exposed(
                        server,
                        wf,
                        e,
                        &m["inputs"],
                        m["key"].as_str(),
                        &who,
                        token.as_deref(),
                        Value::Null,
                    ) {
                        Ok((id, new)) => {
                            send(stream, &json!({"type": "started", "run": id, "new": new}))?;
                            if !watched.iter().any(|f| f.id == id) {
                                let path = format!("{}/{id}.jsonl", server.runs);
                                watched.push(follow(&path, &id, 0));
                            }
                        }
                        Err((code, why, retry)) => send(
                            stream,
                            &json!({"type": "error", "message": why, "code": code, "retry_after": retry}),
                        )?,
                    }
                }
                "watch" => {
                    let id = m["run"].as_str().unwrap_or("");
                    match exposed_run(server, e, id) {
                        Some(path) => {
                            let after = m["after"].as_u64().unwrap_or(0) as usize;
                            watched.retain(|f| f.id != id);
                            watched.push(follow(&path, id, after));
                        }
                        None => send(
                            stream,
                            &json!({"type": "error", "message": "no such run", "run": id}),
                        )?,
                    }
                }
                "answer" => {
                    let id = m["run"].as_str().unwrap_or("");
                    let at = exposed_run(server, e, id);
                    let m = match at.as_deref().map(|path| taken(server, path, e, &m)) {
                        Some(Err(why)) => {
                            send(stream, &json!({"type": "error", "message": why, "run": id}))?;
                            continue;
                        }
                        Some(Ok(m)) => m,
                        None => m.clone(),
                    };
                    let done = match at {
                        // `asking`, not `n`: on this line `n` numbers the events.
                        Some(path) => match m["asking"].as_u64().and_then(|n| {
                            let (ask, answer) = (
                                m["ask"].as_str().unwrap_or(""),
                                m["answer"].as_str().unwrap_or(""),
                            );
                            asking_mismatch(
                                &path,
                                ask,
                                n,
                                answer,
                                &json!(given_with(&m, answer)),
                                &m["edits"],
                                (&e.role, by_name(e)),
                            )
                        }) {
                            // The same answer again to its asking: already recorded.
                            Some((200, _)) => Ok(()),
                            Some((_, body)) => {
                                Err(body["error"].as_str().unwrap_or("").to_string())
                            }
                            None => answer_exposed(server, &path, id, e, &m),
                        },
                        None => Err("no such run".to_string()),
                    };
                    if let Err(why) = done {
                        send(stream, &json!({"type": "error", "message": why, "run": id}))?;
                    }
                }
                // Told to stop: the run's `cancelled` comes on this line
                // when it is, to whoever follows it.
                "cancel" => {
                    let id = m["run"].as_str().unwrap_or("");
                    let reason = m["reason"].as_str().unwrap_or("");
                    let told = match exposed_run(server, e, id) {
                        Some(path) => {
                            // Where the run stood when it was told: a line
                            // that did not follow it follows it from here.
                            let seen = std::fs::read_to_string(&path)
                                .map(|t| t.lines().count())
                                .unwrap_or(0);
                            cancel_run(server, id, &path, &e.role, reason, false)
                                .map(|_| (path, seen))
                        }
                        None => Err("no such run".to_string()),
                    };
                    match told {
                        Ok((path, seen)) => {
                            send(stream, &json!({"type": "cancelling", "run": id}))?;
                            if !watched.iter().any(|f| f.id == id) {
                                watched.push(follow(&path, id, seen));
                            }
                        }
                        Err(why) => {
                            send(stream, &json!({"type": "error", "message": why, "run": id}))?
                        }
                    }
                }
                other => send(
                    stream,
                    &json!({"type": "error", "message": format!("`{other}` is not a message of this socket: start, watch, answer, cancel, auth or ping")}),
                )?,
            }
        }
        // What the runs it follows have done since.
        for feed in watched.iter_mut() {
            for (n, mut shown) in feed.more() {
                shown["run"] = json!(feed.id);
                if let Some(n) = n {
                    shown["n"] = json!(n);
                }
                send(stream, &shown)?;
            }
        }
        watched.retain(|f| !f.over);
        // A line nobody has spoken on for a while is tried: a caller that
        // left is found, and its thread let go.
        if quiet.elapsed() > Duration::from_secs(25) {
            stream.write_all(&endpoint::frame(0x9, b""))?;
            quiet = std::time::Instant::now();
        }
    }
}
