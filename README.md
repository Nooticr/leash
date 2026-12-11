# Aether

Un langage pour les workflows d'agents : un plan figé, une complétion vérifiée
par le runtime, un journal suivi en direct, et l'humain dans le déroulement.

- La spécification : [`SPEC.md`](SPEC.md)
- Un exemple complet : [`examples/prospection.aether`](examples/prospection.aether)

## Essayer

```bash
cargo build
A=target/debug/aether

$A check examples/prospection.aether      # ce que le compilateur refuse
$A plan  examples/prospection.aether      # le plan et son empreinte

# Lancer. L'hôte scripté joue les agents ; le journal est l'exécution.
$A run examples/prospection.aether --host examples/host.json --as owner \
   --journal run.jsonl --input '{"segment":{"name":"PME industrielles"}}'
```

L'exemple s'arrête deux fois pour un humain (code de sortie 2) :

```bash
$A status run.jsonl                       # où en est-on, qui est attendu

# Une note trop longue après trois tentatives : le owner fournit la sienne.
$A answer run.jsonl '1.2.1[3].2' provide --as owner \
   --value '"Bonjour Louis Garnier, j ai vu que Meca Est équipe 300 ateliers. Un échange ?"'
$A run ... --journal run.jsonl            # reprend où il s'était arrêté

# L'étape d'accord avant envoi.
$A answer run.jsonl 1.4 approve --as owner
$A run ... --journal run.jsonl            # termine
```

Relancer avec le même journal reprend l'exécution : rien de ce qui est fait
n'est rejoué, rien n'est écrit deux fois.

## Dans un programme Rust

```bash
cargo run --example embed
```

[`examples/embed.rs`](examples/embed.rs) embarque Aether : il enregistre le code
Rust derrière `call alert_ops` (`on error`) et `call archive_run`
(`on finalize`), suit les événements en direct et répond aux questions. La
section 11 de `SPEC.md` décrit l'API.

## Le code

| Fichier | Rôle |
|---|---|
| `src/lexer.rs`, `src/parser.rs`, `src/ast.rs` | du texte à l'arbre |
| `src/check.rs` | les refus du compilateur |
| `src/plan.rs` | les adresses et l'empreinte du plan |
| `src/runtime.rs` | l'exécution : tentatives, `ensure`, hooks, humain |
| `src/journal.rs` | les événements, la reprise |
| `src/host.rs` | l'interface vers les agents et les outils, et l'hôte scripté |
| `src/lib.rs` | l'API Rust : `Program`, `Engine`, `answer`, `build_check` |

`SPEC.md` §12 liste ce que ce prototype ne fait pas encore.
