//! The files of the demo repositories, and what the lots changed in them.

use std::collections::BTreeMap;

/// What a demo file holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Body {
    Text(&'static str),
    Binary,
    Large(u64),
}

/// The files of a repository, by path.
pub(super) type Tree = BTreeMap<&'static str, Body>;

/// Paths git ignores in the demo repositories: whole folders end with `/`.
const IGNORED: [&str; 3] = ["node_modules/", "dist/", ".env"];

pub(super) fn is_ignored(path: &str) -> bool {
    IGNORED.iter().any(|rule| match rule.strip_suffix('/') {
        Some(folder) => path == folder || path.starts_with(rule),
        None => path == *rule,
    })
}

const PROGRAMME: &str = r#"import { useEffect, useState } from "react";
import { loadSessions } from "../sessions/loader";
import type { Session } from "../sessions/types";
import { Card } from "inwink-ui";

/** Le programme de l'événement, jour par jour. */
export function Programme({ eventId }: { eventId: string }) {
  const [sessions, setSessions] = useState<Session[]>([]);

  useEffect(() => {
    void loadSessions(eventId).then(setSessions);
  }, [eventId]);

  return (
    <main className="programme">
      <h1>Programme</h1>
      {sessions.map((session) => (
        <Card key={session.id} title={session.title} detail={session.room} />
      ))}
    </main>
  );
}
"#;

const SPEAKERS: &str = r#"import { useSpeakers } from "../sessions/loader";
import { Card } from "inwink-ui";

/** Les intervenants, par ordre alphabétique. */
export function Speakers({ eventId }: { eventId: string }) {
  const speakers = useSpeakers(eventId);
  return (
    <main className="speakers">
      {speakers.map((name) => (
        <Card key={name} title={name} />
      ))}
    </main>
  );
}
"#;

const LOADER: &str = r#"import { api } from "../app/api";
import type { Session } from "./types";

async function fetchSessions(eventId: string): Promise<Session[]> {
  const answer = await api.get(`/events/${eventId}/sessions`);
  return answer.items;
}

/** Les sessions d'un événement. */
export function loadSessions(eventId: string): Promise<Session[]> {
  return fetchSessions(eventId);
}

export function useSpeakers(eventId: string): string[] {
  return api.cached(`/events/${eventId}/speakers`) ?? [];
}
"#;

const LOADER_LOT_6: &str = r#"import { api } from "../app/api";
import { remember } from "./cache";
import type { Session } from "./types";

async function fetchSessions(eventId: string): Promise<Session[]> {
  const answer = await api.get(`/events/${eventId}/sessions`);
  return answer.items;
}

/** Les sessions d'un événement, lues une seule fois. */
export function loadSessions(eventId: string): Promise<Session[]> {
  return remember(eventId, () => fetchSessions(eventId));
}

export function useSpeakers(eventId: string): string[] {
  return api.cached(`/events/${eventId}/speakers`) ?? [];
}
"#;

const SESSION_CACHE: &str = r#"import type { Session } from "./types";

/** Durée de vie d'une liste en mémoire. */
const LIFETIME_MS = 5 * 60 * 1000;

const lists = new Map<string, { at: number; sessions: Promise<Session[]> }>();

/** La liste déjà demandée, ou celle que `load` va chercher. */
export function remember(
  eventId: string,
  load: () => Promise<Session[]>,
): Promise<Session[]> {
  const known = lists.get(eventId);
  if (known && Date.now() - known.at < LIFETIME_MS) {
    return known.sessions;
  }
  const sessions = load();
  lists.set(eventId, { at: Date.now(), sessions });
  return sessions;
}
"#;

const SESSION_CACHE_TEST: &str = r#"import { expect, test, vi } from "vitest";
import { remember } from "../src/sessions/cache";

test("la liste est lue une seule fois", async () => {
  const load = vi.fn().mockResolvedValue([]);
  await remember("salon", load);
  await remember("salon", load);
  expect(load).toHaveBeenCalledTimes(1);
});
"#;

const TYPES: &str = r#"export interface Session {
  id: string;
  title: string;
  room: string;
  startsAt: string;
  endsAt: string;
}
"#;

const BOOT: &str = r#"import { createRoot } from "react-dom/client";
import { Menu } from "./menu";
import { Router } from "./router";
import { loadFonts } from "./fonts";
import { startTracking } from "./tracking";

/** Démarre l'application. */
export async function boot(root: HTMLElement) {
  await loadFonts();
  await startTracking();
  await Menu.load();
  createRoot(root).render(Router());
}

window.addEventListener("load", () => {
  const root = document.getElementById("app");
  if (root) {
    void boot(root);
  }
});
"#;

const BOOT_LOT_5: &str = r#"import { createRoot } from "react-dom/client";
import { later } from "./later";
import { Router } from "./router";
import { loadFonts } from "./fonts";

/** Démarre l'application : la page d'abord, le reste après. */
export async function boot(root: HTMLElement) {
  await loadFonts();
  createRoot(root).render(Router());
  later(() => import("./menu").then(({ Menu }) => Menu.load()));
}

