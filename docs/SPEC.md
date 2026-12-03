---
up:
related:
created: 2026-12-01
tags:
  - area
---
# HoneyPot — Spécification

> Version 0.4 — 2026-12-01. Fin d'étape et gestion des échecs, ordonnanceur sans interblocage, config figée au lancement, lancement direct dans un dépôt, contradictions corrigées, périmètre V1 / V1.1 / V1.2, nouvelles idées (schéma JSON, rapport d'exécution, dépendances, lancement programmé…).

## 1. Vision

HoneyPot est une application de bureau qui fait le **chef d'orchestre d'agents LLM de codage**. L'utilisateur ne supervise pas des agents un par un : il supervise des **tâches**, sur un kanban, et n'intervient qu'aux moments clés (valider un plan, répondre à une question, relire un résultat).

Les outils existants (T3 Code, Orca…) adaptent les anciens flux de travail sans les repenser, et imposent souvent les worktrees et une vision silotée sur un répertoire ou un repo git. 
HoneyPot :
- repense le flux autour d'**orchestrations** (spec → validation → dev → review → PR) définies par l'utilisateur ;
- laisse le choix **worktree ou branche courante** à chaque exécution ;
- fait abstraction du fournisseur de LLM, en utilisant les **abonnements existants** de l'utilisateur via leurs CLI officielles.



HoneyPot met les tâches comme élément principal de travail et de suivi, pas les agents ou les repo git.

&nbsp;

**Public** : d'abord l'auteur, mais publié en open source sur GitHub dès le départ (installation simple, doc, config propre).

**Licence** : MIT OR Apache-2.0 (double licence standard Rust).

## 2. Glossaire

| Terme | Définition |
|---|---|
| **Harnais** | Programme CLI qui fait tourner un LLM et lui donne des outils : Claude Code, Codex, Antigravity, OpenCode, Pi… |
| **Agent** | Comportement réutilisable : harnais + modèle + consignes + skills + politique de permissions. |
| **Orchestration** | Flux de travail en étapes (fichier YAML), le plus souvent des agents. |
| **Tâche** | Fiche de travail d'un projet. Seul objet visible sur le kanban. |
| **Exécution** | Lancement d'une orchestration sur une tâche. Une tâche peut avoir plusieurs exécutions (ex. un essai raté, puis un second). Remplace la notion de "job". |
| **Chat** | Conversation libre avec un agent, dans un projet, hors orchestration. |
| **Dossier racine** | Dossier configurable qui contient toute la configuration HoneyPot (agents, orchestrations, projets). |
| **Dossier maison** | Dossier d'un projet, dans le dossier racine (config, prompt, skills, scratchpad). Chaque agent tourne dans un répertoire de session isolé adossé à ce dossier, sauf l'agent du chat libre, qui démarre dans le dossier maison lui-même. |
| **Scratchpad** | Brouillon libre partagé entre agents (par exécution ou par projet). |
| **Mémoire** | **[Plus tard]** Faits validés par l'humain, donnés à chaque agent du projet. |
| **Boîte de réception** | Tout ce qui attend une action humaine (questions, validations, faits de mémoire proposés…). |
| **Concierge** | **[Plus tard]** Petit agent unique qui voit toutes les tâches de tous les projets : il fait le point, signale les tâches coincées et prépare les décisions de l'humain (§17). |

## 3. Architecture

```
┌──────────────────────┐      ┌──────────────────────┐
│ Appli de bureau      │      │ Webapp mobile         │
│ (Rust + GPUI, riche) │      │ (vue allégée, LAN)    │
└──────────┬───────────┘      └──────────┬────────────┘
           │   API locale (HTTP + WebSocket)│
           └──────────────┬────────────────┘
                ┌─────────▼─────────┐
                │ Service HoneyPot  │  ← tourne en fond (icône zone de notif)
                │ (Rust)            │
                │ - moteur d'orchestration
                │ - connecteurs harnais
                │ - serveur MCP interne
                │ - fichiers JSONL (état vivant)
                └─────────┬─────────┘
                          │ lance / pilote
        ┌─────────────────┼──────────────────┐
     claude CLI       codex (ACP)         agy (Antigravity)  …
```

- **Service central** en Rust, processus séparé. Les tâches continuent quand on ferme l'appli de bureau. L'appli de bureau et la webapp ne sont que des clients.
- **Appli de bureau** : native, fluide, empreinte CPU/mémoire minimale. **Pas de webview** (Tauri/Electron exclus).
  - Choix : **GPUI** (framework UI de Zed) + **gpui-component** (≈75 composants : markdown, coloration Tree-sitter, éditeur de code, listes virtualisées, dock à onglets).
  - **Risque principal** : GPUI est pré-1.0, la version crates.io est figée depuis fin 2025, la doc est mince. Les agents de codage risquent de générer du code pour une mauvaise version.
  - **Mitigation** :
    - épingler une seule révision Git de GPUI, ne jamais mélanger les lignes ;
    - garder la couche UI fine au-dessus d'un cœur indépendant de l'UI ;
    - **prototype jetable d'abord** (2–3 jours, sous Windows) : **journal d'agent qui défile en direct** (des milliers de lignes qui arrivent en continu : c'est l'écran le plus regardé) + vue diff en lecture seule + kanban simple. Critères **Go / No-Go** mesurés : sélection et copier-coller de texte, scroll/redimensionnement fluides, icône zone de notification (systray) indépendante de la fenêtre, temps de compilation incrémentale et capacité d'un agent LLM à coder en GPUI sans boucler sur des erreurs, consommation RAM sur 50 cartes + un diff de 1 000 lignes. Si l'essai échoue, on rediscute du framework (hors webview).
  - À construire soi-même sur GPUI : glisser-déposer du kanban, vue diff en lecture seule (V1) puis commentaires inline sur les lignes, et plus tard l'éditeur graphique d'orchestrations.
- **Webapp mobile** : interface web séparée, simple, servie par le service. Accès sur le réseau local uniquement.
- **Plateformes** : Windows en priorité (la majorité du public), mais cross-platform (macOS, Linux).
- **Stockage** :
  - **Configuration** (agents, orchestrations, skills, mémoire, scratchpad de projet) → fichiers texte dans le **dossier racine**, versionnables avec git.
  - **État vivant** (tâches, exécutions, journaux des agents, artefacts) → **fichiers** (journal JSONL + snapshots, voir ci-dessous) dans le dossier de données de l'application (ex. `%LOCALAPPDATA%\HoneyPot`), **jamais** dans le dossier racine (risque de corruption si la racine est dans OneDrive).
  - **Pas de base de données** dans le MVP : un seul processus écrit (le service), et le journal d'événements est naturellement un fichier où l'on ajoute des lignes.

> Légende : **[MVP]** = dans la V1 ; **[V1.1]** / **[V1.2]** = versions suivantes déjà planifiées ; **[Plus tard]** = après (voir §15).

### Journal d'événements **[MVP]**
Le cœur du service est un **journal d'événements append-only** (on ajoute, on ne modifie jamais) : message d'agent, appel d'outil, demande et réponse de permission, changement d'état d'étape, validation humaine, point de sauvegarde… L'état visible (kanban, statut des exécutions) est **recalculé à partir du journal** (event sourcing).

Ce que ça apporte :
- reprise après plantage (on relit le journal) ;
- synchronisation des clients (bureau, mobile) : ils s'abonnent au flux d'événements ;
- "rembobinage" : revoir ce qu'a fait un agent à un instant donné ;
- base des statistiques (§14).

#### Deux niveaux de journal
- **Journal global, minimaliste** : uniquement ce qui ne dépend d'aucun projet — projets ajoutés / retirés, appareils mobiles appairés / révoqués, événements de quota par harnais / compte (quota épuisé, quota revenu).
- **Journal par projet** : tout le reste — tâches, chats, et un fichier par exécution.

Un projet peut ainsi être archivé, déplacé ou supprimé en bloc, et un journal de projet ne grossit qu'avec l'activité de ce projet.

#### Stockage sur fichiers
```
<données de l'appli>/
  global/events.jsonl                       ← journal global minimaliste
  projects/<projet>/
    events.jsonl                            ← tâches, chats (création, modification, statut)
    executions/<id>/events.jsonl            ← journal d'une exécution
    executions/<id>/artifacts/              ← artefacts de l'exécution
    chats/<id>/events.jsonl                 ← journal d'un chat libre
    snapshots/                              ← photos régulières de l'état du projet
  global/snapshots/
```
- **Format JSONL** : une ligne = un événement JSON (horodatage, type, données).
- **Un seul écrivain** : le service central. Les clients (bureau, mobile) ne lisent que via l'API.
- **Durabilité vs streaming** : on distingue deux flux :
  - **Événements durables** (changement d'état, message complet en fin de tour, appel d'outil, permission, verdict, artefact) → écrits dans le JSONL et forcés sur disque (`fsync`). Au redémarrage, une dernière ligne coupée par un plantage est ignorée.
  - **Deltas de streaming** (tokens/chunks en cours de frappe) → éphémères, diffusés sur WebSocket aux clients connectés mais jamais `fsync` individuellement (évite de saturer les IOPS sous Windows NTFS et de gonfler le JSONL).
