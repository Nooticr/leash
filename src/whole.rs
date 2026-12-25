//! `use: all` in a set of tools, and `tools: [notion.*]` in a task: whatever
//! the set's MCP server lists when a run begins.
//!
//! Before a run they are one tool of the set, `notion.*`, that nothing
//! describes: the checks take it as they take any other such tool (it acts,
//! and answers text from outside). As the run begins the server is asked for
//! its list, which goes on the run's first line, and the run is played on the
//! program with each tool named: what holds a call (the policy, a limit, an
//! approval) then knows it by its own name. A run played again reads the
//! list back: a tool that came since is the next run's.

use crate::ast::{set_of_every, File, Sometimes, Step, Task, TestDecl, TestStep, EVERY};
use serde_json::{json, Map, Value};

/// A tool of a listed set: the program's name for it, and its server's.
pub type Named = (String, String);

/// The sets whose server says which tools they have.
pub fn sets(file: &File) -> Vec<&str> {
    let all = file.tools.iter().filter(|e| e.all);
    all.map(|e| e.name.as_str()).collect()
}

/// A list of a set's tools as it is written: `[search, find]`, `all`.
pub fn list(names: &[String]) -> String {
    match names.iter().any(|n| n == EVERY) {
        true => "all".into(),
        false => format!("[{}]", names.join(", ")),
    }
}

/// Whether a policy's `set.tool` or `set.*` speaks of a tool the program
/// lets in. Of a set that is all its server lists, any name may be one.
pub fn speaks_of(file: &File, pattern: &str) -> bool {
    file.tools.iter().any(|e| {
        let of_set = pattern.strip_prefix(e.name.as_str());
        e.all && of_set.is_some_and(|rest| rest.len() > 1 && rest.starts_with('.'))
            || e.names
                .iter()
                .any(|n| crate::ast::tool_matches(pattern, &format!("{}.{n}", e.name)))
    })
}

/// Every task of some steps, however deep.
fn tasks(steps: &mut [Step], f: &mut impl FnMut(&mut Task)) {
    for s in steps {
        match s {
            Step::Task(t) => f(t),
            Step::Workflow(w) => tasks(&mut w.body.steps, f),
            _ => {}
        }
        for b in s.blocks_mut() {
            tasks(b, f);
        }
    }
}

/// The sets of a program that some workflows offer whole: a run that plays
/// none of these asks no server for its list.
pub fn offered(file: &File, workflows: &[String]) -> Vec<String> {
    let mut whole: Vec<String> = vec![];
    for w in file
        .workflows
        .iter()
        .filter(|w| workflows.contains(&w.name))
    {
        tasks(&mut w.body.steps.clone(), &mut |t| {
            let sets = t.tools.iter().filter_map(|n| set_of_every(n));
            whole.extend(sets.map(String::from));
        });
    }
    let sets = sets(file).into_iter();
    sets.filter(|s| whole.iter().any(|w| w == s))
        .map(String::from)
        .collect()
}

/// `books.*` for a set that names its tools is each of them, from the start.
pub fn spell_out(file: &mut File) {
    let named: Vec<(String, Vec<String>)> = file
        .tools
        .iter()
        .filter(|e| !e.all)
        .map(|e| (e.name.clone(), e.names.clone()))
        .collect();
    spread(file, &named);
}

