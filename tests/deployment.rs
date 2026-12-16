//! `leash deploy`: a deployment file to a Dockerfile, a compose.yaml and
//! Kubernetes manifests. The files of `examples/org` are kept in
//! `tests/files/deploy_org` and must read as generated (`LEASH_BLESS=1 cargo
//! test --test deployment` writes them again); every YAML file must parse,
//! and what it says is held to what Kubernetes needs of it.

use leash::deployment::{self as dep, Plan, Target};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use yaml_rust2::{Yaml, YamlLoader};

fn org() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/org")
}

fn golden() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/files/deploy_org")
}

/// The files of the organization's deployment, as `leash deploy` writes them
/// to its default folder (so that relative paths are the real ones).
fn made(target: Target) -> Vec<(String, String)> {
    let plan = Plan::load(&org().to_string_lossy(), None, None).expect("loads");
    let v = dep::validate(&plan, target);
    assert!(v.problems.is_empty(), "{:?}", v.problems);
    dep::generate(
        &plan,
        target,
        &org().join("deploy").join(target.word()),
        false,
    )
    .files
}

fn to_json(y: &Yaml) -> Value {
    match y {
        Yaml::String(s) => json!(s),
        Yaml::Integer(n) => json!(n),
        Yaml::Boolean(b) => json!(b),
        Yaml::Null => Value::Null,
        Yaml::Real(r) => json!(r.parse::<f64>().unwrap()),
        Yaml::Array(a) => Value::Array(a.iter().map(to_json).collect()),
        Yaml::Hash(h) => Value::Object(
            h.iter()
                .map(|(k, v)| (k.as_str().expect("string keys").to_string(), to_json(v)))
                .collect(),
        ),
        other => panic!("{other:?}"),
    }
}

fn docs(text: &str) -> Vec<Value> {
    YamlLoader::load_from_str(text)
        .unwrap_or_else(|e| panic!("not YAML: {e}\n{text}"))
        .iter()
        .map(to_json)
        .collect()
}

#[test]
fn the_emitter_reads_back_as_it_was_written() {
    let v = json!({
        "a": "plain", "b": "needs: quoting", "c": "true", "d": "1234", "e": "", "f": 7, "g": true,
        "h": [], "i": {}, "j": [1, "two", {"k": "v", "l": [ "x", {"m": null} ]}, [["nested"]]],
        "n/o.p-q": "line\nbreak \"quoted\" # not a comment", "r": "- dash", "s": "yes", "t": "~", "u": "1e3",
        "w": {"x": {"y": {"z": "deep"}}}, "v": "$(HOME) ${X:?set X}"
    });
    let text = dep::yaml(&v);
    assert_eq!(docs(&text), vec![v], "{text}");
}

#[test]
fn every_generated_file_is_yaml_and_kubernetes_shaped() {
    for (file, text) in made(Target::Kubernetes) {
        if !file.ends_with(".yaml") {
            continue;
        }
        for d in docs(&text) {
            assert!(
                d["apiVersion"].is_string() && d["kind"].is_string(),
                "{file}: {d}"
            );
            let kind = d["kind"].as_str().unwrap();
            if kind != "Kustomization" {
                assert!(
                    d["metadata"]["name"].is_string(),
                    "{file}: {kind} has no name"
                );
            }
            // Never a value of a key: only references to Secrets.
            let flat = d.to_string();
            assert!(!flat.contains("sk-ant"), "{file}");
            if kind == "StatefulSet" {
                let ps = &d["spec"]["template"]["spec"];
                let c = &ps["containers"][0];
                assert_eq!(ps["securityContext"]["runAsNonRoot"], json!(true), "{file}");
                assert_eq!(
                    c["securityContext"]["allowPrivilegeEscalation"],
                    json!(false)
                );
                assert_eq!(c["securityContext"]["readOnlyRootFilesystem"], json!(true));
                assert!(
                    c["resources"]["limits"]["memory"].is_string(),
                    "{file}: limits"
                );
                // Every mount has its volume, and every claim template or volume is named once.
                let mut have: Vec<String> = ps["volumes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v["name"].as_str().map(String::from))
                    .collect();
                for c in d["spec"]["volumeClaimTemplates"]
                    .as_array()
                    .into_iter()
                    .flatten()
                {
                    have.push(c["metadata"]["name"].as_str().unwrap().to_string());
                }
                for m in c["volumeMounts"].as_array().unwrap() {
                    assert!(
                        have.contains(&m["name"].as_str().unwrap().to_string()),
                        "{file}: mount {m} has no volume"
                    );
                }
                assert_eq!(d["spec"]["replicas"], json!(1));
            }
        }
    }
}

#[test]
fn the_files_of_the_organization_are_what_was_kept() {
    for target in [Target::Compose, Target::Kubernetes] {
        let dir = golden().join(target.word());
        let files = made(target);
        if std::env::var("LEASH_BLESS").is_ok() {
            let _ = std::fs::remove_dir_all(&dir);
            for (f, t) in &files {
                let p = dir.join(f);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, t).unwrap();
            }
            continue;
        }
        for (f, t) in &files {
            let kept = std::fs::read_to_string(dir.join(f)).unwrap_or_else(|_| {
                panic!(
                    "{}: not kept (LEASH_BLESS=1 writes it)",
                    dir.join(f).display()
                )
            });
            assert_eq!(
                &kept,
                t,
                "{}: differs from what is generated (LEASH_BLESS=1 to keep the new)",
                dir.join(f).display()
            );
        }
        let n = walk(&dir).len();
        assert_eq!(
            n,
            files.len(),
            "{}: files kept and generated differ",
            dir.display()
        );
    }
}