- **Atomicité** : règle de conception → un événement = une ligne dans un seul fichier, qui est l'unique source de vérité. Pas de mise à jour qui touche plusieurs fichiers à la fois.
- **Version de format** : chaque événement porte un numéro de version de schéma (`v`). Au chargement, les anciens formats sont convertis à la volée. Ainsi, une mise à jour de HoneyPot relit toujours les anciens journaux.
- **Config figée au lancement** : au démarrage d'une exécution, l'orchestration *résolue* (sous-orchestrations dépliées, surcharges appliquées, définitions d'agents, politique de permissions) est copiée dans le premier événement du journal de l'exécution. Modifier un YAML pendant qu'une exécution tourne n'a aucun effet sur elle, et le rembobinage reste exact.
- **État calculé en mémoire** : au démarrage, le service charge le dernier snapshot puis rejoue les événements postérieurs.
- **Couche "stockage" abstraite** dans le code : si les statistiques ou la recherche deviennent lourdes, un index (ex. SQLite) pourra être ajouté derrière cette couche **[Plus tard]**, sans changer le reste. Les fichiers JSONL restent la source de vérité.

### Ordonnanceur **[MVP]**
Un "guichet" limite le nombre d'agents actifs en même temps, sur **deux niveaux** :
- **Ordonnanceur global, minimaliste** : il protège ce qui est partagé entre tous les projets, c'est-à-dire les quotas d'abonnement et la machine.
  - limite **par harnais / compte** (ex. 4 agents Claude, 3 Codex, 2 Antigravity) ;
  - limite **totale** d'agents (RAM / CPU) ;
  - répartition équitable entre les projets qui attendent (chacun son tour).
- **Ordonnanceur par projet** : il gère la file d'attente du projet.
  - limite d'agents propre au projet (ex. 3 max pour ce projet) ;
  - priorité réglable par tâche ;
  - garde-fou build/test en branche courante (§8).
- Un agent ne démarre que quand **les deux niveaux** donnent leur accord : le projet choisit quelle étape passe en premier, le global dit si une place est libre.
- **Pas d'interblocage** : une place n'est occupée que par un agent qui *travaille*. Un agent qui attend (superviseur dans `wait_agent`, agent dans `ask_human` ou une demande de permission) **rend sa place**, et la reprend en priorité quand l'attente se termine. Sans cette règle, des superviseurs qui attendent leurs sous-agents pourraient occuper toutes les places : les sous-agents ne démarreraient jamais et tout resterait bloqué.
- **Longue attente humaine** : au-delà d'un délai configurable (ex. 15 min), le processus de l'agent qui attend est arrêté pour libérer la RAM. Il est relancé avec la reprise de session du harnais quand l'humain répond.
- Les étapes en trop attendent leur tour (état visible : "en file d'attente", avec la raison : limite du projet ou quota global) ;
- l'ordonnanceur est aussi le levier principal de consommation RAM : chaque processus d'agent pèse ~150–400 Mo (ordre de grandeur), bien plus que l'interface.

## 4. Dossier racine et projets

Le chemin du dossier racine est configurable.

```
<racine HoneyPot>/
  agents/            ← définitions d'agents communes (YAML)
  orchestrations/    ← orchestrations communes (YAML)
  skills/            ← skills communs (format standard : dossier + SKILL.md)
  projets/
    mon-projet/      ← dossier maison du projet
      projet.yaml    ← nom, dépôts du projet, réglages
      AGENTS.md      ← prompt système du projet
      skills/
      agents/        ← redéfinitions locales (remplacent la version commune de même nom)
      orchestrations/
      memoire/       ← un fichier markdown par fait validé [Plus tard]
      scratchpad/    ← scratchpad durable du projet
```

- Un **projet** = un dossier maison + une liste d'un ou plusieurs répertoires / dépôts git (GitHub et Azure DevOps supportés).
- **Répertoire de session isolé** (comportement uniforme mono- et multi-dépôts) : chaque agent démarre dans un **répertoire de session éphémère** créé par HoneyPot dans le dossier de données de l'application (`%LOCALAPPDATA%`), avec accès aux dépôts (ou worktrees) du projet via les options « répertoires additionnels » des harnais (et leurs chemins injectés dans le contexte).
- **Lancement direct dans un dépôt** : une étape `agent` (option `workdir: <dépôt>`) ou un superviseur (paramètre `repo` de `spawn_agent`) peut lancer un agent **directement dans un dépôt ou son worktree**. Les harnais sont optimisés pour démarrer dans le dépôt : ils y lisent son `CLAUDE.md` / `AGENTS.md`, ses chemins relatifs et ses réglages propres. Dans ce cas, la config HoneyPot (prompt, skills, MCP, permissions) passe uniquement par les options de la CLI, sans écrire de fichier dans le dépôt (faisabilité à vérifier par harnais, surtout pour les skills).
- **Ordre de fusion des prompts** : prompt du projet (`AGENTS.md` du dossier maison) + instructions de l'agent, puis le `AGENTS.md` / `CLAUDE.md` propre au dépôt, que le harnais lit lui-même s'il le trouve.
- **Préparation d'un worktree** : `projet.yaml` déclare une commande `setup` par dépôt (ex. copier le `.env`, `npm install`), lancée à la création de chaque worktree. Sans elle, un worktree neuf est souvent inutilisable.
- Les agents de dev **ne modifient pas** le dossier maison, sauf via les outils MCP (scratchpad, propositions de mémoire). Seul l'agent du chat libre démarre dans le dossier maison (voir §9).
- Un agent ou une orchestration défini dans le projet **remplace** celui du même nom au niveau racine.

### Édition depuis l'interface
L'interface permet de créer, modifier et supprimer les projets (`projet.yaml`, `AGENTS.md`), les agents et les orchestrations, sans ouvrir les fichiers. **Les fichiers YAML restent la source de vérité** : l'interface écrit dans ces mêmes fichiers, et une modification faite à la main reste possible à tout moment.
- Chaque écriture est **validée avant de remplacer le fichier** (écriture atomique) : un contenu invalide est refusé, avec les erreurs et leur position (ligne, colonne).
- **Pas d'écrasement silencieux** : si le fichier a changé depuis sa lecture (édition à la main, autre fenêtre), l'écriture est refusée et l'interface propose de recharger.
- Les commentaires sont conservés autant que possible (les clés non modifiées gardent leur texte ; l'éditeur d'orchestration travaille sur le texte brut).
- Supprimer un agent ou une orchestration encore utilisé demande une confirmation, avec la liste de ce qui l'utilise. Supprimer un projet ne touche **jamais** à ses dépôts ; effacer aussi son dossier maison est un choix explicite.

### Prompt système et skills
HoneyPot **traduit** : on écrit une seule fois (`AGENTS.md` + skills au format `SKILL.md`), et au lancement HoneyPot génère le prompt et les skills là où chaque harnais les attend (ex. `CLAUDE.md` / `.claude/skills` pour Claude, `AGENTS.md` pour Codex…) **dans le répertoire de session de l'agent** (par copie ou via les flags CLI dédiés — pas de symlinks Windows, aucune écriture dans le dossier maison partagé ni dans les dépôts git). Ainsi, plusieurs agents aux skills différents peuvent tourner en parallèle sur le même projet sans collision.

Mise en œuvre pour Claude Code : seuls les skills listés par l'agent sont **copiés** (dossier complet) dans `<dossier de données>/sessions/<exécution>/<agent>/.claude/skills/<nom>/`, et ce répertoire de session est passé avec `--add-dir` (Claude Code charge les skills du `.claude/skills/` de chaque dossier ajouté, voir <https://code.claude.com/docs/en/skills>). Le répertoire de session est supprimé à la fin de la session. Un skill du projet remplace celui du même nom au niveau racine.

## 5. Agents

Un agent est défini en YAML :

```yaml
# agents/dev.yaml
name: dev
harness: claude          # claude | codex | antigravity | opencode | pi
model: sonnet
effort: medium           # si le harnais le permet
instructions: |
  Tu es un développeur. Tu implémentes la partie du plan qui t'est confiée…
skills: [tdd, conventions-projet]   # dossiers skills/<nom>/SKILL.md (racine ou projet)
permissions:
  edit_files: workspace  # libre dans l'espace de travail
  run_commands: ask      # allow | ask | deny, ou liste de motifs autorisés
  network: ask
  delete_files: ask
  git_push: deny
tools:                   # outils intégrés disponibles (disponibilité, pas autorisation)
  allow: [Read, Edit, Write, Glob, Grep, Bash, Skill]   # absent = tous les outils du harnais
  deny: [WebFetch]       # retirés du contexte de l'agent
mcp_servers:             # serveurs MCP en plus (celui de HoneyPot est toujours branché)
  - name: github
    type: http           # stdio (défaut) | http | sse
    url: https://api.githubcopilot.com/mcp/
    headers: { X-Client: honeypot }   # en-têtes HTTP (optionnel)
  - name: fichiers
    command: npx         # stdio : command, args, env
    args: [-y, "@modelcontextprotocol/server-filesystem", "."]
    env: { LOG_LEVEL: warn }
fallback: dev-codex      # agent remplaçant si quota épuisé (optionnel)
user_settings: true      # charge les réglages personnels de l'utilisateur pour le harnais (défaut true)
```

- **Politique par défaut** : modification libre des fichiers de l'espace de travail ; demande pour le reste (réseau, suppression, push git).
- **Surcharges** : un seul ordre de priorité, le plus à droite gagne → `définition de l'agent` < `règles du projet` (dans `projet.yaml`, dont les permissions apprises « dans ce projet ») < `orchestration enfant` < `orchestration parente`. Une orchestration peut changer le harnais, le modèle, la politique de permissions et les outils (`tools`) d'un agent pour une étape ; pour `tools`, chaque champ défini (`allow`, `deny`) remplace celui du niveau inférieur. `skills` et `mcp_servers` font partie de la définition de l'agent et ne se surchargent pas (utiliser un autre agent). Rien n'est redéfini au lancement d'une tâche.
- **`tools`** : décide quels outils intégrés **existent** pour l'agent, pas lesquels sont **autorisés** (c'est le rôle de `permissions`). Claude Code : `allow` → `--tools` (n'affecte pas les outils MCP ; liste vide = aucun outil intégré), `deny` → `--disallowedTools`. Jamais `--allowedTools`, qui pré-autoriserait. Les outils du MCP HoneyPot (`mcp__honeypot__*`) ne peuvent pas être retirés : `honeypot validate` refuse un `deny` qui les masquerait. Avec des `skills` et une liste `allow`, ajouter `Skill` (avertissement sinon).
- **`mcp_servers`** : `name` (unique, `honeypot` est réservé), `type` (`stdio` par défaut, `http`, `sse`), puis `command`/`args`/`env` (stdio) ou `url`/`headers` (http, sse). Ils s'ajoutent au serveur HoneyPot ; leurs outils ne sont **pas** pré-autorisés : chaque appel passe par la politique de permissions (outil inconnu = demande).
- **`skills`** : noms de dossiers `skills/<nom>/` contenant un `SKILL.md`, cherchés dans le projet puis à la racine ; un nom inconnu est une erreur de `honeypot validate`. Voir §4 pour l'installation.
- **`user_settings`** (défaut `true`) : `true` = le harnais se comporte comme lorsque l'utilisateur le lance à la main (réglages personnels chargés) ; `false` = ils sont écartés et seuls ceux du dépôt s'appliquent (Claude Code : `--setting-sources project,local`). Sans effet pour les harnais qui n'ont pas d'équivalent ; propre à l'agent, une orchestration ne le surcharge pas.
- Les demandes de permission non couvertes par la politique remontent dans la **boîte de réception**.

### Permissions qui apprennent **[MVP, version simple]**
Une demande de permission propose trois réponses positives :
- **Oui, une fois** ;
- **Toujours dans ce projet** → la règle est ajoutée à la politique du projet ;
- **Toujours pour cet agent** → la règle est ajoutée à la définition de l'agent.

La boîte de réception se vide avec le temps. Les règles apprises sont écrites dans les fichiers YAML du dossier racine (`learned_permissions` de `projet.yaml` ou de l'agent), visibles et révocables depuis l'interface ou à la main.

### Ce que les permissions protègent (et ce qu'elles ne protègent pas)
- Les permissions sont un **garde-fou contre les erreurs** d'un agent de bonne foi. Ce n'est **pas un bac à sable** : une règle `git_push: deny` se contourne (un script qui pousse, un alias git…). La vraie protection du push, c'est qu'il passe par l'action déterministe du moteur.
- **Injection de prompt** : un ticket, une page web ou un fichier peut contenir du texte qui donne des ordres à l'agent. Les tâches créées depuis un contenu externe (ticket public…) sont marquées « contenu externe » : leur premier lancement demande une validation humaine, et aucune permission n'est assouplie automatiquement pour elles.
- Un vrai bac à sable (conteneur, compte système limité) est une option **[Plus tard]**.

## 6. Connecteurs de harnais

Principe : **aucun risque avec les conditions d'utilisation des fournisseurs**. HoneyPot pilote les CLI officielles, sur lesquelles l'utilisateur s'est connecté lui-même avec son abonnement. HoneyPot ne stocke ni ne manipule jamais d'identifiants.

Modèle interne : HoneyPot parle un format interne inspiré de **ACP** (Agent Client Protocol : nouvelle session, envoi de message, demande de permission, reprise, injection de serveurs MCP). Chaque harnais a un connecteur qui traduit.

| Harnais | Connecteur | Message en cours de route | Demande de permission | Reprise |
|---|---|---|---|---|
| **Claude Code** | **Connecteur maison** qui pilote le binaire officiel `claude` non modifié (`-p --input-format stream-json --output-format stream-json`, `--permission-prompt-tool` vers le MCP HoneyPot, `--mcp-config`). **Pas d'adaptateur ACP tiers** (conditions d'Anthropic). | Oui | Oui | `--resume` |
| **Codex** | **ACP via `codex-acp`** en V1 : premier connecteur ACP, modèle pour OpenCode et Pi. Repli possible sur `codex app-server` (JSON-RPC bidirectionnel) si ACP manque d'une fonction. | Oui | Oui | Oui (threads) |
| **Antigravity** (`agy`) **[V1.1]** | stream-json ou `agy acp` | Oui | **Non en mode sans écran** → la politique de l'agent est traduite en **liste fixe d'autorisations** ; le reste est refusé et l'agent le signale via le MCP HoneyPot. Piste ACP à vérifier pendant le dev. | `--conversation <id>` |
| OpenCode (plus tard) | ACP natif ou `opencode serve` | Oui | Oui | Oui |
| Pi (plus tard) | `pi --mode rpc` ou `pi-acp` | Oui | Non (Pi ne demande pas) | Oui |

Gemini CLI n'est pas visé : il ne sert plus les abonnés grand public depuis juin 2026 (remplacé par Antigravity).

### Options d'agent par harnais
Le YAML d'un agent reste neutre ; chaque connecteur traduit ce que son harnais sait faire et ignore le reste. `honeypot validate` émet un **avertissement** pour chaque option ignorée par le harnais de l'agent.

| Option | Claude Code | Codex | Antigravity | OpenCode | Pi |
|---|---|---|---|---|---|
| `mcp_servers` | Oui (`--mcp-config`) | Oui (`mcpServers` ACP) | Non (pas de connecteur ; fichiers `mcp_config.json` seulement) | Non (pas de connecteur ; ACP le permet) | Non (pas de connecteur ; `mcp.json` seulement) |
| `skills` | Oui (copie + `--add-dir`) | Non (lus seulement dans le dépôt et le dossier personnel) | Non (pas de connecteur) | Non (pas de connecteur) | Non (pas de connecteur ; `--skill` existe) |
| `tools.allow` | Oui (`--tools`) | Non (pas de liste d'outils) | Non | Non | Non (pas de connecteur ; `--tools` existe) |
| `tools.deny` | Oui (`--disallowedTools`) | En partie : `WebSearch`, `Bash`/`shell`, `view_image` (options `-c`) | Non | Non | Non (pas de connecteur ; `--exclude-tools` existe) |
| `user_settings: false` | Oui (`--setting-sources project,local`) | Non (déplacer `CODEX_HOME` perdrait la connexion) | Non | Non | Non |

Le faux harnais accepte tout (il enregistre la demande de session pour les tests).

### Faux harnais **[MVP]**
Un harnais `fake` qui rejoue des conversations scriptées ou enregistrées (messages, appels d'outils, demandes de permission, verdicts, erreurs de quota, plantages).

Usage :
- tester le moteur (boucles, sous-orchestrations, ordonnanceur, reprise) **sans consommer de quota** et sans attendre un vrai LLM ;
- tests automatisés du projet : les agents qui codent HoneyPot ont un moyen fiable de vérifier leur travail ;
- démos et captures d'écran.

Les sessions réelles peuvent être enregistrées depuis le journal d'événements pour devenir des scénarios de test : bouton **« Transformer en test »** dans la vue d'une exécution (idéal pour reproduire un bug du moteur).

**Mode chat** : tout agent en cours (dans une exécution ou dans un chat libre) peut être ouvert en vue chat : suivre son travail en direct, lui répondre, lui donner une instruction en cours de route.

- **Ouvrir** : dans le cockpit, la section « Conversations » liste les agents de l'exécution (un point vert tant que la session tourne). « Ouvrir la discussion » affiche sa conversation dans un onglet « Discussion · agent » : messages de l'agent, actions (lecture, écriture, commande, web, autres outils), demandes de permission avec « Autoriser » / « Refuser » sur place, erreurs. La barre de message s'adresse à cet agent.
- **La conversation se lit dans le journal** : messages humains, messages et appels d'outils de l'agent, fins de tour, erreurs. Elle reste lisible après la fin de l'agent ; on ne peut plus lui écrire (refus `agent_not_running`).
- **Message en plein tour**, selon le harnais :
  - Claude Code (flux JSON) : le message part **tout de suite**, l'agent le lit pendant son tour ;
  - harnais ACP (Codex…) : un tour ne reçoit rien de nouveau ; le message **attend la fin du tour** puis lance le tour suivant. L'interface le signale avant l'envoi et affiche « attend la fin du tour » sur la bulle jusqu'à sa remise.
- **Images** : coller une capture (presse-papiers) ou choisir des fichiers. png, jpeg, gif ou webp ; **4 images au plus par message, 5 Mo au plus par image**. Elles sont gardées dans le dossier de données à côté du journal, jamais dans le dossier racine. Un harnais qui ne lit pas les images refuse le message (l'interface prévient avant l'envoi).
- **Limites** : un message vide est refusé ; les messages refusés ne sont pas journalisés.

**À vérifier** : une source secondaire indique que l'usage de Claude en mode sans écran puiserait dans un quota mensuel séparé ("Agent SDK credit") depuis mi-2026. À vérifier **dès le jalon 1** : si c'est vrai, la promesse « j'utilise mon abonnement » est fragilisée pour Claude.

## 7. Orchestrations

Fichiers YAML.
- **[MVP]** Bouton **« Ouvrir dans mon éditeur »**, rechargement automatique à l'enregistrement, erreurs de validation claires dans l'appli.
- **Schéma JSON** publié avec HoneyPot pour les YAML (agents, orchestrations, `projet.yaml`) : VS Code et les autres éditeurs donnent l'autocomplétion et signalent les erreurs, sans rien coder dans HoneyPot.
- Commande **`honeypot validate`** : vérifie le schéma, l'absence de récursion, les `goto` valides, et que chaque artefact attendu est produit par une étape précédente.
- **[Plus tard]** Fenêtre d'édition YAML intégrée, puis **éditeur graphique** (boîtes et flèches) produisant le même YAML.

Modèle "mixte" : le YAML fixe les grandes phases et les garde-fous (qui ne peuvent pas être sautés) ; à l'intérieur d'une phase supervisée, un agent superviseur décide librement comment découper le travail.

### Les 6 types d'étapes
1. **agent** — un agent fait un travail et produit un résultat (ex. `plan.md`).
2. **human_gate** — validation humaine : l'exécution s'arrête jusqu'à valider / refuser / commenter. Attributs :
   - `kind` : `review` (relecture d'un résultat → colonne `À reviewer`) ou `question` (décision → colonne `Attend une réponse de toi`, valeur par défaut) ;
   - `on_reject` : `abort` par défaut, ou `goto: <step_id>`. En cas de refus ou de commentaire avec `goto`, le moteur génère automatiquement un artefact `human_feedback.md` injecté à l'étape ciblée. Un `goto` ne vise qu'une étape de la même orchestration (pas de saut vers le parent ni vers un enfant) ;
   - `rollback` (avec `goto`) : `false` par défaut → l'étape ciblée repart **du code actuel** ; `true` → le code revient d'abord au point de sauvegarde pris avant l'étape ciblée.
3. **supervised** — un agent superviseur lance les sous-agents de son choix (via le MCP), dans une limite fixée (ex. 4 agents max, liste d'agents autorisés). Il peut lancer un sous-agent directement dans un dépôt ciblé (paramètre `repo` de `spawn_agent`). L'étape se termine quand le superviseur appelle `complete_step`.
4. **loop** — répète un sous-ensemble d'étapes jusqu'à une condition de sortie.
5. **action** — étape sans LLM : `git_push`, `create_pr`, `run_command` (lancer les tests…), `run_checks` (lancer les `checks` déclarés dans `projet.yaml`, un à la fois par dépôt, tous exécutés même si l'un échoue ; `repo:` et `checks: [nom, …]` optionnels, rapport texte dans `output:`), `notify`, `wait_ci` (attendre le résultat de la CI d'une PR **[Plus tard]**)… Le push git reste ainsi une action déterministe du moteur pendant que les agents gardent `git_push: deny`.
6. **orchestration** — exécute une autre orchestration comme une seule étape (sous-orchestration réutilisable, comme une fonction).

### Fin d'une étape et échecs **[MVP]**
- **Fin normale** :
  - étape `agent` → l'agent termine son tour **et** tous les artefacts déclarés en `output` existent ;
  - étape `supervised` → le superviseur appelle l'outil MCP `complete_step`. Le moteur refuse tant qu'un sous-agent tourne encore ;
  - étape `action` → la commande se termine sans erreur.
- **Écriture d'un artefact** : l'agent appelle l'outil MCP `write_artifact` (nom + contenu, ou chemin d'un fichier). Le moteur range le fichier dans le dossier de l'exécution et vérifie son schéma s'il en a un.
- **Échec** : l'étape échoue si l'agent plante, s'arrête sans produire un artefact déclaré, produit un artefact invalide, ou si une action échoue (ex. `create_pr`).
- **Attribut `on_error`** sur chaque étape :
  - `ask_human` (par défaut) → la tâche passe dans `Attend une réponse de toi`, avec « Réessayer », « Ignorer l'étape » ou « Abandonner » ;
  - `retry: N` → relance l'étape depuis son point de sauvegarde, au plus N fois, puis `ask_human` ;
  - `goto: <step_id>`.

### Artefacts **[MVP]**
Le résultat d'une étape est un ou plusieurs **artefacts** : des fichiers nommés (ex. `plan.md`, `review.findings.json`, `diff.patch`), rangés dans un dossier propre à l'exécution (dans le dossier de données de l'application), et visibles dans l'interface.
- Une étape déclare ses artefacts produits (`output`) et attendus (`input`).
- L'étape suivante reçoit le **chemin** des artefacts, pas leur contenu (pas de limite de taille de prompt, l'agent lit ce dont il a besoin).
- Un artefact peut être structuré (JSON avec schéma), ex. les verdicts et listes de points de review.
- Les artefacts font partie du contrat d'entrées/sorties des sous-orchestrations.
- **Artefacts virtuels fournis par le moteur** : `task.md` (énoncé de la tâche), `execution.diff` (diff courant calculé à la volée depuis le premier point de sauvegarde git de l'exécution), et `human_feedback.md` (dernier retour humain sur un `human_gate`). Utilisables directement dans `input` ou `show`.

### Rapport d'exécution **[MVP]**
Avant chaque `human_gate` de type `review` et à la fin de l'exécution (réussie ou non), un petit agent `rapporteur` (modèle léger, désactivable) produit l'artefact **`summary.md`** : ce qui a été fait, les choix faits, les points à vérifier, et l'état de chaque critère de réussite de la tâche.
- Il s'affiche au-dessus du diff pendant la relecture humaine.
- `create_pr` l'utilise pour la description de la PR.
- C'est la vue principale sur mobile, où un gros diff est illisible.

### Sous-orchestrations
Le moteur est **récursif dès la V1** : une orchestration peut en appeler une autre.

Règles :
1. **Contrat d'entrées / sorties** : une orchestration déclare ce qu'elle attend (`inputs`) et ce qu'elle rend (`outputs`). Seul ce contrat passe entre parent et enfant.
2. **Pas de récursion** : au chargement, HoneyPot refuse une orchestration qui s'appelle elle-même (directement ou par un détour). Profondeur maximale configurable (3 par défaut).
3. **Même contexte d'exécution** : l'enfant partage l'espace de travail du parent (worktree ou branche courante, dépôts cochés) et le scratchpad de l'exécution.
4. **Validations humaines** : une étape `human_gate` de l'enfant arrive dans la boîte de réception comme les autres. Le kanban montre **une seule tâche** ; le détail des niveaux est visible en ouvrant l'exécution.
5. **Surcharges** : le parent peut surcharger le harnais, le modèle et la politique de permissions des agents de l'enfant, par nom d'agent. Ordre de priorité (le même qu'au §5) : `agent` < `règles du projet` < `orchestration enfant` < `orchestration parente`.
6. **Limites cumulées** : les limites d'agents (`max_agents`) et de tours (`max_iterations`) de l'enfant s'appliquent dans sa propre portée ; la consommation de jetons remonte dans celle de l'exécution parente.

```yaml
# orchestrations/review-adverse.yaml
name: review-adverse
inputs: [plan]
outputs: [verdict, findings]
steps:
  - id: boucle
    type: loop
    max_iterations: 3
    exit: any
    until:
      - verdict: { from: relecteur, equals: approved }
    steps:
      - id: relecteur
        type: agent
        agent: relecteur
        input: [plan, execution.diff]
        output: findings
      - id: correctif
        type: supervised
        supervisor: superviseur
        allowed_agents: [dev]
        input: findings
```

### Orchestration `surveiller-ci` **[Plus tard]**
Pas de mécanisme spécial : c'est une orchestration réutilisable faite des briques existantes.

```yaml
# orchestrations/surveiller-ci.yaml
name: surveiller-ci
inputs: [pr]
outputs: [ci_status]
steps:
  - id: boucle-ci
    type: loop
    max_iterations: 3
    exit: any
    until:
      - artifact: { name: ci_logs, field: status, equals: success }
    steps:
      - id: attente-ci
        type: action
        action: wait_ci          # attend la fin de la CI, produit ci_logs (statut + journaux)
        output: ci_logs
      - id: correctif-ci
        type: agent
        agent: dev
        input: ci_logs           # corrige ce qui a cassé
      - id: push
        type: action
        action: git_push         # push déterministe par le moteur
```

La tâche ne passe à `Terminé` que quand la CI est verte (si l'orchestration parente utilise `surveiller-ci`).

### Conditions de sortie d'une boucle
- **verdict** : un agent appelle l'outil MCP `submit_verdict` (`approved` / `changes_requested` + liste de points) ;
- **command** : une commande réussit (code de sortie 0), ex. `npm test` ;
- **artifact** : un champ d'un artefact structuré a une valeur donnée, ex. `artifact: { name: ci_logs, field: status, equals: success }` (`verdict` est un raccourci de ce cas) ;
- **human** : l'humain dit "ça suffit" ;
- **max_iterations** : **obligatoire**.

Le YAML précise si l'on sort dès qu'une condition est remplie (`any`) ou quand toutes le sont (`all`). Les conditions `until` sont **évaluées après chaque étape** de la boucle : dès qu'une condition de sortie est satisfaite (ex. `relecteur` renvoie `approved` ou `wait_ci` renvoie `success`), la boucle se termine immédiatement sans exécuter les étapes suivantes du tour. Si `max_iterations` est atteint, la tâche passe dans "Attend une réponse de toi", avec trois réponses : **« Un tour de plus »**, **« Accepter tel quel »** (on passe à l'étape suivante), **« Abandonner »**.

### Exemple

```yaml
# orchestrations/feature-standard.yaml
name: feature-standard
steps:
  - id: spec
    type: agent
    agent: analyste
    override: { harness: codex, model: gpt-5 }
    output: plan.md
  - id: validation-plan
    type: human_gate
    kind: review
    show: plan.md
    on_reject: { goto: spec }
  - id: implementation
    type: supervised
    supervisor: superviseur
    allowed_agents: [dev]
    max_agents: 4
    input: plan.md
  - id: review
    type: orchestration
    use: review-adverse         # sous-orchestration réutilisable
    inputs: { plan: plan.md }
    override:
      relecteur: { model: opus }
  - id: relecture-humaine
    type: human_gate
    kind: review
    show: [summary.md, execution.diff]
    on_reject: { goto: implementation }   # rollback: false par défaut → on repart du code actuel
  - id: push
    type: action
    action: git_push
  - id: pr
    type: action
    action: create_pr
```

## 8. Tâches, exécutions et kanban

- Les **tâches** vivent dans HoneyPot.
- Création :
  - à la main ;
  - **depuis un ticket GitHub ou Azure DevOps** : **[MVP]** on colle le lien, la tâche le garde (titre et description recopiés à la main) ; **[Plus tard]** import automatique du contenu du ticket ;
  - **depuis un chat** (voir §9).
  - Les agents peuvent **proposer** des tâches (via le MCP) ; elles arrivent dans la boîte de réception.
  - Déclenchement automatique depuis les tickets (ex. étiquette `honeypot`) : plus tard, avec validation humaine avant démarrage.
- **Contenu d'une tâche** : titre, description, **critères de réussite** (liste reprise dans `task.md` ; le relecteur rend son verdict critère par critère), **pièces jointes** (captures d'écran, fichiers) transmises aux agents comme artefacts. La description est un document **Markdown** : les images collées dedans (retours de revue d'interface avec captures) sont enregistrées comme pièces jointes de la tâche, dans le dossier de données et jamais dans le journal, et référencées par `attachments/<fichier>`. Au lancement d'une exécution, puis avant chaque étape d'agent, HoneyPot les copie dans le dossier `attachments/` à côté de `task.md` (les liens relatifs fonctionnent) et ajoute une ligne à `task.md` pour que l'agent aille voir les images.
- **Dépendances** : une tâche peut attendre la fin d'une autre (« B attend A »). Elle reste dans `À faire` avec un badge « bloquée » et ne peut pas être lancée avant.
- **Lancement programmé** : « lancer à telle heure » ou « lancer quand le quota de tel harnais revient » (ex. la nuit). L'ordonnanceur global connaît déjà les quotas.
- **Lancement d'une exécution** : choisir l'orchestration, le mode (**worktree** ou **branche courante**), et cocher les **dépôts concernés** (tous cochés par défaut). En mode worktree : un worktree par dépôt coché, une PR par dépôt modifié.
- **Branche courante** : pas de verrou imposé sur les fichiers. Les agents se coordonnent eux-mêmes via le MCP (messages, annonces "je prends ce fichier").
  - **[MVP]** Garde-fou : une seule commande de **build / test** à la fois par dépôt (sinon un agent voit échouer des tests à cause du travail à moitié fait d'un autre et part corriger un faux problème). Les commandes concernées sont déclarées dans `projet.yaml` et exécutées via l'outil MCP dédié `run_check`, qui passe par le verrou de l'ordonnanceur (fonctionne sur tous les harnais, y compris Antigravity, indépendamment des règles de permission).
  - **[Plus tard]** Option "un seul écrivain à la fois", si la coordination libre se passe mal en pratique.
  - **Limite connue** : plusieurs exécutions modifient les mêmes fichiers. Le diff d'une exécution (`execution.diff`) contient donc aussi le travail des autres exécutions et du développeur. Pour une relecture propre, utiliser le mode worktree.

### Points de sauvegarde git **[MVP]**
Avant chaque étape qui peut écrire, HoneyPot photographie l'état du code de chaque dépôt concerné — fichiers suivis **et** nouveaux fichiers non suivis, hors fichiers ignorés par `.gitignore` — (commit sur une **référence git cachée**, ex. `refs/honeypot/<exécution>/<étape>`, via un `GIT_INDEX_FILE` temporaire + `write-tree` / `commit-tree` / `update-ref`, qui ne touche ni à `HEAD`, ni à l'index courant, ni à l'historique).
- Bouton **"annuler cette étape"** / **"revenir avant l'étape X"** dans la vue d'une exécution.
- **Sécurité au rollback** : avant de restaurer un point de sauvegarde, HoneyPot prend un snapshot de sécurité automatique (permettant d'annuler l'annulation). Il **bloque** le retour arrière si d'autres exécutions tournent sur la même branche courante, car le retour effacerait aussi leur travail ; l'utilisateur peut forcer après une confirmation explicite.
- Indispensable en mode branche courante ; utile aussi en worktree.
- Les références cachées sont nettoyées quand la tâche est terminée (après un délai configurable).
- **Colonnes du kanban** (dérivées de l'exécution en cours) :
  `À faire` → `En cours` → `Attend une réponse de toi` → `À reviewer` → `Terminé`, plus `Échoué`, `Annulé`, `En pause (quota)`, `Interrompue`.
- **Correspondance** : `human_gate` de type `review` → `À reviewer` ; `human_gate` de type `question`, `ask_human`, demande de permission, boucle au maximum, échec d'étape → `Attend une réponse de toi`.
- **Glisser-déposer** : les colonnes sont calculées à partir de l'état des exécutions, donc on ne déplace pas une carte librement. Le glisser-déposer sert à **trier les priorités** dans `À faire`, et à **lancer** une tâche (glisser vers `En cours` ouvre la fenêtre de lancement).
- Kanban **global** (tous projets) ou **par projet**.
- Chaque tâche garde l'historique de ses exécutions.

### Chantiers dans d'autres projets (tâches liées) **[V1]**
Problème : une tâche du projet `api` a souvent besoin de travail dans un autre projet (ex. `site-web`, qui consomme l'API). Sans lien, ce travail part de son côté et l'humain doit surveiller des agents. Règle : **l'humain suit une tâche, jamais des agents**.

- Une **tâche mère** peut avoir des **chantiers** : des tâches **enfants**, chacune dans son propre projet (le même projet est permis). Un chantier est une vraie tâche de son projet : son orchestration, son espace de travail, ses règles (`AGENTS.md`, limites de l'ordonnanceur, commandes `run_check`), sa relecture et sa PR.
- **Un seul niveau** : un chantier ne peut pas avoir lui-même de chantiers (refusé par le moteur).
- **Création** :
  - par un **superviseur**, avec l'outil MCP `delegate_task` (§10) ;
  - par l'humain, avec « Ajouter un chantier » sur l'écran de la tâche mère (choix du projet, titre, description, critères).
- **Garde-fou** : `projet.yaml` liste les projets vers lesquels ses agents peuvent déléguer (`delegate_to: [site-web]`). Vide par défaut : aucun. Un appel vers un projet absent de la liste est refusé.
- **Lancement** :
  - par défaut, la création par un agent arrive dans la boîte de réception comme une **décision** : « L'agent dev veut lancer un chantier sur Site web » → **Lancer** (fenêtre de lancement pré-remplie : orchestration proposée par l'agent ou celle par défaut du projet enfant, mode, dépôts) ou **Refuser** (champ de raison optionnel, transmis à l'agent) ;
  - `delegate_auto_launch: true` dans le `projet.yaml` **du projet enfant** lance sans demander.
- **Attente** : le superviseur attend ses chantiers avec `wait_task`. Pendant l'attente il **rend sa place** à l'ordonnanceur (comme `wait_agent`). À la fin, il reçoit pour chacun : l'état final (terminé, échoué, annulé, refusé), le chemin de son `summary.md`, les liens de ses PR et les chemins de ses artefacts de sortie. *Limite actuelle : l'arrêt du processus pendant une longue attente (§3) n'existe pas encore, ni pour `wait_task` ni pour `wait_agent` : le superviseur garde son processus.*
- **Remontée vers la tâche mère** :
  - toute décision d'un chantier (question, permission, relecture, échec) s'affiche **sous la tâche mère**, avec son origine (« Site web · agent dev demande… ») ;
  - l'**état affiché** de la tâche mère est celui de la partie la plus urgente, dans cet ordre : à toi → problème → avance → en attente → terminé ;
  - l'Accueil ne montre que la tâche mère. Un chantier reste visible dans la liste des tâches de son projet, avec le badge « fait partie de <tâche mère> ».
- **Arrêt et fermeture** :
  - annuler l'exécution mère propose aussi d'annuler les chantiers en cours (choix explicite, non coché par défaut) ;
  - fermer la tâche mère exige que ses chantiers soient finis (aucune exécution en cours).
- **Journal** : le lien est écrit **une seule fois**, dans le journal du projet enfant (champ `parent` de la création de tâche : projet, tâche et, si un agent l'a créé, exécution et agent). Le service reconstruit la liste des chantiers d'une tâche en lisant les projets. Aucune ligne n'est écrite dans deux fichiers.
- **Index** : le service tient un index « tâche mère → chantiers » de tous les projets. Il le reconstruit au démarrage en relisant les journaux, puis le tient à jour en direct. Chaque changement d'un chantier (état, étape, décision, artefact, note) part sur le WebSocket dans une trame `workstream_changed` étiquetée avec la tâche mère.
- **Suivi** : pour chaque chantier, le service calcule un résumé : famille d'état, étape k/n et nom de l'étape en cours, dernière activité, nombre de décisions en attente, liens de PR, chemin de `summary.md`, artefacts de sortie, dernière note de progression et questions en attente. La tâche mère reçoit l'état agrégé (la famille la plus urgente) et le compte par famille.
- **Notes au superviseur** : le superviseur de la tâche mère reçoit des **jalons** dans ses messages (`read_messages`, expéditeur `workstreams`) : lancement attendu ou fait, refus, question, permission ou relecture d'un chantier, fin (réussie, échouée, annulée, interrompue), note de progression. Les agents d'un chantier envoient leurs notes avec `report_progress` : la note est écrite dans le journal du projet **enfant**, la dernière s'affiche dans le résumé et part au superviseur.

#### Cycle de vie et cas limites
1. **Contexte** : à son lancement, un chantier reçoit un bloc « Contexte » dans `task.md` (tâche mère, projet, branches et dossiers de travail de la mère). Les dossiers de travail de la mère sont donnés **en lecture seule** (dossiers additionnels du harnais). `inputs` de `delegate_task` copie des artefacts de l'exécution mère dans les artefacts du chantier.
2. **Démarrage** : `start: now` (défaut) demande le lancement tout de suite ; `start: after_parent` le demande quand l'exécution mère réussit. `wait_task` sur un chantier `after_parent` est refusé (l'attente ne finirait jamais).
3. **Clé** : `key` est obligatoire et unique par tâche mère. Un second `delegate_task` avec la même clé ne crée rien : si le chantier tourne, la nouvelle description lui est envoyée comme message ; s'il est fini, le chantier existant est rendu. `relaunch: true` demande un nouveau lancement (nouvelle décision humaine, sauf `delegate_auto_launch`) ; le texte est remis au chantier dans `parent_feedback.md`.
4. **`wait_task`** ne rend la main que sur des états finaux, ou plus tôt quand une question d'un chantier attend le superviseur. `timeout_seconds` (optionnel) rend l'état courant avec `final: false`. `task_status` donne le même résumé sans attendre.
5. **`message_task`** envoie un message aux agents d'un chantier qui tourne (écrit dans le journal du projet enfant). Refusé si rien ne tourne : il faut relancer.
6. **Fin de la tâche mère** : elle n'est « faite » que si sa propre exécution est finie **et** que tous ses chantiers `now` sont dans un état final ; sinon elle reste « en cours ». La fermer est refusé tant qu'un chantier tourne ; un lancement `after_parent` en attente ne bloque pas.
7. **Retour en arrière** : revenir à un point de sauvegarde de la mère ne touche jamais aux chantiers ; la réponse porte l'avertissement « les chantiers ne sont pas annulés ».
8. **Pas de limite de nombre** : une tâche peut avoir autant de chantiers que nécessaire (la validation humaine du lancement et `delegate_to` restent les garde-fous). L'ancienne clé `max_workstreams` de `projet.yaml` est acceptée mais ignorée.
9. **Échec d'un chantier** : un chantier échoué, annulé ou refusé envoie un jalon au superviseur ; l'exécution mère n'échoue jamais toute seule.
10. **Redémarrage** : l'index est reconstruit. Un superviseur qui était dans `wait_task` reprend comme toute exécution interrompue ; à la reprise (bouton **Reprendre**), le superviseur reçoit **automatiquement** dans son prompt l'état courant de ses chantiers (le même résumé que `task_status`) ; il peut appeler `wait_task` pour attendre ceux qui ne sont pas finis. Les questions de chantier en attente d'un superviseur voient leur délai (`parent_answer_timeout_minutes`) **réarmé au démarrage** avec le temps restant d'après le journal ; un délai déjà écoulé renvoie la question à l'humain tout de suite.
11. **Rapport** : le `summary.md` de la mère liste chaque chantier (titre, projet, état final, liens de PR) avec la note « fusionner après la PR de <tâche mère> » quand le chantier s'appuie sur les branches de la mère. C'est le **moteur** qui écrit cette section (entre deux repères `<!-- honeypot:workstreams:* -->`, remise à jour avant chaque `human_gate`, avant `create_pr` et à la fin de l'exécution, même en échec) ; l'agent `rapporteur` peut aussi lire l'artefact virtuel **`workstreams.md`** (même contenu) en entrée.

#### Questions d'un chantier
- Un agent de chantier pose ses questions **techniques sur le travail de la mère** avec `ask_parent` ; `ask_human` reste la voie pour les choix de l'humain. Les descriptions des outils orientent l'agent. Les permissions et les relectures ne vont **jamais** à un agent : elles restent des décisions humaines.
- **Routage** : la question va au superviseur de la mère s'il tourne (jalon dans ses messages). `wait_task` rend la main tout de suite avec les questions en attente ; `task_status` les liste. Le superviseur répond avec `answer_question` ou passe la main à l'humain avec `escalate_question` (note optionnelle).
- **Repli vers l'humain** : la question arrive dans la boîte de réception, **sous la tâche mère**, avec son origine (projet · agent), quand aucun superviseur ne tourne, quand le superviseur l'escalade, ou après `parent_answer_timeout_minutes` (dans `projet.yaml` de la mère, défaut 10). La première réponse gagne : une réponse tardive du superviseur est refusée.
- L'agent qui demande attend comme pour `ask_human` et **rend sa place** pendant l'attente.
- Tout est écrit dans le journal du projet **enfant** (question, escalade, réponse et qui l'a donnée). L'activité de la mère montre qui a tranché. L'API liste les questions d'une tâche mère. L'humain corrige une réponse en écrivant au chantier (même chemin que `message_task`).
- Un superviseur de tâche mère ne peut pas utiliser `ask_parent` (il n'est pas dans un chantier).

### Fermer une tâche **[MVP]**
- Bouton **« Fermer la tâche »** (et `honeypot task close <id>`), possible seulement quand aucune exécution n'est en cours (toutes terminées, échouées, annulées ou interrompues). La fermeture est journalisée (`TaskClosed`) ; **« Rouvrir »** (`TaskReopened`, `honeypot task reopen <id>`) l'annule.
- Une tâche fermée **quitte le kanban et les listes** par défaut ; un filtre **« Fermées »** la montre encore. Son historique, ses artefacts et ses journaux sont conservés.
- La fermeture **libère les ressources** de chaque exécution, au mieux (un échec est signalé sans bloquer le reste) : worktrees (puis `git worktree prune`), références cachées `refs/honeypot/<exécution>/…`, dossiers de session, et branche `hp/<exécution>` **seulement si elle est fusionnée** dans la branche de base. Une branche non fusionnée, ou un worktree avec des modifications non commitées, est **gardé** : on ne détruit jamais de travail.
- HoneyPot affiche un **rapport** : ce qui a été libéré, ce qui a été gardé et pourquoi. Fermer à nouveau retente la libération. Rouvrir ne recrée pas les worktrees.

### Relecture du résultat
- **[MVP]** Dans HoneyPot : rapport **`summary.md`** au-dessus d'une **vue diff en lecture seule** (`execution.diff`), champ de **commentaire global**, bouton **"Ouvrir dans l'IDE / le terminal"** (sur le bon worktree ou la branche), et bouton **"renvoyer aux agents"** qui relance l'étape cible (via `on_reject` + `human_feedback.md`). La PR n'est créée qu'à la fin, quand l'humain est satisfait.
- **[Plus tard]** Commentaires inline sur les lignes dans la vue diff, et détection automatique de modifications faites à la main dans l'IDE avant reprise.

## 9. Chat libre

- Ouvrir un chat dans un projet en choisissant **harnais + modèle** (fixés à la création : une conversation ne se transfère pas d'un harnais à l'autre).
- Un chat appartient toujours à un projet : son **dossier maison est celui du projet** (prompt `AGENTS.md`, skills, scratchpad du projet).
- **Exception à la règle du répertoire de session** : l'agent du chat **démarre directement dans le dossier maison**. Il a accès aux dépôts du projet (répertoires additionnels) et travaille dans la **branche courante**.
- Comme pour le lancement direct dans un dépôt, la config propre au harnais (prompt, skills, MCP, permissions) passe par les options de la CLI : HoneyPot n'écrit aucun fichier généré (`CLAUDE.md`, `.claude/skills`…) dans le dossier maison.
- Ce que l'agent du chat peut modifier dans le dossier maison (ex. `AGENTS.md`, orchestrations du projet) suit la politique de permissions de l'agent `chat`.
- Utilise un agent `chat` par défaut (politique de permissions modifiable).
- Visible et utilisable **aussi depuis la webapp mobile**.
- **"Créer une tâche"** : l'agent du chat rédige la tâche (titre, description, critères de réussite) ; l'humain relit, corrige, enregistre. La tâche garde un lien vers le chat d'origine.

Notes de mise en œuvre :
- Le chat est déclaré dans le journal du projet (harnais, modèle, agent, titre) ; sa conversation a son propre journal dans le dossier de données (`chats/<id>/events.jsonl`), images à côté.
- Sans agent `chat` dans le dossier racine, il faut choisir le harnais à la création (`harness_required`) ; l'application de bureau prend alors Claude.
- Sans titre, le chat prend la première ligne de son premier message.
- La session démarre au premier message, reste ouverte entre les messages jusqu'à son arrêt ; le message suivant la relance (avec l'identifiant de session du harnais quand il le permet).
- Les demandes de permission du chat se répondent dans le chat, pas dans la boîte de réception.
- Application de bureau : à la création, choix de l'agent (par défaut `chat`), du harnais et du modèle ; bouton d'arrêt et état du chat (au travail, en attente, arrêté) ; vignettes des images (clic pour agrandir) ; « Créer une tâche » ouvre l'écran de nouvelle tâche pré-rempli depuis la conversation (titre = première ligne du premier message, description = vos messages + dernière réponse de l'agent) ; l'humain relit et enregistre.
- Pas encore fait : la rédaction de la tâche par l'agent lui-même (outils MCP), le lien de la tâche vers son chat d'origine (le journal des tâches n'a pas ce champ), les fichiers modifiés par le chat (le moteur ne les suit pas) ; le chat ne prend pas de place dans l'ordonnanceur et ses outils MCP (hors permissions) ne sont pas branchés.

## 10. Serveur MCP interne

Toujours branché sur chaque agent lancé par HoneyPot. **Authentification par session** : chaque agent reçoit un jeton de session unique (header / variable d'env) permettant au serveur MCP d'identifier l'exécution, l'étape et le rôle de l'appelant (ex. réserver `spawn_agent` aux seuls superviseurs, isoler les scratchpads). Outils prévus :

| Outil | Rôle |
|---|---|
| `ask_human` | Poser une question à l'humain (→ boîte de réception, notification). |
| `request_permission` | Cible de `--permission-prompt-tool` pour Claude, et équivalents. |
| `run_check` | Exécute une commande de build/test déclarée dans `projet.yaml` derrière le verrou de l'ordonnanceur (garde-fou en branche courante). |
| `scratchpad_read` / `scratchpad_write` | Scratchpad de l'**exécution** (temporaire, attaché à l'exécution, relisible ensuite) ou du **projet** (durable). |
| `send_message` / `read_messages` | Messages directs entre agents d'une même exécution. |
| `list_agents` | Voir les autres agents de l'exécution et ce qu'ils font. |
| `claim_file` / `release_file` | Annonces "je travaille sur ce fichier" (indicatif, pas un verrou). |
| `spawn_agent` / `wait_agent` | Réservé aux superviseurs, dans les limites de l'étape `supervised`. Paramètre optionnel `repo` : lance l'agent directement dans un dépôt (ou son worktree). Pendant `wait_agent`, le superviseur rend sa place à l'ordonnanceur. |
| `complete_step` | Réservé aux superviseurs : déclare l'étape `supervised` terminée (refusé tant qu'un sous-agent tourne). |
| `write_artifact` | Écrit un artefact de l'étape (nom + contenu ou chemin), vérifié contre son schéma. |
| `submit_verdict` | Verdict structuré d'un relecteur (condition de sortie de boucle), critère de réussite par critère. |
| `propose_task` | Proposer une nouvelle tâche (→ boîte de réception). |
| `delegate_task` | Réservé aux superviseurs : crée un **chantier** (tâche enfant) dans un projet autorisé par `delegate_to` (§8, « Chantiers dans d'autres projets »). Paramètres : `project`, `key` (obligatoire, unique par tâche mère), `title`, `description`, `success_criteria`, `orchestration` (optionnel), `start` (`now` ou `after_parent`), `inputs` (artefacts de la mère à copier), `relaunch`. Rend l'action faite (`created`, `message_sent`, `existing`, `relaunched`), le chantier et si le lancement attend l'humain (sauf `delegate_auto_launch`). Refusé dans un chantier (un seul niveau). |
| `wait_task` | Réservé aux superviseurs : attend la fin des chantiers `now` de la tâche (ou de ceux listés par clé ou id), en rendant sa place. Rend la main plus tôt si une question d'un chantier attend, ou après `timeout_seconds` (`final: false`). Rend pour chacun l'état, le chemin de `summary.md`, les liens de PR et les artefacts de sortie. Refusé sur un chantier `after_parent`. `complete_step` reste permis pendant qu'un chantier tourne : le chantier vit sa vie, il ne bloque que si le superviseur l'attend. |
| `task_status` | Réservé aux superviseurs : le même résumé que `wait_task`, sans attendre (un chantier par clé ou id, ou tous). |
| `message_task` | Réservé aux superviseurs : envoie un message aux agents d'un chantier qui tourne. Refusé si rien ne tourne. |
| `answer_question` / `escalate_question` | Réservés aux superviseurs : répondre à une question d'un chantier, ou la passer à l'humain (note optionnelle). Refusé si quelqu'un a déjà répondu. |
| `report_progress` | Réservé aux agents d'un chantier : courte note de progression pour la tâche mère (journal du projet enfant, jalon au superviseur). |
| `ask_parent` | Réservé aux agents d'un chantier : question technique au superviseur de la tâche mère, repli vers l'humain (§8, « Questions d'un chantier »). L'agent rend sa place pendant l'attente. |
| `propose_memory` | **[Plus tard]** Proposer un fait de mémoire (→ boîte de réception). |
| `search_memory` | **[Plus tard]** Chercher dans la mémoire du projet. |

## 11. Mémoire du projet

- **Scratchpad de projet** = brouillon libre. **Mémoire** = faits **validés par l'humain**.
- Les agents **proposent** un fait (`propose_memory`) ; l'humain valide, remplace ou refuse dans la boîte de réception. L'écran de validation montre les faits proches (recherche plein texte + similarité simple) et propose : ajouter, remplacer, ignorer.
- V1 simple, sans bibliothèque externe :
  - un fichier markdown par fait dans `memoire/` (lisible, modifiable à la main, versionnable) ;
  - métadonnées : id, portée (chemins concernés), agent et session d'origine, date de validation, lien `remplacé_par` (on ne supprime pas, on marque comme remplacé) ;
  - tous les faits validés sont injectés au démarrage de chaque agent, dans une limite de taille ;
  - `search_memory` fait une recherche simple dans le texte des fichiers (suffisant pour quelques dizaines de faits). Index plein texte (ex. `tantivy` ou SQLite FTS5) **[Plus tard]** si besoin.
- Plus tard, en option : recherche sémantique (embeddings locaux, ex. `fastembed`). Les crates Rust de "mémoire d'agent" existantes (`rustmem`, `memrust`, `meme`, `memvid-core`) sont jeunes : à réévaluer.
- **À affiner.**

## 12. Webapp mobile **[V1.2]** et sécurité

- **API locale** : authentification obligatoire même sur `localhost` (jeton local stocké dans `%LOCALAPPDATA%` ou named pipe / Unix socket pour l'appli de bureau) et vérification stricte de l'en-tête `Origin` sur les WebSockets (protection CSRF et DNS rebinding depuis le navigateur).
- **Webapp mobile** : suivre les tâches, répondre aux questions et validations, utiliser les chats, depuis le téléphone, **sur le réseau local**.
- **Désactivée par défaut.**
- **Appairage par QR code** : l'appli de bureau affiche un QR code, le téléphone le scanne et reçoit un jeton d'accès. Appareils révocables à tout moment. Sur le LAN, HTTP en clair expose le jeton sur le Wi-Fi : prévoir un avertissement explicite dans l'UI (et TLS local auto-signé ou Tailscale **[Plus tard]**).
- Plus tard, en option : accès hors réseau local via Tailscale.

## 13. Notifications

Via **ntfy** **[V1.2]**, avec le mobile : question d'un agent, validation attendue, exécution terminée / échouée, quota épuisé. En V1, l'app de bureau affiche aussi une **notification du système** (toast Windows ; macOS et Linux via la même bibliothèque) pour chaque nouvel élément de la boîte de réception (permission, validation, question d'un agent) et quand une exécution se termine ou échoue, selon les réglages `notify_waiting` et `notify_finished` ; la boîte de réception reste la source de vérité. Web push natif éventuellement plus tard (demande HTTPS, contraignant sur iPhone).

## 14. Quotas, consommation et robustesse

- Affichage de la consommation (jetons) par exécution et par agent.
- **Quota d'abonnement épuisé** : si l'agent a un `fallback`, bascule sur cet agent, qui **recommence l'étape** depuis son point de sauvegarde (une conversation ne passe pas d'un harnais à l'autre), avec le scratchpad de l'exécution ; sinon l'exécution passe en `En pause (quota)` et reprend automatiquement quand le quota revient. Stratégie de détection du retour : lecture de l'heure de réinitialisation si le harnais la fournit dans l'erreur, sinon sondage périodique avec backoff exponentiel + bouton manuel **"Réessayer maintenant"**.
- **Plantage du service / redémarrage du PC** : les exécutions passent en `Interrompue`, avec un bouton **Reprendre** (utilise la reprise de session des harnais et le journal d'événements). Pas de reprise automatique.
- **Zéro processus orphelin** : chaque arbre de processus d'agent (CLI + sous-processus de build/test) est attaché à un **Windows Job Object** (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) sous Windows et à un process group (`setpgid`) sous Unix, pour garantir qu'aucun agent zombie ne continue à modifier les fichiers ou consommer du quota si le service plante.

### Statistiques **[Plus tard]**
Calculées à partir du journal d'événements, par orchestration, par agent et par modèle :
- taux de réussite des exécutions ;
- jetons consommés, durée ;
- nombre de tours de boucles (review, CI) ;
- nombre de corrections humaines (refus de plan, commentaires de relecture).

But : comparer objectivement des variantes (ex. "Codex pour la spec + Claude pour le dev" vs l'inverse).

## 15. Périmètre

### V1 (MVP)
- Harnais : **Claude Code** (connecteur maison) et **Codex** (via ACP : premier connecteur ACP), plus le **faux harnais** de test.
- Service central + stockage sur fichiers (JSONL versionné + snapshots, pas de base de données) + dossier racine configurable + répertoires de session isolés + **lancement direct dans un dépôt** (`workdir`, `spawn_agent` avec `repo`) + commande `setup` des worktrees.
- **Journal d'événements** comme cœur du système (événements durables `fsync` + deltas de streaming éphémères), **config figée au lancement** ; **ordonnanceur** à deux niveaux (global + par projet), sans interblocage (un agent qui attend rend sa place), limites par harnais / compte.
- **Artefacts** entre étapes (`write_artifact`, artefacts virtuels `task.md`, `execution.diff`, `human_feedback.md`) et **rapport `summary.md`** ; **fin d'étape** (`complete_step`) et **gestion des échecs** (`on_error`) ; **points de sauvegarde git** (fichiers non suivis inclus, snapshot de sécurité, retour arrière bloqué si une autre exécution tourne sur la branche) ; garde-fou build/test via MCP `run_check`.
- **Permissions qui apprennent** (version simple : une fois / projet / agent), marquage « contenu externe ».
- Agents et orchestrations en YAML : **schéma JSON** + `honeypot validate`, « Ouvrir dans mon éditeur » + rechargement ; les 6 types d'étapes, dont les sous-orchestrations, `human_gate` avec `kind` / `on_reject` / `rollback`, conditions de boucle (dont `artifact`), et `action: git_push`.
- Tâches : critères de réussite, pièces jointes, **dépendances**, **lancement programmé**, lien vers un ticket collé à la main.
- Quotas : `En pause (quota)`, détection du retour, remplaçant (`fallback`) qui recommence l'étape.
- Appli de bureau GPUI : kanban (global / par projet ; glisser-déposer pour prioriser et lancer), vue chat d'un agent (journal en direct), boîte de réception, `summary.md` + **vue diff en lecture seule** + commentaire global + « Ouvrir dans l'IDE / le terminal », chat libre + "créer une tâche", bouton « Transformer en test ».
- MCP interne authentifié par session : scratchpads, messages entre agents, `ask_human`, permissions, `run_check`, `spawn_agent`, `complete_step`, `write_artifact`, `submit_verdict`, `propose_task`.
- Worktree ou branche courante au lancement ; choix des dépôts.

### V1.1
- **Antigravity** (liste fixe d'autorisations en mode sans écran ; vérifier `agy acp`).

### V1.2
- **Webapp mobile** : voir les tâches et leur `summary.md`, répondre aux questions et validations, chats. Appairage QR code + authentification de l'API locale + avertissement HTTP sur le LAN.
- **Notifications ntfy**.

### Plus tard (Next steps)
- **Mémoire validée** (§11).
- **Fenêtre d'édition YAML intégrée**.
- **Bac à sable** optionnel pour les agents (conteneur, compte système limité).
- **Vue diff enrichie** : commentaires inline sur les lignes, et détection automatique de modifications faites à la main dans l'IDE avant reprise d'un `human_gate`.
- **Exécutions parallèles « A/B »** sur une même tâche : lancer 2 orchestrations ou 2 harnais en parallèle dans 2 worktrees, comparer leurs diffs côte à côte et ne garder que la meilleure PR.
- **Garde-fou de budget / « Circuit breaker » par étape** : timeout mural et/ou plafond de tours/tokens mettant l'exécution en `Attend une réponse de toi` plutôt que de laisser un agent tourner en rond et vider un abonnement.
- **Aperçu « Dry-run » avant lancement** : visualiser le graphe résolu (sous-orchestrations dépliées, harnais/modèles effectifs après surcharges, dépôts ciblés, alerte si un harnais est en pause quota).
- **Commande / écran `honeypot doctor`** : diagnostic en un clic des CLI installées (`claude`, `codex`, `agy`), versions supportées, état de connexion, `git`, et `ntfy`.
- **Presets / templates de tâches** : boutons rapides (« Bugfix », « Feature », « Exploration ») associés à une orchestration et un mode (worktree / branche courante) par défaut.
- Import automatique du contenu d'un ticket GitHub / Azure DevOps (titre, description, commentaires).
- OpenCode, Pi et autres harnais.
- Éditeur graphique d'orchestrations.
- Déclenchement automatique depuis les tickets.
- Accès distant via Tailscale, TLS local auto-signé, web push.
- Action `wait_ci` et orchestration `surveiller-ci`.
- Statistiques par orchestration / agent / modèle.
- Option "un seul écrivain" en branche courante.
- **Concierge** (§17) : point du jour, alertes « tâche coincée », notes sur les décisions de la boîte de réception, rédaction de tâches.
- **Galerie d'orchestrations partagées** : un dépôt GitHub public d'agents et d'orchestrations prêts à l'emploi ("feature standard", "bugfix avec reproduction d'abord", "review adverse", "surveiller-ci"…), importables depuis l'appli.

### Jalons (chaque jalon est utilisable seul)
L'interface de bureau reste GPUI ; la page web ne sert qu'au téléphone.
1. **Prototype GPUI jetable** sous Windows (journal d'agent en direct + vue diff en lecture seule + kanban simple + critères Go/No-Go §3) → valide le framework. **En parallèle** : vérifier si `claude -p` puise dans un quota séparé (une heure de test).
2. **Moteur sans interface** : journal d'événements versionné, config figée, faux harnais, orchestrations YAML (6 types d'étapes, `on_reject` + `rollback`, `on_error`, `complete_step`, évaluation `until` après chaque étape), artefacts, schéma JSON + `honeypot validate`, ordonnanceur (limite globale + par projet, sans interblocage). Testé entièrement avec le faux harnais, piloté par une petite CLI interactive (qui permet de répondre aux `human_gate` et `ask_human` dans le terminal).
3. **Premier vrai harnais** : connecteur Claude Code + MCP interne authentifié (`ask_human`, permissions, `run_check`, scratchpad, messages, `submit_verdict`, `spawn_agent`) + répertoires de session isolés **et** lancement direct dans un dépôt (comparer la qualité des deux) + points de sauvegarde git + Windows Job Objects + rapport `summary.md`. → Le moteur devient **utilisable en dogfooding** dès ce jalon via la CLI.
4. **Appli de bureau GPUI** : kanban, boîte de réception, `summary.md` + vue diff lecture seule (+ « Ouvrir dans l'IDE »), vue chat d'un agent, chat libre, « Ouvrir dans mon éditeur » pour les YAML. → HoneyPot devient utilisable au quotidien en GUI (et peut servir à se construire lui-même).
5. **Codex via ACP**, limites par harnais/compte dans l'ordonnanceur global, gestion des quotas (pause / détection de retour / remplaçant), lancement programmé. → **Fin de la V1.**
6. **Antigravity** → V1.1.
7. **Mobile** : page web légère, appairage QR code, sécurité API/LAN, notifications ntfy → V1.2.

### Première étape concrète
Jalon 1 : prototype jetable GPUI sous Windows, pour valider le choix du framework avant le reste.

## 16. Points ouverts et risques

- **GPUI** : instabilité de l'API, doc mince, génération de code par les agents sur la mauvaise version. Décision à confirmer après le prototype.
- **Taille du MVP** : réduite (V1 = jalons 1 à 5 : Claude + Codex, sans Antigravity ni mobile) ; les jalons servent à avoir un outil utilisable tôt (jalon 3 en CLI, jalon 4 en GUI).
- **Répertoire de session isolé** : les harnais sont optimisés pour démarrer dans le dépôt. Mesurer au jalon 3 si les agents sont moins bons depuis un répertoire de session ; le lancement direct dans un dépôt (`workdir`, `repo`) est la porte de sortie.
- **Branche courante** : le diff d'une exécution mélange le travail des autres exécutions ; limite assumée, le mode worktree est la réponse.
- **Injection de prompt** via tickets et contenus externes : les permissions ne sont pas un bac à sable (voir §5).
- **RAM** : ordres de grandeur non mesurés — Tauri ~70–250 Mo, appli GPUI légère ~50–100 Mo (estimé), chaque processus d'agent ~150–400 Mo. À mesurer pendant le prototype.
- **Antigravity** : pas de demande de permission en mode sans écran ; vérifier si `agy acp` expose les demandes de permission.
- **Claude** : vérifier l'éventuel quota séparé pour l'usage sans écran, **dès le jalon 1**.
- **Coordination en branche courante** sans verrou : à observer en pratique ; ajouter un mode "un seul écrivain" si les agents se marchent dessus.
- **Mémoire** : format exact des fichiers et règles d'injection à affiner.
- **Traduction des skills/prompts** par harnais : vérifier les emplacements attendus par Antigravity.
- **Concierge** : un petit modèle peut se tromper avec assurance. Mesurer le taux d'accord humain / suggestion avant d'ouvrir le mode `act` (§17).

## 17. Concierge **[Plus tard]**

**Problème** : l'humain suit des tâches, pas des agents (§8). Mais avec 10 tâches dans 4 projets, il doit encore ouvrir chaque tâche pour savoir où elle en est, repérer seul celle qui tourne en rond, et relire tout le contexte avant chaque réponse. Le rapporteur (§7) ne voit qu'une exécution ; un superviseur ne voit que sa tâche. Personne ne voit **tout**.

**Principe** : le **concierge** est un petit agent unique, pour toute l'installation. Il **voit** l'état de tous les projets, il **parle** à l'humain, et il **propose** ; l'humain **décide**. C'est un assistant de direction : il prépare les dossiers, il ne signe pas à la place du patron.

### Définition
- Le concierge est un agent YAML comme les autres : `agents/concierge.yaml` dans le dossier racine (harnais + modèle léger + consignes). Il reste donc neutre vis-à-vis du fournisseur (Haiku, un petit modèle GPT…).
- **Harnais et modèle configurables** : `harness`, `model` et `effort` se choisissent à la main dans le YAML **ou** depuis la page Réglages › Concierge, qui écrit dans ce même fichier (§4, « Édition depuis l'interface » : validation avant écriture, pas d'écrasement silencieux). Tous les harnais pilotés par HoneyPot sont permis. Le changement s'applique au **réveil suivant** : un réveil en cours garde son harnais et son modèle.
- **Remplaçant** : le champ `fallback` (§5) marche aussi pour le concierge. Si le quota de son harnais est épuisé et qu'il n'a pas de remplaçant, le concierge passe en mode `inform` sans LLM jusqu'au retour du quota (comme pour le budget quotidien).
- **Absent = désactivé.** Sans fichier `agents/concierge.yaml`, aucune fonction du concierge n'appelle de LLM. Les règles de détection (plus bas) marchent quand même. Sur la page Réglages, « Activer le concierge » crée le fichier avec le harnais et le modèle choisis, et des consignes par défaut fournies par HoneyPot.
- **Aucun outil intégré** : il ne lit pas les dépôts, ne lance pas de commande, n'écrit pas de fichier. Il n'a que les outils MCP de son rôle (`concierge`, jeton de session dédié, §10). Le moteur le lance **toujours** sans outil intégré, quel que soit son YAML ; `honeypot validate` refuse un agent `concierge` qui déclare `tools.allow` non vide ou des `mcp_servers`. Une demande de permission du concierge est refusée d'office : elle n'arrive jamais dans la boîte de réception.
- **Sessions courtes** : chaque réveil ouvre une nouvelle session, qui se termine après sa réponse. Pas de processus qui tourne en permanence. La continuité passe par un **carnet** (court fichier de notes que le concierge relit et réécrit à chaque réveil).

### Ce qu'il voit
Le concierge ne lit **pas** les journaux bruts : ils sont trop gros pour un petit modèle. Le service lui prépare des **fiches** courtes, calculées à partir du journal (comme le résumé d'un chantier, §8) :
- par tâche ouverte : projet, état, étape k/n, temps depuis le dernier progrès, décisions en attente, tours de boucle, jetons consommés, dernière erreur et nombre de répétitions, chemin de `summary.md`, dernière note de progression ;
- par décision en attente : type, question posée, options, temps d'attente ;
- les quotas (harnais en pause, heure de retour).

Outils MCP du rôle `concierge` (lecture seule sauf les deux derniers) :

| Outil | Rôle |
|---|---|
| `overview` | Toutes les fiches de tâches ouvertes, triées par urgence. |
| `task_digest` | La fiche détaillée d'une tâche, avec ses exécutions et ses chantiers. |
| `read_artifact` | Lire un artefact d'une exécution (`summary.md`, `plan.md`…), avec une taille maximale. |
| `read_log_excerpt` | Les N derniers événements d'une exécution, en texte court (pour comprendre un blocage). |
| `notebook_read` / `notebook_write` | Lire et réécrire le carnet du concierge. |
| `post_note` | Publier une production (point, note sur une décision, alerte, brouillon de tâche). |
| `act` | Faire une action de la liste fermée du mode `act` (voir « Niveaux d'autonomie »). Refusé dans les autres modes. |

### Quand il se réveille
Le concierge ne sonde jamais en boucle. Le service le réveille sur un **événement** :
- un nouvel élément arrive dans la boîte de réception ;
- une exécution finit ou échoue ;
- une **règle de blocage** se déclenche (voir ci-dessous) ;
- l'heure du **point du jour** arrive, ou l'humain clique « Faire le point » ;
- l'humain lui pose une question.

Garde-fous de coût :
- **Regroupement** : les événements qui arrivent en 30 s donnent un seul réveil.
- **Un seul réveil à la fois.** Les événements suivants attendent la fin du réveil en cours.
- **Ordonnanceur** : le concierge prend une place de son harnais dans l'ordonnanceur global, avec la **priorité la plus basse**. Un agent qui code passe toujours avant lui.
- **Budget quotidien** de jetons (`daily_token_budget`). Une fois le budget épuisé, le concierge passe en mode `inform` sans LLM : les alertes des règles arrivent quand même, sans explication. Sa consommation s'affiche à part (§14). *Tant que le journal n'enregistre pas les jetons consommés, le budget se compte en **réveils par jour** (`max_wakeups_per_day`, défaut 20).*
- **Durée maximale** d'un réveil (défaut 5 min). Au-delà, la session est arrêtée et le réveil compte comme échoué.

### Règles de blocage (sans LLM)
Le service détecte lui-même les signes de blocage, avec des règles simples et des seuils réglables :
- **pas de progrès** : aucun événement durable depuis N minutes sur une exécution en cours (défaut 20) ;
- **erreur répétée** : la même erreur d'outil ou de commande N fois dans la même étape (défaut 3), même si d'autres actions réussissent entre deux (cas typique : l'agent corrige, relance les tests, et le même test échoue encore) ;
- **boucle presque au maximum** : une boucle (`max_iterations` ≥ 2) commence son **dernier tour** autorisé sans verdict `approved` ;
- **consommation anormale** : une étape dépasse N fois la consommation moyenne de cette étape dans ce projet (défaut 3). *Attend l'enregistrement des jetons consommés dans le journal (§14) : pas dans la première version.* ;
- **attente humaine longue** : une décision attend depuis plus de N heures (défaut 4). Elle ne crée pas de deuxième carte : l'élément de la boîte de réception passe « en retard » et une notification de rappel part **une fois**.

Une règle qui se déclenche crée une **alerte** : une carte « Tâche coincée » dans la boîte de réception, avec une notification. L'humain peut la **classer** : elle disparaît jusqu'à ce que la situation change (ex. l'exécution progresse, puis se bloque à nouveau). Le classement est journalisé dans le journal du projet. Une alerte disparaît d'elle-même quand sa cause disparaît (l'agent reprend, l'exécution se termine).

Les seuils se règlent dans `settings.json`, bloc `stall_alerts` (`enabled`, `no_progress_minutes`, `repeated_error_count`, `loop_near_max`, `human_wait_hours`), **indépendant du concierge** : les règles marchent sans lui. Si le concierge est actif, il la lit avec la fiche et ajoute une explication ; il peut aussi la classer « pas d'inquiétude » (ex. une longue compilation normale) : l'alerte reste visible, mais sans notification.

### Ce qu'il produit
1. **Le point du jour** : un texte court en tête de l'Accueil, chaque jour à l'heure choisie (défaut 9 h) et sur le bouton « Faire le point ». Si le service ne tournait pas à cette heure-là, le point est fait au premier démarrage qui suit, une seule fois par jour. Le point couvre ce qui s'est passé **depuis le point précédent** (ou les dernières 24 h pour le premier). Les tâches citées sont des liens (`[titre](task:<projet>/<tâche>)`) que l'interface rend cliquables. Sans concierge, l'Accueil garde sa ligne de résumé calculée sans LLM. Exemple : « Depuis hier soir : 3 tâches finies (2 PR prêtes). 2 décisions t'attendent, dont une depuis 6 h. *Export PDF* tourne en rond : même erreur de test 4 fois. Codex est en pause jusqu'à 14 h. » Chaque phrase renvoie à la tâche concernée.
2. **Les alertes** : une carte « Tâche coincée » dans la boîte de réception, avec la règle déclenchée, l'explication du concierge et des boutons qui existent déjà ailleurs (Ouvrir, Envoyer un message à l'agent, Annuler l'exécution). Le concierge n'appuie sur aucun de ces boutons.
3. **Les notes sur les décisions** : sur chaque élément de la boîte de réception (question d'agent, `ask_human`, boucle au maximum, échec d'étape, relecture), une **note du concierge** s'affiche au-dessus : le contexte en 3 lignes, les options, la **recommandation** avec sa raison, et un niveau de confiance (faible / moyen / fort). Le bouton « Prendre cette réponse » remplit la réponse ; l'humain la relit et l'envoie. Pour une **permission**, la note explique seulement ce que fait la commande et ce qu'elle risque : jamais de recommandation.
4. **Les brouillons de tâches** : l'humain écrit une idée vague (« le PDF coupe les tableaux »). Le concierge propose le projet, un titre, une description, des critères de réussite et une orchestration. Le bouton ouvre l'écran de nouvelle tâche pré-rempli ; l'humain relit et enregistre (même chemin que « Créer une tâche » du chat, §9).
5. **Les réponses aux questions** : un panneau « Demander au concierge » (ex. « Où en est le site web ? », « Qu'est-ce qui a échoué cette nuit ? »). Il ne répond qu'à partir des fiches et des artefacts : il ne voit pas le code.

### Niveaux d'autonomie
Réglage `autonomy`, sur la machine, et restreignable par projet :
- **`inform`** : point du jour, alertes, réponses aux questions. Aucune note sur les décisions.
- **`suggest`** (défaut) : `inform` + notes sur les décisions + brouillons de tâches. L'humain décide toujours.
- **`act`** : `suggest` + des actions faites seul, **uniquement** dans une liste fermée, chacune activée à part (`act_actions`) :
  - `retry_transient` : relancer **une fois** une étape échouée sur une erreur passagère (réseau, délai dépassé du harnais, plantage du processus), depuis son point de sauvegarde ;
  - `extra_loop_turn` : répondre « Un tour de plus » **une fois** à une boucle au maximum, si le dernier verdict a moins de points que le précédent.

  La liste ne s'agrandit que par une nouvelle version de cette spec.

**Jamais**, dans aucun mode : répondre à une permission, valider une relecture (`human_gate` de type `review`), répondre à une question d'agent (`ask_human`, `ask_parent` escaladée), pousser du code, créer une PR, annuler, revenir en arrière, fermer une tâche, lancer un chantier, lancer une tâche. Ce sont des décisions humaines (§8, « Questions d'un chantier »).

Règles du mode `act` :
- chaque action est journalisée avec l'acteur `concierge` et sa raison, visible dans l'activité de la tâche avec une icône dédiée ;
- elle déclenche une notification (« Le concierge a relancé l'étape *tests* de *Export PDF* : erreur réseau ») ;
- une tâche marquée « contenu externe » (§5) n'a jamais d'action automatique : le concierge y reste en `suggest`.

### Sécurité
- **Injection de prompt** : le concierge lit des textes écrits par des agents, et des tâches qui viennent parfois d'un ticket public. Ses consignes traitent ces textes comme des **données**, jamais comme des ordres. Le vrai garde-fou est ailleurs : ses seuls effets possibles sont des notes affichées à l'humain et la liste fermée du mode `act`, vérifiée par le service (pas par le modèle).
- `act` est refusé par le serveur MCP si le mode n'est pas `act`, si l'action n'est pas cochée, ou si la cible ne remplit pas la condition (ex. `retry_transient` sur une erreur de test, ou déjà relancée une fois).
- Interrupteur général « Couper le concierge » dans les réglages et dans la barre de l'Accueil.

### Stockage
- Le concierge vit dans le **dossier de données**, jamais dans le dossier racine : `<données>/concierge/events.jsonl` (réveils, points du jour, alertes, actions, consommation) et `<données>/concierge/notebook.md` (carnet).
- Une note sur une décision d'un projet est écrite **une seule fois**, dans le journal **de ce projet** (événement `ConciergeNoteAdded`, avec l'élément de la boîte de réception visé). Une action `act` aussi (avec l'acteur `concierge`). Aucune ligne dans deux fichiers.
- Quand l'humain répond à une décision qui avait une note, l'événement de réponse dit si la réponse **suit** la recommandation. Cela donne le **taux d'accord** par type de décision et par modèle (§14, statistiques).

### Réglages
- Machine (`settings.json`, bloc `concierge`) : `autonomy`, `act_actions`, `digest_time`, `daily_token_budget`. Les seuils des règles de blocage sont dans le bloc `stall_alerts` (voir « Règles de blocage »).
- Projet (`projet.yaml`, bloc `concierge`) : peut seulement **restreindre** (ex. `autonomy: inform` sur un projet sensible, ou `enabled: false`). Jamais élargir.
- L'agent lui-même (harnais, modèle, effort, remplaçant, consignes) : `agents/concierge.yaml`, modifiable à la main ou depuis la page Réglages › Concierge. Un seul concierge pour toute l'installation : un projet ne peut pas changer son harnais ni son modèle.

### Interface
- **Accueil** : le point du jour en haut, repliable, avec la date de sa production et le bouton « Faire le point ».
- **Boîte de réception** : la note du concierge au-dessus de chaque décision, avec « Prendre cette réponse » ; les alertes « Tâche coincée ».
- **Panneau « Demander au concierge »** : un champ de question et les réponses, sur le modèle du chat libre (§9).
- **Activité d'une tâche** : les actions du concierge, avec leur icône et leur raison.
- **Réglages** : une page Concierge : activer / couper, **harnais et modèle** (listes, comme à la création d'un chat, §9), effort, remplaçant, niveau, actions, heure du point, budget, seuils, consommation du jour. Un lien « Ouvrir dans mon éditeur » ouvre `agents/concierge.yaml` pour les consignes.
- **Mobile [V1.2]** : le point du jour devient la première vue.

### Découpage (chaque étape est utilisable seule)
**Première version du concierge = étapes 1 à 3** : le suivi (point du jour, tâches coincées) et la préparation des décisions, livrés ensemble.

1. **Règles de blocage + alertes, sans LLM.** Utile même sans concierge.
2. **Point du jour** (mode `inform`) : fiches, réveil planifié, carnet, budget.
3. **Notes sur les décisions** (mode `suggest`) + mesure du taux d'accord.

Ensuite :

4. **Brouillons de tâches et questions.**
5. **Mode `act`**, seulement quand le taux d'accord mesuré à l'étape 3 est bon.

### Points ouverts
- Quel taux d'accord rend le mode `act` raisonnable ? À fixer après quelques semaines de mesures.
- Le concierge consomme le même abonnement que les agents qui codent. Faut-il un harnais / compte réservé, ou la priorité basse suffit-elle ?
- Taille maximale d'une fiche et de `overview` pour qu'un petit modèle reste précis avec 30 tâches ouvertes.
- Langue du point du jour : celle de l'interface (`language`), à vérifier pour chaque modèle léger.
