# Aether — spécification v0.4

Aether est un langage pour décrire le travail d'agents, écrit pour être lu et
complété par des personnes. Un programme dit quels agents travaillent, quoi
faire, dans quel ordre, avec quels outils, ce que « terminé » veut dire, qui est
prévenu quand ça coince et qui a le droit de décider.

Le langage garantit quatre choses :

1. **Ordre.** Le plan est figé avant l'exécution. Seul le moteur y avance.
   Tout ce qui est écrit est joué : en fin de run, le moteur relit le journal
   contre le plan et ne dit « terminé » que si chaque étape y figure, dans l'ordre.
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

import "prompts/redacteur.md" as voix_redacteur    // un fichier texte, sous un nom

agent redacteur { system: voix_redacteur … }
tools web { … }
use roles { owner, admin, member }
```

`import "x.aether"` apporte des déclarations. `import "x.md" as nom` apporte
le texte d'un fichier sous un nom : c'est une valeur comme une autre, lisible
par `system: nom` ou dans un texte par `{nom}`. Le texte du fichier est pris tel
quel (ses accolades ne sont pas interprétées) et fait partie du programme : le
modifier change l'empreinte du plan.

Les noms acceptent tous les alphabets (`rédacteur`, `société`). Dans une
chaîne, `{nom}` insère une valeur ; `\{` et `\}` écrivent une accolade.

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
  system:     "Tu écris en français, simplement."   // ou : system: voix_redacteur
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

`judge` est le plus faible : une tâche ne peut pas reposer sur lui seul, et il
n'existe que dans une tâche. `check` est un appel d'outil comme un autre : les
`gate` s'y appliquent et l'appel est écrit au journal. Il n'a sa place que dans
un `ensure`.

Comparer une valeur qui n'existe pas (un champ mal orthographié) est une erreur,
pas une égalité : l'`ensure` échoue et dit pourquoi.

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

Avec `parallel N`, jusqu'à N éléments tournent réellement en même temps. Les
résultats sont rassemblés dans l'ordre de la liste, quel que soit l'ordre
d'arrivée. Un élément qui attend un humain ne bloque pas les autres ; un échec
arrête la boucle : aucun nouvel élément n'est commencé.

```
verdict = if contacts.len > 10 {
  ask owner -> ok: Approval { label: "Envoyer à tous ?" }
  yield "validé"
} else {
  yield "petit lot"
}

final = repeat up to 3 until brouillon.len <= 300 {
  task réécrire -> brouillon: Text { … }      // `round` vaut 1, 2, 3
  yield brouillon
}
```

- **`if`** : les deux branches sont dans le plan. Celle qui est jouée est
  décidée par une valeur et écrite au journal (`branch.taken`) ; l'autre n'est
  pas due. Ce qu'une branche produit reste dedans et sort par `yield`.
- **`repeat up to N until …`** : au plus N tours. La condition est lue à la fin
  de chaque tour. Si elle n'est toujours pas vraie au N-ième, le workflow échoue.

Il n'y a ni `while` ni récursion : le plan reste fini.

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

`on fail` s'écrit dans l'ordre où il se joue : `retry` (un seul), puis les
`notify`, puis un `ask` ou un `abort`. Tout autre ordre est refusé.

`on event` écoute ce qui se passe dans le workflow. Il ne voit pas le run
commencer ou finir autour de lui (`before workflow`, `on finalize`, `on error`
sont là pour ça), ni ce que les hooks font eux-mêmes.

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
  timeout 48h then notify admin "Toujours sans réponse"   // ou : then abort
}
```

