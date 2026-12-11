# Aether — spécification v0.1

Aether est un langage pour décrire le travail d'agents. Un fichier `.aether` dit
quoi faire, dans quel ordre, avec quels outils, ce que « terminé » veut dire, qui
est prévenu quand ça coince et qui a le droit de décider.

Le langage garantit quatre choses :

1. **Ordre.** Le plan est figé avant l'exécution. Seul le runtime y avance.
2. **Complétion.** Rien n'est `done` sans que sa sortie ait le bon type et que
   chaque `ensure` ait passé. C'est le runtime qui vérifie, jamais l'agent.
3. **Aucun silence.** Tout échec aboutit à un humain prévenu ou interrogé.
4. **Accès.** Qui lance, qui suit et qui décide est écrit à côté du déroulement.

Ce qu'il ne garantit pas : que tout réussira. Un outil peut échouer
indéfiniment. Un workflow ne finit alors jamais en succès : il finit `failed`,
ou reste `waiting` jusqu'à ce qu'un humain réponde.

## 1. Le principe

**L'agent ne possède jamais le flux de contrôle.** Il reçoit une tâche à la
fois, avec son but, ses entrées et ses seuls outils. Il ne voit pas le plan, ne
peut ni sauter une étape, ni en réordonner deux, ni se déclarer terminé.

Le langage ne contient aucun mot métier. Les outils, les rôles, les valeurs de
contexte et les agents viennent de l'hôte, par `use` ; les types sont déclarés
par le fichier.

## 2. Un fichier

```
use tools linkedin { search_people }      // outils de l'hôte, par espace de noms
use tools web      { fetch_page }
use roles   { owner, admin, member }      // rôles de l'hôte
use context { quota }                     // valeurs lues chez l'hôte
use handlers { alert_ops, archive_run }   // code Rust de l'hôte, appelable par `call`

type Contact { name: Text, company: Text, note: Text }

workflow prospection(segment: Segment, n: Int = 20) -> List<Contact> {
  ...
}
```

Types de base : `Text`, `Int`, `Bool`, `Url`, `List<T>`, `Approval` (la réponse
d'un humain à une demande d'accord), et les types déclarés par `type`.

## 3. Workflow et tâche

Deux mots, un seul contrat.

- **`workflow`** est le conteneur. Il contient des tâches, d'autres workflows,
  des appels `run`, des étapes humaines `ask` et des boucles, à n'importe quelle
  profondeur.
- **`task`** est l'unité de travail, réalisée par un agent.

Les deux ont une sortie typée et au moins un `ensure`.

```
task research -> fact: Fact {
  label: "Recherche sur l'entreprise"          // nom affiché dans le suivi
  system: "Tu cites toujours ta source."       // optionnel, s'ajoute à ceux des workflows
  goal:  "Un fait précis sur {lead.company}"   // ce que l'agent reçoit
  tools: [fetch_page]                          // liste blanche ; [] = aucun outil
  autonomy: ask                                // optionnel, durcit le niveau hérité
  ensure fact.source.host == lead.company_domain
  on fail { retry 1 then ask owner "…" { retry | provide | abort } }
}
```

**Prompt système.** Un workflow déclare `system: "…"`. Chaque tâche reçoit les
prompts système de tous les workflows qui l'entourent, du plus extérieur au
plus intérieur, puis le sien. Un workflow lancé par `run` hérite de ceux de son
appelant. Le texte reçu par l'agent est écrit dans le journal (`task.started`).

Un workflow se définit de trois façons :

| Forme | Écriture | Portée |
|---|---|---|
| racine | `workflow nom(params) -> Type { … }` au niveau du fichier | ses paramètres |
| imbriqué | `workflow nom -> sortie: Type { … }` dans un autre | celle de son parent |
| réutilisé | `run nom(args) -> sortie` | ses arguments seulement |

Un workflow est terminé quand toutes ses étapes le sont, dans l'ordre, et que
ses propres `ensure` ont passé. La garantie remonte ainsi jusqu'à la racine.

