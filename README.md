# Aether

Un langage pour les workflows d'agents, écrit pour être lu par des personnes :
des agents déclarés dans le fichier, un plan figé, une complétion vérifiée par
le moteur, des tests écrits dans le langage, et un serveur qu'on appelle.

- La spécification : [`SPEC.md`](SPEC.md)
- Un programme complet : [`examples/prospection/`](examples/prospection/), à lire depuis `main.aether`

## Essayer

```bash
cargo build
A=target/debug/aether

$A check examples/prospection     # ce que le compilateur refuse
$A test  examples/prospection     # joue les tests écrits en Aether (sans modèle ni réseau)
$A plan  examples/prospection     # le plan et son empreinte
$A fmt   examples/prospection     # une seule mise en page
$A doctor examples/prospection    # les clés que la machine doit avoir
$A audit examples/prospection run.jsonl   # tout le plan a-t-il été joué ?

cargo test                        # les tests de l'exemple et les cas limites du langage
```

## Faire tourner de vrais agents

```bash
cp examples/prospection/.env.example examples/prospection/.env   # puis y mettre les clés
$A doctor examples/prospection    # vérifie qu'il n'en manque aucune
$A serve examples/prospection --port 7700 --runs runs/

curl -X POST localhost:7700/runs -d '{
  "workflow": "prospection",
  "inputs":   {"segment": {"name": "PME industrielles"}, "n": 5},
  "context":  {"quota": {"week": 120}},
  "as":       "owner"
}'                                                   # → {"id": "r…"}

curl "localhost:7700/runs/r…?as=owner"               # où on en est, qui est attendu
curl -N "localhost:7700/runs/r…/events?as=owner"     # le suivi en direct
curl -X POST localhost:7700/runs/r…/answers \
  -d '{"ask": "1.4", "answer": "approve", "as": "owner"}'
```

`aether run <programme> --as owner --input '{…}'` fait la même chose sans
serveur, pour un essai.

L'exemple pointe ses outils et son application sur des adresses locales
(`127.0.0.1:7801`, `:7802`) : remplace-les par tes serveurs MCP et ton
application.

## Depuis un programme Rust

Aether est aussi un crate : `Program::load`, `Program::test`, `Engine`,
`aether::answer`, `aether::status`. Dans un `build.rs`,
`aether::build_check("flows")` fait échouer `cargo build` si le programme est
refusé ou si un de ses tests échoue.

## Le code

| Fichier | Rôle |
|---|---|
| `src/lexer.rs`, `src/parser.rs`, `src/ast.rs` | du texte à l'arbre |
| `src/check.rs` | les refus du compilateur |
| `src/plan.rs` | les adresses et l'empreinte du plan |
| `src/runtime.rs` | l'exécution : la boucle de l'agent, `ensure`, hooks, humain |
| `src/journal.rs` | les événements, la reprise |
| `src/host.rs` | ce que le moteur demande au monde extérieur |
| `src/live.rs` | les vrais modèles (Anthropic, compatible OpenAI, HTTP), MCP, handlers |
| `src/testing.rs` | les tests écrits en Aether |
| `src/serve.rs` | le serveur HTTP |
| `src/lib.rs` | l'API Rust, les imports |

| `src/audit.rs` | la preuve qu'un run a joué tout son plan |
| `src/format.rs`, `src/migrate.rs` | le formateur, la reprise sur un programme modifié |
| `editors/vscode/` | la coloration dans l'éditeur |

`SPEC.md` §13 présente les commandes, §14 ce que cette version ne fait pas encore.
