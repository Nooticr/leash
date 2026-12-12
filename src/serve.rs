//! Spina as a server. An application starts a run, follows it, and passes on
//! what humans answer, with four calls. It keeps nothing of Spina in its own
//! process: the journals on disk are the runs.
//!
//!   POST /runs                 {workflow?, inputs, context?, as}  -> {id}
//!   GET  /runs/{id}?as=role    where the run stands
//!   GET  /runs/{id}/events     the live feed (server-sent events)
//!   POST /runs/{id}/answers    {ask, answer, value?, as}
//!   GET  /runs?as=role&state=  the runs this role may watch
//!   GET  /workflows            what this program can run

use crate::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Server {
    program: Program,
    runs: String,
    /// Runs accepted whose journal has no first line yet, with their workflow.
    starting: Mutex<std::collections::HashMap<String, String>>,
    /// Runs a thread is working on right now.
    active: Mutex<HashSet<String>>,
    /// If set, every call must carry it as a bearer token.
    token: Option<String>,
    counter: AtomicU64,
}

struct Request {
    method: String,
    path: String,
    query: String,
    token: Option<String>,
    body: Value,
}

pub fn serve(program: Program, runs: &str, addr: &str) -> Result<(), String> {
    std::fs::create_dir_all(runs).map_err(|e| format!("{runs}: {e}"))?;
    let listener = TcpListener::bind(addr).map_err(|e| format!("{addr}: {e}"))?;
    let token = std::env::var("SPINA_TOKEN").ok().filter(|t| !t.is_empty());
    println!(
        "spina: serving {} workflow(s) on http://{addr}  plan {}  runs in {runs}{}",
        program.file.workflows.len(),
        &program.plan[..12],
        if token.is_some() {
            ""
        } else {
            "  (no SPINA_TOKEN: open to anyone who can reach it)"
        }
    );
    let server = Arc::new(Server {
        program,
        runs: runs.to_string(),
        starting: Mutex::new(Default::default()),
        active: Mutex::new(HashSet::new()),
        token,
        counter: AtomicU64::new(0),
    });
    resume_unfinished(&server);
    // Time passes for the runs that wait: each is looked at again now and
    // then, so a question's `timeout` does what it says without a visitor.
    let sweeper = server.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(30));
        let Ok(dir) = std::fs::read_dir(&sweeper.runs) else {
            continue;
        };
        for entry in dir.flatten() {
            let path = entry.path();
            let Some(id) = path.file_stem().and_then(|s| s.to_str()).map(String::from) else {
                continue;
            };
            // Journals only: the directory also holds the team's board, the
            // marks of the runs being played and their output.
            if path.extension().is_none_or(|x| x != "jsonl") {
                continue;
            }
            // A run held back by a changed tool is looked at again too: it
            // goes on by itself once a person has locked the tools again.
            let waiting = crate::status(&path.to_string_lossy())
                .is_ok_and(|s| s["state"] == "waiting" || s["state"] == "held");
            if waiting {
                spawn_run(&sweeper, id, None);
            }
        }
    });
    // The clock: every scheduled workflow begins at its moments, from the
    // moment the server started. What was due while it was down is not made
    // up for; a moment it has already begun (same id) is not begun twice.
    let clock = server.clone();
    std::thread::spawn(move || {
        let now = || chrono::Utc::now().timestamp_millis();
        let mut last: std::collections::HashMap<(String, usize), i64> = Default::default();
        let mut previous: std::collections::HashMap<(String, usize), String> = Default::default();
        let began = now();
        loop {
            std::thread::sleep(Duration::from_secs(5));
            for w in &clock.program.file.workflows {
                for (i, s) in w.body.schedules.iter().enumerate() {
                    let key = (w.name.clone(), i);
                    let from = *last.get(&key).unwrap_or(&began);
                    let Some(at) = crate::schedule::next_after(s, from) else {
                        continue;
                    };
                    if at > now() {
                        continue;
                    }
                    last.insert(key.clone(), at);
                    // A moment long past (the machine slept, the process was
                    // stopped) is not made up for, one tick after another.
                    if now() - at > 90_000 {
                        last.insert(key.clone(), now());
                        eprintln!(
                            "spina: schedule of `{}`: the moment of {} is past, it is not made up for",
                            w.name,
                            crate::schedule::show(s, at)
                        );
                        continue;
                    }
                    let id = crate::schedule::run_id(&w.name, i, at);
                    // Read from the journals, not from memory: a server
                    // started again still knows its last run has not ended.
                    let _ = &previous;
                    let prefix = crate::schedule::run_id(&w.name, i, 0);
                    let prefix = prefix
                        .rsplit_once('-')
                        .map(|(p, _)| format!("{p}-"))
                        .unwrap_or_default();
                    let busy = std::fs::read_dir(&clock.runs).is_ok_and(|dir| {
                        dir.flatten().any(|e| {
                            let name = e.file_name().to_string_lossy().to_string();
                            name.starts_with(&prefix)
                                && name.ends_with(".jsonl")
                                && crate::status(&e.path().to_string_lossy()).is_ok_and(|st| {
                                    st["state"] != "done" && st["state"] != "failed"
                                })
                        })
                    });
                    if busy && !s.overlap {
                        eprintln!(
                            "spina: schedule of `{}` skipped at {}: its last run has not ended",
                            w.name,
                            crate::schedule::show(s, at)
                        );
                        continue;
                    }
                    let origin = json!({"schedule": s.src(), "at": crate::schedule::show(s, at)});
                    // What the schedule gives the run, since nobody is there to.
                    let inputs =
                        match crate::runtime::plain_inputs(&clock.program.file, w, &s.inputs) {
                            Ok(inputs) => inputs,
                            Err(m) => {
                                eprintln!("spina: schedule of `{}`: {m}", w.name);
                                continue;
                            }
                        };
                    match begin(&clock, &id, &w.name, inputs, json!({}), &s.role, origin) {
                        Ok(()) => {
                            eprintln!("spina: schedule began `{}` as run {id}", w.name);
                            previous.insert(key, id);
                        }
                        Err(m) => eprintln!("spina: schedule of `{}`: {m}", w.name),
                    }
                }
            }
        }
    });
    for stream in listener.incoming().flatten() {
        let server = server.clone();
        std::thread::spawn(move || {
            let _ = handle(&server, stream);
        });
    }
    Ok(())
}