**Visibilité.** Une étape lit les paramètres de son workflow, les sorties des
étapes écrites au-dessus d'elle, et la portée des workflows qui l'entourent.
Rien ne sort d'un workflow sauf sa sortie déclarée.

## 4. `ensure` : ce que « prêt » veut dire

Trois niveaux, visibles dans la syntaxe :

```
ensure leads.len >= n                                    // calcul pur
ensure check fetch_page(fact.source).contains(fact.quote) // le runtime appelle l'outil
ensure judge "la note ne promet rien"                    // un modèle juge
```

`judge` est le niveau le plus faible : une tâche ne peut pas reposer sur lui
seul. Dans un workflow, un `ensure` est évalué à l'endroit où il est écrit.

Les expressions sont pures et volontairement réduites : comparaisons,
`&& || !`, `+ - *`, `.len`, `.words`, `.exists`, `.host`, `.contains(x)`,
`.starts_with(x)`, `.ends_with(x)`, `.all(x => …)`, `.any(x => …)`, et la
construction `Type { ...source, champ: valeur }`. Toute logique plus lourde est
un outil.

## 5. Ordre et boucles

L'ordre du texte est l'ordre d'exécution.

```
contacts = for lead in leads parallel 5 {
  workflow one_contact -> contact: Contact { … }
  yield contact
}
```

- `for` parcourt une liste finie. Il n'y a ni `while` ni récursion : un
  workflow qui se lance lui-même, directement ou non, est refusé.
- `parallel N` autorise N éléments à la fois. Les résultats sont toujours
  rassemblés dans l'ordre des index.
- Dans une boucle parallèle, un élément en attente d'un humain ne bloque pas
  les autres.

## 6. Hooks

```
before task     { log audit }                              // observe
after workflow  { notify owner "Terminé" }                 // observe
on event task.done { log progress }                        // écoute le flux
on fail { retry 2 then ask owner "…" { retry | provide | abort } }   // conduite d'échec
gate tool_call linkedin.* { require quota.week < 400 }     // bloque
on error    { notify owner "Échec" call alert_ops }        // ce workflow finit failed
on finalize { call archive_run }                           // ce workflow finit, done ou failed
```

`before`, `after`, `on event`, `on fail` et `gate` se posent sur un workflow et
valent pour tout ce qu'il contient, y compris les workflows lancés par `run`.
Pour `on fail`, le plus proche l'emporte (celui de la tâche, puis du workflow le
plus intérieur). Les `gate` se cumulent : aucun niveau inférieur ne peut en
retirer une.

`on error` et `on finalize` ne valent que pour le workflow qui les déclare. Ils
ne se déclenchent pas tant que le workflow attend un humain : attendre n'est pas
finir. `on error` observe l'échec, il ne le transforme pas en succès.

**`call nom`** passe la main à du code Rust enregistré par le programme hôte
sous ce nom (`use handlers { nom }`). Il est permis dans `before`, `after`,
`on event`, `on error` et `on finalize`. Le handler reçoit le hook, l'adresse et
le chemin de l'étape, le statut (`done`, `failed`, ou `running` hors fin de
workflow), la raison de l'échec, la sortie et les valeurs visibles à cet
endroit. L'appel est d'abord écrit au journal (`handler.called`) : un handler
tourne au plus une fois par exécution, quel que soit le nombre de reprises.

## 7. L'humain

Trois niveaux d'autonomie, hérités vers le bas et seulement durcissables :

```
autonomy: auto      // tourne et continue
autonomy: notify    // tourne, continue, prévient ceux qui décident
autonomy: ask       // attend un accord avant de tourner
```

`notify rôle "message"` informe sans arrêter. `ask rôle "message" { choix }`
met l'étape en attente :

- `retry` accorde une tentative de plus ;
- `provide` : l'humain fournit lui-même la sortie, **soumise aux mêmes
  `ensure`** que celle d'un agent ;
- `abort` arrête le workflow.

`ask` est aussi une étape à part entière, à sa place dans l'ordre :

```
ask owner -> ok: Approval {
  label: "Valider les contacts avant envoi"
  show:  unique
  timeout 48h then notify admin
}
```

