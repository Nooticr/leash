//! Signing in as the machine a program runs on, or with what a cloud's own
//! tools were told: `identity`, `credentials`, `profile` (`src/identity.rs`).
//! The clouds are stand-ins of this test: what they ask of a request was
//! compared with the clouds' own libraries.

use base64::{engine::general_purpose::STANDARD, engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use leash::Program;
use rsa::pkcs1::EncodeRsaPublicKey;
use rsa::pkcs8::{DecodePublicKey, EncodePrivateKey};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, Default)]
struct Asked {
    method: String,
    path: String,
    heads: HashMap<String, String>,
    body: String,
}

impl Asked {
    fn head(&self, name: &str) -> &str {
        self.heads.get(name).map_or("", String::as_str)
    }

    /// One part of the form that was sent, or of the query.
    fn part(&self, name: &str) -> String {
        let query = self.path.split_once('?').map_or("", |(_, q)| q);
        url::form_urlencoded::parse(format!("{}&{query}", self.body).as_bytes())
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.to_string())
            .unwrap_or_default()
    }
}

type Seen = Arc<Mutex<Vec<Asked>>>;

/// A cloud of this test, and the service that is asked in its name (`/svc`,
/// which answers what it was shown, letters turned round so that no key is
/// recognised in it).
fn cloud(says: impl Fn(&Asked) -> (u16, String) + Send + 'static) -> (String, Seen) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", l.local_addr().unwrap());
    let seen: Seen = Default::default();
    let kept = seen.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut r = BufReader::new(s);
            let mut line = String::new();
            if r.read_line(&mut line).unwrap_or(0) == 0 {
                continue;
            }
            let mut words = line.split(' ').map(String::from);
            let mut a = Asked {
                method: words.next().unwrap(),
                path: words.next().unwrap(),
                ..Default::default()
            };
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
                    break;
                }
                let (k, v) = h.split_once(':').unwrap();
                a.heads.insert(k.to_lowercase(), v.trim().to_string());
            }
            let mut body = vec![0; a.head("content-length").parse().unwrap_or(0)];
            r.read_exact(&mut body).unwrap();
            a.body = String::from_utf8(body).unwrap();
            let (status, v) = says(&a);
            kept.lock().unwrap().push(a);
            let _ = r.get_mut().write_all(format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{v}", v.len()).as_bytes());
        }
    });
    (at, seen)
}

fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("leash-machine-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Plays a program that asks a service of this cloud twice, signed in to as
/// `way` says, on a machine that has these variables alone.
fn play(dir: &Path, at: &str, way: &str, vars: &[(&str, &str)]) -> String {
    let src = format!(
        r#"
api shop {{
  url: "{at}/svc"
  {way}
  tool look(id: Int) -> Json get "/items/{{id}}" "One."
  tool put(id: Int, note: Text) -> Json once post "/items/{{id}}" "Writes."
}}
main() -> Text {{
  call look(id: 1) -> x: Json
  call put(id: 2, note: "é") -> y: Json
  return "done"
}}"#
    );
    std::fs::write(dir.join("main.leash"), src).unwrap();
    said(dir, &["run", ".", "--quiet", "yes"], vars)
}

fn said(dir: &Path, args: &[&str], vars: &[(&str, &str)]) -> String {
    let mut c = Command::new(env!("CARGO_BIN_EXE_leash"));
    c.args(args).current_dir(dir).stdin(Stdio::null());
    let ours = [
        "AWS_",
        "AZURE_",
        "OCI_",
        "GOOGLE_",
        "GCE_",
        "CLOUDSDK_",
        "IDENTITY_",
        "LEASH_",
    ];
    for (k, _) in std::env::vars_os() {
        let k = k.to_string_lossy().to_string();
        if ours.iter().any(|o| k.starts_with(o)) {
            c.env_remove(k);
        }
    }
    c.env("NO_PROXY", "127.0.0.1").env("HOME", dir);
    // (Nothing beyond this machine is asked, whatever it runs on.)
    c.env("AWS_EC2_METADATA_DISABLED", "true");
    c.envs(vars.iter().copied());
    let o = c.output().unwrap();
    String::from_utf8_lossy(&[&o.stdout[..], &o.stderr[..]].concat()).to_string()
}

/// What the service was shown, once for each request.
fn shown(seen: &Seen) -> Vec<String> {
    let seen = seen.lock().unwrap();
    let svc = seen.iter().filter(|a| a.path.starts_with("/svc"));
    svc.map(|a| a.head("authorization").to_string()).collect()
}

fn asked(seen: &Seen, path: &str) -> Vec<Asked> {
    let seen = seen.lock().unwrap();
    let those = seen.iter().filter(|a| a.path.starts_with(path));
    those.cloned().collect()
}

fn in_an_hour() -> String {
    (chrono::Utc::now() + chrono::Duration::hours(1)).to_rfc3339()
}

fn refused(way: &str, why: &str) {
    let src = format!(
        r#"api shop {{ url: "https://shop.example"  {way}  tool look(id: Int) -> Json get "/{{id}}" "One." }}
main() -> Text {{ call look(id: 1) -> x: Json  return "done" }}"#
    );
    let said = match Program::parse(&src) {
        Ok(_) => panic!("accepted: {way}"),
        Err(e) => e.join("\n"),
    };
    assert!(
        said.contains(why),
        "{way}: refused, but not for `{why}`:\n{said}"
    );
}

fn key() -> rsa::PrivateKey {
    let mut rng = getrandom::rand_core::UnwrapErr(getrandom::SysRng);
    rsa::PrivateKey::new(&mut rng, 2048).unwrap()
}

/// Whether this was signed (RSA, SHA-256) with the key of this public half.
fn holds(public: &rsa::PublicKey, over: &[u8], sig: &[u8]) -> bool {
    let der = public.to_pkcs1_der().unwrap();
    ring::signature::UnparsedPublicKey::new(
        &ring::signature::RSA_PKCS1_2048_8192_SHA256,
        der.as_bytes(),
    )
    .verify(over, sig)
    .is_ok()
}

#[test]
fn google_gives_its_machine_a_token_and_reads_the_file_of_an_account() {
    let whose = key();
    let public = whose.to_public_key();
    let (at, seen) = cloud(move |a| {
        if a.path
            .starts_with("/computeMetadata/v1/instance/service-accounts/default/token")
        {
            assert_eq!(a.head("metadata-flavor"), "Google");
            return (
                200,
                json!({"access_token": "of-the-machine", "expires_in": 3599}).to_string(),
            );
        }
        if a.path == "/token" && a.part("grant_type") == "refresh_token" {
            let all = [
                a.part("client_id"),
                a.part("client_secret"),
                a.part("refresh_token"),
            ];
            assert_eq!(all, ["cid", "csecret", "rtoken"]);
            return (
                200,
                json!({"access_token": "of-somebody", "expires_in": 3599}).to_string(),
            );
        }
        if a.path == "/token" {
            let stated = a.part("assertion");
            let (over, sig) = stated.rsplit_once('.').unwrap();
            assert!(holds(
                &public,
                over.as_bytes(),
                &URL_SAFE_NO_PAD.decode(sig).unwrap()
            ));
            let claims = URL_SAFE_NO_PAD
                .decode(over.split_once('.').unwrap().1)
                .unwrap();
            let c: Value = serde_json::from_slice(&claims).unwrap();
            assert_eq!(c["aud"], "https://oauth2.googleapis.com/token");
            assert_eq!(c["scope"], "read write");
            assert_eq!(c["iss"], "desk@p.iam.gserviceaccount.com");
            let who = c["sub"].as_str().unwrap().replace('@', "-at-");
            return (
                200,
                json!({"access_token": format!("for-{who}"), "expires_in": 3599}).to_string(),
            );
        }
        (200, "{}".into())
    });
    let d = folder("google");
    let host = at.trim_start_matches("http://");
    let way = r#"oauth { identity: google  scopes: ["read", "write"] }"#;
    let out = play(&d, &at, way, &[("GCE_METADATA_HOST", host)]);
    assert!(out.contains("done"), "{out}");
    assert_eq!(shown(&seen), ["Bearer of-the-machine"; 2]);
    let one = asked(&seen, "/computeMetadata");
    assert_eq!(one.len(), 1, "it is asked for once: {one:?}");
    assert!(one[0].path.ends_with("?scopes=read,write"), "{one:?}");

    // The file that a variable names comes before the machine.
    let pem = whose.to_pkcs8_pem(rsa::pkcs8::LineEnding::LF).unwrap();
    let file = json!({
        "type": "service_account", "client_email": "desk@p.iam.gserviceaccount.com",
        "private_key_id": "k1", "private_key": pem.as_str(), "token_uri": format!("{at}/token"),
    })
    .to_string();
    let path = d.join("account.json").display().to_string();
    std::fs::write(&path, &file).unwrap();
    let vars = [
        ("GOOGLE_APPLICATION_CREDENTIALS", path.as_str()),
        ("GCE_METADATA_HOST", host),
    ];
    seen.lock().unwrap().clear();
    let out = play(&d, &at, way, &vars);
    assert!(out.contains("done"), "{out}");
    assert_eq!(
        shown(&seen),
        ["Bearer for-desk-at-p.iam.gserviceaccount.com"; 2]
    );
    assert_eq!(asked(&seen, "/token").len(), 1);

    // A variable of the program's holds the file or its path, for whom it
    // acts beside it.
    for held in [&path, &file] {
        seen.lock().unwrap().clear();
        let way = r#"oauth { credentials: SHOP_ACCOUNT  scopes: ["read", "write"]  user: BOSS }"#;
        let out = play(
            &d,
            &at,
            way,
            &[("SHOP_ACCOUNT", held), ("BOSS", "ana@shop.example")],
        );
        assert!(out.contains("done"), "{out}");
        assert_eq!(shown(&seen), ["Bearer for-ana-at-shop.example"; 2]);
    }

    // Where nobody told the machine, what `gcloud` left is taken.
    let own = d.join(".config/gcloud");
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(
        own.join("application_default_credentials.json"),
        json!({"type": "authorized_user", "client_id": "cid", "client_secret": "csecret",
               "refresh_token": "rtoken", "token_uri": format!("{at}/token")})
        .to_string(),
    )
    .unwrap();
    seen.lock().unwrap().clear();
    let out = play(&d, &at, way, &[]);
    assert!(out.contains("done"), "{out}");
    assert_eq!(shown(&seen), ["Bearer of-somebody"; 2]);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn what_is_no_account_of_googles_is_said_and_nothing_is_asked() {
    let (at, seen) = cloud(|_| (200, "{}".into()));
    let d = folder("google-no");
    let way = r#"oauth { credentials: SHOP_ACCOUNT  scopes: ["read"] }"#;
    for (held, why) in [
        (
            r#"{"type":"external_account"}"#,
            "is of the type `external_account`",
        ),
        (r#"{"type":"service_account"}"#, "has no `client_email`"),
        (r#"{"a": 1}"#, "does not say its `type`"),
        ("/nowhere/at-all.json", "SHOP_ACCOUNT"),
    ] {
        let out = play(&d, &at, way, &[("SHOP_ACCOUNT", held)]);
        assert!(out.contains(why), "{held}: {out}");
    }
    // The policy holds the address that a file names.
    let away = r#"{"type":"authorized_user","client_id":"a","client_secret":"b","refresh_token":"c","token_uri":"https://elsewhere.example/token"}"#;
    let mut src = std::fs::read_to_string(d.join("main.leash")).unwrap();
    src.push_str("\npolicy { egress allow [\"127.0.0.1\"] }\n");
    std::fs::write(d.join("main.leash"), src).unwrap();
    let out = said(
        &d,
        &["run", ".", "--quiet", "yes"],
        &[("SHOP_ACCOUNT", away)],
    );
    assert!(out.contains("elsewhere.example"), "{out}");
    assert!(out.contains("egress"), "{out}");
    assert_eq!(seen.lock().unwrap().len(), 0);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn microsoft_gives_its_machine_a_token_for_one_service() {
    let (at, seen) = cloud(|a| {
        let of = |t: &str| json!({"access_token": t, "expires_in": "3599", "token_type": "Bearer"});
        let resource = a.part("resource");
        if a.path.starts_with("/metadata/identity/oauth2/token") {
            assert_eq!(a.head("metadata"), "true");
            assert_eq!(resource, "https://vault.example");
            return (200, of(&format!("vm-{}", a.part("client_id"))).to_string());
        }
        if a.path.starts_with("/msi") {
            assert_eq!(a.head("x-identity-header"), "word");
            return (200, of("app").to_string());
        }
        if a.path == "/ten/oauth2/v2.0/token" {
            assert_eq!(a.part("client_assertion"), "from-kubernetes");
            assert_eq!(a.part("client_id"), "cc");
            assert_eq!(a.part("scope"), "https://vault.example/.default");
            return (200, of("pod").to_string());
        }
        (200, "{}".into())
    });
    let d = folder("azure");
    let way = r#"oauth { identity: azure  resource: "https://vault.example" }"#;
    let vm = ("AZURE_POD_IDENTITY_AUTHORITY_HOST", at.as_str());
    let msi = format!("{at}/msi");
    let file = d.join("token").display().to_string();
    std::fs::write(&file, "from-kubernetes\n").unwrap();
    let one =
        r#"oauth { identity: azure  scopes: ["https://vault.example/.default"]  client: DESK }"#;
    let pod = [
        ("AZURE_FEDERATED_TOKEN_FILE", file.as_str()),
        ("AZURE_CLIENT_ID", "cc"),
        ("AZURE_TENANT_ID", "ten"),
        ("AZURE_AUTHORITY_HOST", at.as_str()),
    ];
    let app = [
        ("IDENTITY_ENDPOINT", msi.as_str()),
        ("IDENTITY_HEADER", "word"),
        vm,
    ];
    for (way, vars, token) in [
        (way, &[vm][..], "Bearer vm-"),
        (one, &[vm, ("DESK", "d7")], "Bearer vm-d7"),
        (way, &app, "Bearer app"),
        (way, &pod, "Bearer pod"),
    ] {
        seen.lock().unwrap().clear();
        let out = play(&d, &at, way, vars);
        assert!(out.contains("done"), "{token}: {out}");
        assert_eq!(shown(&seen), [token; 2]);
        assert_eq!(seen.lock().unwrap().len(), 3, "{token}: asked for once");
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn amazon_is_asked_where_its_own_tools_ask_and_in_their_order() {
    let (at, seen) = cloud(|a| {
        let keys = |id: &str| {
            json!({"Code": "Success", "AccessKeyId": id, "SecretAccessKey": "a-secret-of-it", "Token": format!("token-of-{id}"), "Expiration": in_an_hour()})
                .to_string()
        };
        match a.path.as_str() {
            "/latest/api/token" => {
                assert_eq!(a.method, "PUT");
                assert_eq!(a.head("x-aws-ec2-metadata-token-ttl-seconds"), "21600");
                (200, "the-word".into())
            }
            "/latest/meta-data/iam/security-credentials/" => {
                assert_eq!(a.head("x-aws-ec2-metadata-token"), "the-word");
                (200, "desk-role\n".into())
            }
            "/latest/meta-data/iam/security-credentials/desk-role" => {
                assert_eq!(a.head("x-aws-ec2-metadata-token"), "the-word");
                (200, keys("MACHINE"))
            }
            "/container" if a.head("authorization") == "its-word" => (200, keys("CONTAINER")),
            "/sts/" => {
                assert_eq!(a.part("WebIdentityToken"), "from-kubernetes");
                if a.part("RoleArn").ends_with("no") {
                    return (403, "<ErrorResponse><Error><Message>Not authorized</Message></Error></ErrorResponse>".into());
                }
                (200, format!("<A><Credentials><AccessKeyId>ROLE</AccessKeyId><SecretAccessKey>a-secret-of-it</SecretAccessKey><SessionToken>token-of-ROLE</SessionToken><Expiration>{}</Expiration></Credentials></A>", in_an_hour()))
            }
            p if p.starts_with("/svc") => (200, "{}".into()),
            _ => (404, "{}".into()),
        }
    });
    let d = folder("aws");
    let own = d.join(".aws");
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(own.join("credentials"), "[work]\naws_access_key_id = WORK\naws_secret_access_key = a-secret-of-work\n[odd]\nrole_arn = arn:aws:iam::1:role/x\n").unwrap();
    let file = d.join("token").display().to_string();
    std::fs::write(&file, "from-kubernetes\n").unwrap();
    let (sts, container) = (format!("{at}/sts/"), format!("{at}/container"));
    let way = r#"aws { identity: machine  region: "eu-west-1"  service: "execute-api" }"#;
    let imds = [
        ("AWS_EC2_METADATA_DISABLED", "false"),
        ("AWS_EC2_METADATA_SERVICE_ENDPOINT", at.as_str()),
    ];
    let ecs = [
        ("AWS_CONTAINER_CREDENTIALS_FULL_URI", container.as_str()),
        ("AWS_CONTAINER_AUTHORIZATION_TOKEN", "its-word"),
    ];
    let role = [
        ("AWS_WEB_IDENTITY_TOKEN_FILE", file.as_str()),
        ("AWS_ROLE_ARN", "arn:aws:iam::1:role/desk"),
        ("AWS_ENDPOINT_URL_STS", sts.as_str()),
    ];
    let env = [
        ("AWS_ACCESS_KEY_ID", "SAID"),
        ("AWS_SECRET_ACCESS_KEY", "a-secret-that-is-said"),
    ];
    let profile = [("AWS_PROFILE", "work")];
    let named = r#"aws { profile: "work"  region: "eu-west-1"  service: "execute-api" }"#;
    // Each comes before those that stand below it.
    let all = [&env[..], &role[..], &profile[..], &ecs[..], &imds[..]];
    let whose = ["SAID", "ROLE", "WORK", "CONTAINER", "MACHINE"];
    for (i, id) in whose.iter().enumerate() {
        seen.lock().unwrap().clear();
        let out = play(&d, &at, way, &all[i..].concat());
        assert!(out.contains("done"), "{id}: {out}");
        let shows = shown(&seen);
        assert_eq!(shows.len(), 2);
        for s in shows {
            let of = format!("AWS4-HMAC-SHA256 Credential={id}/");
            assert!(
                s.starts_with(&of) && s.contains("/eu-west-1/execute-api/aws4_request"),
                "{s}"
            );
        }
        for a in asked(&seen, "/svc") {
            let token = match *id {
                "SAID" | "WORK" => String::new(),
                _ => format!("token-of-{id}"),
            };
            assert_eq!(a.head("x-amz-security-token"), token);
        }
    }
    seen.lock().unwrap().clear();
    let out = play(&d, &at, named, &all.concat());
    assert!(out.contains("done"), "{out}");
    assert!(shown(&seen)[0].contains("Credential=WORK/"));

    // What cannot be had is said, and the service is asked nothing.
    seen.lock().unwrap().clear();
    let no = [role[0], ("AWS_ROLE_ARN", "arn:aws:iam::1:role/no"), role[2]];
    let odd = r#"aws { profile: "odd"  region: "eu-west-1"  service: "execute-api" }"#;
    let far = [(
        "AWS_CONTAINER_CREDENTIALS_FULL_URI",
        "http://keys.example/x",
    )];
    for (way, vars, why) in [
        (
            way,
            &no[..],
            "did not give the role `arn:aws:iam::1:role/no` (403): Not authorized",
        ),
        (way, &[], "this machine has no identity at Amazon"),
        (
            odd,
            &[],
            "has a `role_arn`, and Leash takes one that holds keys",
        ),
        (way, &far, "neither on https:// nor on this machine"),
    ] {
        let out = play(&d, &at, way, vars);
        assert!(out.contains(why), "`{why}` is not in: {out}");
    }
    assert_eq!(shown(&seen).len(), 0);
    let _ = std::fs::remove_dir_all(&d);
}

/// Reads who signed a request to Oracle, and holds the signature to a key.
fn signed_by(a: &Asked, with_host: bool, public: &rsa::PublicKey) -> String {
    let said = a.head("authorization").strip_prefix("Signature ").unwrap();
    let part = |name: &str| {
        let (_, rest) = said.split_once(&format!("{name}=\"")).unwrap();
        rest.split_once('"').unwrap().0.to_string()
    };
    let names = part("headers");
    assert_eq!(names.split(' ').any(|n| n == "host"), with_host, "{names}");
    let over: Vec<String> = (names.split(' '))
        .map(|n| match n {
            "(request-target)" => format!("{n}: {} {}", a.method.to_lowercase(), a.path),
            _ => format!("{n}: {}", a.head(n)),
        })
        .collect();
    let sig = STANDARD.decode(part("signature")).unwrap();
    assert!(holds(public, over.join("\n").as_bytes(), &sig), "{said}");
    part("keyId")
}

fn token(n: usize) -> String {
    let ends = chrono::Utc::now().timestamp() + 1200;
    let claims = json!({"exp": ends, "n": n}).to_string();
    format!("e30.{}.c2ln", URL_SAFE_NO_PAD.encode(claims))
}

#[test]
fn a_machine_of_oracles_shows_its_certificate_and_signs_with_a_key_of_its_own() {
    let d = folder("oci");
    let (pem, cert) = (d.join("key.pem"), d.join("cert.pem"));
    let whose = format!("ocid1.tenancy.oc1..{}", "a".repeat(60));
    let made = Command::new("openssl")
        .args([
            "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2", "-subj",
        ])
        .arg(format!(
            "/CN=ocid1.instance.oc1.phx.abc/OU=opc-certtype:instance/OU=opc-tenant:{whose}"
        ))
        .arg("-keyout")
        .arg(&pem)
        .arg("-out")
        .arg(&cert)
        .output();
    if !made.is_ok_and(|m| m.status.success()) {
        eprintln!("not played: no `openssl` here to make a certificate");
        return;
    }
    let (pem, cert) = (
        std::fs::read_to_string(pem).unwrap(),
        std::fs::read_to_string(cert).unwrap(),
    );
    let its = {
        use rsa::pkcs8::DecodePrivateKey;
        rsa::PrivateKey::from_pkcs8_pem(&pem)
            .unwrap()
            .to_public_key()
    };
    let given: Arc<Mutex<Option<rsa::PublicKey>>> = Default::default();
    let (kept, named) = (given.clone(), format!("{whose}/fed-x509/"));
    let (at, seen) = cloud(move |a| {
        if let Some(what) = a.path.strip_prefix("/opc/v2/") {
            assert_eq!(a.head("authorization"), "Bearer Oracle");
            return match what {
                "identity/cert.pem" | "identity/intermediate.pem" => (200, cert.clone()),
                "identity/key.pem" => (200, pem.clone()),
                _ => (404, String::new()),
            };
        }
        if a.path == "/v1/x509" {
            let by = signed_by(a, false, &its);
            assert!(by.starts_with(&named), "{by}");
            assert_eq!(by[named.len()..].split(':').count(), 20, "{by}");
            let v: Value = serde_json::from_str(&a.body).unwrap();
            let public = STANDARD.decode(v["publicKey"].as_str().unwrap()).unwrap();
            let public = rsa::PublicKey::from_public_key_der(&public).unwrap();
            *kept.lock().unwrap() = Some(public);
            return (200, json!({"token": token(1)}).to_string());
        }
        (200, "{}".into())
    });
    let base = format!("{at}/opc/v2");
    let way = "oci { identity: machine }";
    let vars = [
        ("OCI_METADATA_BASE_URL", base.as_str()),
        ("OCI_SDK_AUTH_CLIENT_REGION_URL", at.as_str()),
    ];
    let out = play(&d, &at, way, &vars);
    assert!(out.contains("done"), "{out}");
    assert_eq!(asked(&seen, "/v1/x509").len(), 1);
    let public = given.lock().unwrap().clone().unwrap();
    for a in asked(&seen, "/svc") {
        assert!(signed_by(&a, true, &public).starts_with("ST$e30."));
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn oracles_functions_and_profiles_say_who_asks() {
    let (at, seen) = cloud(|_| (200, "{}".into()));
    let d = folder("oci-profile");
    let k = key();
    let public = k.to_public_key();
    let pem = k.to_pkcs8_pem(rsa::pkcs8::LineEnding::LF).unwrap();
    let (key, session) = (d.join("key.pem"), d.join("session"));
    std::fs::write(&key, pem.as_str()).unwrap();
    std::fs::write(&session, token(7)).unwrap();
    std::fs::create_dir_all(d.join(".oci")).unwrap();
    std::fs::write(d.join(".oci/config"), format!("[DEFAULT]\ntenancy=t1\nkey_file=~/key.pem\n[KEYS]\nuser=u1\nfingerprint=aa:bb\n[SESSION]\nsecurity_token_file={}\n", session.display())).unwrap();
    let (key, session) = (key.display().to_string(), session.display().to_string());
    let one = token(9);
    let st = |n| format!("ST${}", token(n));
    let function = [
        ("OCI_RESOURCE_PRINCIPAL_VERSION", "2.2"),
        ("OCI_RESOURCE_PRINCIPAL_RPST", one.as_str()),
        ("OCI_RESOURCE_PRINCIPAL_PRIVATE_PEM", key.as_str()),
    ];
    let held = [("DESK_TOKEN", session.as_str()), ("DESK_KEY", key.as_str())];
    for (way, vars, who) in [
        ("oci { identity: machine }", &function[..], st(9)),
        (r#"oci { profile: "KEYS" }"#, &[], "t1/u1/aa:bb".into()),
        (r#"oci { profile: "SESSION" }"#, &[], st(7)),
        ("oci { token: DESK_TOKEN  key: DESK_KEY }", &held, st(7)),
    ] {
        seen.lock().unwrap().clear();
        let out = play(&d, &at, way, vars);
        assert!(out.contains("done"), "{way}: {out}");
        let all = asked(&seen, "/svc");
        assert_eq!(all.len(), 2);
        for a in all {
            // (The end of a token is a second or two later than another's.)
            let by = signed_by(&a, true, &public);
            assert_eq!(by.len(), who.len(), "{way}");
            assert_eq!(by[..7], who[..7], "{way}");
        }
    }
    let out = play(&d, &at, r#"oci { profile: "NOT" }"#, &[]);
    assert!(out.contains("has no profile `NOT`"), "{out}");
    let out = play(&d, &at, r#"oci { profile: "DEFAULT" }"#, &[]);
    assert!(out.contains("has no `user`"), "{out}");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_token_that_is_turned_down_is_asked_for_again_once() {
    let n = Arc::new(Mutex::new(0));
    let (at, seen) = cloud(move |a| {
        if a.path.starts_with("/computeMetadata") {
            let mut n = n.lock().unwrap();
            *n += 1;
            return (
                200,
                json!({"access_token": format!("token-number-{n}"), "expires_in": 3599})
                    .to_string(),
            );
        }
        match a.head("authorization") {
            "Bearer token-number-1" => (401, "{}".into()),
            _ => (200, "{}".into()),
        }
    });
    let d = folder("again");
    let host = at.trim_start_matches("http://");
    let way = r#"oauth { identity: google  scopes: ["read"] }"#;
    let out = play(&d, &at, way, &[("GCE_METADATA_HOST", host)]);
    assert!(out.contains("done"), "{out}");
    let two = "Bearer token-number-2";
    assert_eq!(shown(&seen), ["Bearer token-number-1", two, two]);
    // None of them is in what the run left behind.
    for f in std::fs::read_dir(d.join("runs"))
        .into_iter()
        .flatten()
        .flatten()
    {
        let text = std::fs::read_to_string(f.path()).unwrap_or_default();
        assert!(!text.contains("token-number"), "{text}");
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn doctor_says_where_the_machine_is_known_from() {
    let (at, seen) = cloud(|_| (200, "{}".into()));
    let d = folder("doctor");
    let way = r#"aws { identity: machine  region: "eu-west-1"  service: "execute-api" }"#;
    play(&d, &at, way, &[]);
    let vars = [("AWS_ACCESS_KEY_ID", "A"), ("AWS_SECRET_ACCESS_KEY", "B")];
    let out = said(&d, &["doctor", "."], &vars);
    assert!(
        out.contains("this machine, at Amazon    `AWS_ACCESS_KEY_ID`"),
        "{out}"
    );
    let out = said(&d, &["doctor", "."], &[]);
    assert!(out.contains("once it is asked"), "{out}");
    play(
        &d,
        &at,
        r#"aws { profile: "work"  region: "eu-west-1"  service: "execute-api" }"#,
        &[],
    );
    let out = said(&d, &["doctor", "."], &[]);
    assert!(
        out.contains("NOT known: Amazon's tools have no profile `work` here"),
        "{out}"
    );
    assert_eq!(seen.lock().unwrap().len(), 0);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn what_does_not_go_with_a_machines_identity_is_refused() {
    refused("aws { identity: machine }", "region");
    refused(
        r#"aws { identity: machine  id: A  secret: B  region: "x"  service: "y" }"#,
        "says who asks in two ways, with `id` and with `identity`",
    );
    refused(
        r#"aws { identity: machine  session: A  region: "x"  service: "y" }"#,
        "has a `session`, which goes with a key that is told",
    );
    refused(
        r#"aws { profile: "work"  identity: machine  region: "x"  service: "y" }"#,
        "in two ways, with `identity` and with `profile`",
    );
    refused(
        r#"aws { id: A  region: "x"  service: "y" }"#,
        "does not say its `secret`",
    );
    refused(
        r#"aws { region: "x"  service: "y" }"#,
        "does not say its `id`",
    );
    refused(
        r#"aws { identity: "machine" }"#,
        "`identity: machine` signs as the machine this runs on",
    );
    refused("oci { token: A }", "does not say its `key`");
    refused(
        r#"oci { profile: "X"  key: A }"#,
        "has a `key`, which goes with a key that is told",
    );
    refused(r#"oci { tenancy: "t"  key: A }"#, "does not say its `user`");
    refused(
        "oauth { identity: google }",
        "does not say what for: `scopes:",
    );
    refused(
        "oauth { credentials: A }",
        "does not say what for: `scopes:",
    );
    refused(
        "oauth { identity: azure }",
        "is given a token for one service",
    );
    refused(
        r#"oauth { identity: azure  scopes: ["a", "b"] }"#,
        "is given a token for one service",
    );
    refused(
        r#"oauth { identity: oracle  scopes: ["a"] }"#,
        "`oci { identity: machine }`",
    );
    refused(
        r#"oauth { identity: google  client: A  scopes: ["a"] }"#,
        "has `identity: google` and a `client`",
    );
    refused(
        r#"oauth { identity: google  user: A  scopes: ["a"] }"#,
        "has `identity: google` and a `user`",
    );
    refused(
        r#"oauth { credentials: A  token: "https://a.example"  scopes: ["a"] }"#,
        "has `credentials` and a `token`",
    );
    refused(
        r#"oauth { credentials: A  identity: google  scopes: ["a"] }"#,
        "has both `credentials` and an `identity`",
    );
    refused(
        r#"oauth { credentials: "x.json"  scopes: ["a"] }"#,
        "credentials",
    );
}