Passé le `timeout`, ce qui est écrit se produit une fois, et la question reste
ouverte (ou le run s'arrête, avec `abort`). Le serveur regarde les runs en
attente toutes les trente secondes.

Un workflow imbriqué peut restreindre l'accès de son parent, jamais
l'élargir. Un workflow qui en lance un autre par `run` ne peut pas être lancé
par un rôle que celui-ci n'autorise pas. Un `label` est un texte fixe.

Il n'y a pas d'état « sauté » : une étape finit `done`, `waiting` ou `failed`.
Un run terminé ne laisse aucune question ouverte.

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
  later 49h                                         // le temps passe, si personne ne répond

  expect done                                       // done | failed | waiting | refused
  expect result.len == 1
  expect called archive_run
  expect event tool.denied in research
}
```

`aether test` les lance tous. Un test ne peut pas passer par accident :

- il est refusé à la compilation s'il nomme une tâche, un outil, une entrée, une
  étape ou un événement qui n'existe pas ;
- il échoue si une tâche a tourné sans qu'il dise ce qu'elle fait, ou si une de
  ses réponses n'a jamais été demandée ;
- un lancement refusé (rôle, entrées, contexte) est `refused`, pas `failed`.

## 10. Ce que le compilateur refuse

- une tâche ou un workflow sans `ensure` ; une tâche qui ne repose que sur `judge` ;
- une tâche sans agent, ou sans conduite d'échec, sur place ou héritée ;
- un `on fail` qui ne prévient ni n'interroge personne ;
- un agent, un outil, un rôle, un type ou un handler non déclaré ;
- un nom lu avant d'être produit ;
- une autonomie plus souple que celle du parent, un accès plus large ;
- un workflow qui se lance lui-même ; un workflow qui ne produit pas sa sortie ;
- une étape écrite après `return` (elle ne serait jamais jouée) ;
- deux étapes du même nom dans un workflow ; un type qui se contient lui-même ;
- une méthode qui n'existe pas (`.size(…)`), un événement qui n'existe pas
  (`on event task.finished`), une `gate` qui ne vise aucun outil déclaré ;
- un workflow racine dont personne n'entendrait l'échec ;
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

Un crédit de `budget` est un tour de modèle, payé avant d'être pris : même à
plusieurs en parallèle, le dernier crédit n'est dépensé qu'une fois. `time`
compte le temps passé dans les tours de modèle et les appels d'outils, pas
l'attente d'un humain. Une erreur passagère du service
(429, 5xx, coupure réseau) est réessayée par le moteur avant de compter comme
une tentative échouée.

### Le plan et le journal

À la compilation, chaque étape reçoit une adresse stable (`1.2.1[3].2`). Le
programme a une empreinte ; un run la porte et refuse de reprendre sous une
autre : il finit sur le plan où il a commencé.

### La preuve que tout a été joué

Avant d'écrire `run.done`, le moteur parcourt le plan (boucles dépliées) et
exige dans le journal, pour chaque étape, sa trace de fin : `task.done`,
`ask.done`, `workflow.done`, et un `ensure.passed` par `ensure` de workflow.
Il refuse aussi une étape finie avant celle qui la précède, ou une étape finie
qui n'est pas dans le plan. S'il manque quoi que ce soit, le run finit `failed`
avec la liste. `aether audit <programme> <journal>` refait ce contrôle à tout
moment et, pour un run en cours, liste ce qui reste à jouer.

Chaque changement d'état est une ligne JSON ajoutée au journal du run. Le suivi
en direct, l'historique, l'audit et la reprise lisent les mêmes lignes. Relancer
un run reparcourt le plan : ce qui est fait n'est pas rejoué, rien n'est écrit
deux fois. Une tentative coupée par l'arrêt du processus est notée
(`task.attempt_interrupted`) et rejouée en entier, sans compter comme un échec.
Une dernière ligne écrite à moitié est retirée à la reprise.

Aucun échec n'est muet : si rien n'a prévenu personne en chemin, le run prévient
en finissant ceux qui décident, ou à défaut ceux que nomme son `on fail`.

**Ce qu'un run a coûté** se lit dans son journal : `aether status` et
`GET /runs/{id}` donnent les tours de modèle, les tokens entrés et sortis, les
appels d'outils, les tentatives refusées et le temps occupé.

**Quand le programme change pendant qu'un run attend**, `aether migrate
<programme> <journal>` le fait passer sur la nouvelle version, à une condition :
ce qui a déjà été joué est toujours dans le programme, à la même place et écrit
de la même façon. Tout ce qui n'a pas encore été joué est libre de changer.
Sinon le run finit sur le programme avec lequel il a commencé.

**Reprendre un run.** Un run appartient à ce avec quoi il a été lancé : le
reprendre avec d'autres entrées ou un autre rôle est refusé. Lire ou répondre à
un run qui n'existe pas ne le crée pas.

## 12. Le serveur

```
aether serve mon-programme/ --port 7700 --runs runs/

GET  /workflows                 ce que le programme sait lancer
POST /runs                      {workflow, inputs, context, as}   → {id}
GET  /runs/{id}?as=role         l'état, chaque étape, les questions ouvertes
GET  /runs/{id}/events?as=role  le suivi en direct (server-sent events)
POST /runs/{id}/answers         {ask, answer, value, as}
```

Les runs sont les journaux du dossier `--runs`. Au démarrage, le serveur
reprend ceux qui étaient en cours. Un lancement invalide (workflow, entrée ou
contexte inconnu, mauvais type, rôle sans droit) est refusé tout de suite, avant
qu'un run n'existe. Si `AETHER_TOKEN` est défini, chaque appel doit le porter. Le rôle
(`as`) est celui que l'application appelante annonce : c'est elle qui connaît
ses utilisateurs.

## 13. Les outils autour du langage

| Commande | Ce qu'elle fait |
|---|---|
| `aether check` | les refus du compilateur, avec la ligne et, pour un nom mal écrit, le nom le plus proche |
| `aether test` | joue les tests du programme |
| `aether fmt [--check yes]` | une seule mise en page ; ne déplace que le début des lignes |
| `aether doctor` | les clés que la machine doit avoir, et celles qui manquent |
| `aether plan`, `status`, `audit` | le plan, l'état d'un run, la preuve que tout a été joué |
| `aether migrate` | fait passer un run en attente sur un programme modifié |
| `aether run`, `serve` | de vrais agents ; refusent de démarrer s'il manque une clé |

Les clés ne sont jamais dans le programme : il ne nomme que les variables qui
les portent. Elles viennent, par ordre d'autorité :

1. d'un fichier nommé par `--env-file` ;
2. de l'environnement de la machine ;
3. du fichier `.env` posé à côté du programme (lignes `NOM=valeur`), chargé
   tout seul et à ne pas versionner.

`aether doctor` dit pour chaque clé d'où elle vient, ou qu'elle manque.

`editors/vscode/` colore les fichiers `.aether`.

## 14. Ce que cette version ne fait pas encore

- **Parallélisme** : seules les boucles `for … parallel` tournent côte à côte.
- **Coût en argent** : le journal compte des tokens, pas des euros.
- **`migrate`** refuse dès qu'une étape déjà jouée a bougé ou a été réécrite.
- **Idempotence des outils.** Une tentative interrompue en plein appel est
  rejouée ; il faudra une clé d'idempotence pour les outils qui écrivent.
- **Ce que la tâche peut lire** est envoyé en entier au modèle, sans tri.
- **Serveur.** Pas de TLS (à placer derrière un proxy), écoute sur
  `127.0.0.1`, pas de liste des runs.
- **Typage statique des expressions.** Les noms sont résolus à la compilation,
  les types des valeurs vérifiés à l'exécution.