window.addEventListener("DOMContentLoaded", () => {
  const root = document.getElementById("app");
  if (root) {
    void boot(root);
  }
});
"#;

const LATER: &str = r#"/** Lance un travail quand le navigateur n'a plus rien à faire. */
export function later(work: () => unknown) {
  if ("requestIdleCallback" in window) {
    window.requestIdleCallback(() => void work());
  } else {
    setTimeout(work, 200);
  }
}
"#;

const MENU: &str = r#"import { api } from "./api";

export const Menu = {
  entries: [] as string[],

  async load() {
    this.entries = await api.get("/menu");
  },
};
"#;

const MENU_LOT_5: &str = r#"import { api } from "./api";

export const Menu = {
  entries: [] as string[],
  ready: false,

  /** Le menu arrive après la page : `ready` dit quand l'afficher. */
  async load() {
    this.entries = await api.get("/menu");
    this.ready = true;
  },
};
"#;

const ROUTER: &str = r#"import { Programme } from "../pages/programme";
import { Speakers } from "../pages/speakers";

export function Router() {
  const [, eventId, page] = location.pathname.split("/");
  return page === "speakers" ? (
    <Speakers eventId={eventId} />
  ) : (
    <Programme eventId={eventId} />
  );
}
"#;

const ROUTER_LOT_5: &str = r#"import { lazy, Suspense } from "react";

const Programme = lazy(() => import("../pages/programme"));
const Speakers = lazy(() => import("../pages/speakers"));

export function Router() {
  const [, eventId, page] = location.pathname.split("/");
  return (
    <Suspense fallback={null}>
      {page === "speakers" ? (
        <Speakers eventId={eventId} />
      ) : (
        <Programme eventId={eventId} />
      )}
    </Suspense>
  );
}
"#;

const API: &str = r#"const answers = new Map<string, unknown>();

export const api = {
  async get(path: string) {
    const response = await fetch(`/api${path}`);
    const answer = await response.json();
    answers.set(path, answer);
    return answer;
  },

  cached(path: string) {
    return answers.get(path) as never;
  },
};
"#;

const TRACKING: &str = r#"import { api } from "./api";

/** Prévient l'outil de mesure que l'application démarre. */
export async function startTracking() {
  await api.get("/tracking/start");
}
"#;

const FONTS: &str = r#"export async function loadFonts() {
  await document.fonts.load("16px Inter");
}
"#;

const AUDIT: &str = "# Audit de performance\n\n\
| Point | Avant | Objectif |\n\
|-------|-------|----------|\n\
| Démarrage de l'application | 4,1 s | 2 s |\n\
| Chargement du programme | 1,8 s | 0,5 s |\n\
| Poids des images | 6,2 Mo | 1 Mo |\n";

/// The report once lot 6 is done: with a diagram.
const AUDIT_LOT_6: &str = "# Audit de performance\n\n\
Le programme se charge **une seule fois** : les pages demandent la liste au cache, jamais au \
service.\n\n\
```mermaid\n\
flowchart LR\n\
  programme[Page Programme] --> cache{Déjà en mémoire ?}\n\
  speakers[Page Intervenants] --> cache\n\
  cache -->|oui| liste[La liste]\n\
  cache -->|non| service[(Service)]\n\
  service --> liste\n\
```\n\n\
## Mesures\n\n\
| Point | Avant | Objectif | Après |\n\
|-------|-------|----------|-------|\n\
| Démarrage de l'application | 4,1 s | 2 s | |\n\
| Chargement du programme | 1,8 s | 0,5 s | 0,4 s |\n\
| Poids des images | 6,2 Mo | 1 Mo | |\n\n\
## À faire\n\n\
- [x] Garder la liste des sessions cinq minutes\n\
- [ ] Mesurer sur un téléphone, avec `npm run mesure`\n";

const FRONT_README: &str = "# Inwink Front\n\nLe site public des événements.\n\n\
```sh\nnpm install\nnpm run dev\n```\n";

const FRONT_PACKAGE: &str = r#"{
  "name": "inwink-front",
  "private": true,
  "scripts": {
    "dev": "vite",
    "build": "vite build",
    "test": "vitest run"
  },
  "dependencies": {
    "inwink-ui": "^3.2.0",
    "react": "^19.0.0",
    "react-dom": "^19.0.0"
  }
}
"#;

