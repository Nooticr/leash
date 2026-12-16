//! `leash clean`: frees the disk the downloaded models take.

use std::path::Path;
use std::process::Command;

fn leash(models: &Path, servers: &Path, args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(args)
        .env("LEASH_MODELS", models)
        .env("LEASH_SERVERS", servers)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn clean_removes_models_keeps_a_programs_and_servers_unless_asked() {
    let d = std::env::temp_dir().join(format!("leash-clean-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let (models, servers, prog) = (d.join("models"), d.join("servers"), d.join("prog"));
    for (f, n) in [
        ("someone/m-GGUF/m-Q8_0.gguf", 3_000_000),
        ("someone/m-GGUF/m-Q8_0.gguf.part-1-2", 1_000_000),
        ("other/x-GGUF/x-Q4.gguf", 2_000_000),
    ] {
        let p = models.join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, vec![0u8; n]).unwrap();
    }
    std::fs::create_dir_all(servers.join("bin")).unwrap();
    std::fs::write(servers.join("bin/llama-server"), b"x").unwrap();
    std::fs::create_dir_all(&prog).unwrap();
    std::fs::write(
        prog.join("main.leash"),
        r#"use roles { owner }
agent small {
  provider: local
  model: hub::text("someone/m-GGUF", "Q8_0")
}
workflow main(name: Text) -> Text {
  agent: small
  task greet -> out: Text { goal: "Say hello to {name}" ensure out.words <= 20 }
  return out
}
"#,
    )
    .unwrap();

    let dry = leash(&models, &servers, &["clean", "--dry-run", "yes"]);
    assert!(dry.contains("would free 6 MB"), "{dry}");
    assert!(models.join("other/x-GGUF/x-Q4.gguf").exists());

    let kept = leash(
        &models,
        &servers,
        &["clean", "--keep", prog.to_str().unwrap()],
    );
    assert!(kept.contains("freed 3 MB"), "{kept}");
    assert!(models.join("someone/m-GGUF/m-Q8_0.gguf").exists());
    assert!(!models.join("someone/m-GGUF/m-Q8_0.gguf.part-1-2").exists());
    assert!(!models.join("other").exists(), "empty folders go too");
    assert!(
        servers.join("bin/llama-server").exists(),
        "servers stay unless asked"
    );

    let all = leash(&models, &servers, &["clean", "--servers", "yes"]);
    assert!(all.contains("freed"), "{all}");
    assert!(!models.join("someone/m-GGUF/m-Q8_0.gguf").exists());
    assert!(!servers.join("bin/llama-server").exists());
    assert!(models.exists(), "the cache folder itself stays");

    let again = leash(&models, &servers, &["clean"]);
    assert!(again.contains("nothing to remove"), "{again}");
    let _ = std::fs::remove_dir_all(&d);
}
