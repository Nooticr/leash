# Aether — spécification v0.2

Aether est un langage pour décrire le travail d'agents, écrit pour être lu et
complété par des personnes. Un programme dit quels agents travaillent, quoi
faire, dans quel ordre, avec quels outils, ce que « terminé » veut dire, qui est
prévenu quand ça coince et qui a le droit de décider.

Le langage garantit quatre choses :

1. **Ordre.** Le plan est figé avant l'exécution. Seul le moteur y avance.
2. **Complétion.** Rien n'est `done` sans que sa sortie ait le bon type et que
   chaque `ensure` ait passé. C'est le moteur qui vérifie, jamais l'agent.
3. **Aucun silence.** Tout échec aboutit à un humain prévenu ou interrogé.
4. **Accès.** Qui lance, qui suit et qui décide est écrit à côté du déroulement.

Ce qu'il ne garantit pas : que tout réussira. Un workflow ne finit alors jamais
en succès : il finit `failed`, ou reste `waiting` jusqu'à ce qu'un humain réponde.

Trois règles tiennent le langage simple :

- une seule façon de faire chaque chose, et peu de mots ;
- un fichier se lit de haut en bas, comme une liste de choses à faire ;
- ce qui est technique (clés, reprises, journal) reste hors du fichier.

## 1. Un programme

Un programme est un dossier avec un fichier d'entrée, `main.aether`, qui importe
autant de fichiers qu'on veut. Tout ce qui est déclaré, dans n'importe quel
fichier, est visible partout : un seul espace de noms.

```
// main.aether
import "types.aether"
import "prospection.aether"
import "tests.aether"

agent redacteur { … }
tools web { … }
use roles { owner, admin, member }
```

L'usage : `main.aether` porte ce que tout le monde partage (agents, outils,
rôles) ; chaque workflow vit dans son fichier. Lancer un programme sans nommer
de workflow lance celui qui s'appelle `main`, sinon le premier.

## 2. Les agents

Un agent se décrit entièrement dans le langage.

```
agent redacteur {
  provider:   anthropic              // anthropic | openai | http
  model:      "claude-opus-5-5"
  thinking:   medium                 // off | low | medium | high | xhigh | max
  system:     "Tu écris en français, simplement."
  max_turns:  8                      // tours de modèle pour une tentative
  max_tokens: 16000
  url:        "https://…"            // pour un point d'accès qui n'est pas celui par défaut
  key:        MA_CLE                 // le NOM d'une variable du serveur, jamais la clé
}
```

N'importe quel agent se branche par l'une des trois portes :

| `provider` | Ce que c'est |
|---|---|
| `anthropic` | l'API Messages de Claude |
| `openai` | tout point d'accès qui parle ce protocole (c'est le cas de la plupart des modèles) |
| `http` | n'importe quel agent derrière une URL : il reçoit un tour en JSON, répond `{"text", "calls"}` |

Un workflow nomme son agent (`agent: redacteur`), valable pour tout ce qu'il
contient ; une tâche peut en nommer un autre (`by: chercheur`).

## 3. Les outils et le code de l'application

```
tools web {
  url: "https://…/mcp"               // un serveur MCP
  key: WEB_TOKEN
  use: [fetch_page]
}

handlers app {
  url: "https://mon-app/hooks"       // reçoit un POST à chaque `call`
  use: [alert_ops, archive_run]
}

use roles   { owner, admin, member }  // qui existe
use context { quota }                 // valeurs données au lancement
```

## 4. Workflow et tâche

- **`workflow`** est le conteneur. Il contient des tâches, d'autres workflows,
  des `run`, des étapes humaines `ask` et des boucles, à n'importe quelle
  profondeur.
- **`task`** est l'unité de travail, réalisée par un agent.

Les deux ont une sortie typée et au moins un `ensure`.

```
task research -> fact: Fact {
  label:  "Recherche sur l'entreprise"         // nom affiché dans le suivi
  by:     chercheur                            // optionnel
  system: "Tu cites toujours ta source."       // optionnel
  goal:   "Un fait précis sur {lead.company}"
  tools:  [fetch_page]                         // liste blanche ; [] = aucun outil
  ensure fact.source.host == lead.company_domain
}
```