fn read_request(stream: &TcpStream) -> Option<Request> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let (mut length, mut token) = (0usize, None);
    loop {
        let mut h = String::new();
        reader.read_line(&mut h).ok()?;
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            match k.to_ascii_lowercase().as_str() {
                "content-length" => length = v.trim().parse().unwrap_or(0),
                "authorization" => token = v.trim().strip_prefix("Bearer ").map(String::from),
                _ => {}
            }
        }
    }
    let mut raw = vec![0u8; length.min(16 * 1024 * 1024)];
    reader.read_exact(&mut raw).ok()?;
    let body = serde_json::from_slice(&raw).unwrap_or(Value::Null);
    Some(Request {
        method,
        path: path.to_string(),
        query: query.to_string(),
        token,
        body,
    })
}

fn respond(mut stream: &TcpStream, status: u16, body: &Value) -> std::io::Result<()> {
    let text = body.to_string();
    let reason = match status {
        200 => "OK",
        201 => "Created",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        _ => "Error",
    };
    write!(
        stream,
        "HTTP/1.1 {status} {reason}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}",
        text.len()
    )
}

fn query_value<'q>(query: &'q str, key: &str) -> Option<&'q str> {
    query
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v)
}

fn handle(server: &Arc<Server>, stream: TcpStream) -> std::io::Result<()> {
    let Some(req) = read_request(&stream) else {
        return respond(&stream, 400, &json!({"error": "cannot read the request"}));
    };
    if server.token.is_some() && req.token != server.token {
        return respond(
            &stream,
            401,
            &json!({"error": "missing or wrong bearer token"}),
        );
    }
    let segments: Vec<&str> = req.path.trim_matches('/').split('/').collect();
    match (req.method.as_str(), segments.as_slice()) {
        ("GET", ["runs"]) => {
            // Every run this caller may watch, the newest last, optionally
            // only those in one state.
            let wanted = query_value(&req.query, "state");
            let mut ids: Vec<String> = std::fs::read_dir(&server.runs)
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|e| {
                    let p = e.path();
                    (p.extension().is_some_and(|x| x == "jsonl"))
                        .then(|| p.file_stem().and_then(|s| s.to_str()).map(String::from))
                        .flatten()
                })
                .collect();
            ids.sort();
            let mut list = vec![];
            for id in ids {
                let Ok(path) = readable(server, &id, &req) else {
                    continue;
                };
                let Ok(s) = crate::status(&path) else {
                    continue;
                };
                if wanted.is_some_and(|w| s["state"] != w) {
                    continue;
                }
                list.push(json!({
                    "id": id, "workflow": s["workflow"], "state": s["state"], "events": s["events"],
                    "waiting_on": s["pending"].as_array().map(|p| p.len()).unwrap_or(0), "cost": s["cost"],
                }));
            }
            respond(&stream, 200, &json!({"runs": list}))
        }
        ("GET", ["team"]) => {
            let board = format!("{}/board.json", server.runs);
            match crate::team_status(&server.program, Some(&board), Some(&server.runs)) {
                Ok(s) => respond(&stream, 200, &s),
                Err(m) => respond(&stream, 404, &json!({"error": m})),
            }
        }
        ("GET", ["schedules"]) => {
            let now = chrono::Utc::now().timestamp_millis();
            let mut list = vec![];
            for w in &server.program.file.workflows {
                for s in &w.body.schedules {
                    let next = crate::schedule::next_after(s, now);
                    list.push(json!({
                        "workflow": w.name, "schedule": s.src(), "as": s.role, "overlap": s.overlap,
                        "next": next.map(|t| crate::schedule::show(s, t)), "next_ms": next,
                    }));
                }
            }
            respond(&stream, 200, &json!({"schedules": list}))
        }
        ("GET", ["workflows"]) => {
            let list: Vec<Value> = server
                .program
                .file
                .workflows
                .iter()
                .map(|w| {
                    json!({
                        "name": w.name, "label": w.body.label,
                        "inputs": w.params.iter().map(|p| json!({
                            "name": p.name, "type": crate::expr::type_name(&p.ty), "required": p.default.is_none(),
                        })).collect::<Vec<_>>(),
                        "output": crate::expr::type_name(&w.out_type),
                        "access": w.body.access.as_ref().map(|a| json!({"run": a.run, "watch": a.watch, "decide": a.decide})),
                    })
                })
                .collect();
            respond(
                &stream,
                200,
                &json!({"plan": server.program.plan, "workflows": list}),
            )
        }
        ("POST", ["runs"]) => start(server, &stream, &req),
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
            match crate::signal_from_outside(&server.program, signal, &b["value"], by) {
                Err(m) => respond(&stream, 400, &json!({"error": m})),
                Ok(list) => {
                    let mut begun = vec![];
                    for req in list {
                        if let Err(m) = begin(
                            server,
                            &req.id,
                            &req.workflow,
                            req.inputs,
                            json!({}),
                            &req.role,
                            req.origin,
                        ) {
                            return respond(&stream, 500, &json!({"error": m, "begun": begun}));
                        }
                        begun.push(json!({"workflow": req.workflow, "id": req.id}));
                    }
                    respond(&stream, 201, &json!({"signal": signal, "begun": begun}))
                }
            }
        }
        ("GET", ["runs", id]) => match readable(server, id, &req) {
            Ok(path) => match crate::status(&path) {
                Ok(mut s) => {
                    s["id"] = json!(id);
                    respond(&stream, 200, &s)
                }
                Err(m) => respond(&stream, 404, &json!({"error": m})),
            },
            Err((code, m)) => respond(&stream, code, &json!({"error": m})),
        },
        ("GET", ["runs", id, "events"]) => match readable(server, id, &req) {
            Ok(path) => events(&stream, &path),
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
            let value = if b["value"].is_null() {
                None
            } else {
                Some(b["value"].clone())
            };
            match crate::answer(&path, ask, answer, value, role) {
                Ok(()) => {
                    spawn_run(server, id.to_string(), None);
                    respond(&stream, 200, &json!({"recorded": true}))
                }
                Err(m) => respond(&stream, 400, &json!({"error": m})),
            }
        }
        _ => respond(&stream, 404, &json!({"error": "no such route"})),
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