/// `inwink-front` on `main`: lots 1 to 4 are in.
pub(super) fn front() -> Tree {
    BTreeMap::from([
        (".env", Body::Text("API_URL=http://localhost:5000\n")),
        (".gitignore", Body::Text("node_modules/\ndist/\n.env\n")),
        ("README.md", Body::Text(FRONT_README)),
        ("dist/index.html", Body::Text("<!doctype html>\n")),
        ("docs/perf/audit.md", Body::Text(AUDIT)),
        (
            "node_modules/react/index.js",
            Body::Text("module.exports = {};\n"),
        ),
        ("package.json", Body::Text(FRONT_PACKAGE)),
        ("public/images/accueil.webp", Body::Binary),
        ("public/images/plan-du-salon.svg", Body::Large(3_481_600)),
        ("public/logo.png", Body::Binary),
        ("src/app/api.ts", Body::Text(API)),
        ("src/app/boot.ts", Body::Text(BOOT)),
        ("src/app/fonts.ts", Body::Text(FONTS)),
        ("src/app/menu.ts", Body::Text(MENU)),
        ("src/app/router.tsx", Body::Text(ROUTER)),
        ("src/app/tracking.ts", Body::Text(TRACKING)),
        ("src/pages/programme.tsx", Body::Text(PROGRAMME)),
        ("src/pages/speakers.tsx", Body::Text(SPEAKERS)),
        ("src/sessions/loader.ts", Body::Text(LOADER)),
        ("src/sessions/types.ts", Body::Text(TYPES)),
        ("tsconfig.json", Body::Text("{\n  \"strict\": true\n}\n")),
    ])
}

/// What lot 5 committed, then what its agent has not committed yet.
pub(super) fn lot_5(tree: &mut Tree) -> Tree {
    tree.insert("src/app/boot.ts", Body::Text(BOOT_LOT_5));
    tree.insert("src/app/router.tsx", Body::Text(ROUTER_LOT_5));
    let mut work = tree.clone();
    work.insert("src/app/later.ts", Body::Text(LATER));
    work.insert("src/app/menu.ts", Body::Text(MENU_LOT_5));
    work.remove("src/app/tracking.ts");
    work
}

/// What lot 6 committed.
pub(super) fn lot_6(tree: &mut Tree) {
    tree.insert("docs/perf/audit.md", Body::Text(AUDIT_LOT_6));
    tree.insert("src/sessions/cache.ts", Body::Text(SESSION_CACHE));
    tree.insert("src/sessions/loader.ts", Body::Text(LOADER_LOT_6));
    tree.insert("tests/sessions.test.ts", Body::Text(SESSION_CACHE_TEST));
}

const CARD: &str = r#"import "./card.css";

export interface CardProps {
  title: string;
  detail?: string;
}

export function Card({ title, detail }: CardProps) {
  return (
    <article className="card">
      <h2>{title}</h2>
      {detail && <p>{detail}</p>}
    </article>
  );
}
"#;

const CARD_EDITED: &str = r#"import { memo } from "react";
import "./card.css";

export interface CardProps {
  title: string;
  detail?: string;
}

/** Une longue liste ne redessine que les cartes qui changent. */
export const Card = memo(function Card({ title, detail }: CardProps) {
  return (
    <article className="card">
      <h2>{title}</h2>
      {detail && <p>{detail}</p>}
    </article>
  );
});
"#;

const BUTTON: &str = r#"import type { ButtonHTMLAttributes } from "react";

export function Button(props: ButtonHTMLAttributes<HTMLButtonElement>) {
  return <button type="button" {...props} />;
}
"#;

const COLORS: &str = r##"export const colors = {
  brand: "#e8a317",
  text: "#1d1b16",
  paper: "#fffdf7",
};
"##;

/// `inwink-ui` on `main`.
pub(super) fn ui() -> Tree {
    BTreeMap::from([
        (".gitignore", Body::Text("node_modules/\ndist/\n")),
        (
            "README.md",
            Body::Text("# Inwink UI\n\nLes composants partagés des sites.\n"),
        ),
        (
            "node_modules/react/index.js",
            Body::Text("module.exports = {};\n"),
        ),
        (
            "package.json",
            Body::Text("{\n  \"name\": \"inwink-ui\",\n  \"version\": \"3.2.0\"\n}\n"),
        ),
        ("src/components/button.tsx", Body::Text(BUTTON)),
        (
            "src/components/card.css",
            Body::Text(".card {\n  padding: 16px;\n}\n"),
        ),
        ("src/components/card.tsx", Body::Text(CARD)),
        ("src/theme/colors.ts", Body::Text(COLORS)),
    ])
}

/// The edit in progress in `inwink-ui`.
pub(super) fn ui_edited(tree: &Tree) -> Tree {
    let mut work = tree.clone();
    work.insert("src/components/card.tsx", Body::Text(CARD_EDITED));
    work
}

/// The e-mails of the task whose points are in every state: one is on lines 42 and 43.
pub(super) fn mails() -> Tree {
    let mut tree = small();
    let layout = Body::Text(include_str!("layout.html"));
    tree.insert("src/mails/layout.html", layout);
    tree
}

/// The files of any other demo repository.
pub(super) fn small() -> Tree {
    BTreeMap::from([
        (".gitignore", Body::Text("dist/\n")),
        ("README.md", Body::Text("# Démo\n\nUn projet de la démo.\n")),
        ("dist/main.js", Body::Text("start();\n")),
        (
            "src/app/main.ts",
            Body::Text("import { start } from \"./start\";\n\nstart();\n"),
        ),
        (
            "src/app/start.ts",
            Body::Text("export function start() {\n  console.log(\"prêt\");\n}\n"),
        ),
    ])
}