/// Puts the tools of each set in the place of `set.*`, in every task.
fn spread(file: &mut File, sets: &[(String, Vec<String>)]) {
    let of = |name: &str| {
        let set = set_of_every(name)?;
        sets.iter().find(|(s, _)| s == set).map(|(_, names)| names)
    };
    let mut each =
        |t: &mut Task| {
            if !t.tools.iter().any(|n| of(n).is_some()) {
                return;
            }
            // One named beside it goes by what is said of it there.
            let said = t.tools.clone();
            let taken = |n: &String, out: &Vec<String>| said.contains(n) || out.contains(n);
            let mut out: Vec<String> = vec![];
            for n in &said {
                match of(n) {
                    Some(names) => {
                        for x in names {
                            if !taken(x, &out) {
                                out.push(x.clone());
                            }
                        }
                    }
                    None => out.push(n.clone()),
                }
            }
            let mut when: Vec<Sometimes> = vec![];
            for s in &t.tools_when {
                match of(&s.name) {
                    Some(names) => when.extend(names.iter().filter(|n| !said.contains(n)).map(
                        |n| Sometimes {
                            name: n.clone(),
                            ..s.clone()
                        },
                    )),
                    None => when.push(s.clone()),
                }
            }
            let whose = std::mem::take(&mut t.theirs);
            for (n, who) in whose {
                match of(&n) {
                    Some(names) => t.theirs.extend(
                        (names.iter().filter(|x| !said.contains(x)))
                            .map(|x| (x.clone(), who.clone())),
                    ),
                    None => t.theirs.push((n, who)),
                }
            }
            t.tools = out;
            t.tools_when = when;
        };
    for w in &mut file.workflows {
        tasks(&mut w.body.steps, &mut each);
    }
    // And of what an agent brings with it.
    for a in &mut file.agents {
        if a.tools.iter().any(|n| of(n).is_some()) {
            let mut out: Vec<String> = vec![];
            for n in std::mem::take(&mut a.tools) {
                let all = of(&n).cloned().unwrap_or_else(|| vec![n]);
                out.extend(
                    all.into_iter()
                        .filter(|x| !out.contains(x))
                        .collect::<Vec<_>>(),
                );
            }
            a.tools = out;
        }
    }
}

/// What the program calls the tools a server lists: by the name it has given
/// one (a contract, `reads:`), or by the server's own where that is a name
/// (`notion-search` is `notion_search`), with the set's before it where
/// another tool of the program has it.
pub fn named(file: &File, set: &str, served: &[String]) -> Vec<Named> {
    let Some(e) = file.tools.iter().find(|e| e.name == set) else {
        return vec![];
    };
    let mut out: Vec<Named> = vec![];
    for theirs in served {
        let known = e
            .program_name(theirs)
            .filter(|n| e.names.iter().any(|x| x == n));
        if let Some(own) = known {
            if !out.iter().any(|(x, _)| x == own) {
                out.push((own.to_string(), theirs.clone()));
            }
            continue;
        }
        if theirs.is_empty() {
            continue;
        }
        let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let mut own: String = theirs
            .chars()
            .map(|c| if word(c) { c } else { '_' })
            .collect();
        let taken = |n: &str, out: &[Named]| {
            n == "submit"
                || n == "calc"
                || out.iter().any(|(x, _)| x == n)
                || file.tools.iter().any(|e| e.names.iter().any(|x| x == n))
        };
        if taken(&own, &out) || own.starts_with(|c: char| c.is_ascii_digit()) {
            own = format!("{set}_{own}");
        }
        let mut nth = 1;
        let first = own.clone();
        while taken(&own, &out) {
            nth += 1;
            own = format!("{first}_{nth}");
        }
        out.push((own, theirs.clone()));
    }
    out
}

/// How a run's first line holds it: each set's tools, the program's name for
/// each and its server's.
pub fn said(listed: &[(String, Vec<Named>)]) -> Value {
    let one = |names: &Vec<Named>| {
        let all = names.iter().map(|(n, r)| (n.clone(), json!(r)));
        Value::Object(all.collect::<Map<String, Value>>())
    };
    Value::Object(listed.iter().map(|(s, n)| (s.clone(), one(n))).collect())
}

/// The same, read back.
pub fn read(said: &Value) -> Vec<(String, Vec<Named>)> {
    let sets = said.as_object().into_iter().flatten();
    sets.map(|(set, names)| {
        let names = names.as_object().into_iter().flatten();
        let names = names.filter_map(|(n, r)| Some((n.clone(), r.as_str()?.to_string())));
        (set.clone(), names.collect())
    })
    .collect()
}