Il n'y a pas d'état « sauté ». Une étape finit `done`, `waiting` ou `failed`.

## 8. Accès et budget

```
access {
  run:    [owner, admin]            // qui peut lancer
  watch:  [owner, admin, member]    // qui peut suivre
  decide: [owner]                   // qui répond aux ask
}
budget { credits: 200, time: 30m }
```

Un workflow imbriqué peut restreindre l'accès de son parent, jamais l'élargir.
Il consomme le budget de son parent et peut s'en fixer un plus bas.

## 9. Ce que le compilateur refuse

- une tâche ou un workflow sans `ensure` ;
- une tâche qui ne repose que sur `judge` ;
- une tâche sans conduite d'échec, sur place ou héritée ;
- un `on fail` qui ne prévient ni n'interroge personne ;
- un outil, un rôle, un type ou un handler non déclaré ;
- un `call` dans `on fail` (sa place est `on error` ou `on finalize`) ;
- un nom lu avant d'être produit ;
- une autonomie plus souple que celle du parent, ou un accès plus large ;
- `ask` ou `notify` sans personne désignée pour décider ;
- un workflow qui se lance lui-même ;
- un workflow qui ne produit pas sa sortie.

## 10. Modèle d'exécution

### Le plan

À la compilation, le fichier devient un arbre où chaque étape a une adresse
stable :

```
1               prospection      workflow
1.1               find           task
1.2               prepare        workflow
1.2.1[i]            one_contact  workflow
1.2.1[i].1            research   task
1.2.1[i].2            write      task
1.3               dedupe         workflow (run)
1.3.1               merge        task
1.4               ok             ask
```

Le plan porte une empreinte (SHA-256 du programme, insensible aux commentaires
et à la mise en page). Chaque événement d'une exécution porte cette empreinte.
Modifier le fichier crée un autre plan : une exécution en cours refuse de
reprendre sous une empreinte différente et finit sur le plan où elle a
commencé. Les boucles se déplient quand leur liste est connue (`loop.expanded`),
après quoi cette partie du plan est figée à son tour.

### Les états

```
pending → running → done
                  ↘ retrying → running
                  ↘ waiting   (un humain doit répondre)
                  ↘ failed    (quelqu'un a été prévenu)
```

### Une tentative

1. `task.started`. L'agent reçoit le but et ce que la tâche peut lire.
2. Chaque appel d'outil passe par le runtime : hors liste blanche →
   `tool.denied` ; bloqué par une `gate` → `gate.blocked` ; sinon `tool.called`.
3. La sortie est comparée à son type (`output.rejected` sinon).
4. Chaque `ensure` est évalué (`ensure.passed` / `ensure.failed`).
5. Tout a passé → `task.done`. Sinon `task.attempt_failed`, et la conduite
   d'échec s'applique : nouvelles tentatives, puis `notify` et `ask`.

### Le journal

Chaque changement d'état est une ligne JSON ajoutée au journal :

```
{"seq":76,"ts":…,"plan":"b759…","addr":"1.2.1[3].2","path":"prospection/prepare/one_contact[3]/write",
 "kind":"ask.waiting","data":{"id":"1.2.1[3].2","roles":["owner"],"choices":["retry","provide","abort"],…}}
```

Le journal est la seule source de vérité. Le suivi en direct, l'historique,
l'audit et la reprise lisent les mêmes lignes.

**Reprise.** Relancer une exécution sur son journal reparcourt le plan depuis
le début : une tâche `done` rend sa sortie enregistrée sans être rejouée, les
tentatives échouées restent comptées, les réponses humaines sont relues dans
l'ordre. Aucun événement n'est écrit deux fois.

Événements : `run.started|done|failed`, `workflow.started|done|failed`,
`task.started|attempt_failed|done|failed`, `tool.called|denied`,
`gate.blocked`, `output.rejected`, `ensure.passed|failed`, `loop.expanded`,
`ask.waiting|answered|done|rejected`, `notify.sent`, `hook.fired`,
`handler.called`,
`budget.exceeded`.

## 11. Aether dans un programme Rust