fn journal_path(server: &Server, id: &str) -> Option<String> {
    let safe = safe_id(id);
    let path = format!("{}/{id}.jsonl", server.runs);
    (safe && std::path::Path::new(&path).exists()).then_some(path)
}

/// The run's journal, if this caller's role may watch its workflow.
fn readable(server: &Server, id: &str, req: &Request) -> Result<String, (u16, String)> {
    let path = journal_path(server, id).ok_or((404, "no such run".to_string()))?;
    let first = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| {
            t.lines()
                .find(|l| !l.trim().is_empty())
                .and_then(|l| serde_json::from_str::<Value>(l).ok())
        })
        .unwrap_or(Value::Null);
    // A run just accepted has written nothing yet: the server remembers
    // which workflow it is. A file with no workflow to its name is not a run
    // anyone may be shown, whatever role they give.
    let name = match first["data"]["workflow"].as_str() {
        Some(n) if first["kind"] == "run.started" => Some(n.to_string()),
        _ => server.starting.lock().unwrap().get(id).cloned(),
    };
    let wf = name
        .as_deref()
        .and_then(|n| server.program.file.workflow(n));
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

/// A server that stopped mid-run left runs with no one working on them.
/// Each is picked up where its journal ends.
fn resume_unfinished(server: &Arc<Server>) {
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
        let state = crate::status(&path.to_string_lossy()).ok();
        if state.is_some_and(|s| s["state"] == "running" || s["state"] == "held") {
            println!("spina: resuming run {id}");
            spawn_run(server, id, None);
        }
    }
}