| Forme de workflow | Écriture | Ce qu'il lit |
|---|---|---|
| racine | `workflow nom(params) -> Type { … }` | ses paramètres |
| imbriqué | `workflow nom -> sortie: Type { … }` dans un autre | ce que lit son parent |
| réutilisé | `run nom(args) -> sortie` | ses arguments seulement |

**Prompt système.** Une tâche reçoit, dans l'ordre : celui de son agent, ceux
des workflows qui l'entourent (du plus extérieur au plus intérieur), le sien.

Types : `Text`, `Int`, `Bool`, `Url`, `List<T>`, `Approval`, et ceux déclarés
par `type Nom { champ: Type }`.

## 5. `ensure` : ce que « prêt » veut dire

```
ensure leads.len >= n                                          // calcul pur
ensure check fetch_page(url: fact.source).contains(fact.quote) // le moteur appelle l'outil
ensure judge "la note ne promet rien"                          // un modèle juge
```

`judge` est le plus faible : une tâche ne peut pas reposer sur lui seul.

Les expressions sont pures et réduites : comparaisons, `&& || !`, `+ - *`,
`.len`, `.words`, `.exists`, `.host`, `.contains(x)`, `.starts_with(x)`,
`.ends_with(x)`, `.all(x => …)`, `.any(x => …)`, `Type { ...source, champ: v }`.
Toute logique plus lourde est un outil.

## 6. Ordre et boucles

L'ordre du texte est l'ordre d'exécution.

```
contacts = for lead in leads parallel 5 {
  workflow one_contact -> contact: Contact { … }
  yield contact
}
```

Il n'y a ni `while` ni récursion. Les résultats d'une boucle sont rassemblés
dans l'ordre des index. Un élément qui attend un humain ne bloque pas les autres.

## 7. Hooks

```
before task     { log audit }                          // observe
after workflow  { notify owner "Terminé" }
on event task.done { call on_task_done }               // écoute le flux
on fail { retry 2 then ask owner "…" { retry | provide | abort } }
gate tool_call linkedin.* { require quota.week < 400 } // bloque
on error    { notify owner "Échec" call alert_ops }    // ce workflow finit failed
on finalize { call archive_run }                       // ce workflow finit, done ou failed
```

`before`, `after`, `on event`, `on fail` et `gate` valent pour tout ce que le
workflow contient. `on error` et `on finalize` ne valent que pour le workflow
qui les déclare, et ne se déclenchent pas tant qu'il attend un humain.
`on error` observe l'échec, il ne le transforme pas en succès.

`call nom` envoie un POST au `handlers` qui déclare ce nom, avec le hook,
l'étape, le statut, la raison, la sortie et les valeurs visibles. L'appel est
d'abord écrit au journal : il part au plus une fois par run. Une erreur du
handler est un événement (`handler.failed`).

## 8. L'humain et les accès

```
autonomy: auto      // tourne et continue
autonomy: notify    // tourne, continue, prévient ceux qui décident
autonomy: ask       // attend un accord avant de tourner

access {
  run:    [owner, admin]            // qui peut lancer
  watch:  [owner, admin, member]    // qui peut suivre
  decide: [owner]                   // qui répond aux questions
}
```

Une question (`ask`) propose des choix fermés : `retry` accorde une tentative,
`provide` laisse l'humain fournir la sortie (soumise aux mêmes `ensure`),
`abort` arrête. `ask` est aussi une étape à part entière :

```
ask owner -> ok: Approval {
  label: "Valider les contacts avant envoi"
  show:  unique
}
```

Il n'y a pas d'état « sauté » : une étape finit `done`, `waiting` ou `failed`.

## 9. Les tests : vérifier toute la boucle dans le langage

Un `test` joue un run entier. Les agents et les humains sont écrits dans le
test ; le moteur est le vrai : même plan, mêmes `ensure`, mêmes reprises, mêmes
hooks. Aucun modèle, aucune clé, aucun réseau.