Aether est un crate Rust. Un programme l'embarque en trois gestes : charger un
`Program` (le fichier est analysé et vérifié une fois), construire un `Engine`
autour d'un hôte, lancer un workflow.

```rust
use aether::{Engine, Outcome, Program};

let program = Program::load("flows/prospection.aether")?;      // Err = les refus du compilateur

let run = Engine::new(&program, my_host)
    .journal("runs/42.jsonl")                                   // même fichier = reprise
    .handler("alert_ops",   |call| pager.send(&call.path, &call.reason))
    .handler("archive_run", |call| store.save(&call.status, &call.output))
    .on_event(|event| sse.push(event))                          // le suivi en direct
    .run(None, &inputs, "owner")?;

match run.outcome {
    Outcome::Done(output)   => { /* tout a passé */ }
    Outcome::Waiting        => { /* run.pending : les questions posées */ }
    Outcome::Failed(reason) => { /* quelqu'un a déjà été prévenu */ }
}

aether::answer("runs/42.jsonl", "1.4", "approve", None, "owner")?;   // puis relancer
```

| Besoin côté Rust | Point d'entrée |
|---|---|
| réagir à une erreur du workflow | `on error { call x }` + `.handler("x", …)`, ou `Outcome::Failed` |
| agir à la fin, succès ou échec | `on finalize { call x }` + `.handler("x", …)` |
| agir avant ou après chaque tâche | `before task { call x }`, `after task { call x }` |
| suivre chaque événement | `.on_event(…)` |
| répondre à une question | `aether::pending(journal)`, `aether::answer(…)` |
| refuser un fichier invalide dès `cargo build` | `aether::build_check("flows")` dans `build.rs` |

Un `call` déclaré dans le fichier mais sans handler enregistré est refusé au
lancement, avant la première étape : ce qui tourne peut faire tout ce que le
fichier dit.

### L'hôte

Aether ne connaît les agents et les outils que par une interface (`src/host.rs`) :

```rust
trait Host {
    fn perform(&mut self, call: &TaskCall) -> Attempt;                   // un agent tente une tâche
    fn tool(&mut self, name, args) -> Result<Value, String>;             // pour `ensure check`
    fn judge(&mut self, path, name, prompt, output) -> Option<bool>;     // pour `ensure judge`
    fn context(&self, name) -> Option<Value>;                            // pour `use context`
}
```

`TaskCall` porte le chemin de la tâche, le numéro de tentative, le prompt
système, le but, les entrées et la liste des outils permis. Le fichier ne nomme aucun agent : quel modèle exécute quelle tâche est le choix
de l'hôte au lancement.

## 12. Ce que le prototype ne fait pas encore

- **Agents réels.** L'hôte fourni est scripté (`examples/host.json`). Il
  déclare ses appels d'outils après coup ; un hôte réel fera passer chaque
  appel par le runtime avant de l'exécuter.
- **Parallélisme réel.** `parallel N` s'exécute un élément après l'autre,
  dans l'ordre des index. La sémantique (ordre des résultats, attente qui ne
  bloque pas) est celle de la spec.
- **Temps.** `budget.time` et `timeout` sont lus mais pas appliqués.
- **Typage statique des expressions.** Les noms sont résolus à la compilation ;
  les types des valeurs sont vérifiés à l'exécution.
- **`if`, `repeat up to N until`, imports entre fichiers.** Prévus, pas écrits.
  Pour `if`, la branche non prise sera notée `not_taken` avec la valeur de la
  condition : une décision du plan, tracée, jamais celle d'un agent.
- **Idempotence des outils.** Une tentative interrompue en plein appel est
  rejouée ; il faudra une clé d'idempotence par appel pour les outils qui
  écrivent.
- **Macro Rust.** La vérification à la compilation passe par `build.rs`
  (`aether::build_check`). Il n'y a pas encore de macro qui transforme un
  workflow en types Rust (entrées et sortie typées côté appelant).
- **Handlers qui échouent.** Un handler ne renvoie rien : une erreur dans le
  code Rust appelé n'est pas encore un événement du journal.