fn start(server: &Arc<Server>, stream: &TcpStream, req: &Request) -> std::io::Result<()> {
    let b = &req.body;
    if !b.is_object() {
        return respond(
            stream,
            400,
            &json!({"error": "the body must be a JSON object: {workflow, inputs, context, as}"}),
        );
    }
    let wf = match server.program.startable(b["workflow"].as_str()) {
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
    // Refused here, while the caller is still listening, not inside the run.
    if let Err(m) = crate::runtime::preflight(&server.program.file, wf, &inputs, &context, &role) {
        let code = if m.contains("may not run") { 403 } else { 400 };
        return respond(stream, code, &json!({"error": m}));
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let id = format!(
        "r{now:x}{:03x}",
        server.counter.fetch_add(1, Ordering::SeqCst) % 4096
    );
    if let Err(e) = begin(server, &id, &wf.name, inputs, context, &role, Value::Null) {
        return respond(stream, 500, &json!({"error": e}));
    }
    respond(
        stream,
        201,
        &json!({"id": id, "workflow": wf.name, "plan": server.program.plan}),
    )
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
    let path = format!("{}/{id}.jsonl", server.runs);
    // Begun for good once its first line is written; a journal created and
    // still empty is a run that was about to begin, and begins now.
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 0) {
        spawn_run(server, id.to_string(), None);
        return Ok(());
    }
    server
        .starting
        .lock()
        .unwrap()
        .insert(id.to_string(), workflow.to_string());
    // The journal exists from this moment: the run can be read at once.
    // Created, never emptied: if another call got there first, the run is
    // already begun and this call adds nothing.
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
    {
        Ok(_) => {}
        // Created by an earlier call. If it holds its first line, the run
        // is begun and is picked up; if it is still empty (the server died
        // right after creating it), it begins now, with what it is given.
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            if std::fs::metadata(&path).is_ok_and(|m| m.len() > 0) {
                spawn_run(server, id.to_string(), None);
                return Ok(());
            }
        }
        Err(e) => return Err(format!("cannot create the run's journal: {e}")),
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
    Ok(())
}

/// The workflow, its inputs, its context, who starts it, and what began it.
type Launch = (String, Value, Value, String, Value);

/// Works on a run until it ends or waits for a human. A resumed run reads
/// what it was started with from its own journal.
fn spawn_run(server: &Arc<Server>, id: String, launch: Option<Launch>) {
    if !server.active.lock().unwrap().insert(id.clone()) {
        return;
    }
    let server = server.clone();
    std::thread::spawn(move || {
        let path = format!("{}/{id}.jsonl", server.runs);
        let launch = launch.or_else(|| {
            let text = std::fs::read_to_string(&path).ok()?;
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
            loop {
                // A `spawn` step begins another run on this same server.
                let again = server.clone();
                let run = Engine::live(&server.program)
                    .journal(&path)
                    .board(crate::board::FileBoard(
                        std::path::Path::new(&server.runs).join("board.json"),
                    ))
                    .on_spawn(move |req| {
                        begin(
                            &again,
                            &req.id,
                            &req.workflow,
                            req.inputs.clone(),
                            json!({}),
                            &req.role,
                            req.origin.clone(),
                        )
                    })
                    .origin(origin.clone())
                    .run(Some(&wf), &inputs, &context, &role);
                let waiting_on = match run {
                    Ok(r) if matches!(r.outcome, Outcome::Waiting) => r.pending.len(),
                    Ok(_) => break,
                    Err(m) => {
                        eprintln!("spina: run {id}: {m}");
                        break;
                    }
                };
                // An answer can land while the run is still walking. It is in
                // the file, not in this walk's memory: read the file, and let
                // go of the run only under the lock the answerer also takes.
                let mut active = server.active.lock().unwrap();
                let open = crate::pending(&path).map(|p| p.len()).unwrap_or(waiting_on);
                if open < waiting_on {
                    continue;
                }
                active.remove(&id);
                return;
            }
        }
        server.active.lock().unwrap().remove(&id);
    });
}

/// Streams the journal as it grows, one event per line, until the run ends
/// or the reader leaves.
fn events(mut stream: &TcpStream, path: &str) -> std::io::Result<()> {
    write!(stream, "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncache-control: no-cache\r\nconnection: close\r\n\r\n")?;
    let mut sent = 0usize;
    let mut idle = 0u32;
    loop {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let lines: Vec<&str> = text.lines().collect();
        let mut ended = false;
        for (n, line) in lines.iter().enumerate().skip(sent) {
            // The id is the event's place in the run: a reader can resume from it.
            write!(stream, "id: {}\ndata: {line}\n\n", n + 1)?;
            ended |=
                line.contains("\"kind\":\"run.done\"") || line.contains("\"kind\":\"run.failed\"");
        }
        stream.flush()?;
        if ended {
            return Ok(());
        }
        if lines.len() == sent {
            idle += 1;
            // A comment line: it costs nothing and finds a reader who left.
            if idle.is_multiple_of(50) {
                write!(stream, ": waiting\n\n")?;
            }
        } else {
            idle = 0;
        }
        sent = lines.len();
        std::thread::sleep(Duration::from_millis(200));
    }
}