```
test "une note trop longue remonte au owner" {
  run prospection(segment: Segment { name: "PME" }, n: 1) as owner
  given quota = { week: 120 }                       // le contexte
  tool fetch_page returns "L'entreprise équipe 300 ateliers."

  task find calls search_people(segment: segment.name) returns [ Lead { … } ]
  task write returns "…trop long…"                  // ce que fait l'agent
       then returns "Bonjour {lead.name}"           // à la tentative suivante

  answer write with provide "Bonjour Louis Garnier" // ce que répond l'humain
  answer ok with approve

  expect done                                       // done | failed | waiting
  expect result.len == 1
  expect called archive_run
  expect event tool.denied in research
}
```

`aether test` les lance tous. Un test qui nomme une tâche, un outil ou une
entrée qui n'existe pas est refusé à la compilation.

## 10. Ce que le compilateur refuse

- une tâche ou un workflow sans `ensure` ; une tâche qui ne repose que sur `judge` ;
- une tâche sans agent, ou sans conduite d'échec, sur place ou héritée ;
- un `on fail` qui ne prévient ni n'interroge personne ;
- un agent, un outil, un rôle, un type ou un handler non déclaré ;
- un nom lu avant d'être produit ;
- une autonomie plus souple que celle du parent, un accès plus large ;
- un workflow qui se lance lui-même ; un workflow qui ne produit pas sa sortie ;
- un test qui parle de ce qui n'existe pas, ou qui n'attend rien.

## 11. Comment une tâche s'exécute

**L'agent ne possède jamais le flux de contrôle.** Le moteur pilote sa boucle,
un tour de modèle à la fois.

1. Le moteur envoie au modèle le prompt système, le but, ce que la tâche peut
   lire, et les seuls outils de la tâche, plus `submit` pour rendre le résultat.
2. Le modèle demande un outil. Le moteur vérifie la liste blanche
   (`tool.denied`) et les `gate` (`gate.blocked`), puis appelle lui-même
   l'outil (`tool.called`, `tool.returned`) et rend le résultat au modèle.
3. Le modèle appelle `submit`. Le moteur compare la sortie à son type, puis
   évalue chaque `ensure`.
4. Tout passe : `task.done`. Sinon `task.attempt_failed` : la tentative suivante
   reçoit la raison du refus, puis la conduite d'échec s'applique.

Un crédit de `budget` est un tour de modèle.

### Le plan et le journal

À la compilation, chaque étape reçoit une adresse stable (`1.2.1[3].2`). Le
programme a une empreinte ; un run la porte et refuse de reprendre sous une
autre : il finit sur le plan où il a commencé.

Chaque changement d'état est une ligne JSON ajoutée au journal du run. Le suivi
en direct, l'historique, l'audit et la reprise lisent les mêmes lignes. Relancer
un run reparcourt le plan : ce qui est fait n'est pas rejoué, rien n'est écrit
deux fois.

## 12. Le serveur

```
aether serve mon-programme/ --port 7700 --runs runs/

GET  /workflows                 ce que le programme sait lancer
POST /runs                      {workflow, inputs, context, as}   → {id}
GET  /runs/{id}?as=role         l'état, chaque étape, les questions ouvertes
GET  /runs/{id}/events?as=role  le suivi en direct (server-sent events)
POST /runs/{id}/answers         {ask, answer, value, as}
```

Les runs sont les journaux du dossier `--runs` : le serveur redémarre sans rien
perdre. Si `AETHER_TOKEN` est défini, chaque appel doit le porter. Le rôle
(`as`) est celui que l'application appelante annonce : c'est elle qui connaît
ses utilisateurs.

## 13. Ce que cette version ne fait pas encore

- **Parallélisme réel.** `parallel N` s'exécute un élément après l'autre.
- **Temps.** `budget.time` et `timeout` sont lus mais pas appliqués.
- **`if`, `repeat up to N until`.** Prévus, pas écrits.
- **Idempotence des outils.** Une tentative interrompue en plein appel est
  rejouée ; il faudra une clé d'idempotence pour les outils qui écrivent.
- **Ce que la tâche peut lire** est envoyé en entier au modèle, sans tri.
- **Serveur.** Pas de TLS (à placer derrière un proxy), écoute sur
  `127.0.0.1`, pas de liste des runs.
- **Typage statique des expressions.** Les noms sont résolus à la compilation,
  les types des valeurs vérifiés à l'exécution.