fn walk(d: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    for e in std::fs::read_dir(d).unwrap().flatten() {
        if e.path().is_dir() {
            out.extend(walk(&e.path()));
        } else {
            out.push(e.path());
        }
    }
    out
}

#[test]
fn compose_has_a_service_a_volume_and_the_nats_files_for_each_member() {
    let files = made(Target::Compose);
    let compose = &docs(&files.iter().find(|(f, _)| f == "compose.yaml").unwrap().1)[0];
    for m in ["care", "finance", "shipping"] {
        let s = &compose["services"][m];
        assert_eq!(s["command"][0], json!("serve"));
        assert_eq!(
            s["environment"]["LEASH_NATS_NKEY"],
            json!(format!("/keys/{m}.seed"))
        );
        assert_eq!(
            s["environment"]["LEASH_TRANSPORT"],
            json!("tls://nats:4222")
        );
        // Only names: the key is asked of the shell that starts compose.
        assert_eq!(
            s["environment"]["LEASH_TOKEN"],
            json!("${LEASH_TOKEN:?set LEASH_TOKEN}")
        );
        assert!(compose["volumes"][format!("{m}-runs")].is_object());
    }
    let conf = &files.iter().find(|(f, _)| f == "nats/nats.conf").unwrap().1;
    assert!(conf.contains("jetstream") && conf.contains("tls {") && conf.contains("nkey: UCARE"));
}