/// A set with the tools its server listed among its own.
pub fn grown(e: &mut crate::ast::Endpoint, names: &[Named]) {
    e.names.retain(|n| n != EVERY);
    for (own, theirs) in names {
        if !e.names.contains(own) {
            e.names.push(own.clone());
        }
        if own != theirs && !e.remote.iter().any(|(n, _)| n == own) {
            e.remote.push((own.clone(), theirs.clone()));
        }
    }
}

/// The program a run is played on: each tool of a listed set by its name.
pub fn told(file: &File, listed: &[(String, Vec<Named>)]) -> File {
    let mut file = file.clone();
    let mut all = vec![];
    for e in file.tools.iter_mut().filter(|e| e.all) {
        let names = listed.iter().find(|(s, _)| *s == e.name);
        let names = names.map_or(&[][..], |(_, n)| n.as_slice());
        grown(e, names);
        // One the program holds to a contract is offered as any such tool
        // is; one it only speaks of (`reads:`), where the server has it.
        let there = |n: &&String| {
            names.iter().any(|(x, _)| x == *n) || e.contracts.iter().any(|c| &c.name == *n)
        };
        all.push((
            e.name.clone(),
            e.names.iter().filter(there).cloned().collect(),
        ));
    }
    spread(&mut file, &all);
    file
}

/// Why a run cannot begin with what the servers list: a line of the policy
/// holds a tool that is not there. It may be there under another name, which
/// the line would not hold.
pub fn unheld(file: &File, listed: &[(String, Vec<Named>)]) -> Option<String> {
    let mut there = file.clone();
    for (set, names) in listed {
        for e in there.tools.iter_mut().filter(|e| e.name == *set) {
            let held = |n: &String| e.contracts.iter().any(|c| &c.name == n);
            e.names = e.names.iter().filter(|n| held(n)).cloned().collect();
            for (own, _) in names {
                if !e.names.contains(own) {
                    e.names.push(own.clone());
                }
            }
            // (`notion.*` speaks of all of them, were there none.)
            e.all = e.names.is_empty();
        }
    }
    let mut gone: Vec<String> = vec![];
    for m in crate::check::check(&there) {
        let end = [" matches no declared tool", " is no declared tool"];
        let Some(at) = end.iter().find_map(|e| m.find(&format!("`{e}"))) else {
            continue;
        };
        let name = m[..at].rsplit('`').next().unwrap_or("").to_string();
        if !gone.contains(&name) {
            gone.push(name);
        }
    }
    let names: Vec<String> = gone.iter().map(|n| format!("`{n}`")).collect();
    (!names.is_empty()).then(|| {
        format!(
            "the policy speaks of {}, and its server lists no such tool (`use: all`): it may go by another name now, which that line does not hold. See what the server lists (`leash tools check`), and mend the policy",
            names.join(" and ")
        )
    })
}

/// The program as the run of a journal has it, where that is another: with
/// the tools its first line lists.
pub fn of_run(file: &File, first: Option<&Value>) -> Option<File> {
    if sets(file).is_empty() {
        return None;
    }
    Some(told(file, &read(&first?["data"]["listed"])))
}

/// The program as a test plays it, where that is another: the server of its
/// set lists the tools the test speaks for that no line of the program names.
pub fn of_test(file: &File, test: &TestDecl) -> Option<File> {
    let set = *sets(file).first()?;
    let of_set = file.tools.iter().find(|e| e.name == set)?;
    // Those the program speaks of are there too, whatever is said for them.
    let spoken = of_set.names.iter().filter(|n| *n != EVERY);
    let mut out: Vec<String> = spoken.map(|n| of_set.remote_name(n).into()).collect();
    for s in test.plays().flat_map(|t| &t.steps) {
        if let TestStep::Tool(n, _, _) = s {
            let known = file.tools.iter().any(|e| e.names.iter().any(|x| x == n));
            if !known && !out.contains(n) {
                out.push(n.clone());
            }
        }
    }
    let listed = vec![(set.to_string(), named(file, set, &out))];
    Some(told(file, &listed))
}