#[test]
fn what_a_deployment_asks_is_held_to_the_programs() {
    let tmp = std::env::temp_dir().join(format!("leash-deploy-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let base = std::fs::read_to_string(org().join("deploy.toml")).unwrap();
    let load = |name: &str, text: &str| -> (Plan, dep::Verdict) {
        let f = tmp.join(format!("{name}.toml"));
        let text = format!("workspace = {:?}\n{text}", org().display().to_string());
        std::fs::write(&f, text).unwrap();
        let plan = Plan::load("", Some(&f.to_string_lossy()), None)
            .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let v = dep::validate(&plan, Target::Kubernetes);
        (plan, v)
    };
    let says = |v: &dep::Verdict, w: &str| v.problems.iter().any(|p| p.contains(w));
    let swap = |from: &str, to: &str| {
        assert!(base.contains(from), "{from}");
        base.replacen(from, to, 1)
    };
    let (_, ok) = load("ok", &base);
    assert!(ok.problems.is_empty(), "{:?}", ok.problems);

    // Two copies of a member on one folder of runs.
    let (_, v) = load(
        "replicas",
        &format!("{base}\n[member.finance]\nreplicas = 2\n")
            .replace("[member.finance]\nstorage = \"10Gi\"\nmax_runs = 4\n", ""),
    );
    assert!(says(&v, "replicas = 2"), "{:?}", v.problems);
    // A key the programs name and no list holds.
    let (_, v) = load("nokey", &swap("\"ANTHROPIC_API_KEY\", ", ""));
    assert!(says(&v, "ANTHROPIC_API_KEY"), "{:?}", v.problems);
    // Clear text beyond this machine.
    let (_, v) = load("clear", &swap("deploy = true\nissuer = \"shop-ca\"\nissuer_kind = \"ClusterIssuer\"\nstorage = \"10Gi\"", "url = \"nats://nats.example.com:4222\""));
    assert!(says(&v, "clear text"), "{:?}", v.problems);
    // A server of the deployment with no TLS.
    let (_, v) = load(
        "notls",
        &swap(
            "issuer = \"shop-ca\"\nissuer_kind = \"ClusterIssuer\"\n",
            "",
        ),
    );
    assert!(says(&v, "TLS only"), "{:?}", v.problems);
    // An ingress with no TLS.
    let (_, v) = load("ingress", &swap("cluster_issuer = \"letsencrypt\"", ""));
    assert!(says(&v, "TLS is required"), "{:?}", v.problems);
    // A member with no NKey.
    let (_, v) = load("nokeys", &swap("care     = ", "# care     = "));
    assert!(says(&v, "nats.nkeys.care"), "{:?}", v.problems);
    // A secret written in the file.
    let (_, v) = load(
        "value",
        &format!("{base}\n[config]\nANTHROPIC_API_KEY = \"sk-ant-123\"\n"),
    );
    assert!(says(&v, "never with its value"), "{:?}", v.problems);
    // A key the file does not know.
    let f = tmp.join("typo.toml");
    std::fs::write(&f, format!("{base}\nreplicass = 1\n")).unwrap();
    let err = Plan::load("", Some(&f.to_string_lossy()), None)
        .err()
        .unwrap();
    assert!(err[0].contains("replicass"), "{err:?}");
    // No image for Kubernetes.
    let (_, v) = load(
        "noimage",
        &swap("image     = \"registry.example.com/shop:1.0.0\"\n", ""),
    );
    assert!(says(&v, "image"), "{:?}", v.problems);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn a_model_server_of_the_deployment_gives_its_address_to_the_agents_that_name_it() {
    let tmp = std::env::temp_dir().join(format!("leash-deploy-model-{}", std::process::id()));
    let prog = tmp.join("p");
    std::fs::create_dir_all(&prog).unwrap();
    std::fs::write(
        prog.join("main.leash"),
        "agent writer {\n  provider: openai\n  model: \"qwen\"\n  url: MODEL_URL\n  key: MODEL_KEY\n}\nworkflow hello(who: Text) -> Text {\n  return \"hi {who}\"\n}\n",
    )
    .unwrap();
    std::fs::write(
        prog.join("deploy.toml"),
        "image = \"r.example/p:1\"\n[secrets]\nkeys = [\"LEASH_TOKEN\", \"MODEL_KEY\"]\n[model.llm]\nvar = \"MODEL_URL\"\nurl = \"https://vllm.internal.example.com/v1\"\n",
    )
    .unwrap();
    let plan = Plan::load(&prog.to_string_lossy(), None, None).unwrap_or_else(|e| panic!("{e:?}"));
    let v = dep::validate(&plan, Target::Kubernetes);
    assert!(v.problems.is_empty(), "{:?}", v.problems);
    let files = dep::generate(
        &plan,
        Target::Kubernetes,
        &prog.join("deploy/kubernetes"),
        false,
    )
    .files;
    let sts = &files
        .iter()
        .find(|(f, _)| f.starts_with("member-"))
        .unwrap()
        .1;
    assert!(
        sts.contains("https://vllm.internal.example.com/v1"),
        "{sts}"
    );
    assert!(sts.contains("secretKeyRef"));
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn a_second_pass_shows_what_changed() {
    let tmp = std::env::temp_dir().join(format!("leash-deploy-diff-{}", std::process::id()));
    let files = made(Target::Compose);
    assert!(dep::diff(&tmp, &files)
        .iter()
        .all(|l| l.starts_with("+ new file")));
    std::fs::create_dir_all(&tmp).unwrap();
    for (f, t) in &files {
        let p = tmp.join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, t).unwrap();
    }
    assert!(dep::diff(&tmp, &files).is_empty());
    let mut changed = files.clone();
    changed[0].1.push_str("# more\n");
    let d = dep::diff(&tmp, &changed);
    assert_eq!(d[0], format!("~ changed {}", changed[0].0), "{d:?}");
    assert!(
        d.iter().any(|l| l.contains("- ") || l.contains("+ # more")),
        "{d:?}"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

// -- the probes of the server -------------------------------------------------

#[test]
fn a_server_says_it_is_alive_and_ready_without_a_token() {
    let dir = std::env::temp_dir().join(format!("leash-probe-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("main.leash"),
        "workflow hello(who: Text) -> Text {\n  return \"hi {who}\"\n}\n",
    )
    .unwrap();
    let program = leash::Program::load(&dir.to_string_lossy()).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let runs = dir.join("runs").to_string_lossy().to_string();
    std::thread::spawn(move || {
        leash::serve::serve(program, &runs, &format!("127.0.0.1:{port}")).unwrap();
    });
    let get = |path: &str| -> (u16, Value) {
        for _ in 0..300 {
            match ureq::get(&format!("http://127.0.0.1:{port}{path}")).call() {
                Ok(r) => {
                    return (
                        r.status(),
                        serde_json::from_str(&r.into_string().unwrap()).unwrap(),
                    )
                }
                Err(ureq::Error::Status(c, r)) => {
                    return (c, serde_json::from_str(&r.into_string().unwrap()).unwrap())
                }
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(20)),
            }
        }
        panic!("no server");
    };
    assert_eq!(get("/health"), (200, json!({"status": "ok"})));
    assert_eq!(get("/ready"), (200, json!({"status": "ready"})));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn replicas_share_one_folder_of_runs_where_the_volume_can_be_shared() {
    let tmp = std::env::temp_dir().join(format!("leash-deploy-replicas-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let base = std::fs::read_to_string(org().join("deploy.toml")).unwrap();
    let with = |name: &str, care: &str| -> Plan {
        let text = base.replacen("[member.care]\n", &format!("[member.care]\n{care}"), 1);
        let f = tmp.join(format!("{name}.toml"));
        std::fs::write(
            &f,
            format!("workspace = {:?}\n{text}", org().display().to_string()),
        )
        .unwrap();
        Plan::load("", Some(&f.to_string_lossy()), None).unwrap_or_else(|e| panic!("{name}: {e:?}"))
    };
    let out = org().join("deploy");

    // compose: one named volume, every replica mounts it.
    let plan = with("compose", "replicas = 3\n");
    let v = dep::validate(&plan, Target::Compose);
    assert!(v.problems.is_empty(), "{:?}", v.problems);
    let files = dep::generate(&plan, Target::Compose, &out.join("compose"), false).files;
    let compose = &docs(&files.iter().find(|(f, _)| f == "compose.yaml").unwrap().1)[0];
    let care = &compose["services"]["care"];
    assert_eq!(care["deploy"]["replicas"], json!(3));
    // Each replica keeps the name the engine gives it: a run's mark says
    // which machine walks it, and three of one name would take each other's.
    assert!(care.get("hostname").is_none(), "{care}");
    assert_eq!(care["volumes"][0], json!("care-runs:/runs"));
    assert_eq!(care["ports"][0], json!("127.0.0.1:7701-7703:7700"));
    assert_eq!(care["stop_grace_period"], json!("30s"));
    // A member of one copy keeps its name.
    assert_eq!(compose["services"]["finance"]["hostname"], json!("finance"));

    // Kubernetes: a ReadWriteOnce volume is one node's; refused, and said why.
    let v = dep::validate(&plan, Target::Kubernetes);
    assert!(
        v.problems
            .iter()
            .any(|p| p.contains("replicas = 3") && p.contains("ReadWriteMany")),
        "{:?}",
        v.problems
    );
    let plan = with(
        "rwx",
        "replicas = 2\nruns_access = \"ReadWriteMany\"\nstorage_class = \"efs\"\n",
    );
    let v = dep::validate(&plan, Target::Kubernetes);
    assert!(v.problems.is_empty(), "{:?}", v.problems);
    let files = dep::generate(&plan, Target::Kubernetes, &out.join("kubernetes"), false).files;
    let items = docs(
        &files
            .iter()
            .find(|(f, _)| f == "member-care.yaml")
            .unwrap()
            .1,
    );
    let claim = items
        .iter()
        .find(|d| d["kind"] == "PersistentVolumeClaim")
        .expect("a claim of its own");
    assert_eq!(claim["metadata"]["name"], json!("shop-care-runs"));
    assert_eq!(claim["spec"]["accessModes"], json!(["ReadWriteMany"]));
    assert_eq!(claim["spec"]["storageClassName"], json!("efs"));
    let set = items.iter().find(|d| d["kind"] == "StatefulSet").unwrap();
    assert_eq!(set["spec"]["replicas"], json!(2));
    assert!(set["spec"].get("volumeClaimTemplates").is_none(), "{set}");
    let ps = &set["spec"]["template"]["spec"];
    assert!(ps["volumes"].as_array().unwrap().iter().any(
        |v| v["name"] == "runs" && v["persistentVolumeClaim"]["claimName"] == "shop-care-runs"
    ));
    assert_eq!(ps["terminationGracePeriodSeconds"], json!(30));
    let c = &ps["containers"][0];
    assert_eq!(c["readinessProbe"]["httpGet"]["path"], json!("/ready"));
    assert_eq!(c["livenessProbe"]["httpGet"]["path"], json!("/health"));

    // A value it does not know.
    let plan = with("bad", "runs_access = \"ReadWriteSometimes\"\n");
    let v = dep::validate(&plan, Target::Kubernetes);
    assert!(
        v.problems.iter().any(|p| p.contains("ReadWriteSometimes")),
        "{:?}",
        v.problems
    );
    let _ = std::fs::remove_dir_all(&tmp);
}
