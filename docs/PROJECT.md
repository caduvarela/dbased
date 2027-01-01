# DBased — Project Documentation

Single source of truth for the DBased project: the Constitution (why, and
what kind of project this is) and the Architecture Decisions (what was
decided, and how it works).

---

## How to read this document

- **Part A, Constitution.** Durable principles and philosophy. Changes
  rarely, and only deliberately.
- **Part B, Architecture Decisions.** Concrete technical decisions, each
  written as **Decision / Why / Trade-off**. Grows as the project evolves.
- If Part A and Part B ever appear to disagree, Part B wins on technical
  specifics (it carries the detailed reasoning), and Part A wins on
  philosophy and pillars.
- Part B closes with **Open Decisions**, listing what is resolved and what
  still needs a human call, and with **Part 8**, which traces every
  philosophy in Part A to the decisions that serve it and names the places
  where a decision knowingly trades against one.

This document supersedes two earlier, separate drafts: the original
Constitution (which specified Tauri and Preact for the UI) and a later note
exploring Qt Widgets. Both UI directions were superseded by **GPUI plus
gpui-component** after evaluation, documented in Part B, Part 0. Nothing
here is silently rewritten: superseded choices are marked as such, with the
reasoning kept, rather than deleted.

### Revision log

- **2026-11-15 — Ecosystem re-verification.** Every technology choice was
  re-checked against live sources (crates.io, GitHub, release notes) because
  the first draft was written long before implementation started. Result:
  no core choice was overturned (GPUI + gpui-component, sqlx, Rust core), but
  many specifics changed. Sections touched are marked
  **(revised 2026-11)**. Summary of what changed:
  - GPUI is now consumed from crates.io with exact pins (via the `gpui-pre`
    snapshot that gpui-component requires), not from git commits (0.1).
  - gpui-component moved to `longbridge/gpui-kit`; Dock is confirmed, Tiles was
    not found in 0.9.x (0.4, 6.3).
  - Multi-cursor now exists upstream; OPEN-6 shrinks to finishing touches.
  - sqlx moved to 0.9: dynamic SQL needs `AssertSqlSafe`, TLS feature naming
    changed, and cancel-safety bugs mean a cancelled connection is discarded
    (1.2, 3.2; refined by the spike entry below).
  - Each editor tab gets a dedicated session, not a pooled one (2.2, 9.1).
  - SQL handling is a hybrid: an in-house tokenizer for splitting, parameters
    and cursor position, `sqlparser` for ASTs (4.2, 9.3, new 2.7).
  - keyring 4 split into `keyring-core` plus per-platform stores (5.1);
    `directories` is replaced by `etcetera` (5.2).
  - A week-one spike was added as a gate before building the real UI (Part 10).
- **2026-11 — Week-one spike, items 6-8** (live Postgres 17 / MySQL 8.4,
  sqlx 0.9.0). Sections marked **spike** or **revised after spike**:
  - Cancel: explicit side-connection cancel, then drain; a session is kept after
    a clean cancel (health-checked) and closed only on unknown protocol state.
    This reverses "discard after every cancel" (3.2).
  - Editor sessions are opened outside the pool (2.2, 9.1).
  - Ad-hoc SQL runs one statement per `raw_sql` call over the text protocol
    (1.2, 2.3, 2.5, 9.2).
  - The in-house scanner is the only lexer; `sqlparser`'s tokenizer is a test
    oracle (2.7).
  - Keyring wiring decided for Linux; TLS verify modes still to verify (5.1, 5.3).
- **2026-11 — Week-one spike, items 1-5 (GUI)** (X11, AMD GPU,
  gpui-component 0.9.1). Sections marked **(revised 2026-11, spike)**:
  - The Table virtualizes rows and is kept; grid frame-budget rules, loading
    cells, and Core-driven export and sort (6.3, 3.3).
  - Editor used as provided; `tree-sitter-sql` feature and a direct
    `gpui-base` pin in `ui` only; large-file warning; memory is a watch item
    (0.1, 0.4, 6.1).
  - Dock: no Tiles, floating or detach. Result tabs stay in the bottom dock;
    detached windows are Later (0.4, 9.2). Layout persists as an opaque JSON
    file per workspace (5.2).
  - Gate passed for starting the real UI, with scheduled checks left (Part 10).
- **2026-11 — Human testing on X11/MATE.** Sections marked
  **(revised 2026-11, human test)**:
  - Grid end-of-list check passed; Latin input, dead keys and paste work;
    CJK and Wayland still pending (Part 10).
  - The editor must take focus on open and tab activation (6.1); shortcut
    tests go through the real keymap (7.1).
  - Emoji hotkeys depend on an XIM input method; `Ctrl+.` stays bound to
    upstream code actions (VS Code-consistent), and a DBased emoji/symbol
    picker is low priority, command palette only (6.1).
- **2026-11 — Editor UX and Later features.** Sections marked
  **(revised 2026-11, editor UX)** or **(new 2026-11)**:
  - The default keymap preset is VS Code-like (VS Code Windows mapping on
    every OS, confirmed), with desktop-grab notes and the upstream gap list
    (9.4, OPEN-6).
  - Smart multi-cursor, syntax-aware, on by default; the scanner will move to
    a shared pure crate (9.4.1, 1.3, 2.7).
  - Fragment debugging grows into a step-by-step debug mode with a block
    tree, per-step row counts and read-only safety (9.5).
  - New: SQL formatting with portable, deterministic style files (9.6).
  - New: explain visualization over a common plan model, with rollback and
    confirmation for `EXPLAIN ANALYZE` of non-reads (9.7).
- **2026-11 — Core service layer.** New Part 11 **(new 2026-11)**:
  - The MVP `Command` / `Event` contract, UI-allocated request and tab ids,
    one terminal event per request; serde leaves `commands`, passwords travel
    as `SecretString`.
  - The cross-seam channel is `async-channel` (runtime-agnostic, already in
    the tree), refining 0.3; tokio channels stay inside `core`.
  - Dispatcher plus one actor per tab; scripts are split in the Core, so only
    single statements reach `raw_sql`; rows stay in the Core buffer and the
    UI pulls windows; coalesced progress events; shutdown on channel close.
  - A pure `FakeCore` behind a `commands` feature for UI work and tests; a
    five-step implementation plan; product calls listed in Open decisions.
- **2026-12 — SQLite joins the MVP.** Product decision: SQLite becomes a
  target database alongside PostgreSQL and MySQL, implemented after
  csv-export and mysql-driver were merged into the app (done 2026-12). It
  stays separate from the internal history store (5.2). Sections touched are
  marked **(revised 2026-12)**; the design is the new Part 12:
  - MVP Scope, Quick reference, Technology Stack, 1.2, 1.3, 2.1, 2.5, 2.7,
    3.2, 5.1, 5.2, Part 7, 11.1 and 11.5 now name SQLite. Four product calls
    are listed as OPEN-10 to OPEN-13.
  - A connection is a file path plus a read-only flag: no host, TLS or
    password. `ConnectionSettings` splits into a server and a file endpoint
    (12.2).
  - Cancel is an in-process interrupt through sqlx's safe progress handler;
    `sqlite3_interrupt` would need `unsafe` and is not used (12.4).
  - The driver tracks transaction state with a `BEGIN` probe and reports
    when SQLite rolled back an open transaction by itself (12.5).
  - Bundled SQLite, sqlx feature narrowed to `sqlite-bundled` (12.1).
  - SQLite driver tests need no Docker and run in the default suite (12.12).
  - Recorded in 11.2: the implementation deviations found by the execution
    review.
- **2026-12 — Simple row editing.** New Part 13 **(new 2026-12)** turns 2.6
  into a mechanism: browse tabs opened from the explorer, row identity per
  driver (SQLite `rowid` with a full-row match), text editing converted by
  the server, staging in the UI, one previewable transaction per apply with
  an exactly-one-row check per statement, a reload after commit, the
  contract additions and a seven-step plan. Three product calls are listed
  as OPEN-14 to OPEN-16.
- **2026-12 — App wiring of SQLite and the browse contract.** 12.13 steps
  2 to 6 and Part 13 step 1 are done (the manual SQLite run is pending),
  OPEN-11 is implemented, metadata asked for while a connection is opening
  now waits for it (11.2, 11.4), and a MySQL `CALL` limit is recorded (9.2).
- **2026-12 — Global search.** New Part 14 **(new 2026-12)**: one box
  (`Ctrl+K` / `Ctrl+P`, `Ctrl+Shift+P` for commands only) over commands, tabs,
  connections and objects, fed by a name index per connection. `Ctrl+K` stops
  being a chord prefix (9.4). Three product calls are listed as OPEN-17 to
  OPEN-19.
- **2026-12 — Autocomplete joins the MVP.** New Part 15 **(new 2026-12)**: table
  and column names while typing, computed in memory on each edit, never waiting
  for the database. Tables come from Part 14's index, now also loaded for editor
  tabs; columns are loaded per table as soon as a statement names it. A tolerant
  context finder joins `dbased-sql`, and the popup is ours, because the upstream
  one cannot keep a selection, show a status or accept with `Tab`. Three product
  calls are listed as OPEN-20 to OPEN-22.
- **2026-12 — Menu bar, settings and two languages.** Product owner: options
  were hard to find, the theme choice above all. A menu bar with words now
  holds every action, a small settings dialog holds appearance and language,
  the overflow menus gave way to right-click menus, and English and Brazilian
  Portuguese join the MVP (6.4, 6.6, 5.2, 9.4, MVP Scope).
- **2026-12 — Environments, folders and a saved session.** Product owner, for
  version 0.1. New Part 16 (a connection can be Development, Staging, Production or
  custom, shown everywhere, and Production confirms possible writes, also enforced by
  the Core), Part 17 (one level of folders in the explorer) and Part 18 (tabs and
  typed SQL survive a crash, in plain files), all **(new 2026-12)**. The Core becomes
  the only writer of `config.toml` (5.2). Three product calls are listed as OPEN-23
  to OPEN-25.
- **2026-12 — Core side of Parts 16 to 18 (E1 to E4 of 18.8).** OPEN-23 to OPEN-25
  follow their recommendations. A connection id is never reused (11.1), an empty
  `config.toml` is damage (5.2), and `session::open` takes the restore setting
  (18.7). Smaller refinements are marked where they apply.
- **2026-12 — Table details and DDL.** Product owner, for version 0.2. New Part 19
  **(new 2026-12)**: the browse tab gains Columns, Indexes, Keys, Triggers and DDL views,
  loaded one by one. MySQL and SQLite return their own DDL; Postgres DDL is rebuilt from
  the catalog, lists what it could not represent, and is proven by a round trip judged by
  `pg_dump`. Three product calls are listed as OPEN-26 to OPEN-28.
- **2026-12 — Query history.** For version 0.2. New Part 20 **(new 2026-12)**: a dialog
  (`Ctrl+Shift+H`) finds past runs and reopens them in a new tab, never running them. One
  entry per run, repeats merged, in a Core-owned SQLite file in the state directory
  (5.2), searched with `LIKE`, written after the run without delaying it. Four product
  calls are listed as OPEN-29 to OPEN-32; their recommendations apply meanwhile.
- **2026-12 — Faster result grid.** For version 0.2. New Part 21 **(new 2026-12)**: a
  profile of the grid's frames (cost grows with every visible cell, and the p95 is the frame
  after a present), then honest numbers, cached window bars and a body that paints its own
  cells, with a gate after each step. Two product calls are listed as OPEN-33 and OPEN-34.
- **2026-12 — Grid selection and copy.** Product owner, for version 0.2. New Part 22
  **(new 2026-12)**: ranges of cells, whole rows and columns, a row number gutter, and Copy As
  (headers, CSV, JSON, Markdown, INSERT, IN list) built by the Core from its buffer, up to
  10 MB. An INSERT never guesses its table. Selection waits for the painted body, so G3 and
  G4 of Part 21 are now certain (21.4). Four product calls are listed as OPEN-35 to OPEN-38.
- **2026-12 — Value viewer.** For version 0.2. New Part 23 **(new 2026-12)**: a panel at the
  right of the grid (`F7`) shows the active cell laid out, as an image or as hex, always says
  how, and saves or opens it. The grid stops loading whole values (23.4). Five product calls
  are listed as OPEN-45 to OPEN-49.
- **2026-12 — Verified servers and SSH tunnels.** For version 0.3. New Part 28 **(new 2026-12)**:
  new connections check who the server is, saved ones do not change; one SSH tunnel per connection
  through `russh`, with a private socket and no silent host keys. Six product calls are listed as
  OPEN-50 to OPEN-55.
- **2026-12 — Query parameters.** For version 0.3. New Part 29 **(new 2026-12)** replaces 9.3:
  `:name` is asked for when it runs, bound and never pasted, with rows still in the server's
  text; reads run again with the same values, writes always show them. Five product calls are
  listed as OPEN-56 to OPEN-60.
- **2026-12 — Several cursors.** For version 0.3. New Part 30 **(new 2026-12)**: `Ctrl+D` and three
  companions over the selections the library already holds, after updating it, because undo with several
  cursors is slow in the pinned version. Four product calls are listed as OPEN-61 to OPEN-64.
- **2026-12 — What DBased leaves on a server.** Product owner. New Part 31 **(new 2026-12)**: measured on
  the server; idle connections are given back, a dead session is replaced before a run, and nothing that
  was sent runs again. 2.2, 26.1, 26.3 and 28.6 point to it; `pause_seconds` goes from 120 to 30.
- **2026-12 — Finding your way and sharing.** For version 0.4. New Part 33 **(new 2026-12)**: foreign keys
  as links, the rest of the tree, connections in a file, background tasks, signed updates, river style and
  what 0.3 left over. Ten product calls are listed as OPEN-65 to OPEN-74.
- **2027-01 — Execution plan.** For version 0.5. New Part 34 **(new 2027-01)**, checked on real servers: why a query is
  slow, in sentences over a tree of steps; plain plans can write, so the server fences them too. Settles 9.7. Five
  product calls are listed as OPEN-75 to OPEN-79.
- **2027-01 — Changing tables.** For version 0.5. New Part 35 **(new 2027-01)**: columns, indexes and keys are edited in
  the lists of Part 19, with the SQL always in sight; the Core writes it and runs exactly what was shown. Part 19 is no
  longer read-only. Its five product calls (OPEN-85 to OPEN-89) are answered.
- **2026-12 — Our own title bar.** Product owner: a slim bar that hides the menu
  behind a button, as the Zed editor does. It replaces the system's title bar
  and the menu row (6.4).

---

## Quick reference

| | |
|---|---|
| **Vision** | The SQL client developers enjoy using every day. Best experience, not most features. |
| **Language** | Rust (stable, pinned by `rust-toolchain.toml`), workspace of `commands`, `core`, `ui`, `app` |
| **UI** | GPUI + gpui-component. Native, GPU-accelerated, no webview. Contained to the `ui` crate. Exact-pinned from crates.io. |
| **Async** | `tokio`, confined to `core` |
| **Database access** | `sqlx` 0.9 (runtime API, `AssertSqlSafe` for user SQL), PostgreSQL + MySQL + SQLite for MVP *(revised 2026-12)* |
| **SQL handling** | In-house tokenizer (split, parameters, cursor) + `sqlparser` (AST, DDL classification) |
| **Config storage** | TOML (human-facing, written only by `core`) + plain files (saved session, Part 18) + SQLite via sqlx (history) + OS keychain via `keyring-core` stores (credentials) |
| **Result loading** | Ad-hoc queries: bounded buffer in Core. Table browse: keyset pagination, continuous scroll. |
| **Editing** | Table-browse only. Tiered key resolution (PK/unique → read-only → explicit all-columns opt-in). Staged in the UI, applied in one transaction (Part 13). |
| **Docking / Grid / Editor** | gpui-component's Dock / virtualized Table / native code editor (multi-cursor exists upstream; Ctrl+D family built in-house, upstream-first) |
| **Status** | See Part B, Open Decisions, and Part 10 (week-one spike). |

---

## Table of contents

**Part A — Project Constitution**
Overview · Vision · Core Pillars · Product Philosophy · Project Organization ·
Dependency Direction · Core Independence · Own Components · Technological
Independence · MVP Scope · Technology Stack · High Level Architecture ·
Workspace Model · Communication Model · Jobs · Metadata · Result Loading ·
Drivers · Explorer · UX Guidelines · Command Palette · Search · Performance
Goals · Logging · Configuration · Future Features · Code Style · Naming ·
Functions · Readability · Comments · Error Handling · Architecture
Principles · Dependencies · Testing · Commits · Commit Frequency · Pull
Requests · Session Handoff · Refactoring · Development Behavior · Final
Principle

**Part B — Architecture Decisions**
Part 0, UI Platform · Part 1, Foundations · Part 2, The Data Path · Part 3,
Jobs, Cancellation, Errors · Part 4, Metadata and Explorer · Part 5,
Persistence and Security · Part 6, Frontend (GPUI) · Part 7, Testing ·
Part 9, Editor and Session UX · Part 10, Week-One Spike · Part 11, Core
Service Layer · Part 12, SQLite Driver · Part 13, Simple Row Editing ·
Part 14, Global Search · Part 15, Autocomplete · Part 16, Connection
Environments · Part 17, Explorer Folders · Part 18, Saved Session ·
Part 19, Table Details and DDL · Part 20, Query History · Part 21, Faster
Result Grid · Part 22, Grid Selection and Copy · Part 23, Value Viewer ·
Part 24, Configurable Numbers ·
Part 25, Export Formats and the Result Bar ·
Part 26, Loading a Result in Portions, and Totals ·
Part 27, Transaction Modes ·
Part 28, Verified Servers and SSH Tunnels ·
Part 29, Query Parameters ·
Part 30, Several Cursors ·
Part 31, What DBased Leaves on a Server ·
Part 32, Daily Use ·
Part 33, Finding Your Way and Sharing ·
Part 34, Execution Plan ·
Part 35, Changing Tables · Open Decisions · Part 8, Constitution and Philosophy Alignment

---


# Part A — Project Constitution

> Revision note. Earlier drafts of this Constitution specified Tauri and
> Preact for the UI layer. A later note explored Qt Widgets. Both were
> superseded by **GPUI (the Zed framework) plus gpui-component (Longbridge)**
> after evaluation. The reasoning, alternatives considered, and containment
> strategy live in Part B, Part 0. This document reflects the current
> decision throughout. Sections that changed as a result are marked
> **(updated)**; nothing else was altered. Sections changed by the
> 2026-11 re-verification are marked **(revised 2026-11)**, and sections
> changed by the 2026-12 decision to add SQLite to the MVP are marked
> **(revised 2026-12)**.

## Overview

You are helping build **DBased**, a modern desktop SQL client focused on **performance, simplicity and user experience**.

This document is the project's constitution.

Every architectural, design and implementation decision must follow these principles.

When in doubt, follow this document over assumptions. Where this document and
Part B (Architecture Decisions) appear to disagree on a technical specific,
Part B wins, since it carries the detailed reasoning; this document wins on
philosophy and pillars.

---

# Vision

DBased is **not** intended to become "another DBeaver".

It is intended to become the SQL client that developers actually enjoy using every day.

The goal is not to have the most features.

The goal is to provide the best experience.

---

# Core Pillars

Every decision must improve at least one of these pillars without significantly harming the others.

* Performance
* Simplicity
* User Experience
* Maintainability

If a change does not improve any pillar, it probably should not be part of the project.

---

# Product Philosophy

## Performance First

The application should feel instant.

Users should never wonder whether the application froze.

Loading indicators are acceptable.

Frozen interfaces are not.

---

## Simplicity First

Every feature increases complexity.

New features should only exist if they improve the daily workflow.

Avoid feature bloat.

Avoid unnecessary configuration.

---

## UX First

The common workflow should require as few clicks as possible.

Frequently used actions should always be easy to access.

Keyboard navigation should be treated as a first-class feature.

---

## Hidden Power

Advanced features should exist without making the interface intimidating.

Power should be discoverable, not constantly visible.

---

## No Magic

Code should behave exactly as it appears.

Avoid hidden side effects.

Avoid unexpected automatic behaviors.

Explicit is better than implicit.

---

## Engineering Quality Over Speed

DBased is developed prioritizing engineering quality, architecture, performance,
low resource consumption, and the project's longevity. Speed of development is
not a decision criterion when it would compromise the quality of the solution.

Every technical decision must consider the project's sustainability over the
long term.

---

# Project Organization *(updated)*

The project uses a **Cargo workspace (monorepo)**. Each crate has a single
responsibility and explicit dependencies. New crates are created only when
there is a clear architectural reason.

The current crate layout is: `commands`, `core`, `ui`, `app` (package names
`dbased-commands`, `dbased-core`, `dbased-ui`, `dbased-app`). The concrete
structure, what belongs in each crate, and the reasoning are in Part B, 1.3.

---

# Dependency Direction *(updated)*

Dependencies must always point toward the Core.

```
App

↓

UI

↓

Commands

↓

Core

↓

Drivers
```

No internal module may depend on the UI.

Drivers must never know about the UI.

The Core must never import any UI-framework library.

---

# Core Independence *(updated)*

The Rust Core must never depend on:

* GPUI
* gpui-component
* Any other UI framework

The Core should be reusable by:

* CLI
* another GUI
* server
* tests

without modification.

---

# Own Components

Whenever possible, the components that define DBased's identity should be
built by the project itself.

Examples:

* Data Grid
* Connection Tree
* SQL Editor
* Command Palette
* Docking Manager

Generic components, such as menus, dialogs, toolbars, splitters, and status
bar, may use what the UI framework provides directly.

---

# Technological Independence

The Core is the project's greatest asset.

The UI must be treated as a replaceable presentation layer.

All business logic, connection management, query execution, cache, history,
plugins, commands, and other functionality must remain independent of
whichever UI technology is in use.

---

# MVP Scope *(revised 2026-12)*

The first version should support only:

* PostgreSQL
* MySQL
* SQLite (a local database file)

Nothing else.

SQLite was added by a product decision in 2026-12. It is a user-facing
target database, separate from the SQLite file DBased uses internally for
query history (Part B, 5.2). Items below that SQLite does not have
(functions and procedures) are simply absent for it. Design in Part B,
Part 12.

The MVP must provide:

* Connection management
* Connection environments, with a confirmation before writing to production *(added 2026-12)*
* Folders for connections in the explorer *(added 2026-12)*
* Schema explorer
* Tables
* Views
* Functions
* Procedures
* SQL editor
* Autocomplete of tables and columns *(added 2026-12)*
* Query execution
* Query cancellation
* Result visualization
* Simple row editing
* CSV export
* A saved session: tabs and typed SQL survive a restart or a crash *(added 2026-12)*
* The interface in English and in Brazilian Portuguese *(added 2026-12)*

Anything beyond this belongs to future milestones. Detailed elaboration of the
SQL editor and query execution items (tabs, multi-statement scripts, execution
modes, parameters, keymaps) is in Part B, Part 9; autocomplete is Part 15;
environments, folders and the saved session are Parts 16 to 18.

---

# Technology Stack *(updated, revised 2026-11)*

## Core

Rust

Responsible for:

* connections
* query execution
* metadata
* cache
* drivers
* configuration
* logging
* jobs
* background jobs

All business logic belongs here.

---

## UI

**GPUI** (the Zed framework) plus **gpui-component** (Longbridge, now
`longbridge/gpui-kit`), consumed from crates.io with exact version pins.

Native, GPU-accelerated desktop UI. No webview, no separate frontend runtime.
Desktop-first. No web version is planned.

This is a deliberate high-ceiling, lower-maturity bet: GPUI is pre-1.0 and
gpui-component depends on a snapshot crate (`gpui-pre`) published by its own
maintainer. The bet is contained to the `ui` crate so it stays reversible; the
Core is unaffected regardless of how the UI evolves. Full reasoning,
alternatives considered (Qt Widgets, Slint, egui, Iced, Floem, Xilem, Freya,
Dioxus, a Tauri-plus-web hybrid), and the containment strategy are in Part B,
Part 0.

---

## SQL Editor

gpui-component's native code editor (Tree-sitter highlighting, LSP support,
multi-cursor basics), extended in-house where needed (select-next-occurrence,
select-all-occurrences) and with configurable keymap presets. No embedded
webview editor. Details in Part B, 6.1 and the resolved OPEN-6.

---

## Data Grid

gpui-component's virtualized Table, fed by windowed fetches from the Core.

---

## Docking

gpui-component's Dock, for panel arrangement, resizing, and layout
persistence.

---

## Virtualization

Every large collection must be virtualized.

Examples:

* query results
* explorer tree
* lists
* history

Never render thousands of components. Provided natively by gpui-component's
virtualized Table and List.

---

## Database Access *(revised 2026-12)*

`sqlx` 0.9, async, using its runtime query API rather than compile-time
macros, covering PostgreSQL, MySQL and SQLite through one dependency behind
the project's own `Driver` trait.

---

## Async Runtime

`tokio`, confined to the Core. The UI event loop and the Core's async runtime
are reconciled through an explicit seam. Details in Part B, 1.1 and 0.3.

---

# High Level Architecture *(updated)*

The architecture must remain layered.

```
GPUI UI

↓

Commands / Events

↓

Rust Core

↓

Database Driver

↓

Database
```

The UI and Core now share a process, so this boundary is an in-process typed
Rust API rather than a serialized IPC channel, but it is kept just as strict:
the UI never calls Core internals directly, and never communicates directly
with database drivers. Details in Part B, 0.2.

---

# Workspace Model

Everything belongs to a Workspace.

```
Workspace

├── Connections
│
├── Tabs
│
├── Layout
│
├── History
│
└── Settings
```

Tabs belong to connections.

Connections belong to workspaces.

Avoid global mutable state.

---

# Communication Model

Communication should be event-driven.

Example:

```
ExecuteQuery

↓

QueryStarted

↓

RowsReceived

↓

RowsReceived

↓

RowsReceived

↓

QueryFinished
```

Everything should work similarly.

Examples:

* OpenConnection
* CloseConnection
* RefreshMetadata
* CancelQuery
* ExportCsv

The UI sends commands.

The Core emits events.

---

# Jobs

Every long-running operation should become a Job.

Examples:

* query execution
* CSV export
* metadata refresh
* future imports
* future backups

Jobs expose state:

* queued
* running
* completed
* failed
* cancelled

---

# Metadata

Metadata is managed exclusively by the Core.

The UI never decides:

* caching
* invalidation
* refresh strategy

Metadata includes:

* schemas
* tables
* views
* columns
* indexes
* constraints
* foreign keys

---

# Result Loading

Never load an entire result set.

Flow:

```
Query

↓

Cursor

↓

Rust Cache

↓

UI
```

The UI requests pages.

Example:

0–200

201–400

401–600

Never attempt to load millions of rows.

---

# Drivers

Drivers should implement a common interface.

The Query Engine should not know which database it is using.

Avoid giant match expressions.

Prefer traits and composition.

---

# Explorer

Metadata should be loaded lazily.

Expanding a node loads only its children.

Connecting to a database must not load the entire metadata tree.

---

# UX Guidelines

The application should resemble a modern desktop application.

Reference:

VS Code

Avoid:

Eclipse-style interfaces.

Goals:

* clean layout
* generous spacing
* minimal icons
* keyboard-first navigation
* responsive interactions

---

# Command Palette

Implement early.

Every major action should eventually be accessible from it.

Examples:

* Open Connection
* Run Query
* Search Table
* Refresh Metadata
* Toggle Theme
* Open Settings

---

# Search

Searching should be global.

Users should not need to manually expand large trees.

Search should eventually include:

* schemas
* tables
* views
* columns
* functions

---

# Performance Goals

Startup:

< 1 second

UI:

Never blocks

Scrolling:

Always smooth: 165 frames per second in the release build, which leaves 6 ms per frame *(2026-12)*

Memory:

Keep usage low

Measure before optimizing.

Optimize architecture first.

Micro-optimizations come last.

## Measured *(2026-12-26)*

`scripts/perf.sh` (dev/README.md) on an AMD Ryzen 7 5700U (16 threads, Linux
6.12), release build, FakeCore, 1920x1080 in Xvfb with software rendering. A
frame is one input plus the draw it causes, on the main thread's CPU; GPU time
and presenting are **not** in it. Load average 0.6 to 1.9; "before" and "after"
run alternately, twice each, and each cell is their mean. p50 / p95 in ms,
against a budget of 6 ms:

| Frame | Before | After |
|---|---|---|
| Result grid, 40 columns x 100,000 rows, vertical | 5.6 / 8.2 | 3.9 / 6.3 |
| The same, horizontal | 5.6 / 7.7 | 3.8 / 6.2 |
| Editor scroll, 5,000 lines | 4.9 / 7.2 | 3.7 / 6.4 |
| Typing, small script, suggestions open | 3.5 / 5.4 | 2.5 / 4.3 |
| Typing, 5,000-line script (330 KB) | 6.5 / 9.5 | 4.9 / 6.7 |
| Search box: open (8 samples, p95 is the worst) | 5.8 / 11.2 | 4.7 / 9.6 |
| Search box: type (24 samples) | 7.0 / 12.3 | 5.9 / 8.6 |
| Explorer scroll, 10,000 tables | 7.8 / 10.2 | 4.3 / 6.8 |
| Grid scroll with that tree open | 7.8 / 10.1 | 4.3 / 6.7 |
| Explorer: expand 10,000 tables | 96 / 103 | 83 / 88 |
| Running a query with them expanded (whole action) | 191 / 237 | 41 / 96 |

| Other | Before | After |
|---|---|---|
| Start to first frame, median | 202 ms | 200 ms |
| First start, no shader cache | 883 ms | 869 ms |
| Resident after start, no connections | 165 MB (47 private) | the same |
| With a query tab and a small result | 215 MB (68) | 208 MB (67) |
| After a 100,000-row result (no rows held: FakeCore) | 236 MB (86) | 230 MB (85) |
| Idle, query tab focused | 2 frames a second | none after 10 s |
| Release binary | 82.5 MB | 59.7 MB |
| Clean release build, `-j 4` | about 6 min | 8.5 min |

Idle CPU once nothing is drawn is 0.5 to 0.6% of one core, all of it the
toolkit's refresh timer on X11.

What got it there: the explorer view is redrawn only when it changes and its
tree rebuilt only when the connections or the explorer model change; a plain
grid cell is its text alone; a long script is no longer split whole after every
space; release builds are optimized as one unit (fat LTO, one codegen unit,
panics still unwinding); and the caret **stops blinking, visible, after 10 s**
without typing or moving, as GTK desktops do.

**Still over budget.** p95 of the grid, the editor and the explorer sits at 6 to
7 ms, mostly inside the toolkit (element building, layout, painting). Opening
the search box takes up to 10 ms once. Expanding 10,000 tables stalls for about
85 ms: the whole tree is built at once. A run of the query scenario still has
one frame sequence near 95 ms. The `tsy` search takes 5.3 ms (14.4).

**Version 0.3** *(2026-12-31, same machine and way, one run, load 2 to 3)*, p50 / p95: grid vertical
3.2 / 4.1 and horizontal 3.8 / 4.3; editor scroll of 5,000 lines 5.9 / 6.3; typing in them 4.6 / 6.2;
explorer scroll of 10,000 tables 7.2 / 7.7, **over budget**; start to first frame 200 ms; 177 MB after start.
The editor had been at 9.5 / 9.9 and typing at 9.2 / 11.2 since the colors of `:name` came as grammar rules
about two neighbors, which make every draw walk all the statements. They are now marks set on each edit.

**Not measured.** GPU time, presenting and input-to-screen latency need a person
on real hardware (dev/README.md). Memory of a big result in the real Core, and
its startup with a keychain and a configuration file, are not covered.

---

# Logging

Structured logs.

Examples:

* connection
* query
* metadata
* ipc
* cache
* errors

Logs should contain context. Secrets (passwords, tokens, key material) never
appear in logs or `Debug` output.

---

# Configuration

Human-readable configuration.

Prefer:

TOML

or

JSON

Concrete storage split (TOML for human-facing config, SQLite for
machine-managed history, OS keychain for credentials) is in Part B, 5.1
and 5.2.

---

# Future Features

Not part of the MVP.

Examples:

* SSH
* Explain Visual
* ERD
* Plugins
* AI Assistant
* Git integration
* Snippets
* Sync
* Themes
* Import tools
* Schema diff
* Migration tools

These should not influence the MVP architecture negatively.

---

# Code Style

Everything must be written in English.

Including:

* files
* folders
* variables
* functions
* structs
* enums
* traits
* commits
* documentation
* comments

Do not mix languages.

---

# Naming

Prefer readable names.

Good:

connection

connectionId

selectedTable

databaseDriver

Bad:

conn

db

tbl

tmp

res

Clarity is always preferred over brevity.

---

# Functions

Functions should do one thing.

Split large functions.

Avoid files with thousands of lines.

---

# Readability

Readable code is preferred over clever code.

Avoid:

* nested one-liners
* unnecessarily long iterator chains
* deeply nested logic
* difficult-to-read expressions

Prefer:

* intermediate variables
* early returns
* small functions
* explicit control flow

---

# Comments

Comments explain WHY.

Never explain WHAT.

Use comments sparingly.

Accepted formats:

```rust
// @TODO: ...

// @FIXME: ...

// @NOTE: ...
```

Good code should be mostly self-documenting.

---

# Error Handling

Never panic in production.

Avoid:

unwrap()

expect()

outside tests.

Return meaningful errors. The workspace enforces this with clippy lints
(`unwrap_used`, `expect_used`) and forbids `unsafe` code.

---

# Architecture Principles

Prefer:

* composition
* traits
* dependency injection
* immutable state

Avoid:

* singletons
* global mutable state
* tight coupling

---

# Dependencies

Every dependency has a cost.

Before adding one, ask:

* Can the standard library solve this?
* Is this dependency actively maintained?
* Is the dependency worth the maintenance cost?

Prefer fewer dependencies.

A dependency is declared in a crate only when that crate uses it.

---

# Testing

Business logic should be testable independently.

The Rust Core must be testable without any UI.

---

# Commits

Use Conventional Commits.

Examples:

```
feat(connection): add postgres connector

feat(query): implement query cancellation

fix(metadata): avoid duplicated schemas

refactor(cache): simplify invalidation

docs(architecture): describe event flow

test(query): add pagination tests
```

---

# Commit Frequency

Commit early.

Commit often.

Do not wait until an entire module is complete.

Each commit should represent one logical change.

Avoid large commits.

Protect progress continuously.

---

# Pull Requests

One feature per pull request.

Avoid unrelated changes.

---

# Session Handoff *(added)*

Work moves between machines and between AI sessions.

The repository, not the conversation, is the source of continuity.

Every working branch carries a `HANDOFF.md` at the repository root.

Rules:

* Update it as the work progresses, not only at the end of a session.
* Update it at every meaningful milestone, and always before ending a session.
* Record: what is done, what is in progress, the next concrete step, and open questions.
* Keep it short and current. Overwrite stale content instead of appending a log.
* Commit it with the work and push it, so another machine can pull and continue.
* Write it in English, like everything else in the project.
* A new session starts by reading this document and `HANDOFF.md`.

`HANDOFF.md` is working state, not documentation.

It never reaches the master branch.

Delete it in the final squash, the one that prepares the branch for merge, and confirm that the pull request diff does not contain it.

Durable decisions never live only in `HANDOFF.md`.

Anything that must outlive the branch belongs in this document (Part B) or in the code documentation.

---

# Refactoring

Do not intentionally accumulate technical debt.

If a feature makes the code noticeably harder to understand, refactor before moving forward.

Always leave the project cleaner than you found it.

---

# Development Behavior

When implementing features:

* Prefer maintainability over speed of implementation.
* If a requirement is ambiguous, choose the simplest solution that respects this constitution.
* Do not introduce unnecessary abstractions.
* Avoid overengineering.
* Build only what is required for the current milestone.
* Design today's code so tomorrow's features fit naturally.

Whenever proposing a significant architectural change, explain:

* why it improves the project;
* which pillar(s) it benefits;
* what trade-offs it introduces.

---

# Final Principle

DBased should feel like a native, modern, lightweight tool.

Every interaction should communicate one idea:

**Fast. Clean. Predictable.**

---

# Part B — Architecture Decisions

Companion to Part A, the Constitution. The Constitution states *principles*.
This part states *decisions*: the concrete, locked choices that the
Constitution leaves open and that are expensive to change once code exists.

Format of each decision:

- **Decision**: what we commit to.
- **Why**: the reasoning and which pillar it serves.
- **Trade-off**: what we give up.

When a decision conflicts with an assumption in code, this document wins on
technical specifics; the Constitution wins on philosophy and pillars.
Decisions marked **OPEN** in the Open Decisions section need a human call
before the related code is written.

---

## Part 0: UI Platform (decided, revised 2026-11)

**Decision.** The UI is built with **GPUI** (the Zed framework) plus
**gpui-component** (Longbridge; the repository is now `longbridge/gpui-kit`).
This is a deliberate high-ceiling, lower-maturity bet. The bet is accepted
knowingly, on the condition that its blast radius is contained to the UI layer
(0.1).

**Re-verification result (2026-11-15).** GPUI + gpui-component was compared
again against Slint, egui (+ egui_table / egui_dock), Iced, Xilem/Masonry,
Floem, Dioxus (native/Blitz), Freya, Tauri 2, and Qt via cxx-qt. Among native,
non-webview stacks only GPUI + gpui-component ships all of: a virtualized
table, Dock, a tree-sitter editor with LSP hooks, a command palette, and
AccessKit accessibility. Slint, egui and Iced would each require building the
grid, dock or editor from scratch; Xilem and Floem are stalled; Freya is a
single-maintainer project without a proven grid/dock/editor. Tauri (webview,
best ecosystem) and Qt (most mature widgets, weak Rust ergonomics) are the
only credible alternatives, each giving up one core requirement. Decision:
keep GPUI + gpui-component. Closest real-world analogs built on the same
stack: dbdelve and dbflux (both active as of this date).

### 0.1 Containment: the bet must be reversible *(revised 2026-11)*

**Decision.** GPUI and gpui-component are allowed **only** inside the `ui` crate.
The `core` crate never imports `gpui`, `gpui-component`, or any of their types.

Dependency sourcing: everything comes from crates.io. Since gpui-component 1.0
it builds on the official `gpui` crate, published by Zed (`gpui` 0.3.0 with
`gpui_platform`); up to 0.9 it used `gpui-pre`, a snapshot published by the
gpui-component maintainer *(2026-12, U1)*. Therefore:

- every `gpui-*` crate is pinned with an exact `=x.y.z` requirement and
  recorded in the workspace manifest;
- upgrades are deliberate and scheduled (roughly monthly, or when a needed fix
  lands), never automatic, and happen on their own branch;
- *(Spike, 2026-11.)* The UI also needs two things the default set lacks:
  gpui-component's `tree-sitter-sql` feature (SQL highlighting) and a direct
  `gpui-base` dependency (the Dock lives there, and the `AddCursorAbove` /
  `AddCursorBelow` actions are not re-exported by `gpui_component::input`).
  Both are declared only in `crates/ui` (added with the first code that uses
  them), `gpui-base` is exact-pinned to the same version as gpui-component and
  upgraded in lockstep with it, and neither ever reaches `core`;
- escape hatches, in order: vendor the pinned crates (`cargo vendor`);
  switch to a git revision of Zed's `gpui` if gpui-component stays compatible
  (it is built against one release);
  the community fork `gpui-ce`; and, as a last resort, a different frontend
  (Tauri or Qt) on the same Core.

**Why.** The accepted risk is "a future rewrite of the UI", not "a rewrite of the
project". That distinction only holds if the toolkit cannot leak past the `ui`
crate. Exact pins contain the instability, since gpui-component ships breaking
changes on minor versions roughly weekly.

**Trade-off.** Some ergonomic friction: the UI cannot reach into Core internals
directly and must go through the command/event API (0.2). Additionally, the
whole UI stack depends on a snapshot maintained by one or two people backed by
one company (bus-factor risk), accepted and mitigated by the escape hatches
above and by the spike in Part 10.

### 0.2 No IPC boundary, but keep the command/event API

**Decision.** With GPUI, UI and Core are Rust in the same process, so there is no
serialization/IPC boundary anymore (Tauri's IPC, and `tauri-specta` type
generation, are gone). Even so, the command/event contract stays a **typed Rust
API**: the UI sends `Command` values and consumes `Event` values through a thin
boundary, instead of calling Core functions ad hoc. The transport is now an
in-process channel; it used to be IPC; it could be IPC again under a different UI.

**Why.** Keeping the seam explicit is what lets a future Tauri (or any other) UI
sit on the exact same Core by adding only a thin transport adapter. Drop the seam
and let GPUI entities call Core internals directly, and the reversibility in 0.1
evaporates. The command/event enums survive every UI change; only the transport
differs.

**Trade-off.** A boundary that looks like overkill in a single-process app. It is
cheap insurance for the bet.

### 0.3 Runtime seam (Core tokio ↔ GPUI executor)

**Decision.** Two async worlds coexist. The Core runs database I/O on its own
multi-threaded `tokio` runtime (sqlx needs it). GPUI runs the UI event loop with
its own executor on the main thread. They communicate by **bounded** channels
(`async-channel`, runtime-agnostic, so `ui` needs no tokio; refined in 11.1):
Core pushes progress/results onto a channel; the UI
drains it with a task on the GPUI executor and applies changes to UI state on
the GPUI event loop. Latest-state values (for example connection status)
travel as events that carry the full new state (11.1). The UI thread never blocks on
database work. (Exact GPUI APIs may shift while it is pre-1.0; the pattern,
tokio for I/O plus event-loop hand-off for UI updates, is the stable part.)

**Why.** Replaces the Tauri Channel mechanism. Keeps the "UI never blocks" pillar
intact across the new toolkit and keeps tokio (and therefore sqlx) entirely inside
Core. Bounded channels give natural backpressure.

**Trade-off.** Two executors to reason about. Standard for a native UI plus an
async I/O core.

### 0.4 Superseded Tauri-era UI decisions *(revised 2026-11, spike)*

These earlier decisions are replaced by their gpui-component equivalents. The
Core-side decisions they depended on are unaffected.

- **SQL editor:** Monaco (and its lazy-load, see 6.1) is replaced by
  gpui-component's native code editor (Tree-sitter highlighting, line numbers,
  find, soft wrap, tab config, LSP-capable). Its own docs target about 50K
  lines; the spike opened 100K lines acceptably (Part 10, item 2). No webview,
  so the startup-budget concern no longer applies. Honest
  scope: this editor is *sufficient* for a SQL client, not *equivalent* to
  Monaco. Rich find-and-replace, minimap, code folding, snippets and a VS Code
  keymap are not provided. **Multi-cursor now exists upstream** (Alt-click,
  add-cursor-above/below, and a public `add_selection` API merged in October
  2026); see OPEN-6. Contained to `ui`.
- **Data grid:** TanStack Table/Virtual is replaced by gpui-component's
  virtualized `Table`. Its rows are virtual (the delegate reports a row count
  and renders cells on demand; only visible rows are requested), verified at
  5,000,000 logical rows. The grid is still always fed by windowed fetches from
  the Core (2.3, 2.4): cell access is synchronous, so rows must already be in a
  small UI-side window cache when painted (6.3).
- **UI state:** Zustand is replaced by GPUI entities. The boundary in 6.2
  (bulk result rows stay out of global app state) still holds: large row buffers
  live in Core (2.3), not in UI entities.
- **Docking:** gpui-component's **Dock** (in `gpui-base`; resizable panels,
  draggable tabs, nested splits, serializable layout). Placements are only
  left, right, bottom and center: there are **no Tiles and no floating,
  popup or detached panels** in 0.9.x, and none are planned for the MVP.
  Layout persists per workspace (5.2, 6.3).
- **IPC type generation:** `tauri-specta` is not used; 0.2 replaces it.

### 0.5 What this change does NOT touch

Everything in Core survives the UI swap unchanged, which is the whole point and the
reason the bet is affordable: the sqlx layer (1.2), the Driver trait (2.1), the
pool and session model (2.2), result loading and the row buffer (2.3, 2.4), the
Value model (2.5), editing (2.6), jobs and cancellation (3.1, 3.2), export (3.3),
the error model (3.4), metadata caching and DDL invalidation (4.1, 4.2),
credential storage and workspace persistence (5.1, 5.2), and the testing
strategy (Part 7). If GPUI is abandoned in a year, this is the part that does
not get rewritten.

---

## Part 1 — Foundations

### 1.1 Async runtime

**Decision.** The Core uses a single `tokio` multi-threaded runtime for all
database I/O. The app starts this runtime; GPUI runs the UI event loop separately
(see 0.3 for the seam between them). The Core exposes an async API and stays
runtime-agnostic at its boundary. CPU-bound work (CSV serialization, large row
encoding) runs on `tokio::task::spawn_blocking` or a dedicated thread, never on
the I/O reactor. Cancellation uses `tokio_util::sync::CancellationToken`.

**Why.** Keeping tokio (and sqlx) entirely inside Core, behind a runtime-agnostic
API, preserves Core Independence: a CLI, test harness, or future non-GPUI UI
provides its own way to drive it. Serves Performance and Maintainability.

**Trade-off.** Two executors coexist (Core tokio + GPUI). Reconciled in 0.3. The
Core API is async end to end, so synchronous test code must spin up a runtime.
Acceptable.

### 1.2 Database access crate *(revised 2026-11, spike)*

**Decision.** Use `sqlx` 0.9 (MSRV 1.94) with the runtime query API, **not** the
`query!` compile-time macros. Features: `runtime-tokio`, an explicit rustls
variant with native roots (for example `tls-rustls-ring-native-roots`; the bare
`tls-rustls` is only a compatibility alias), `postgres`, `mysql`, and
`sqlite-bundled` rather than the umbrella `sqlite` *(revised 2026-12, see
12.1)*. No `DATABASE_URL` at build time. Concrete rules that follow from sqlx 0.9 and from
running arbitrary SQL:

1. **User SQL is wrapped in `AssertSqlSafe`.** sqlx 0.9 requires `&'static str`
   or `AssertSqlSafe(..)` for every query function. A SQL client executes
   user-written SQL by definition, so the wrapper is applied at exactly one
   place in each driver (the execution entry point), never scattered. The
   invariant is enforced by types, not by comments: a `UserSql` newtype
   represents SQL typed by the user, and a single conversion function per
   driver turns `UserSql` into `AssertSqlSafe`. DBased's own statements
   (metadata, pagination, editing) stay `&'static str` or are assembled with
   `quote_identifier` and never become `UserSql`. The only comment lives on
   that conversion function and is short and version-independent (why user SQL
   is executed as-is, and that SQL we assemble ourselves must never pass
   through it).
2. **Ad-hoc SQL uses `raw_sql`, one statement per call** (text protocol on
   both databases, so every value arrives as the server renders it, see 2.5).
   Scripts are split by our tokenizer and sent statement by statement (9.2),
   read with `fetch_many` (rows, then one `QueryResult` boundary). `sqlx::query`
   is never used for unparameterized user SQL: on MySQL it still uses the
   binary protocol, which turns zero-dates into NULL-lookalikes, and it rejects
   multi-statement text. Parameterized statements *(revised 2026-12)* bind
   their values and still read text, each database in its own way (29.2),
   with `persistent(false)` / statement cache disabled, so cached plans
   never go stale after DDL.
3. **Never use `sqlx::Any`.** Its decoding is lossy (decimal, uuid, enums,
   chrono). Use `PgPool` / `MySqlPool` / `SqlitePool` concretely behind the
   `Driver` trait (SQLite raw cell access is in 12.7).
   Raw cell access in 0.9 (`ValueRef::as_bytes()` is private) is
   `try_get_unchecked::<Option<String>, _>` for Postgres text-format values and
   `try_get_unchecked::<Option<&[u8]>, _>` for MySQL and binary-format values,
   with `type_info().name()` choosing the `Value` variant (2.5). Typed
   `try_get::<String>` is not an option: it rejects non-text types.
4. **Never drop a sqlx future or stream to stop work** (it does not stop the
   server, see 3.2). Editor sessions never enter the pool (2.2), and a pool
   connection whose work was cancelled is closed, never returned (3.2).
5. `Cargo.lock` is committed by this project; sqlx itself no longer tracks one,
   so its transitive dependencies drift unless we pin them.

**Why.** A SQL client runs arbitrary user SQL, so compile-time query checking
is useless and the macros would force a live database at build time. sqlx gives,
for Postgres, MySQL and SQLite in one dependency: async pooling, lazy row
streaming with on-demand decoding, and a unified type layer. Re-verification
compared it with `tokio-postgres` + `mysql_async` (+ deadpool), diesel-async and
sea-orm. No alternative covers both databases in one API; the ORMs add nothing
for arbitrary SQL. Serves Maintainability and the "fewer dependencies" rule.

**Trade-off.** sqlx exposes neither a cancel token nor the backend PID, and has
open cancel-safety issues (cancelled `begin()` / `prepare`). The spike showed
a dropped query future does not cancel anything: the server keeps running and
the connection's next use silently waits for it, and the pool does not stop a
stateful connection from being reused. So cancellation is done at the SQL
layer from a side connection, and connection hygiene is our policy (3.2). sqlx
also releases slowly (0.8.6 in May 2025, 0.9.0 in May 2026) and fixes sit on
`main` for months; we pin the version and accept taking a git revision if
needed. **Escape hatch:** because every database sits behind the `Driver` trait,
the Postgres driver alone can be reimplemented on `tokio-postgres` (native
`CancelToken` with a real wire CancelRequest, `simple_query`, `connect_raw` for
SSH streams, portals for batched fetch) without touching the engine. We start
on sqlx and switch only if cancel-safety or streaming problems bite in practice.

### 1.3 Cargo workspace layout *(revised 2026-11)*

**Decision.** An all-Rust Cargo workspace, four crates, dependencies pointing
toward the Core:

```
dbased/
└── crates/
    ├── commands/   # dbased-commands: the contract. Command / Event enums
    │                 and shared DTOs (Value, ColumnMeta, ConnectionConfig,
    │                 JobId, error shape). No dependency on core or gpui.
    ├── core/       # dbased-core: business logic: sqlx, Driver trait + driver
    │                 impls (as modules: drivers::postgres, drivers::mysql,
    │                 drivers::sqlite), jobs, cache, metadata, SQL tokenizer,
    │                 workspace/settings persistence, credential storage.
    │                 No GPUI. Depends on `commands`.
    ├── ui/         # dbased-ui: GPUI + gpui-component: panels, editor, grid,
    │                 dock, entities (UI state). Depends on `commands` and the
    │                 pure `sql` crate, never on `core` directly (see 0.2).
    └── app/        # dbased-app: binary `dbased`. Depends on `ui` and `core`.
                      Starts the tokio runtime and the GPUI event loop, and
                      wires Core's command executor to the UI's command/event
                      channel (the seam in 0.3).
```

`core` and `ui` both depend on `commands` and `sql`; `ui` does not depend on `core`;
`app` depends on `ui` and `core`. Dependency direction: `app → ui → commands`
and `app → core → commands`, so nothing points away from the Core toward the
UI. Drivers stay as modules inside `core` until a concrete architectural need
(for example a plugin system) justifies splitting them. *(Revised 2026-11,
editor UX.)* One such split exists: the SQL scanner (2.7) is the pure `dbased-sql`
crate, used by `core` and `ui` (9.4.1). Approved by the product owner (2026-11).

Workspace-wide enforcement (in the root manifest): `unsafe` code is forbidden,
clippy denies `unwrap_used` and `expect_used`, `[workspace.dependencies]`
centralizes versions, and the toolchain is pinned by `rust-toolchain.toml`.
The dependency rules are verified with `cargo tree` (core has no `gpui`, ui has
no `dbased-core`).

**Why.** Enforces Core Independence physically: the compiler refuses a `gpui`
import inside `core`, and refuses a `core` import inside `ui`, since `ui`
only ever sees the `commands` contract. That second constraint is stricter
than strictly necessary for Core Independence alone, but it is what keeps the
command/event boundary (0.2) real instead of aspirational. Serves
Maintainability and Testing.

**Trade-off.** Slightly more boilerplate than a single crate, and everything
Core wants to expose to the UI must be expressed as a `commands` type.
Worth it for the guarantee.

### 1.4 Contract type safety

**Decision.** Because `ui`, `core`, and `app` are all Rust in one workspace,
the `commands` crate's `Command` and `Event` enums are used directly by both
sides. No serialization boundary, no code generation step, no bindings to keep
in sync.

**Why.** This is a direct win from the GPUI decision (Part 0) over the earlier
Tauri-era plan. A backend rename is now a compiler error on the `ui` side
directly, with zero tooling. Serves Maintainability and "No Magic".

**Trade-off.** None; this is strictly simpler than the IPC-era approach it
replaces.

---

## Part 2 — The Data Path

This is the heart of the application and where the Constitution was thinnest.

### 2.1 The Driver trait *(revised 2026-11, spike)*

**Decision.** One trait abstracts the database. The Query Engine talks only to
this trait. Dialect differences live behind it, not in `match` expressions.
`async-trait` stays: native `async fn` in traits is stable but not
dyn-compatible, and the engine holds drivers as trait objects. (An enum of
backends would avoid the macro, but a trait object fits the extension story
better; the per-call boxing is irrelevant next to a network round trip.)

```rust
#[async_trait]
pub trait Driver: Send + Sync {
    /// Opens a driver for a saved connection. A free constructor per driver
    /// (not part of the trait object) keeps `dyn Driver` usable.
    // connect lives on a separate `DriverFactory` trait.

    /// Opens a dedicated session (one physical connection, outside the
    /// pool) for an editor tab. See 2.2.
    async fn open_session(&self) -> Result<Box<dyn Session>, CoreError>;

    // Metadata, loaded lazily per node (see Part 4).
    async fn list_schemas(&self) -> Result<Vec<Schema>, CoreError>;
    async fn list_tables(&self, schema: &str) -> Result<Vec<TableRef>, CoreError>;
    async fn list_columns(&self, table: &TableRef) -> Result<Vec<Column>, CoreError>;
    async fn list_views(&self, schema: &str) -> Result<Vec<ViewRef>, CoreError>;
    async fn list_routines(&self, schema: &str) -> Result<Vec<Routine>, CoreError>;

    // Dialect helpers, kept tiny and pure.
    fn rewrite_parameters(&self, tokens: &[Token]) -> RewrittenSql;
}

#[async_trait]
pub trait Session: Send {
    /// Backend identifier captured when the session is opened
    /// (`pg_backend_pid()` i32 / `CONNECTION_ID()` u64, stored as u64),
    /// used by cancellation.
    fn session_id(&self) -> SessionId;

    /// Runs ONE statement and streams its rows into the sink. Column metadata
    /// arrives with the first row, or from a describe when there are none
    /// (2.3). On cancel it drains to the terminal result; it never returns
    /// with the statement still in flight (3.2).
    async fn execute(
        &mut self,
        sql: UserSql,
        sink: RowSink,
        token: CancellationToken,
    ) -> Result<StatementOutcome, CoreError>;

    /// Cheap liveness probe (`SELECT 1`) used after a cancel. See 3.2.
    async fn health_check(&mut self) -> Result<SessionHealth, CoreError>;
}

#[async_trait]
pub trait Canceller: Send + Sync {
    /// Issues a cancel from a SEPARATE connection. See 3.2.
    async fn cancel(&self, session: SessionId) -> Result<(), CoreError>;
}
```

(The scaffold currently carries the first draft of this trait; the Session /
Canceller split is applied when the first real driver is written.)

**Why.** Matches the Constitution's "traits and composition, not giant match".
Postgres and MySQL each implement it once, and SQLite is the third impl
*(revised 2026-12, Part 12)*: it fits the trait unchanged, with an
in-process interrupt behind `Canceller` and a counter as `SessionId`.
Adding a database is a new impl, not a change to the engine. Splitting
`Session` from `Driver` makes the per-tab dedicated connection (2.2) a
first-class concept instead of a pool side effect. Serves Maintainability.

**Trade-off.** Some duplication between impls for similar metadata queries. We
accept duplication over a leaky shared base.

### 2.2 Connection, pool and session model *(revised 2026-11, spike)*

**Decision.** Each saved Connection owns one pool (small, e.g. max 5) used for
**stateless** work: metadata loading, table browse, export, and cancellation
side-connections. Each **editor tab owns a dedicated session**: one physical
connection opened directly from the same connect options (**not** checked out
of the pool) on first run and held for the life of the tab (closed when the
tab closes or after a configurable idle timeout). A running query borrows
nothing extra; it runs on its tab's session. The pool is created on first use
("Open Connection"), not at app start. Connect options are built with the
typed sqlx builders, never as URL strings, so the password never sits in a
formatted string.

Sessions stay outside the pool because the spike showed (a) session state
lives on the physical connection and survives a return to the pool, so a
pooled session would leak `SET search_path` / `USE db` / temp tables into
metadata queries, and (b) with sessions held from the pool, a full pool makes
even the cancel side connection fail with `PoolTimedOut`. Out-of-pool sessions
make both impossible by construction rather than by accounting.

**Why.** Users expect session state to persist between executions in the same
editor: `SET`, temporary tables, `USE database`, transactions opened by hand.
Executing each run on an arbitrary pooled connection would silently break all
of that. Keeping stateless work on the pool still guarantees a connection is
never held hostage by a result grid: results are copied into the Core buffer
(2.3) and the session is free for the next statement immediately. We still do
**not** keep server cursors open per tab. Serves UX and Performance.

**Trade-off.** One physical connection per open editor tab on top of the pool,
so the server sees up to pool size plus open tabs; sessions get none of the
pool's lifetime management, so idle timeout and reconnect are ours. The idle
timeout and a clear "session released" indicator keep this bounded and
visible (No Magic). *(2026-12)* Built as Part 31 says. Table-browse pagination (2.4) re-queries per portion on the
pool, an extra round trip per page versus a held cursor; cheap, and it frees
connections.

### 2.3 Result loading: ad-hoc queries *(revised 2026-11, spike; 2026-12: portions, Part 26)*

**Decision.** Running arbitrary SQL streams rows from `sqlx` into a **bounded**
in-memory buffer inside the Core, then frees the session. The UI paginates
against that Core buffer. The buffer has **two caps, whichever is reached first**:
a maximum row count and a maximum memory budget. Both are **user-configurable**
(defaults: 200,000 rows / 512 MB, treated as starting points to tune). When
either cap is reached, the Core stops buffering, cancels the statement if it is
clearly read-only (3.2.4) and drains the session (3.2; simply dropping the
stream would let the server keep producing and stall the next run), marks the
result `truncated`, and tells the
UI to suggest refining the query or exporting (export streams to disk without
buffering, see 3.3). sqlx's stream does not buffer client side (memory stayed
flat over 2M rows), so the caps are the only buffer.

Column headers come from the first row. A statement that returns no rows
carries no column metadata through `raw_sql`, so when the statement looks
row-returning the Core describes it (prepare only, nothing executes) to show
headers; a describe failure just shows no headers. The row
count shown is the rows received; `rows_affected` is shown only for
statements without rows (Postgres reports it for `SELECT`, MySQL reports 0).

```
ad-hoc SQL → sqlx stream → Core bounded buffer → session free
                                    ↓
                          UI requests pages (0–200, ...)
```

The grid never receives the full buffer: it asks for the windows around the
visible range and keeps only a small bounded cache of them (6.3). The grid was
verified at 5,000,000 logical rows (Part 10); a row cap configured above that
is untested for scroll precision.

**Why.** Honors "never load millions of rows" while keeping paging instant
(it reads from RAM, not the wire). Serves Performance and Simplicity.

**Trade-off.** The cap means a huge ad-hoc result is shown partially. This is
correct behavior for a desktop client and the truncation is explicit, not
magic.

### 2.4 Result loading: table browse

**Decision.** Browsing a table (double-clicking it in the explorer) is a
**separate mode** from ad-hoc SQL. It uses **keyset pagination** by default,
re-querying per portion, and does not buffer the whole table. The default
portion size is **200 rows, user-configurable** (shared setting with the ad-hoc
page size).

Three points this decision pins down:

1. **Keyset implies continuous scroll, not numbered pages.** Keyset cannot jump
   to an arbitrary page (`row 50,000`) directly; it walks forward from the last
   seen key. So the grid commits to the DBeaver-style model: fetch the next
   portion when the user scrolls to the bottom, accumulating fetched rows so
   scrolling back up reads from memory. "Go to row N" navigates within already
   fetched rows.
2. **Keyset needs a deterministic total order.** It pages on the primary key (or
   a unique index). When the user sorts by a non-unique column, the Core appends
   the unique key as a tiebreaker so the order stays total and the cursor stays
   correct.
3. **No usable unique key means no keyset.** A table with no PK and no unique
   index falls back to `LIMIT/OFFSET` (slower on deep scroll, acceptable because
   such tables are rare and usually small). On Postgres the Core may order by
   `ctid` as a cheaper physical-order fallback within a single browse session.
   This is the same class of table that is read-only-by-default for editing
   (see 2.6).

**Why.** Keyset is the most optimized option and fits the app's performance
philosophy. Serves Performance and UX.

**Trade-off.** Two code paths (ad-hoc vs browse) and a slower fallback for
keyless tables. Both are deliberate and bounded.

### 2.5 The Value model *(revised 2026-11, spike)*

**Decision.** Decode every cell into one common enum. Anything we do not model
explicitly falls back to the database's text representation.

```rust
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Decimal(String),   // exact; never f64
    Text(String),
    Bytes(Vec<u8>),    // shown as hex / size in grid
    Timestamp(String), // as rendered by the server (DateStyle, session tz)
    Date(String),
    Time(String),
    Uuid(String),
    Json(String),      // raw JSON text, not re-parsed
    Unknown(String),   // driver's text form for unmodeled types
}
```

Column metadata (name, declared type, nullability) travels **once** per result.
Rows travel as arrays of `Value`, not as objects, to avoid repeating keys.

Decoding is per driver, from the raw cell plus the driver's type name (1.2,
rule 3). Ad-hoc results use the text protocol, verified faithful in the
spike: Postgres renders every tested type exactly (numeric, timestamptz,
interval, ranges, arrays, enums, composites, jsonb, uuid, inet, money, xml,
geometric, infinity; `bytea` as `\x` hex), and MySQL renders everything
except `BIT`, `GEOMETRY`, `BLOB` / `VARBINARY`, which arrive as raw bytes and
become `Bytes` (hex in the grid; `BIT` also as a bit string). Mapping text to
a typed variant is an optimization: a text that does not fit its variant (for
example `BIGINT UNSIGNED` above `i64::MAX`) falls back to `Unknown`, never
to an error or a rounded value. The Core never rewrites user SQL to fix a
type (no injected `ST_AsText`); table browse, whose SQL we build, may.

*(Revised 2026-12.)* SQLite is dynamically typed: the storage class of each
cell, not the column's declared type, picks the variant (12.7).

Known quirks: Postgres simple mode reports enum, composite and xml type names
as `?`, so the Core resolves unknown type OIDs through a cached `pg_type`
lookup on the pool; MySQL `SET` columns report `CHAR`. Session settings
(`DateStyle`, `bytea_output`, `lc_monetary`) shape Postgres text; DBased shows
what the server rendered and does not normalize it. The server's `TimeZone` and
`DateStyle` apply to every connection, except that the pool (which reads
browsed values) writes dates in ISO. sqlx would override both at startup, so
the repository `sqlx-postgres-dbased` holds a copy patched not to, and to take values for text rows (its README). The binary formats
are not used for the user's statements, with parameters or without
*(revised 2026-12, 29.2)*, so they need no decoders.

**Why.** A SQL client must never silently corrupt data. `Decimal` and money
types as strings prevent float rounding. `Unknown` guarantees we always render
*something* faithful rather than erroring on an exotic type. Serves UX,
Performance, "No Magic".

**Trade-off.** The frontend formats values for display from typed-but-stringy
data. Acceptable; display formatting is a UI concern anyway.

### 2.6 Editing

*(2026-12.)* The mechanism (browse entry, identity per driver, value
binding, staging, preview, apply and the contract) is specified in Part 13.

**Decision.** In the MVP, **only table-browse results are editable.** Ad-hoc
query results are read-only. Editing resolves the row identity through a
**three-tier key strategy**, following DBeaver's model:

1. **Physical key (default, silent).** If the table has a primary key or a unique
   index, edits use it: `UPDATE <table> SET col = $1 WHERE <key> = $2`, plus the
   analogous `INSERT` / `DELETE`.
2. **No key, read-only by default.** A table without any unique key is read-only
   and the UI says so clearly (a visible indicator, not a silent failure on
   save).
3. **Explicit opt-in: all-columns key.** From the read-only state the user can
   choose "edit using all columns as key". This builds a `WHERE` matching every
   column's current value. It is never automatic; it is an explicit choice with a
   warning that it may match more than one row.

To make tier 3 safe, every all-columns edit runs inside a transaction and checks
the affected-row count: if it is not exactly 1, the Core **rolls back** and
reports it instead of silently changing multiple rows. (A persisted
user-defined "virtual key" on specific columns is the natural post-MVP
extension; not in v1.)

Every edit is a single explicit statement, and the generated SQL is previewable
before it runs.

**Why.** "Simple row editing" is only simple when the row's identity is known. A
joined `SELECT` has no single identity, so ad-hoc results stay read-only. The
tiered fallback matches what users expect from DBeaver while the
rollback-on-multi-row check is a safety net even DBeaver does not enforce.
Serves Simplicity, "No Magic", and data safety.

**Trade-off.** Users cannot edit query results directly in v1, and keyless
tables need a deliberate opt-in. Both are documented limitations, not bugs, and
keep destructive operations honest.

### 2.7 SQL text handling: tokenizer plus parser *(new 2026-11, revised after spike)*

**Decision.** SQL text is processed in two layers, both inside `core` (the
scanner later moves to a pure `dbased-sql` crate shared with `ui`, 1.3, 9.4.1):

1. **An in-house tokenizer** (small, dialect-aware for Postgres, MySQL and,
   *revised 2026-12*, SQLite, whose rules are in 12.9)
   that never fails on broken SQL. It understands line and block comments
   (including nesting where the dialect allows it), single-quoted and
   double-quoted strings, backtick identifiers, Postgres dollar-quoted strings
   (`$tag$ ... $tag$`), `::` casts, and parameter markers (`:name`, `?`). It is
   the single source for: **statement splitting** (script execution, 9.2),
   **statement under the cursor**, **query parameter detection** (9.3), and
   **block navigation** (9.4). Because it works at token level, half-typed SQL
   still splits and navigates correctly.
2. **`sqlparser`** (Postgres, MySQL and SQLite dialects) for everything that needs a real
   AST: DDL classification and target extraction for cache invalidation (4.2),
   CTE and subquery extraction (9.5). It is applied only to statements that
   parse; a parse failure is a normal outcome handled by the conservative
   fallbacks in 4.2 and 9.5, never an error shown to the user.

Tree-sitter (via gpui-component's `tree-sitter-sequel` grammar) remains the
editor's syntax-highlighting layer and may later back tolerant, syntax-aware
editor features. It is not used by the Core. `pg_query` (exact Postgres
grammar) is deliberately not adopted: it needs a C toolchain, covers only
Postgres, and rejects partial SQL.

**Why.** `sqlparser` is strict and returns no partial AST for incomplete input,
which makes it the wrong tool for editor-time behavior (cursor, split,
parameters) but the right tool for classification of complete statements.
Splitting responsibilities puts each need on the layer that fits it, and keeps
the "ignore `::`, strings and dollar quotes" requirement in one tested place.
Serves Maintainability and UX.

**Spike outcome (2026-11).** `sqlparser`'s tokenizer (0.64) lexes clean text
correctly but cannot be our base: it returns an error with **no partial
tokens** on an unterminated string, quoted identifier, block comment or
dollar quote (the normal state while typing, and one bad statement loses the
whole script), and its locations count chars, not bytes. The spike suggested
wrapping it for clean text plus a tolerant scanner for broken text; that is
rejected because two lexers would give different splits for the same script
depending on whether a quote is closed yet. The in-house scanner is the
**only** lexer for split, cursor, parameters and navigation; it works in byte
offsets; strings, comments and dollar quotes, the hard part, have to be
tolerant anyway, and the rest is trivial. `sqlparser`'s tokenizer serves as a
**test oracle** (differential tests on complete inputs). AST spans from
`sqlparser` (9.5, error positions) are converted with a per-line char-to-byte
table.

Dialect rules the scanner must implement (confirmed or found by the spike):
nested block comments in Postgres only; `#` comments and backtick
identifiers in MySQL; `E''` strings and `$tag$` quotes in Postgres. To be
covered by the test matrix as well: MySQL `--` needs a following whitespace,
MySQL backslash escapes in strings, MySQL `/*! ... */` executable comments
(treated as comments for splitting, as "may hide DDL" for 4.2). Splitting on
top-level `;` is not enough: `BEGIN ... END` bodies in MySQL `CREATE
PROCEDURE / FUNCTION / TRIGGER / EVENT` and Postgres `BEGIN ATOMIC` bodies
are tracked as blocks (a bare `BEGIN;` is a transaction start), and MySQL's
client-side `DELIMITER` directive is honored by a line-level pre-pass and never
sent to the server. SQLite has its own lexing rules (12.9): its `CREATE
TRIGGER` ends only at `; END ;`, as in `sqlite3_complete`, and `:a`, `@a` and
`$a` are three distinct parameters, so binding keys on the full marker text.

**Trade-off.** We own and must test a tokenizer. Its scope is intentionally
small (no grammar), and its test matrix (table-driven with `rstest`, snapshot
with `insta`) is the place where DBeaver-style parameter bugs are prevented.
Block tracking for compound bodies is the one piece that edges toward grammar;
it is kept to `BEGIN`/`CASE` ... `END` nesting inside `CREATE` routine
statements (where `END IF`, `END LOOP` and similar close their own
constructs, not a `BEGIN`).

**Blank lines separate statements** *(new 2026-12)*. As in DBeaver, `begin`,
an empty line and a `select` are two statements for run current, run all and
selection. A wrong split can turn a harmless statement into a destructive one
(`explain`, blank, `delete`), so the blank line is only a candidate and
`split_statements` cuts there when **all** of these hold:

- it is whitespace at parenthesis depth 0, outside strings, quoted names,
  comments and dollar quotes, with no compound body open and no custom
  `DELIMITER` in force;
- the next word, looking past comments, starts a statement in that dialect.
  Words that can also continue one (`do`, `end`, `desc`, `lock`, `fetch`,
  `values`, `table`, `where`, `union`, ...) never qualify;
- the statement above is recognised and complete: its last token is not an
  operator, a comma or a word that asks for more; `EXPLAIN`-like prefixes and
  `WITH` lists have reached their main verb; `INSERT` has its rows and
  `UPDATE` its `SET`; and it holds no MySQL `/*! */` comment.

Comments below the blank line go with the statement below. The statement above
has no terminator, and a cursor on the blank line still picks it. A `;` works
as before.

**Limits, on purpose.** No blank-line split after `ALTER`, `GRANT`, `REVOKE`,
`MERGE`, `COPY`, `DECLARE`, `PREPARE`, `EXECUTE`, `DO`, `COMMENT`, `LOCK` and
other unlisted heads; after `CREATE` of a view, routine, trigger, event, rule,
policy or schema, or with a `DEFINER`; after MySQL `CREATE TABLE` when a query
follows; after a statement starting with `(`; after `DESCRIBE t` or `ANALYZE t`;
or after a statement ending in a word such as `on`. There the user adds `;`.
The word lists are not a grammar: an unquoted alias spelled like a statement
keyword, alone after a blank line, is read as a new statement.

---

## Part 3 — Jobs, Cancellation, Errors

### 3.1 Job system

**Decision.** Every long-running operation (query, export, metadata refresh) is
a `Job` with a `JobId`, a state (`Queued | Running | Completed | Failed |
Cancelled`), and a `CancellationToken`. A `JobRegistry` in Core state holds
active jobs. The UI gets a `JobId` back immediately from the command that starts
the work and listens on a bounded channel keyed by that id.

**Why.** Matches the Constitution's Jobs section exactly and gives one uniform
lifecycle for everything cancellable. Serves Maintainability and UX.

**Trade-off.** None significant.

### 3.2 Cancellation *(revised 2026-11, spike)*

**Decision.** Cancel is always explicit, then the statement is driven to its
end; a future is never dropped as a way to stop work.

*(Revised 2026-12.)* Item 1 describes the server databases. SQLite has no
server and no side connection: its cancel is an in-process interrupt flag
read by a progress handler (12.4). Items 2 to 5 apply to it unchanged.

1. **Server-side cancel.** When a session is opened the Core captures its
   backend id (`SELECT pg_backend_pid()` / `SELECT CONNECTION_ID()`). Cancel
   runs `SELECT pg_cancel_backend($pid)` (Postgres) or `KILL QUERY <id>`
   (MySQL) from a **separate** pool connection (short acquire timeout,
   falling back to a one-off connection). Cancellable pool jobs (export,
   browse) capture their own backend id at job start. A cancel is only ever
   issued while the Core still holds the target connection open, because
   MySQL reuses connection ids after close: a late `KILL` could hit a stranger.
   A failed cancel is reported, not swallowed. A session released after its
   connection failed cancels nothing, since a restarted server may have given
   the id to another client. Closing never waits on the server: only an idle
   connection the caller closes says goodbye, bounded to 2 s, and any other is
   dropped (sqlx's TLS flush would otherwise wait for data that never comes).
2. **Drain, then decide.** After the cancel the Core keeps reading the stream
   (discarding rows) until the terminal result, bounded by a drain timeout. The
   job's `CancellationToken` stops buffering, not reading. The same path
   handles the buffer cap (2.3) and closing a tab (cancel, then close).
3. **Session policy.** An editor session is **kept** after a clean cancel:
   cancel acknowledged, stream drained, and a `SELECT 1` health check
   answered. A cancel error on the health check itself means a late cancel
   was absorbed; it is retried once. A Postgres "transaction aborted" (25P02)
   answer counts as alive: the user's manual transaction is theirs, so the
   tab shows "transaction aborted, ROLLBACK required" instead of silently
   rolling it back by reconnecting. The session is **closed** (and the next
   run opens a fresh one, with a visible "session reset" note) only when the
   drain times out, the health check fails with an I/O or protocol error, or
   a future was ever dropped mid-operation (a bug path, kept as a guard).
   A cancelled statement with parameters follows the same rules
   *(revised 2026-12, 29.2)*. sqlx's `Transaction` API is never used on sessions (user transactions are
   plain SQL), so its transaction-depth cancel bugs cannot apply there.
   *(Revised 2026-12, K8.)* While a transaction holds the user's work, the drain
   and the health check wait `transaction_cancel_wait_seconds` (Settings >
   Limits, 60 s) instead of the drivers' 10 s and 5 s: closing the session there
   loses that work, waiting loses nothing. Outside a transaction nothing
   changed. A tab still cancelling after 1 s says it is waiting and offers
   "Close the session", on a line away from Cancel, which sends
   `GiveUpCancel`; the drivers then close the session as on a timeout. 60 s
   covers a server busy undoing a large statement or a stalled link, without
   leaving the tab stuck for good when nobody is watching.
4. **Pool policy.** Pool connections hold no user state, so a pool connection
   whose work was cancelled or ended abnormally is detached and closed, never
   returned. Short metadata queries are not cancelled; an unwanted result is
   simply ignored.
5. **Recording.** "Cancelled" is a Core fact, not inferred from the result:
   after `KILL QUERY`, MySQL may return success (`SELECT SLEEP` returns 1,
   `DO SLEEP` returns Ok) or error 1317, and Postgres 57014 also comes from
   `statement_timeout`. A job is `Cancelled` if the Core issued a cancel before
   the statement's terminal result arrived; the server outcome is attached
   (for example "server reported success: the statement may have taken
   effect"), and rows received so far are kept and marked partial.

**Why.** The spike showed dropping a future leaves the server running and
stalls the connection's next use silently (30 s for a 30 s sleep), while a
clean server-side cancel leaves the connection usable within milliseconds with
its session state intact (temp tables, settings). Discarding after every
cancel would throw that state away for no safety gain; discarding only when
the protocol state is unknown keeps both safety and the user's session. Serves
Performance, UX and No Magic.

**Trade-off.** A drain and a health-check round trip after each cancel, and
more states to test (clean, late cancel, aborted transaction, drain timeout).
The spike verified the clean path on simple-protocol queries only. If Postgres cancel proves fragile, the `tokio-postgres` escape hatch
(1.2) provides a native wire-level cancel.

#### 3.2.4 Postgres driver: implementation status and deviations *(new 2026-11)*

Recorded after the first Postgres slice and an independent review (the
service-layer deviations found by the execution review are in 11.2):

- **Multi-statement strings run in full on the server.** `raw_sql` executes
  every statement (`SELECT 1; DROP TABLE x` drops the table). The driver only
  reports `extra_statements_discarded` afterwards. The caller must split
  scripts first (9.2, needs the `dbased-sql` scanner).
- **The pool is lazy.** `connect` opens one direct connection, then builds the
  pool lazily, so typed connect errors surface at once. The first cancel can
  therefore pay the pool's first connect and fall back to the one-off cancel
  connection.
- **Describe runs on the user's session** (Parse/Describe of the user SQL),
  so headers reach the UI before a slow statement finishes. It runs only for
  row-returning statements outside a transaction (a failed Parse would abort
  an open transaction; unknown state counts as inside). Cancel during Parse
  follows the normal cancel policy. Cost: one extra Parse round trip per
  statement. Inside a transaction, headers still arrive with the first row.
- **Abnormal close** (drain timeout, error, dropped future, failed health
  check) cancels the backend while the connection is still held, then drops
  the socket. A dropped `execute` future is only cancelled on the next call or
  on `close()`; callers must always call `close()`.
- **Unsupported for now:** COPY via `raw_sql` (closes the session), session
  idle timeout and reconnect, connect timeouts, parameterized/extended
  protocol. (`list_routines` is implemented since 2026-12, see 4.1.)
- **Decided (2026-11), Core-initiated cancel inside a user transaction:** a
  row cap or a gone consumer must not abort the user's `BEGIN` block. While a
  transaction is open the driver drains and discards the remaining rows
  instead of cancelling. An explicit user cancel still cancels. Requires
  reliable transaction-state tracking (sqlx hides the ReadyForQuery status).
  *Implemented:* the session tracks Idle / InTransaction / Unknown. Plain
  DML/DDL statements keep the state without a round trip, and a successful
  BEGIN is known to open a block (a probe there is a query, and would make a
  following `SET TRANSACTION ISOLATION LEVEL` fail); anything else
  (COMMIT, ROLLBACK, DO, CALL, scripts) gets one probe,
  `transaction_timestamp() = statement_timestamp()`. Unknown counts as inside
  a transaction (a false "inside" only costs time). Trade-off: a discard has
  no drain timeout, so a huge result inside a transaction is read to the end
  unless the user cancels. The same state is what `SessionHealth::InTransaction`
  reports (9.1), on all three drivers.
- **Decided (2026-12), caps and gone consumers on writing statements (all
  three drivers):** a stop the user did not ask for (row cap, memory cap, gone
  consumer) cancels a statement only when it is **clearly read-only** and no
  user transaction is open. Otherwise the driver reads to the end and discards
  the rows, so the statement finishes as written. An explicit user cancel
  still cancels. If a discarded statement then fails, its result is `Failed`
  with the server's error, never `Truncated` or `Cancelled`. A consumer
  already gone before the statement was sent still means it is not run.
  - *Clearly read-only* is one shared textual rule,
    `dbased_sql::is_clearly_read_only`: exactly one statement, starting with
    `SELECT`, `WITH`, `VALUES`, `TABLE`, `SHOW`, `DESCRIBE`, `DESC` or
    `EXPLAIN`, with no writing word anywhere outside strings, comments and
    quoted identifiers (`INSERT`, `UPDATE`, `DELETE`, `INTO`, `CALL`,
    `EXECUTE`, `NEXTVAL` and the like), and no MySQL executable comment.
    Everything else counts as a possible write.
  - *Evidence.* With a cancel on the cap, an autocommit
    `INSERT ... RETURNING` into a table with a deferred foreign key lost every
    row on Postgres while reporting `Truncated`. Plain `INSERT`, `UPDATE` and
    `DELETE ... RETURNING` and a data-modifying CTE happened to commit,
    because the server finishes the changes before sending rows; DBased does
    not rely on that. On MySQL a capped or abandoned `CALL` never ran the
    statements that followed its result set.
  - **Limit.** The text cannot tell what a function does:
    `SELECT writes_something(x) FROM t` passes as read-only, a cap cancels it
    and the server rolls its writes back (MySQL: on transactional tables).
    SQLite is not exposed to this: DBased registers no functions and loads no
    extensions. A safer mechanism, **not implemented and not verified**, would
    ask the server from the side connection, just before cancelling, whether
    the running transaction has written (Postgres
    `pg_stat_activity.backend_xid`, MySQL
    `information_schema.innodb_trx.trx_rows_modified`). It would not cover a
    first write made after the check, or effects outside the transaction. The
    only complete alternative is to never cancel on a cap.
  - *Trade-off.* A discard has no drain timeout, and the rule errs on the side
    of reading: `SELECT ... FOR UPDATE`, `PRAGMA` or `SHOW CREATE TABLE` are
    read to the end when capped.
- **Decided (2026-11), canceller API:** cancellation goes through a handle tied
  to a live session, never a bare `SessionId`, so a cancel can only reach the
  backend while the Core still holds that connection (no PID-reuse hazard).
  *Implemented:* `Session::cancel_handle()` returns a cloneable `CancelHandle`;
  cancel after close returns `SessionClosed`, and a lock on a "connection still
  held" flag orders a cancel against the close.

### 3.3 Export *(revised 2026-11)*

**Decision.** CSV export streams directly from a fresh query to disk via a
`spawn_blocking` writer using the `csv` crate over a buffered file. It never
reuses the result buffer and never holds the whole file in memory. It is a Job,
emits progress on a channel, and is cancellable like any other. The writer
emits UTF-8 and offers an optional BOM for spreadsheet compatibility. JSON,
JSON Lines, Excel and INSERT are in Part 25; Parquet is a later milestone.
Export and large copy-to-clipboard are always Core jobs, never driven through
the grid widget (its `dump` helpers call the delegate for every row, see 6.3).

*(Revised 2026-12.)* The export's session first takes what the tab's session
reads through: on Postgres `search_path`, `DateStyle`, `TimeZone` and the role;
on MySQL the current database, `sql_mode` and `time_zone`; on SQLite the
attached databases (`ExportCsv` carries the `tab`). What cannot be carried is
never exported silently: an aborted transaction, or a statement naming a
temporary table (Postgres and SQLite; MySQL cannot list them), is refused, and
the UI warns that an open transaction's uncommitted changes are not included.

*(Revised 2026-12.)* An export runs the statement again, so the UI **asks for
confirmation** before exporting a statement that is not clearly read-only, or
onto a file that already exists. The UI uses the same
`dbased_sql::is_clearly_read_only` as the Core, with the connection's dialect;
a statement whose connection is gone counts as a possible write. If the file cannot be written, the Core
cancels only a clearly read-only statement; any other one is read to the end
with its rows discarded (3.2.4), and the export then fails with the storage
error although the statement's changes were applied. On a connection that confirms
writes, the Core also refuses an unconfirmed export of such a statement (16.5).

**Why.** Export is the one operation that legitimately touches the full result
set; it must not inherit the row cap. Streaming to disk keeps memory flat for
arbitrarily large exports. Serves Performance.

**Trade-off.** Export re-runs the query rather than reusing buffered rows. This
is correct: the buffer is capped and possibly truncated; the export must be
complete.

### 3.4 Error model

**Decision.** One `CoreError` enum built with `thiserror`, defined in `core`
and mirrored as a stable `Event::Error { kind, message, detail? }` shape in the
`commands` crate, where `kind` is a machine-readable variant name. No `unwrap`
/ `expect` outside tests. The mapping from `CoreError` to the `commands` shape
happens at the single boundary where Core executes a `Command` (0.2); no
per-call ad hoc logic anywhere else. Database errors carry the server-reported
position when available so the editor can underline the offending token.
`anyhow` is allowed only at the `app` edge.

**Why.** A stable `kind` lets the UI react to error *categories*
(auth failed vs query syntax vs connection lost) without string matching.
Serves UX, Maintainability, and the Constitution's error-handling rules.

**Trade-off.** Maintaining the enum as new error sources appear. Expected cost.

---

*(2026-12, K8)* The fixed English a `CoreError` carries after its kind (what timed out, why a
selection or a setting is refused, why a session closed) is a `CoreSentence` of `commands`, so the UI
translates it without copying the words. What the system, a parser or a server says stays as sent.

## Part 4 — Metadata and Explorer

### 4.1 Lazy loading

**Decision.** Connecting loads nothing but the schema list. Expanding a node
loads only its direct children, through the Driver trait's `list_*` methods.

**Why.** Directly from the Constitution; a large database has thousands of
objects and eager loading would stall the connect. Serves Performance.

**Trade-off.** More round trips as the user explores. Each is small and lazy.

Routines load only when a schema's "Functions" or "Procedures" folder is
expanded. On Postgres, routines owned by an extension and routines the server
generates for another object (such as range constructors) are hidden: they are
not the user's and would bury the ones that are. MySQL lists the stored
functions and procedures of `information_schema.ROUTINES`.

### 4.2 Caching and invalidation *(revised 2026-12, implemented)*

**Decision.** Loaded metadata is held by the explorer (the UI), not cached by
the Core: the Core answers every `LoadChildren` from the driver, and there is no
TTL and no polling. Two refresh paths:

- **Manual.** The "Refresh metadata" action (palette, for the selected or active
  connection) marks everything loaded stale and reloads what is on screen.
- **Automatic, on DBased's own DDL.** When statements executed *through DBased*
  may have changed the schema, the Core sends `Event::MetadataInvalidated {
  connection }` and the UI does the same as for a manual refresh.

*Implemented detection (Core).* Each executed statement is classified by
`dbased_sql::schema_effect`, built on the in-house tokenizer (2.7), not on the
first keyword alone: comments, case, quoting and strings are skipped;
`EXPLAIN ANALYZE <ddl>` and Postgres `SELECT ... INTO new_table` count as
changes; a text with several statements or a MySQL executable comment counts as
a change. Clearly read-only statements (`SELECT`, `WITH`, `VALUES`, `SHOW`,
plain `EXPLAIN`), plain DML (`INSERT`, `UPDATE`, `DELETE`, `REPLACE`, `MERGE`),
`SET`, `USE`, `PRAGMA`, `ANALYZE`, `VACUUM`, `PREPARE` and savepoints do not.
`CREATE`, `ALTER`, `DROP`, `TRUNCATE`, `RENAME`, `COMMENT`, `GRANT`, `REVOKE`,
`ATTACH`, `DO`, `CALL`, `EXECUTE`, and anything unknown or unparseable do
(conservative fallback).

*Transactions.* The explorer reads through the pool, so it never sees an
uncommitted change. A per-tab `SchemaChangeTracker` remembers that a change may
sit in an open transaction (the text cannot tell whether one is open, so it
assumes it until the next end). `COMMIT` and `END` then invalidate again;
`ROLLBACK` (not `ROLLBACK TO`) and closing the session forget the change;
SQLite `RELEASE` invalidates, since it commits when it releases the outermost
savepoint. MySQL DDL commits implicitly, so its first invalidation is already
the right one. The price is at most one extra reload after an autocommit DDL
followed by a later `COMMIT`.

*When it fires.* After a statement was sent, whatever came of it: completed,
failed or cancelled, because it may have applied partly (scripts, MySQL implicit
commits, procedures that commit). Coalesced to at most one event per execution,
sent just before `ExecutionFinished`.

*UI mechanics (implemented).* Every loaded node is marked stale but keeps its
children on screen. Expanded nodes whose ancestors are all expanded reload at
once in the background and update in place, with a subtle "refreshing..."
marker; expansion and selection are kept. Collapsed or hidden stale nodes
reload when next shown, showing their old children meanwhile. A node that
vanished from its parent's new listing is dropped with its expansion (a late
answer for it is ignored). A reload that fails keeps the old children, marks the
node "may be outdated", shows a notice, and retries on the next expand. A newer
invalidation supersedes a reload in flight. Disconnecting forgets everything, so
reconnecting always starts from fresh metadata.

**Scope: connection-wide.** The event names a connection, not an object. The
explorer is lazy (4.1), so a full reload is only the few expanded nodes, small
queries on the pool; scoping would need the `sqlparser` AST for the target
object and buys little. *@TODO:* scoped invalidation with `sqlparser` (2.7).

**Limits.**
- Text only: `SELECT my_function()` that runs DDL, a trigger that does, and
  other server-side effects are not detected. `CALL` and `DO` are, by being
  treated as changes.
- Changes from another connection or tool stay invisible without polling; the
  manual refresh is the escape hatch. No client can guarantee zero staleness on
  a shared database without server-side hooks, which a client must not install.
- A server confirmation (command tag) is not available: sqlx's `QueryResult`
  exposes only `rows_affected` (see 1.2).
- Exports and table browse editing never run DDL, so they do not invalidate.

**Why.** Stale metadata after a user's own `ALTER TABLE` is one of the most
common DBeaver complaints. Over-invalidating is cheap because metadata is lazy
and small (4.1). The behavior stays predictable: it only ever reacts to the
user's own action. The FakeCore applies the same classifier and understands
`create table <name>` and `drop table <name>` (11.4), so UI tests see tables
appear and vanish.

*Also fixed with it:* expanding a disconnected connection in the explorer now
sends a tracked `Connect` (saved password, or the prompt when there is none) and
loads its children once connected, instead of an untracked `Connect` plus a
queued load that could only show a notice on `PasswordRequired`.

---

## Part 5 — Persistence and Security

### 5.1 Credential storage *(revised 2026-11, spike)*

**Decision.** Passwords are stored in the OS keychain through the `keyring`
ecosystem. `keyring` 4.x is split into `keyring-core` (the `Entry` API) plus one
crate per platform credential store; DBased depends on `keyring-core` and the
stores directly, selected per target OS, rather than on the umbrella crate:

- Linux: `zbus-secret-service-keyring-store` (pure Rust, no system packages)
  with exactly one runtime feature, `rt-tokio-crypto-rust` (the store has no
  default runtime; tokio is already in `core`). The libdbus-based store is
  rejected: it needs `libdbus-1-dev` to build. KWallet should work through its
  Secret Service API but is untested.
- macOS: `apple-native-keyring-store` (resolves, not yet compiled).
- Windows: `windows-native-keyring-store` (resolves, not yet compiled).

Wiring: the store is created once at Core startup and held as injected Core
state (entries are built from it, not from a process-wide default store).
Every keyring call is blocking, and an unlock prompt can block indefinitely,
so calls run on `spawn_blocking` and are never on the connect critical path:
while a prompt is pending the UI offers "enter password instead". Errors map
by variant (the enum is non-exhaustive, so there is a catch-all):
`NoEntry` means no saved password, `NoStorageAccess` (locked or dismissed)
means prompt for this connect, `PlatformFailure` (no D-Bus or no Secret
Service) means the store is unavailable for this run, with the platform
error's text kept as detail. The Core does not downcast to `secret_service` /
`zbus` errors: that would need both as direct dependencies kept in lockstep
with the store's, to change only a message.

The workspace config file stores only non-secret connection metadata (host,
port, database, user, options; for SQLite, the file path and read-only flag,
*revised 2026-12*) plus a key referencing the keychain entry. SQLite
connections have no password and never touch the keychain (12.2).
Plaintext passwords are never written to disk. In DBased's own code, secrets
are held in `secrecy::SecretString` and excluded from `Debug` and log output.
**Known limit, stated rather than overpromised:** `secrecy` only limits copies
on our side. `keyring-core` returns a plain `String`, D-Bus buffers hold the
secret, and sqlx's connect options keep the password in memory for the pool's
lifetime so it can open new connections.

If no Secret Service provider is present on Linux, the app falls back to
prompting per session, and may later offer an explicit, encrypted-file store as
a user opt-in (not a silent default).

**Why.** Secrets must never be on disk in plaintext. Taking the stores
directly keeps the dependency tree small and per-platform. Serves UX (no
re-typing) and security.

**Trade-off.** Slightly more wiring than a single crate. Validated on Linux
with gnome-keyring only (Part 10, item 7); macOS, Windows and KWallet are
verified when those targets are first built.

### 5.2 Configuration and workspace files *(revised 2026-11, spike)*

**Decision.** Storage is split by data shape, not forced into one store:

- **Human-facing config in a TOML file** (located via `etcetera`, XDG on Linux
  and macOS, no Tauri dependency; `directories` was dropped after 10 months
  without a release): connection metadata, their folders and environments, and
  settings. Changed with `toml_edit` so comments survive, and only by the Core
  (below). Written with atomic replace (temp file, sync, then rename) so a crash
  mid-write cannot corrupt it.
- **The saved session in plain files** *(new 2026-12)*: open tabs, their text and
  the layout, in the state directory, written only by the Core (Part 18).
- **Machine-managed, append-heavy data in SQLite**: query history first (later,
  saved snippets and cached metadata snapshots if they earn it). SQLite is
  reused through sqlx's sqlite backend, so it is **not a new major dependency**
  (see 1.2), and it gives durable incremental appends plus indexed search and
  pagination over a history that grows without bound. (`rusqlite` is the
  lighter alternative if sqlx is ever dropped.) *(Revised 2026-12.)* SQLite
  is now also a user-facing target database (Part 12). The two never mix:
  the history store is a Core-owned file in the state directory (20.4), opened
  by its own module with its own options (it may create its file and choose
  WAL), never listed as a connection and never reachable through the
  `Driver` trait or user SQL.
- Credentials stay in the OS keychain (5.1), never in either store.

**The settings in `<config dir>/dbased/config.toml`** *(2026-12)*, under
`%APPDATA%\dbased` on Windows:

```toml
[general]
language = "system"        # "system", "en" or "pt-BR"

[appearance]
theme = "dark"             # "light", "dark" or "system"
editor_font_size = 13      # 8 to 40
interface_size = "default" # "small", "default" or "large"
format_style = "standard"  # "standard" or "river" (33.6)
format_keywords = "upper"  # "upper", "lower" or "keep"
```

A missing or unknown value is its default. A file that is not valid TOML is
reported and left as it is; it never blocks startup. Part 16 adds two keys to
`[[connections]]`, Part 17 adds `[[folders]]`, `folder` and `position`, and Part 18
adds `[session] restore`, Part 20 `[history] keep`. Custom themes read from files and custom shortcuts would
each be a further table or file here.

**One writer: the Core** *(revised 2026-12)*. Until now `ui` saved the settings and
`core` rewrote the whole file for connections, dropping comments, and both could
write at once.

- **`ui` only reads,** once, before the first frame: the theme and the sizes must be
  known then, and waiting for an event would flash the wrong ones. It reads the file
  itself, so it still does not depend on `core`.
- **Every change is a command.** Connections and folders have theirs; settings use:

  ```rust
  pub enum SettingsTable { General, Appearance }
  pub enum SettingValue { Text(String), Integer(i64), Boolean(bool) }

  SaveSetting { request: RequestId, table: SettingsTable, key: String, value: SettingValue },
  ```

  It ends with `RequestCompleted` or `RequestFailed` (`Storage`). The UI applies a
  setting at once and shows a notice if saving failed. The meaning of a value stays in
  `ui`; the Core only writes it. The enum has no table for connections, so a setting
  cannot damage them.
- **A change is read, edit, write.** The Core reads the file again, changes only the
  record or key concerned with `toml_edit`, and writes it. Comments, unknown keys and
  edits made by hand meanwhile are kept. A new connection id is the highest of the
  file and of memory, plus one.
- **Two running instances** take turns: an exclusive lock on `config.lock` beside the
  file (`File::try_lock`, retried for 2 s, then `Storage`) covers the three steps. The
  other instance shows the change at its next start.
- **An invalid file is never overwritten,** by any command. *(2026-12)* A file of zero
  bytes counts as invalid: DBased never writes one, so it is a lost write, and reading
  it as "no connections" would hide that.
- *(2026-12)* The temporary file is synced before the rename, and on Unix the directory
  after it. A replaced file keeps its permissions, and a symbolic link to the file is
  followed, not replaced.
- **A connection id is never used again** *(2026-12)*: `[ids] last_connection` records
  the highest ever given, so a secret left in the keychain cannot pass to a new
  connection. Existing ids do not change.
- The earlier `<config dir>/dbased/theme` file is moved into `[appearance]` by the Core
  at startup and removed once that is saved. `ui` reads that file *before*
  `config.toml` and uses it when the key is absent, so it never falls between the two.
- **FakeCore** remembers saved settings (`saved_settings()`) and can refuse them.

*Acceptance tests:* comments, unknown keys and a hand edit made after startup survive a
settings change and a connection change; two stores saving in turn keep both changes;
an invalid file is byte for byte the same after a refused save; `ui` contains no call
that writes the file. The step is E2 of 18.8, then E5.

**Why.** Config is small, mostly static, and benefits from being readable and
diffable, which a flat file gives and a database does not. History is unbounded
and needs indexed search and cheap incremental writes, which a flat file handles
badly and SQLite handles well. Serves Simplicity, Performance, and the
Constitution's human-readable-config preference.

**Trade-off.** Three places instead of one store. The boundary is unambiguous: if
a human edits it, it is the TOML file; if it is where the user left off, it is the
session; if it grows without bound, it is SQLite. The file's format is known on both
sides, `ui` for reading settings and `core` for writing. *(Revised 2026-12.)* The
Dock's own serialized tree is no longer stored (18.1).

### 5.3 Transport security *(new 2026-11, revised after spike)*

**Decision.** TLS uses rustls with the operating system trust store (the sqlx
rustls-with-native-roots feature, and `rustls-platform-verifier` where a
non-sqlx path needs it). Connection settings expose the standard modes
`disable`, `prefer` and `require`. Certificate verification modes, a custom CA
file and client certificates are **not implemented**: the traffic is encrypted
but the server is not authenticated. **The default for a new connection is
`require`.**
sqlx's own default on Postgres is `prefer`, which silently falls back to
plaintext, so DBased always sets the mode explicitly and never inherits the
library default. Choosing `prefer` or `disable` is an explicit user choice shown
with a visible warning in the connection form and on the connection itself
(No Magic: an unencrypted connection is never an accident). The form names the
modes in plain words (required, preferred, off) with one line saying what the
chosen one does, including that none of them yet checks the server's identity. *(Spike, 2026-11.)* `tls-rustls-ring-native-roots`
builds; `require` works on both databases and fails clearly against a server
without TLS. Verification against native roots or a real CA bundle is
**not yet tested** (the spike only had a self-signed certificate); this must
be verified before verify modes are added.

**A server without TLS (2026-12).** The default stays `require`; `prefer` and `disable`
stay explicit opt-ins, never an automatic fallback. When a connect or test fails only
because the server answers the TLS request with "no TLS here" (sqlx reports the same
message for Postgres and MySQL), the drivers map it to the dedicated
`CoreError::TlsUnsupported` / `ErrorKind::TlsUnsupported` (stable kind
`tls_unsupported`) instead of the generic `Tls`, so the UI never matches on message
text. Other TLS failures (bad certificate, handshake errors) stay `Tls` and offer no
shortcut. For `TlsUnsupported` the UI offers the explicit action "Connect without
encryption" in the connection dialog's test result and in the notice shown when a
connect or run fails.

*(2026-12, product owner)* It is offered to **every mode that demands encryption**, `require`
and `verify-full`, on any machine, with or without a tunnel. *Trade-off, accepted:* whoever
controls the network can force this answer and then read the password; a question stands in
between. A certificate that fails its check, a timeout or a dropped connection never leads
here.

- The question opens on Cancel (16.4). It shows the connection's mark, name and environment,
  names `host:port`, and says that the queries, the data and possibly the password can be
  read on the network, and that a VPN or an SSH tunnel protects that stretch. Through a
  tunnel it says that the stretch to the SSH server stays encrypted; on this computer
  (`localhost`, `127.0.0.1`, `::1`, no tunnel) that nothing crosses the network.
- Confirming sets that one connection's mode to **`prefer`**. The notice saves it with
  `PasswordUpdate::Keep` and connects once the save is confirmed; if the save fails nothing
  connects and the notice says so. The dialog changes its form and tests again, and the
  choice is saved with Save, like any other field.
- The answer holds only for the server the question named: an edit drops the offer.
- *Why `prefer` and not `disable`:* in both drivers `prefer` encrypts whenever the server
  offers TLS, without checking the certificate, and when that handshake fails the connect
  fails; it never falls back to clear text (proven with a stand-in server in
  `crates/core/tests/tls_impostor.rs`). So it goes unencrypted only while the server has no
  TLS, and encrypts by itself once it has. *Trade-off:* it stays unchecked after that, and
  the user raises the mode by hand.
- MySQL: an account with `caching_sha2_password` whose password the server has not cached
  gives it only over TLS (sqlx's RSA exchange is not built in), so the next connect fails with
  a message that says so and names the two ways out.

The default for new connections never changes, and nothing is downgraded without the
confirmation. The explorer shows the open padlock on every server connection whose mode is
not `require` or `verify-full`. FakeCore simulates the failure: a mode that demands
encryption against the host `fake::NO_TLS_HOST` (`no-tls.test`) fails with `TlsUnsupported`.

**Dev servers.** `compose.yaml` runs the dev Postgres with `ssl=on` and a self-signed
certificate generated inside the container on first start into the `postgres_tls`
volume (nothing committed; the entrypoint wrapper fixes the key's owner and mode 0600,
which Postgres insists on). MySQL 8.4 generates its own certificates. Both accept
`require` from the app; see `dev/README.md`. Integration tests keep their own
containers, with and without TLS (a stock Postgres, a Postgres with a
certificate generated on start, and MySQL with its own or `--tls-version=`).

*(2026-12)* For version 0.3, Part 28 adds the check of the server's identity, which becomes the
default for new connections, and connecting through an SSH server.

**Why.** Defaults must be safe.

**Trade-off.** Until Part 28 is built, an encrypted connection does not say who answers it.

---

## Part 6 — Frontend (GPUI)

These sections are the GPUI-era replacements for the superseded Tauri-era UI
decisions listed in 0.4. They live entirely in the `ui` crate.

### 6.1 SQL editor *(revised 2026-11, spike, human test)*

**Decision.** Use gpui-component's native code editor (`EditorState` with
`.language("sql")`) for the SQL editor; it is used as provided, not rebuilt.
Capabilities and honest limits are recorded in 0.4. No lazy-load gymnastics are
needed (it is native, not a webview), so there is no startup penalty to schedule
around. The editor is treated as a **swappable sub-component behind an
interface** (UI exchanges SQL text, selections and completion requests), so it
can be replaced or wrapped without touching the rest of `ui`.

*(Spike, 2026-11.)* SQL highlighting needs the `tree-sitter-sql` feature and
the multi-cursor actions need `gpui-base` (0.1). Large files: the editor's
own docs target about 50K lines; a 100K-line file opened in about 0.3 s and
edited at under 9 ms per keystroke, but RSS grew from 127 MB after open to
about 295-385 MB. The editor is for scripts, not dumps: files above the
upstream target (about 50K lines or 5 MB, to be tuned) open only after a
warning that names the size. Editor memory is a **watch item, not a budget**,
until it is known whether the growth is a one-time cost (highlighting, layout)
or grows with edits; the latter would be a defect to fix upstream.

*(Human test, 2026-11.)* Every editor shortcut needs keyboard focus, and the
spike's shortcuts silently did nothing until it focused the editor. Rule: the
editor takes focus when its tab is opened or activated, and a tab restores
focus to its editor when the user returns to it.

*(Human test, 2026-11.)* **Input methods and symbol entry.** gpui on X11 talks
to input methods only through XIM (the `zed-xim` crate): it needs
`XMODIFIERS=@im=<name>` and a running XIM-capable daemon (ibus, fcitx5),
otherwise it finds no server and text arrives as plain key events. There is no
IBus/fcitx D-Bus path, and `Window::show_character_palette()` does nothing on
Linux. `Ctrl+.` stays bound to the upstream code actions (`ToggleCodeActions`),
matching VS Code's Quick Fix; they become useful once an SQL language server
is attached. An emoji and symbol picker (a command-palette entry that inserts
text at the cursor, independent of any input method) is **low priority** and
may be dropped. Where an input method is connected and uses `Ctrl+.` itself,
it sees the key first and wins (to verify on XIM and Wayland). The docs list
the environment an input method needs, because a hotkey that opens nothing is
usually the desktop, not DBased.

**Why.** Native, Tree-sitter highlighted, LSP-capable, GPU-rendered. Covers a SQL
client's editing needs without a webview. Serves Performance and Simplicity.

**Trade-off.** Below Monaco in power (see 0.4). Multi-cursor basics exist
upstream; the VS Code-style commands built on them are tracked as OPEN-6. The
input component exposes no IME preedit/commit callbacks (only
`marked_text_range` and Change / PressEnter / Focus / Blur events), so IME,
dead keys and paste quality can only be checked by a manual checklist on X11
and Wayland (Part 10, item 3). The own picker is a small extra component, kept
because symbol entry would otherwise depend on each user's desktop setup.
Contained to `ui` either way.

### 6.2 UI state *(revised 2026-11, spike)*

**Decision.** UI state lives in GPUI entities (owned by the GPUI `App`), sliced by
concern: connections, open tabs, explorer/metadata view-models, jobs. Large
result-set rows do **not** live in UI entities; they stay in the Core buffer (2.3)
and the grid reads pages from there. The only rows the UI holds are the grid's
small, bounded window cache of display strings (6.3).

**Why.** Keeping bulk rows out of UI state preserves the virtualization win and
keeps UI updates cheap. Matches the Constitution's "keep state simple" and
"avoid global mutable state". Serves Performance and Maintainability.

**Trade-off.** Two homes for state (UI view-models vs Core buffers). The boundary
is clear: shared UI facts in entities, bulk data in Core.

### 6.3 Grid, tree, and docking *(revised 2026-11, spike)*

**Decision.** The data grid is gpui-component's virtualized `Table`, kept as
is, fed by windowed fetches (2.3); the explorer tree and history use its
virtualized `List` / `tree`; panel arrangement uses its **Dock** (resizable
panels, draggable tabs, nested splits, serializable layout). The grid consumes
the columns-once / rows-as-arrays payload from 2.5 directly. Grid and editor are
wrapped behind our own traits so a custom element built on `gpui-base`
primitives can replace either if a limit is hit.

*(Spike, 2026-11.)* Grid rules:

- The `TableDelegate` reports the row count and renders each cell on demand;
  `visible_rows_changed` requests the windows around the visible range (200
  rows each) from the Core, and requests for windows already scrolled past are
  dropped. The UI keeps a small LRU of windows as display-ready strings (the
  spike used 24 windows, 4,800 rows); bulk rows stay in the Core (6.2).
- `render_td` is O(1): a lookup and a clone, no formatting or decoding. Cells
  of a window not yet arrived render a deliberate loading state (a muted
  skeleton of the same height), never a layout shift.
- **Frame budget.** The grid repaints only on change (scroll, window arrival,
  selection, resize); an idle grid renders no frames. Scroll APIs such as
  `scroll_to_row` are called only when the target row changes, never per frame
  (each call notifies). Window arrivals notify once per window (cheap: about
  100 notifies/s while flinging still gave one render per frame). The grid's
  render cost must stay **under 8 ms of CPU per frame** on the reference
  machine at the default window size; the spike measured 8-11 ms (including
  its stats overlay), which leaves no headroom under CPU contention (frames
  then fall to 30 fps). Profiling and reducing that cost is part of the grid
  milestone; if the Table's own per-cell overhead cannot be brought under the
  budget, that is the trigger for the custom element above.
- **Autofit.** Double-clicking a column's resize handle (the Table's
  `TableDelegate::fit_column` hook) or the palette's "Autosize all columns"
  fits columns to `max(header, widest cell)`, shaped with the theme font through
  GPUI's text system, clamped to 40-600 px of content (a floor that keeps the
  column grabbable, a ceiling so one huge value cannot push the other columns
  off screen) plus the Table's cell padding. Only rows in the window cache are
  measured, and only the 64 longest strings among them, so the fit is instant
  and can be off after scrolling loads longer values. It runs on the gesture,
  never per frame.
- Sorting is a delegate callback that sends a `Command` to the Core and reloads
  the windows; export and large copies are Core jobs (3.3), never the Table's
  `dump` / `dump_range`.

Dock rules: placements are left, right, bottom and center only (0.4). Panels
are registered with `register_panel(name, builder)` keyed by `panel_name()`,
wrapped with `panel_handle` and added with `panel_view` / `add_panel_view`
(plain `add_panel` loses tab titles). Layout can round-trip through
`DockArea::dump` / `load` (sizes and per-panel state included; unknown panel
names restore as placeholders that keep their state). *(Revised 2026-12.)* It is
not used in 0.1: the saved session keeps the tabs and sizes instead (18.1). The panel registry is a library-owned
global, accepted because it is confined to `ui`.

**Why.** All three are provided and GPU-virtualized, and the spike confirmed the
Table virtualizes rows rather than holding them. Removes the need to build or
wire TanStack-equivalents. Serves Performance and the Constitution's
virtualization mandate.

**Trade-off.** Tied to gpui-component's component APIs, which are pre-1.0 and
change on minor versions. Contained to `ui` and pinned per 0.1. The grid's
fixed per-frame cost is the tightest performance margin in the UI; the release
build now draws it near the 6 ms of a 165 Hz frame on the CPU side
(Performance Goals, Measured), with little to spare. *(2026-12.)* Part 21 measures where
it goes and designs the custom body.

### 6.4 Theme and toolbars *(new 2026-12)*

**Decision.** DBased ships Ayu Dark (default) and Ayu Light, defined in
`crates/ui/themes/ayu.json` after `ayu-theme/ayu-colors`. Text colours that
fall short of WCAG AA in the upstream palette (mostly light syntax colours and
muted text) are darkened or lightened with the hue kept. The choice (`light`,
`dark` or `system`; dark when there is none) is made in the View menu, in the
settings dialog or from the button at the end of the status bar, which stays as
a shortcut; Ctrl+Shift+D and the palette toggle light and dark. `system`
follows the appearance the OS reports, which on Linux comes from the XDG
desktop portal (without one it reads as light). The choice is kept in the TOML
config (5.2).

**Title bar and menu** *(2026-12, product owner: the options were hard to find,
then: one slim row that hides the menu)*. We draw the title bar. Folded, it is
one row: the window's buttons, a menu button (tooltip "Menu (F10)"), the
application name and the active tab's connection and engine, and room to drag.
The button or F10 replaces the context with the words File, Edit, View,
Connection, Query and Help, the first menu open; pointing at another word
switches, and closing the menu folds them back. The connection's environment
goes after its name and a search entry before the right-hand buttons.

The window's buttons sit where the desktop's layout puts them (left on MATE,
right on Windows); macOS keeps its traffic lights and native menu bar. Dragging,
double-click to maximize, edge resizing and the right-click window menu work as
in any window, and closing asks as Quit does. Where Linux only offers the
system's title bar (X11 without a compositor or without `_GTK_FRAME_EXTENTS`,
some Wayland compositors), it stays and the menu words get a row of their own,
never two title bars. The library tells compositing apart loosely: an X11 window
manager with compositing switched off can leave a dark margin around the window.
While a dialog is open the bar is dimmed like the rest of the window.

Its entries come from the action registry, as the palette and the
tooltips do, with their shortcuts; every action is in exactly one menu (the theme toggle is in none: the three
theme entries are enough), one
that does not apply is disabled, and the current theme and the shown explorer
are ticked. Connect, disconnect, edit and delete (menu, explorer toolbar and
palette) act on the connection selected in the explorer, else on the one of the
tab on screen; the menu entry names it and delete still asks. F10 opens the menu, arrows move, Esc closes. The menus are built on the upstream popup menu because upstream's `AppMenuBar`
cannot be opened from the keyboard, and the bar is our own because upstream's
`TitleBar` draws its buttons on the right only, whatever the desktop says.
Alt alone does not open it. On macOS the same entries go to the
native menu bar, which shows no ticks or disabled states.

**Edit menu and copying.** The Edit menu starts with undo, redo, cut, copy,
paste and select all. They are the input's own actions and go to whatever had
the keyboard when the menu opened; on a grid only copy applies. Ctrl+C on a grid
cell copies its whole value (asked from the Core, because the grid holds
shortened text), NULL as empty text. For this the result grids select cells, as
browse grids do. These six are not in the palette, which takes away the focus
they act on. *(2026-12.)* Copying more than one cell, and other formats: Part 22.

**Settings** (Ctrl+comma, File menu, palette): theme, interface size, editor
font size and language, each applied and saved as it is picked. It is our own
small dialog; upstream's `setting` page brings a sidebar and a search box.

There is no window-wide toolbar. Each toolbar belongs to what it acts on: the
editor tab (run, run all, cancel, connection selector, session status when it
needs attention, new tab), the browse tab (reload, add and delete row, preview, apply), the result
tab (autosize, export) and the explorer (new connection, connect or
disconnect, refresh). Universal actions are icon buttons whose
tooltip names the action and its shortcut. What concerns one row or cell is in
its right-click menu, in the explorer tree and in both grids, and everything is
also in the menu bar; toolbars have no overflow menu of their own. The explorer
stands beside the dock, not in it, so the dock adds no menu to it (Ctrl+B hides
it). The editor and result tab bars keep the dock's own "⋯" (zoom and close),
which upstream always draws. A tab cannot change connection while it runs or after a
failed transaction.

**Why.** What a button affects is visible from where it sits, and the idle
screen shows few controls. Serves UX and Simplicity.

**Trade-off.** Icon buttons need a hover to be learned. The contract does not
say whether a session has an open transaction, so changing connection closes
such a session, rolling the transaction back.

---

### 6.5 Wheel scrolling *(new 2026-12, product owner)*

On Linux a wheel notch arrives as one event of three lines and the toolkit
applies it in one jump; neither gpui nor gpui-component 0.9.1 eases it. The grids
(results and browse) and the explorer tree do, through one small piece in `ui`
that listens in the capture phase and moves the public scroll handles:

- A notch adds to a target; the offset eases out towards it (exponential, time
  constant 40 ms, so the path is the same at any frame rate), is clamped to the
  content, ends exactly on the target and asks for no further frames.
- Input that is already fine-grained is applied by the toolkit as before and
  ends the motion: pixel deltas, and line deltas under one line (X11 reports
  touchpads and high-resolution wheels as lines).
- A key press, a mouse button (cell, scrollbar) or any other change of the
  offset (`scroll_to_row`, a reload) ends the motion: it never pulls the view
  back.
- The system's reduced-motion setting turns it off.

The dev profile builds dependencies with `opt-level = 1`: without it a grid of
40 columns took about 58 ms to draw a frame, far over the budget, so no easing
could look smooth in a dev build; with it about 9 ms, close to a release build.

The SQL editor is not covered. Its offset can only be set for the next layout
and its content height is not public, so it would need its own variant of this;
it is revisited if the upstream input exposes a scroll handle.

### 6.6 Languages *(new 2026-12, product owner)*

**Decision.** English and Brazilian Portuguese, with `rust-i18n`, the library
gpui-component uses for its own texts, at the same version, so one switch
changes both. One file per language in `crates/ui/locales`, keys grouped by
area. The choice is `system` (what the OS reports, on Windows the display language;
any `pt` is Portuguese, anything else English), `en` or `pt-BR`, and applies without a restart. Counts have
`one` and `other` keys, and numbers take the language's separators. The palette
finds a command by its English or its translated name.

Not translated: SQL, object names, database server messages, logs, and the
names of drivers. An error from the core is put into words from
its `ErrorKind`, keeping the detail as sent; sentences `core` writes inside that
detail stay in English until the contract gives them a structure. A notice
already on screen keeps the language it was written in.

Tests check that both files have the same keys and placeholders, that every key
is used and exists, and that no text is written straight into the code.

---

### 6.7 Dialogs *(new 2026-12, product owner)*

- **Motion.** Every dialog opens and closes the same way: a fade with a settle of a few pixels, 140 ms,
  ease-out, the dim behind it fading along. The search box appears at once. All go through
  `crate::modal`; a test refuses any other call.
- *Why not upstream's own:* it slides from the top of the window in 250 ms and its dim appears at full
  strength on the first frame. The workspace draws the dim, and the theme's `overlay` is transparent.
- With an alert over a dialog, only the workspace is dimmed.
- **The connection dialog has two tabs**, so that creating a connection stays simple. *Connection* has what
  is needed to connect. *Environment* has the environment, the question before writes (Part 16) and
  later the transaction mode (Part 27). Its label shows the environment chosen. Version 0.3 adds *SSH*
  between them (28.7).
  An error on the other tab brings that tab up, on its field. Switching never moves the buttons.
- **History search:** Enter before the results of the typed text arrive opens the first one when they do.

## Part 7 — Testing *(revised 2026-11)*

**Decision.** The Core is tested with (a) unit tests using a mock `Driver` impl
(`mockall` at the trait boundary; hand-written fakes for stateful things such as
an in-memory catalog), and (b) integration tests against ephemeral Postgres and
MySQL via `testcontainers` (with `testcontainers-modules`, falling back to
`GenericImage` if a module lags the core crate), one container per test binary
and one database per test. The tokenizer and parser layers (2.7) use
table-driven tests (`rstest`) and snapshot tests (`insta`). Tooling: `cargo
nextest` for test runs (plus `cargo test --doc`), `cargo deny` for licenses,
advisories and sources, and `cargo machete` for unused dependencies. The `app`
crate stays thin enough to need almost no tests. The Core never needs a UI to be
tested; the UI has its own automated layers (7.1), kept apart from the Core's.

**Why.** Fulfills "the Rust Core must be testable without any UI". The mock
driver tests the engine logic; testcontainers tests the real driver impls; the
tokenizer is exactly the kind of component where tables and snapshots catch
regressions cheaply. Serves Testing and Maintainability.

**Standardization.**

1. **Layers, separated by cost.** Unit and tokenizer tests need no Docker and
   always run (`cargo test`). Integration tests need a container runtime and sit
   behind an `integration` cargo feature, so a plain `cargo test` stays fast for
   anyone without Docker. *(Revised 2026-12.)* SQLite driver tests need no
   container (temporary files) and run in the default suite (12.12).
2. **One source of truth for images.** Database images and versions are
   declared once, in a test-support module of `core`. Initial matrix: Postgres 17
   and MySQL 8.4; older supported versions (Postgres 14, MySQL 8.0) and MariaDB
   are added as the matrix grows. The development compose file (below) reads the
   same versions.
3. **One runner.** `cargo nextest` with `default` and `ci` profiles, plus
   `cargo test --doc` (nextest does not run doctests). The exact commands live in
   `AGENTS.md`.
4. **Automated tests never depend on a shared, long-lived database.** They use
   `testcontainers` exclusively: one container per test binary, one database
   per test.
   *(2026-12, Postgres 18)* `DBASED_TEST_POSTGRES_IMAGE` overrides the Postgres image, so
   that `.env` stays at 17 and the default run is not doubled. One more CI job runs the
   Postgres suites on 18.
5. **Podman is supported** through testcontainers (`DOCKER_HOST`); the project
   does not require Docker specifically.
6. **Manual development environment.** A `compose.yaml` at the repository root
   provides Postgres and MySQL with sample data for exploring the real app
   (explorer, grid, editing) by hand. It is a developer convenience and is never
   used by automated tests.

**Trade-off.** Integration tests need Docker or Podman available locally and in
CI, and are slower than tests against an already-running database because
containers must start (reusing one container per binary limits this). Keeping both
testcontainers and a development compose file means image versions live in two
places; the single declaration in item 2 prevents drift.

### 7.2 Continuous integration and builds *(new 2026-12)*

**Decision.** GitHub Actions builds and tests on Linux (`ubuntu-22.04`, so the
binary also runs on older distributions) and Windows (`windows-2025`, MSVC).
Linux runs format, clippy, tests, doctests, the dependency-direction checks and,
in a separate job, the container integration tests. Windows runs clippy, the
tests and a real Credential Manager round trip; it runs no containers. Both
upload a release build as a short-lived artifact. The Windows exe is a GUI
subsystem program with a version resource, a static C runtime and an 8 MiB main
thread stack; CI checks its imports and starts it once. Third-party actions are
pinned by commit SHA and only official ones are used.

**Why.** Windows is a daily target and nothing else catches its path, line
ending and linking differences.

**Trade-off.** The hosted Windows runner has no GPU, so the smoke test shows
that the app starts and paints through software rendering, not how it behaves on
real graphics hardware, display scaling or keyboard layouts.

### 7.3 Packages and releases *(new 2026-12)*

**Decision.** Every CI run builds what a release would ship and tests it:

- **Windows:** an Inno Setup installer (per user, no administrator rights) and a
  portable zip. CI installs an older version number, upgrades it, starts the app,
  uninstalls and checks that the settings stay, then installs again as an account
  that is not an administrator.
- **Linux:** a `.deb` and a portable `tar.gz`, built on `ubuntu-22.04`, so the
  oldest supported releases are Ubuntu 22.04 and Debian 12 (glibc 2.35). CI
  installs the `.deb` in clean containers and starts the app under Xvfb. No
  AppImage: bundling the graphics stack is where it breaks, and the tarball
  covers other distributions.
- **Licenses:** `THIRD-PARTY-LICENSES.txt`, written by
  `scripts/release/licenses.sh` (`cargo-about` plus the notice files it does not
  collect, such as the Lucide icons'), ships in every package. `about.toml` lists
  the accepted licenses; a new one fails the build until reviewed. The source
  offer of the GPL is met by the source archive of the tag, on the same page as
  the binaries.
- **Version:** only `[workspace.package] version` in `Cargo.toml`.
- **Icon:** `assets/icon/`; after changing a drawing run
  `scripts/release/render-icons.py`. A database whose middle slice is a visor;
  `variants/sunglasses*.svg` is the runner-up the product owner asked to keep *(2026-12)*.

**Why Inno Setup and not WiX.** Inno Setup is free for any use, is on the Windows
runner, installs per user naturally and is a first-class `winget` installer type.
An MSI matters mainly for central deployment in companies; per-user MSI is
awkward, the WiX 3 on the runner is past its end of life, and WiX 6 added a
maintenance fee for its binaries.

**Steps of a release.**

1. Set the version in `Cargo.toml`, run `cargo metadata` to update `Cargo.lock`,
   and merge to `master` with CI green.
2. Tag the merge commit `v<version>` and push the tag. `release.yml` runs the
   whole CI and creates a **draft** release with the installers, the portable
   archives and `SHA256SUMS`. It fails if the tag and `Cargo.toml` differ.
3. Try the files on a real Windows machine and a real Linux desktop (window,
   icon, menu entry, connecting, a saved password after a restart, upgrade from
   the previous release).
4. From 0.4, sign before publishing (33.5): download the draft's files into an
   empty folder (`gh release download v<version> --dir <folder>`), run
   `scripts/release/sign.sh <version> <folder> <secret-key> <public-key-file>`
   from a checkout of the tag, and add `SHA256SUMS.minisig` to the draft. The
   script refuses files of another version and a key the app does not hold,
   and checks the signature it made. Without the signature installed copies see
   the new version and download nothing.
5. Edit the notes and publish the draft. Nothing is published automatically.

**Signing keys** *(new 2026-12)*. Two Ed25519 minisign key pairs, the one in
use and a spare kept offline, each with a password (`minisign -G`; from minisign
2.0, `minisign -G -E`). The secret keys never enter the repository or GitHub.
The second line of each public key file goes into `PUBLIC_KEYS`
(`crates/core/src/update/verify.rs`); both are there since 2027-01-01. A build
with an empty list would check for versions and download none.

**Unsigned builds.** Windows SmartScreen warns about the installer and the exe,
and the warning returns with each new file until it gains reputation. Signing
needs a code signing certificate issued to a verified person or organization,
with the key in a hardware token or a cloud signing service, then a signing step
for the exe before packaging and for the installer after it, with the credential
as a repository secret. Options to evaluate: a free programme for open source
projects (SignPath Foundation), Microsoft's paid signing service (availability
depends on the country and kind of account), or a commercial certificate.
The `.deb` is not signed either; that only matters with an APT repository.

### 7.1 UI testing *(new 2026-11, revised 2026-11, human test)*

**Decision.** The UI is tested automatically in layers, all in `crates/ui` (and
`crates/app` where needed), none touching a real database (a fake command/event
channel stands in for the Core, 0.2):

1. **Logic, no UI.** Core and `commands` tests (above). SQL lexing, command
   dispatch and result formatting stay free of GPUI.
2. **Interaction tests, no display or GPU.** `#[gpui::test]` with
   `TestAppContext` / `VisualTestContext`: simulated keystrokes and clicks,
   actions, focus, keybindings, layout bounds (`debug_bounds`), deterministic
   time (`run_until_parked`, `advance_clock`), and state of the Table, Dock and
   editor. One shared `launch()` helper initializes `gpui_component::init`,
   fonts, theme and keybindings and wraps the view in `gpui_component::Root`.
   Structure dumps (the Dock layout dump, accessibility info per element) use
   `insta` text snapshots.
3. **Visual snapshot tests, no display server.** `gpui::HeadlessAppContext` with
   the headless renderer (wgpu/Vulkan on Linux, Metal on macOS) and
   `capture_screenshot`, which returns an image. It needs a Vulkan device (a real
   GPU or the lavapipe software driver) but no X11 or Wayland. Rules: one fixed
   window size per case, one theme per case, a **bundled font** (system fonts are
   the main source of drift between machines), and the real asset source so icons
   render. Baselines live in `tests/visual/baselines/<os>/` (Linux and macOS
   never share baselines: different text rendering), compare per channel with a
   small tolerance and a match threshold (start from Zed's 2 and 99%), write
   `*_actual.png` and `*_diff.png` on failure, and regenerate with
   `UPDATE_BASELINE=1`. Visual tests run with `--test-threads=1` because the wgpu
   device is process-wide, and fail with a clear message, never silently skip,
   when no Vulkan device exists.
4. **Optional end-to-end on a real display (local only).** Launch the app, drive
   it with `xdotool` (X11) or `ydotool` (Wayland), capture with `import`, `grim`
   or a desktop-portal screenshot, compare loosely. Fragile and compositor
   dependent, so never required in CI.

*(Human test, 2026-11.)* Shortcut and multi-cursor behavior is tested through
the real keymap, not by calling actions directly: `dispatch_keystroke` in
layer 2, XTEST events (as `xdotool` sends them, also under Xvfb) in layer 4.
Gap: the editor has no public getter for the selection count or the list of
selections, so such tests can only assert through text or a DBased-side
wrapper until upstream exposes one (OPEN-6).

Not adopted: Zed's own visual runner and `VisualTestAppContext` (macOS only), and
the `gpui-mcp` bridge (needs a patched GPUI; revisit only if it supports the
pinned snapshot).

Dev-dependencies (added when the first UI test exists, not before, to respect the
no-unused-dependencies rule): `gpui`, `gpui-component` and `gpui-pre-platform`
with their `test-support` features, `gpui-pre-wgpu` (exact pin, centralized in
`[workspace.dependencies]`), `image`, and optionally `image-compare` and `insta`.
CI on Linux installs `mesa-vulkan-drivers` and `libvulkan1` (software Vulkan);
macOS runs its own Metal baselines.

**Why.** The maintainers develop on machines with a display, so visual
regressions should be caught automatically instead of by eye. Headless rendering
gives deterministic, compositor-independent images, which the optional layer 4
cannot. The first two layers cover most behavior at low cost and without a GPU.
Serves Maintainability and UX.

**Trade-off.** The headless path does not capture window chrome or the compositor.
Baselines are per OS and need a tolerance, and the visual layer depends on a
Vulkan device and on a bundled font. In one scene, a real GPU and lavapipe gave
identical pixels; shadows, blur and gradients were not checked, so expect to
tune tolerance and to re-baseline after wgpu or driver upgrades. The a11y tree is
inactive in tests, so only per-element accessibility info can be asserted. GitHub
runner behavior (GPU and ICD availability) is unverified and must be confirmed
when CI is set up.

---

## Part 9 — Editor and session UX (DBeaver-informed)

Each item is tagged **MVP** or **Later** to respect "build only what the milestone
requires" and avoid scope creep.

### 9.1 Tab and session model (MVP) *(revised 2026-11, spike)*

**Decision.** Each editor tab is bound to exactly one connection (Constitution:
tabs belong to connections) and owns a **dedicated session** (2.2), so session
state persists across runs in that tab. A tab's editor holds multiple statements
separated by a configurable delimiter (default `;`). Multiple tabs may target the
same connection; each has its own session, opened from that connection's
settings outside its pool (2.2).
This is the DBeaver-like model: multi-tab, multi-statement per tab, one
connection per tab.

**Why.** Matches the Constitution's workspace model and the mental model the target
users already have, and makes `SET`, temp tables and manual transactions behave as
expected. Serves UX.

**Trade-off.** One physical connection per open tab (see 2.2).

**Open transactions** *(new 2026-12)*. Releasing a session rolls its
transaction back, so the user is never allowed to do it unknowingly. After
each statement every driver reports `SessionHealth::InTransaction` (reusable
exactly like `Healthy`) when its tracked state is inside a transaction **or
unknown** (3.2.4, 12.5), and the tab actor emits it as
`SessionState::InTransaction`. In the UI:

- the tab toolbar and the status bar show "In transaction";
- the connection selector is disabled, with a tooltip saying to commit or
  roll back first;
- closing the tab (shortcut, palette, close button), disconnecting, deleting
  the connection and closing the window ask first, saying the transaction
  will be rolled back. `TransactionAborted` counts too: a savepoint can still
  recover its work.

*(2026-12: modes, Commit and Roll back buttons: Part 27.)* The dock can forbid a close but not veto it, so a tab in a transaction turns
the built-in close button off and draws its own. Editing a connection asks
nothing: saving settings leaves open sessions, and their transactions, as
they are.

**Staged row changes** *(new 2026-12)*. Closing the window and deleting a
connection also drop staged edits (13.4), so the same confirmation covers them:
one dialog that names the tables with changes, how many there are and the
transactions to be rolled back, never one dialog after another. Text still
being typed in a cell is staged first, so it is counted, and it stays staged
if the user says no.

**SQL text** *(new 2026-12)* is never asked about: the saved session keeps it (Part
18), with the two exceptions of 18.3 (over 5 MB) and 18.6 (saving turned off).

**Limits.**

- Nothing can ask when the process is killed, crashes or loses the
  connection. A quit that does not close the window (a future Quit action or
  macOS `cmd-q`) must go through the same guard.
- A session the Core resets itself (drain timeout, lost connection) loses its
  transaction and only shows "Session reset".
- MySQL: `autocommit=0` is read when the session opens (the server default or
  `init_connect`), and seen later once a statement's text mentions
  `autocommit`. When a stored procedure turns it off without that word,
  later plain statements are not reported until a transaction statement or a
  `CALL` makes the driver probe again.

### 9.2 Statement execution and result sets (run-current and run-all: MVP; parallel / separate-tab / detached window: Later) *(revised 2026-11, spike)*

**Decision.** Execution modes: run the current statement (under cursor), run the
selection, run the whole script (all statements). Statement boundaries come from
the in-house tokenizer (2.7), not blank-line guessing. One execution may yield
multiple result sets; each becomes its own result tab linked to its statement,
pinnable. Result tabs live in the bottom dock and can be dragged between dock
groups and splits like any panel. There are **no floating panels** (the Dock
has none, 0.4). Detaching a result to a separate OS window is Later: the spike
showed the same panel entity can be hosted in a second `Root` window, but its
lifecycle, focus, persistence (the dock layout does not cover extra windows)
and Wayland behavior are unvalidated. MVP ships run-current and run-all into
sequential result tabs; DBeaver's "execute each statement in a separate tab, in
parallel" is Later.

*(Revised 2026-11, spike.)* Run-all sends the split statements **one at a
time** on the tab's session, stopping at the first error (the error is tied
to its statement), rather than one multi-statement `raw_sql` call. A
multi-statement call ends at the first error too, but it reports results only
as a flat stream, gives no headers for empty results, and a cancel or row cap
on one statement would abort every statement after it. One statement per
call keeps each result, error, cap and DDL-invalidation signal (4.2) attached
to its statement, matching psql and DBeaver semantics (each statement
autocommits on its own).

**Known limit (2026-12).** A MySQL `CALL` (or an `EXECUTE` of a prepared
`CALL`) whose procedure returns several result sets is accepted as one
statement, but only the first result set is shown, and only the first is
exported (3.3). The others are read and dropped with no warning.

**Writing statements** *(new 2026-12, product owner)*. Many write "river" SQL, the
clause words pushed right to end where `select` ends, so:

- Enter after a statement's terminator (or on the blank lines below it) starts at
  column 0, whatever the line above is indented by.
- Such lines are alignment: they say nothing about the indentation of a text (9.6).
- The editor draws no indent guides. The library draws one for any indented line
  and carries it onto the empty lines below, so a finished statement looked open.
- `Ctrl+Backspace` and `Ctrl+Delete` over a line break remove only the blanks, up
  to the word. With several cursors the library's word rules act at every one.
- `Ctrl+/` and `Ctrl+;` (the ABNT2 key for `;` sits where others have `/`) toggle
  `-- ` at the smallest indentation of the selected lines, blank lines skipped.

**Why.** DBeaver-parity for the core editing loop, without taking on parallel
execution complexity in v1. Serves UX and Simplicity.

**Trade-off.** Multiple result sets add result-area complexity; phased in.
Run-all now depends on the splitter being right (compound bodies, `DELIMITER`,
2.7), and costs one round trip per statement, negligible interactively.

### 9.3 Query parameters *(revised 2026-11, replaced 2026-12)*

*(2026-12.)* **Replaced by Part 29.** What stays: the tokenizer finds the markers and values are bound. What
changed: rows keep the text format, `?` and `$1` wait (OPEN-59), and `ARRAY[:a]` holds values, not a slice.
The first decision is kept below.

**Decision.** Support `:name` named parameters and opt-in anonymous `?`,
DBeaver-style, with a bind dialog / parameters panel and remembered values.
Detection is performed by the **in-house tokenizer** (2.7), never regex: it
ignores `::` casts, string literals, comments, and Postgres dollar-quoted strings
(`$tag$ ... $tag$`), which are exactly the cases where naive detection misfires
(DBeaver has shipped bugs treating `$a` in dollar-quoted strings as a
parameter). Values are passed as **real bound parameters** (sqlx bind), never
interpolated into SQL, and the Core rewrites `:name` / `?` into the driver's
native placeholders (`$1..$n` for Postgres, `?` for MySQL) through the Driver
trait. Param values reuse the Value model (2.5). Statements with parameters run
on the extended protocol (not `raw_sql`), so their results take the binary
decoding path and its quirks (2.5).

*(Spike, 2026-11.)* Rules confirmed or added: `?` is a jsonb operator on
Postgres (`?`, `?|`, `?&`), so anonymous `?` stays opt-in and off by default
there; `:name` is a parameter only when the name directly follows a single
colon (not `::`) and the colon is not inside `[...]` (Postgres array slices
`a[1:n]`); a native `$1` typed by the user is left untouched.

**Why.** Safety (no injection), correct typing, and DBeaver-parity. Serves UX First
and Hidden Power.

**Trade-off.** The tokenizer sits in the execution path; it is small and heavily
tested.

### 9.4 Keymaps and block navigation (keymap layer: MVP-enabling; presets: Later) *(revised 2026-11, editor UX)*

**Decision.** The editor has a configurable keymap layer with selectable
presets. The **default preset is VS Code-like**; DBeaver-like and native (the
editor's upstream per-OS bindings) stay selectable, and any binding can be
remapped. Presets are needed because the same shortcut collides across tools:
VS Code Alt+Up/Down *moves lines*, DBeaver Alt+Up/Down *navigates between query
blocks*. In the default preset block navigation (which reuses the statement
boundaries from 9.2) takes Alt+Up/Down *(2026-12, product owner: statements
matter more here than moving lines, which is on Ctrl+Up/Down)*,
and is always in the command palette. DBased's bindings live in its own
`bind_keys` in the editor's `"Input"` key context.

Default preset (Linux and Windows; macOS uses Cmd for Ctrl, as VS Code does):

| Action | Binding | Upstream (gpui-base 0.9.1) |
|---|---|---|
| Select previous / next statement | Alt+Up / Down | built |
| Move line(s) up / down | Ctrl+Up / Down (macOS: Ctrl+Cmd+Up / Down) | built |
| Copy line(s) up / down | Shift+Alt+Up / Down | built |
| Add cursor above / below | Ctrl+Alt+Up / Down | exists; rebind on Linux; smart by default (9.4.1) |
| Add cursor at click | Alt+click, also Ctrl+Alt+click | Alt+click exists; Ctrl+Alt+click to verify |
| Select next occurrence | Ctrl+D | build (Part 30) |
| Select all occurrences | Ctrl+Shift+L | build (Part 30) |
| Skip occurrence | Shift+Alt+D | build (Part 30) |
| Undo last cursor | Ctrl+U | build (Part 30) |
| Toggle line comment | Ctrl+/ | build |
| Format document or selection | Shift+Alt+F | 9.6 (Later) |
| Code actions (quick fix) | Ctrl+. | 6.1 |
| Suggest names (Part 15) | Ctrl+Space, also Ctrl+I | build |

Application shortcuts of the same default preset (macOS uses Cmd for Ctrl):

| Action | Binding |
|---|---|
| Search everything (Part 14) | Ctrl+P, also Ctrl+K |
| Command palette | Ctrl+Shift+P |
| Zoom the query editor in / out / back to the default (editor focused; sets the editor font size) | Ctrl++ / Ctrl+- / Ctrl+0, also Ctrl+= and the keypad |
| Focus explorer | Ctrl+Shift+E |
| Focus editor | Ctrl+1 |
| Focus results | Ctrl+2 |
| Run current statement or selection | Ctrl+Enter |
| Run all statements | Ctrl+Shift+Enter |
| Cancel the running statement | Esc |
| New tab / close tab | Ctrl+T / Ctrl+W, also Ctrl+Shift+W |
| Next / previous tab, in the order of the strip, wrapping | Ctrl+Tab / Ctrl+Shift+Tab, Ctrl on macOS too |
| New connection | Ctrl+Shift+N |
| Connect / disconnect the selected connection | Ctrl+Shift+O / Ctrl+Alt+O |
| Edit the selected connection | F4 |
| Delete the selected connection (explorer) | Shift+Delete |
| Refresh metadata | F5 |
| Open the selected table (explorer) | Enter |
| Export CSV | Ctrl+Shift+X |
| Toggle theme | Ctrl+Shift+D |
| Open the menu | F10 |
| Settings | Ctrl+, |
| Show or hide the explorer | Ctrl+B |
| Quit | Ctrl+Q |
| Edit cell | F2 |
| Copy the selected cell | Ctrl+C |
| Select in the grid, Copy As (Part 22) | 22.2 |
| Set cell to NULL | Ctrl+Alt+N |
| Add row / delete row | Alt+Insert / Alt+Delete |
| Revert row | Ctrl+Alt+Z |
| Preview / apply changes | Ctrl+Shift+S / Ctrl+S |
| Discard all changes | Ctrl+Alt+Backspace |

The keymap, the command palette and the toolbar tooltips are built from one action
registry in `ui`: a control says its action's title and shortcut on hover, with Cmd
for Ctrl on macOS. Add row and delete row follow DBeaver. Autosize columns and set
cell to its default have no default binding.

**This mapping is VS Code's on Windows and macOS, not on Linux.** VS Code on
Linux uses Shift+Alt+Up/Down for *add cursor* and Ctrl+Shift+Alt+Up/Down for
*copy line*, and upstream gpui-base binds Shift+Alt+Up/Down to add cursor on
Linux too. DBased uses the table above on every OS (one muscle memory across
machines), so on Linux it overrides the upstream Shift+Alt binding and adds
Ctrl+Alt+Up/Down. Confirmed by the product owner (2026-11): the VS Code
Windows mapping is the default on every OS; Linux users who want VS Code's
Linux bindings remap them.

**Desktop grabs (measured on MATE / marco).** The window manager takes
Alt+click and Alt+drag (`mouse-button-modifier` = Alt), so Alt+click never
reaches the app there; Ctrl+Alt+click is the in-app alternative, and the docs
name the desktop setting. Ctrl+Alt+Left/Right switch workspaces there, while
Ctrl+Alt+Up/Down are free; other desktops (GNOME and others) commonly grab
Ctrl+Alt+Arrows, which is why upstream avoids them on Linux. A shortcut that
does nothing is most likely grabbed by the desktop: every action stays
reachable from the command palette and remappable. DBased never defaults to
Ctrl+Alt+D or Ctrl+Alt+L (common desktop "show desktop" / "lock screen").

**Up and Down at the ends** *(new 2026-12, product owner)*. Up on the first
line goes to its start and Down on the last line to its end, from any column,
and Shift extends the selection the same way; the next vertical move aims for
the new column, as in VS Code. "Line" is the row on screen, so a soft-wrapped
line has several. An open completion or code action menu takes the arrows
first. With more than one cursor the arrows are left to the input: it has no
public cursor count, so the editor takes "several" from the add-cursor keys and
Alt+click until Escape or a plain click.

**Move and copy line** *(new 2026-12, product owner)*. They behave as in VS
Code: every line the selection touches goes, a selection ending at column 0
leaves that line out, the selection stays on the moved text (on the lower copy
after copying down, the upper one after copying up), nothing moves past an end
of the text, and one undo takes back one press. Only the move keys differ:
Alt+Up/Down already select statements here, so lines move with Ctrl+Up/Down
(Ctrl+Cmd on macOS, where Ctrl+Up belongs to the system and Cmd+Up goes to the
document start). With several cursors the commands act on the active one and
drop the others, because the input has no public list of them.

**What upstream gives and what DBased builds.** Upstream has add cursor
above/below, Alt+click, column selection (Alt+Shift+drag, Ctrl+Alt+drag on
Linux), undo/redo, search/replace, indent/outdent, word movement, and the
public `add_selection`, `set_selected_range`, `selected_range`, `cursor`
and `selected_text`. Select all occurrences is built on `add_selection`
(5,000 selections in about 75 ms in the spike). The selection list, the undo
manager and `add_cursor_at` are private and there is no public selection-count
getter, so multi-selection-aware move and copy line, skip
occurrence, undo last cursor and smart multi-cursor need upstream API first
(OPEN-6: upstream-first, a pinned fork only until the PR merges).

**Why.** VS Code is the editor most of the target users already know, and the
Constitution names it as the UX reference. Presets still let DBeaver users keep
their muscle memory. The keymap layer is needed anyway for the multi-cursor
commands (OPEN-6), so it is not extra scope. Serves UX.

**Trade-off.** A keymap indirection layer, required regardless by OPEN-6. The
default differs from VS Code on Linux and from the editor's upstream Linux
bindings, so it must be documented in the keymap help. Several commands wait on
upstream API.

#### 9.4.1 Smart multi-cursor (Later, on by default) *(new 2026-11)*

**Decision.** Add cursor above / below (Ctrl+Alt+Up/Down) is context-aware by
default, through DBased's own `SmartAddCursorAbove` / `SmartAddCursorBelow`
actions. A setting `smart_multicursor` (default `true`) turns it off, which
routes the binding back to the upstream actions. The behavior is inspired by
the VS Code extension Smart Multi Cursor (`idanpa/vscode-smartmulticursor`)
and reimplemented independently in DBased:

1. Take the last cursor (the first one for "above") and look at the
   character just before or just after it, allowing one adjacent space.
2. If that is a trigger, and **every** existing selection stands in the same
   relation to the same trigger, put the new cursor on the next (previous)
   line at the same Nth occurrence of that trigger plus the same offset.
3. Otherwise fall back to plain column insertion (visible columns, tab size,
   full-width characters). No next line means nothing happens.

The extension's triggers are the characters `" ' = : , ; . ( ) { } [ ] < > |`
and Tab, matched by a regex, with no notion of strings or comments. DBased
changes two things. **Triggers are SQL tokens** from the in-house scanner
(2.7): `,`, `(`, `)`, `=` and the other comparison operators, `::`, `.`, `;`,
string and quoted-identifier boundaries, and the keyword `AS`. **Context is
syntax-aware**: a comma inside a string literal or a comment is not a trigger.
The scan covers only the enclosing statement, so it stays bounded. Offsets are
counted in characters per line (the extension counts UTF-16 columns) and
converted to the editor's UTF-8 offsets at the boundary.

The scanner lives in `core`, which `ui` must not depend on (1.3), and a cursor
action cannot wait on a Command round trip. When this is built, the scanner
moves into a small pure crate (`dbased-sql`: no I/O, no async, no GPUI) used
by both `core` and `ui`, so there is still exactly one lexer (2.7). It also
needs the upstream selection getter and line helpers (OPEN-6). No code is
taken from the extension, so no licence obligation applies; crediting it as
inspiration is a courtesy. If code from it were ever copied or translated, its
MIT copyright notice must be kept, in the same commit.

**Why.** Column-shaped SQL (`INSERT ... VALUES` rows, column lists, `CASE`
branches, aligned `=` in `SET`) has lines of different lengths, where plain
column insertion lands in the wrong place. Following the structure instead
makes multi-cursor edits work on real SQL. Serves UX and Hidden Power.

**Trade-off.** A new cursor that does not always go straight down is less
literal than the upstream action (tension with No Magic, Part 8); the rule is
simple, the fallback is the plain behavior, and the setting turns it off. A
new crate, justified by the dependency rule rather than by size.

### 9.5 Step-by-step query debugging (Later; best differentiator candidate) *(revised 2026-11, editor UX)*

**Decision (future).** A debug mode for large nested and legacy queries: test
them step by step, block by block, without rewriting them by hand.

- **Block tree.** The Core parses the statement with `sqlparser` (2.7) and
  builds a tree of query blocks: CTEs, sub-queries in `FROM`, `WHERE` and the
  select list, and set-operation branches. AST spans are converted from chars
  to bytes (2.7) to map each block to its text. If the statement does not
  parse, the mode is simply unavailable for it.
- **Outline and isolated runs.** An outline panel shows the tree. Any node can
  be run alone: the Core rewrites the SQL to that node plus only the
  dependencies it needs (for example `WITH a AS (...), b AS (...) SELECT * FROM
  b`), and the generated SQL is **always shown before it runs** (No Magic).
- **Row counts per step.** Each node can show rows in and rows out, which
  finds the step where rows disappear: the differentiator. Counts run on
  request (a count over the node), as cancellable jobs (3.1, 3.2).
- **Per-node cache.** Results are kept per node, keyed by the node's
  generated SQL and parameter values, labeled with when they ran, and never
  reused after the text changes.
- **Correlated sub-queries** cannot run alone. They are marked "not runnable
  in isolation", or the user picks a row of the outer block and its values
  bind as parameters. Detection is best-effort: a qualified reference to an
  outer alias is certain, an unqualified column is ambiguous without the
  catalog, and a server "unknown column" error is reported as "probably
  correlated".
- **Safety.** A CTE can modify data (Postgres `WITH x AS (INSERT ... RETURNING
  ...)`). Any node that is not a pure read is refused before it runs (AST
  check), and fragments run inside a `READ ONLY` transaction as a second guard
  (it also stops functions that write). Fragments run on the tab's session
  (2.2) so temp tables and settings apply; if that session is inside a user
  transaction, the mode does not open its own and refuses to run.
- **Cost.** Each step re-runs its upstream steps, so results use a visible,
  configurable row limit. Optionally a node can be materialized into a temp
  table on the tab's session; that is a write, so it is opt-in, previewed and
  explicit.
- **Parameters** (9.3) carry through to every generated fragment.

Phasing: (1) CTE chains without correlation; (2) general sub-queries,
correlation by picked outer row; (3) per-step plans with 9.7; later, predicate
bisection ("why zero rows": drop `WHERE` predicates one at a time to find the
one that removes every row).

**Why.** Large companies run huge legacy SQL with many nested blocks, and
debugging them today means copying fragments by hand. Built on the parser
already in the stack. Serves UX and Hidden Power.

**Trade-off.** Real complexity: rewriting has dialect edge cases, correlation
detection is heuristic, and each step costs a query. Kept safe by refusing
non-reads, the read-only transaction and always-visible SQL; deferred until the
core loop is solid.

### 9.6 SQL formatting with portable styles (Later) *(new 2026-11)*

A second fixed style and the case of keywords come first, as settings (33.6).

**Decision (future).** There is no shared standard for SQL formatting. DBased
treats formatting as a **specification problem**: a portable style format plus
a deterministic engine, so a team can define a style once and get the same
output on every machine.

- **Style file.** Declarative data only, never code, so importing someone
  else's style is safe. One TOML file with a schema version, a minimum engine
  version, a name, a description, the dialects it applies to, and its rules.
  It may extend a bundled preset and store only the differences (presets only,
  not other files, so a style never depends on a chain of remote files).
  Field names are fixed with the format; for example:

  ```toml
  format = 1
  min_engine = "1.0"
  name = "acme"
  dialects = ["postgres", "mysql"]
  extends = "preset:<name>"
  [rules]
  keyword_case = "upper"
  comma = "leading"
  max_width = 100
  ```

- **Sharing.** By file, git repository or URL. Import is explicit: the file is
  validated against its schema and stored as a local copy; a URL is fetched
  once and never updated behind the user's back.
- **Determinism.** Same input, same style file and same engine version give
  the same output on any machine. The spec ships a **conformance suite**
  (input, style, expected output snapshots) per format version; every engine
  release passes the suites of all format versions it supports. Output
  changes within a format version are bug fixes only, each adding a
  conformance case and a release note; a deliberate style change needs a new
  format version.
- **Engine.** In the Core, on top of the in-house scanner (2.7), with a light
  structural layer (parenthesis depth, clause keywords). It keeps every
  comment, never touches string, quoted identifier or dollar-quote contents,
  and leaves any region it does not understand verbatim. After formatting it
  re-scans and checks that the token stream is unchanged except for whitespace
  and keyword case; if not, it aborts and changes nothing. It does **not**
  print `sqlparser`'s AST back to text, which loses comments and layout. The
  `sqlformat` crate is only a baseline to compare against, not adopted.
  *(Phase 1 placement)* The engine lives in the pure `dbased-sql` crate rather
  than in `dbased-core`: it needs no I/O, and the UI may call it directly, as it
  does for completion.
- **Rules.** A small, deliberate set: keyword case, indentation, comma
  position, line breaks for `JOIN`, `AND` / `OR` and clauses, maximum width,
  plus dialect handling (dollar-quoted bodies, `DELIMITER`, MySQL `ON
  DUPLICATE KEY UPDATE`). Fewer options give more consensus (Prettier's
  lesson) and keep Simplicity.
- **No Magic.** Formatting runs only on command (Shift+Alt+F in the default
  preset, 9.4), on the whole document or the selection, as one undo step.
  Never on save or on run.
- **CI check.** A Core-only command line entry, `dbased fmt --check`, exits
  non-zero when files differ from the style, so a team can enforce it. A
  connection may override the style used for its tabs.

Phasing: (1) engine with one fixed default style; (2) style format v1 and 3-4
presets (names and contents chosen later); (3) import / export; (4) the CLI
check; (5) maybe a place to share styles. Reading sqlfluff or pgFormatter
configs is a later step, not a goal.

**Why.** Formatting debates cost teams time, and no style travels between
tools. A portable, safe, deterministic style turns DBased into the place where
a team's SQL style is defined. Serves UX and Maintainability (of the users'
SQL), and fits Core Independence (the engine runs without a UI).

**Trade-off.** Ambitious: a spec, a conformance suite and an engine to
maintain, and correctness risk (a formatter must never change meaning; the
token check guards it). Scope creep is the main danger, so the rule set stays
small and compatibility with other tools waits.

### 9.7 Explain visualization (Later) *(new 2026-11, settled 2027-01)*

**Designed in Part 34, for 0.5, which wins where they differ:** MySQL is read from its tree and not from JSON, a write is
measured on PostgreSQL only, and plain plans are fenced too. The text below is the first idea.

This is the Constitution's "Explain Visual" future feature (Part A, Future
Features), worked out here.

**Decision (future).** Show query plans, including `EXPLAIN ANALYZE`, in a
summarized and a detailed view.

- **Sources.** Postgres: `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`, or
  `EXPLAIN (FORMAT JSON)` without executing. MySQL: `EXPLAIN FORMAT=JSON`
  for a plain plan and `EXPLAIN ANALYZE` (tree text) for actuals; whether
  MySQL 8.4 offers JSON output for `ANALYZE` is to be verified, and is
  preferred if so.
- **Common plan model.** The formats differ greatly, so the Core parses each
  into one model (like the Value model, 2.5): a tree of nodes with operation,
  relation, estimated and actual rows, loops, time (total and self), buffers
  and cost, plus the raw fields it does not model. The UI sees only this
  model; the raw plan text stays one click away.
- **Two views.** *Summary*: the slowest nodes by self time, sequential scans
  on large tables, sorts and hashes spilling to disk, large estimate-versus-actual
  divergence, nested loops with many iterations. *Detail*: the full tree with
  the bottleneck highlighted.
- **Safety.** `EXPLAIN ANALYZE` **executes** the statement. A pure read (AST
  classification, 2.7) runs as is, with a warning that it runs to completion
  and can be costly. Anything else, including anything that does not parse,
  needs explicit confirmation and runs inside a transaction that is rolled
  back. The confirmation says that a rollback cannot undo non-transactional
  effects (sequences, MySQL non-transactional tables, external side effects
  of functions). If the tab's session is inside a user transaction, a
  non-read is refused. It runs on the tab's session as a cancellable job
  (3.1, 3.2); parameters (9.3) are bound as usual.
- Ideas, not code, come from pev2, explain.dalibo.com and explain.depesz.com.

Phasing: (1) plain and analyzed plans with the slowest node highlighted; (2)
summary and detail views; (3) per-step plans inside the debug mode (9.5).

**Why.** Raw `EXPLAIN ANALYZE` output is hard to read, and the common question
is "which node is slow, and why". A model in the Core keeps both databases
behind one view and keeps the analysis testable without a UI. Serves UX and
Hidden Power.

**Trade-off.** Two plan parsers to maintain against changing server output
(unmodeled fields are kept raw, never an error). Executing a statement to
explain it is inherently risky; the rollback, the confirmation and the honest
warning bound that risk without hiding it.

---

## Part 10 — Week-One Spike *(new 2026-11, revised 2026-11, spike, human test)*

**Decision.** Before the real UI is built, a time-boxed spike validates the
riskiest assumptions of the GPUI bet and of the new SQL handling. It is a gate:
the findings are recorded here (and failures trigger the escape hatches in 0.1)
before feature work proceeds. The spike code is throwaway or lives on its own
branch; only conclusions enter this document.

Checks:

1. **Grid scale.** Scroll a table backed by 5,000,000 logical rows through
   windowed fetches from a fake Core source. Measure scroll smoothness, memory,
   and window-fetch latency. Pass: smooth scrolling and flat memory.
   **DONE (2026-11, X11, AMD GPU, gpui-component 0.9.1).** Rows are virtual;
   RSS 109 to 138 MB over 5M rows (200-row windows, 4,800-row cache). Quiet
   machine: steady 16.7 ms frames (p95 ~16.8) at 2k-500k rows/s, fetch latency
   up to 50 ms; under CPU contention 33 ms. The grid costs 8-11 ms CPU per
   frame, hence the budget rules in 6.3. *Human check (2026-11, X11/MATE):*
   scrolling to the end of the 5M rows with the mouse wheel and by dragging
   the scrollbar was smooth to the last row with correct positions: pass.
2. **Editor.** Open a 100,000-line SQL file; exercise highlighting, find,
   multi-cursor (Alt-click, add-cursor above/below, `add_selection`), soft wrap.
   **DONE (2026-11).** First render 165 ms (next frame 295 ms), insert at line
   50,000 7.7 ms avg (p95 8.3), jump to end 17 ms; RSS 127 MB after open,
   ~295-385 MB after edits (watch item, 6.1). Alt-click and `add_selection`
   (select-all-occurrences) work. Needs `tree-sitter-sql` and `gpui-base` (0.1).
   *Human test (2026-11, X11/MATE):* editor shortcuts first failed because the
   spike never focused the editor on open; reproduced under Xvfb with XTEST
   key events and fixed, after which Ctrl+D (the spike's select-all) gave
   5,000 selections (its cap), Shift+Alt+Down 2 cursors, and Ctrl+Alt+Down
   (after adding that binding) 3 cursors after two presses. Rule: the editor
   takes focus when opened and when its tab is activated (6.1). Alt-click
   never reached the app because the window manager grabs Alt+click (9.4);
   the spike's help text claiming Ctrl+Alt+Arrows on Linux was wrong.
3. **Input quality.** IME composition with CJK input, dead keys, and clipboard
   behavior; behavior on Wayland and X11 for Linux, then macOS and Windows.
   **PARTIAL (2026-11).** No preedit/commit callbacks exist, so this is a
   manual checklist only (6.1). gpui picks Wayland if `WAYLAND_DISPLAY` is set,
   else X11 if `DISPLAY` is set (`XDG_SESSION_TYPE` is ignored). *Human test
   (2026-11, X11/MATE):* Latin input including dead keys and accents, a large
   multi-line paste, and basic editing and undo work. The emoji hotkeys
   (Ctrl+. / Ctrl+;) opened nothing: no input method runs on that machine,
   and gpui on X11 talks only XIM, so this is an environment limit, not an
   app bug (6.1). Pending: CJK composition with a real input method (XIM on
   X11), and the whole checklist on Wayland.
4. **Startup.** Cold start to first interactive window. Budget: under 1 second.
   **DONE (2026-11, warm caches).** Median 136 ms (126-153, 10 runs) from
   process start to first rendered frame, release build, empty window.
   Re-measure cold (dropped caches) and once the real UI exists.
5. **Dock.** Layout save and restore round-trip; detach/float of a result panel.
   **DONE (2026-11).** `DockArea::dump` / `load` round-trips structure, sizes
   and per-panel state. No Tiles, floating or detach in 0.9.1 (left, right,
   bottom, center only); a second-window workaround exists. Result: 0.4, 5.2,
   6.3, 9.2.
6. **Tokenizer groundwork.** Behavior of `sqlparser`'s tokenizer on `:name`, `?`,
   dollar quotes and `::`; decide how much the in-house tokenizer can reuse.
   **DONE (2026-11).** sqlparser 0.64 lexes clean text correctly (`::`, dollar
   quotes, dialect comments) but fails with no partial tokens on unterminated
   input and reports char columns. Decision: the in-house scanner is the only
   lexer, sqlparser's tokenizer is a test oracle; splitting needs compound-body
   tracking and `DELIMITER` (2.7, 9.3).
7. **Keyring stores.** Compile and exercise the `keyring-core` + platform store
   wiring from 5.1, including the "no Secret Service" path on Linux.
   **DONE (2026-11, Linux only).** `keyring-core` 1.0 + zbus store round-trips
   against gnome-keyring with no system packages; calls block, so they run on
   `spawn_blocking`; no-service maps to `PlatformFailure`, locked to
   `NoStorageAccess` (5.1). KWallet, macOS and Windows untested.
8. **Driver gotchas.** Against live Postgres and MySQL (testcontainers):
   cancellation via side connection, discard-after-cancel, `raw_sql` multi-statement
   results, and the Value decoding matrix from 2.5.
   **DONE (2026-11, Postgres 17, MySQL 8.4, sqlx 0.9.0).** Side-connection cancel
   works and leaves the session usable with its state; dropped futures do not
   cancel and stall the next use; MySQL may return success after `KILL QUERY`.
   Result: keep-after-clean-cancel policy, sessions outside the pool, per-statement
   text-protocol execution (2.2, 2.3, 2.5, 3.2, 9.2). TLS verify modes untested (5.3).

**Gate status (2026-11).** Passed for starting the real UI: no finding
triggers an escape hatch (0.1), and every remaining check can only be fixed
inside `ui` (upstream fix or contained workaround). The human checks of
2026-11 (grid end-of-list, Latin input, editor shortcuts on X11) passed.
Still pending, scheduled rather than blocking: CJK composition with a real
input method (before the editor milestone closes); items 1-5 on Wayland; and
the grid on a lower-end CPU/GPU and under GPU contention (before the first
release). A failure there that cannot be fixed in `ui` reopens this gate.

**Why.** The documentation is a plan; these are the points where the plan could
be wrong in ways that are expensive to discover later. Serves Engineering
Quality Over Speed.

**Trade-off.** About a week before visible product progress. Cheaper than
discovering a grid or editor limit after the UI is built.

---

## Part 11 — Core service layer *(new 2026-11)*

The layer between the `commands` contract and the drivers: it owns
connections, sessions and result buffers, turns `Command` values into driver
calls, and turns driver results into `Event` values. Scope is the MVP slice
only: connection CRUD, test, connect, disconnect; one session per tab;
run-current, run-selection and run-all (9.2); streamed results paged from the
Core buffer (2.3); cancel; lazy schema browse (4.1); the error shape (3.4).
Not in this slice: table browse
and editing (2.4, 2.6, Part 13), export (3.3), parameters (9.3), session idle timeout
(2.2), history, workspace and layout persistence (5.2). Each lands later as
new variants and handlers, without reshaping what is below.

### 11.1 The contract: `commands` types

**Decision.** The contract crate defines ids, DTOs, `Command`, `Event` and the
channel pair. It stays free of tokio, sqlx and gpui.

Ids. Who allocates an id is fixed so neither side waits for the other:

| Id | Allocated by | Shape | Lifetime |
|---|---|---|---|
| `ConnectionId` | Core (above every id ever given, 5.2) | `u64` | persistent |
| `TabId` | UI (process-wide counter) | `u64` | process |
| `RequestId` | UI (process-wide counter) | `u64` | process |
| `ResultId` | derived | `{ request: RequestId, statement: u32 }` | until released |

`RequestId` replaces the scaffold's `JobId`. The UI knows every id before the
Core replies, so a reply is matched without a round trip. Every command that
expects an answer carries a `RequestId`, and **each request ends with exactly
one terminal event**: its specific success event or `RequestFailed`.

*(Revised 2026-12.)* Later additions are specified where they belong: settings in
5.2, environments and `confirmed` in 16.6, folders in 17.3, the session in 18.7,
single values and the `whole` of `FetchRows` in 23.8.

DTOs (connection settings never travel as a URL, 2.2; passwords only as
`secrecy::SecretString`, 5.1):

*(Revised 2026-12.)* `ConnectionSettings` below is the shape implemented
for the server databases. Adding SQLite replaces it with a server or file
endpoint, `DatabaseKind` gains `Sqlite`, and `ResultOutcome` gains
`transaction_rolled_back`; the exact change is in 12.2 and 12.5.

```rust
pub enum DatabaseKind { Postgres, MySql }
pub enum TlsMode { Disable, Prefer, Require }      // verify-* arrive with 5.3

pub struct ConnectionSettings {
    pub name: String, pub kind: DatabaseKind,
    pub host: String, pub port: u16, pub user: String, pub database: String,
    pub tls: TlsMode,
}
pub struct ConnectionSummary { pub id: ConnectionId, pub settings: ConnectionSettings,
                               pub password_saved: bool, pub state: ConnectionState }
pub enum ConnectionState { Disconnected, Connecting, Connected }

pub enum PasswordUpdate { Keep, Save(SecretString), Forget }   // SaveConnection
pub enum PasswordSource { Saved, Typed(SecretString), None }  // Test / Connect

pub enum ExecuteTarget {
    Current { cursor: usize },                 // byte offset into `script`
    Selection { start: usize, end: usize },    // byte range into `script`
    All,
}
pub struct StatementSpan { pub index: u32, pub start: usize, pub end: usize } // bytes into `script`

pub enum MetadataNode { Connection, Schema { schema: String },
                        Table { schema: String, name: String },
                        Functions { schema: String },              // a schema's functions folder (4.1)
                        Procedures { schema: String } }
pub enum MetadataItemKind { Schema, Table, View,
                            Function { arguments: String, return_type: String }, // arguments without parentheses;
                            Procedure { arguments: String },                    // overloads differ here
                            Column { type_name: String, nullable: bool } }
pub struct MetadataItem { pub kind: MetadataItemKind, pub name: String }

pub enum SessionState { NotOpen, Open, InTransaction, TransactionAborted,
                        Reset { reason: SessionResetReason } }
pub enum SessionResetReason { DrainTimeout, HealthCheckFailed, ConnectionError, FutureDropped }

pub enum ResultStatus { Completed, Failed, Cancelled, Truncated }   // mirrors StatementStatus
pub struct ResultOutcome {
    pub status: ResultStatus, pub rows_received: u64, pub rows_affected: Option<u64>,
    pub partial: bool, pub error: Option<DatabaseError>, pub cancel_error: Option<String>,
}
pub enum ExecutionStatus { Completed, StoppedOnError { statement: u32 },
                           Cancelled { statement: u32 }, Aborted { statement: u32, error: ErrorInfo } }

pub struct CsvOptions { pub delimiter: char, pub header: bool, pub bom: bool }  // default: ',', header, no BOM (3.3)
pub enum ExportStatus { Completed, Cancelled }       // a cancelled export removes its partial file

pub struct DatabaseError { pub sqlstate: String, pub message: String, pub detail: Option<String>,
                           pub hint: Option<String>, pub position: Option<u32> }
pub struct ErrorInfo { pub kind: ErrorKind, pub message: String, pub database: Option<DatabaseError> }
```

`Value` and `ColumnMeta` stay as they are (2.5). `DatabaseError.position` is
the server's 1-based character offset into the statement; the UI adds the
statement's `StatementSpan.start` (converting characters to bytes on that
statement's text) to underline it.

Commands:

```rust
pub enum Command {
    // Connections
    SaveConnection   { request: RequestId, id: Option<ConnectionId>, settings: ConnectionSettings, password: PasswordUpdate },
    DeleteConnection { request: RequestId, id: ConnectionId },
    TestConnection   { request: RequestId, id: Option<ConnectionId>, settings: ConnectionSettings, password: PasswordSource },
    Connect          { request: RequestId, id: ConnectionId, password: PasswordSource },
    Disconnect       { request: RequestId, id: ConnectionId },
    // Tabs and execution
    OpenTab     { tab: TabId, connection: ConnectionId },
    CloseTab    { tab: TabId },
    Execute     { request: RequestId, tab: TabId, script: String, target: ExecuteTarget },
    Cancel      { tab: TabId, request: RequestId },        // the Execute request to stop
    FetchRows   { result: ResultId, start: u64, count: u32 },
    ReleaseResult { result: ResultId },
    // Export (3.3): a fresh run of ONE statement streamed to `path`
    ExportCsv    { request: RequestId, connection: ConnectionId, sql: String, path: PathBuf, options: CsvOptions },
    CancelExport { request: RequestId },                   // the ExportCsv request; no-op when not running
    // Metadata
    LoadChildren { request: RequestId, connection: ConnectionId, node: MetadataNode },
}
```

Events:

```rust
pub enum Event {
    ConnectionsChanged { connections: Vec<ConnectionSummary> },     // full list, after load and every change
    ConnectionStateChanged { id: ConnectionId, state: ConnectionState },
    ConnectionSaved  { request: RequestId, id: ConnectionId },
    RequestCompleted { request: RequestId },                        // delete, test, connect, disconnect
    RequestFailed    { request: RequestId, error: ErrorInfo },
    TabClosed        { tab: TabId },
    SessionStateChanged { tab: TabId, state: SessionState },
    ExecutionStarted  { request: RequestId, tab: TabId, statements: Vec<StatementSpan> },
    ResultStarted     { result: ResultId, columns: Vec<ColumnMeta> },
    ResultProgress    { result: ResultId, rows_buffered: u64 },
    ResultFinished    { result: ResultId, outcome: ResultOutcome },
    ExecutionFinished { request: RequestId, status: ExecutionStatus },
    RowsWindow        { result: ResultId, start: u64, rows: Vec<Vec<Value>> },
    ChildrenLoaded    { request: RequestId, connection: ConnectionId, node: MetadataNode, items: Vec<MetadataItem> },
    MetadataInvalidated { connection: ConnectionId },               // not a request's answer (4.2)
    ExportProgress    { request: RequestId, rows_written: u64, bytes_written: u64 },   // dropped when the channel is full
    ExportFinished    { request: RequestId, status: ExportStatus, rows_written: u64, bytes_written: u64 },
    Error             { error: ErrorInfo },                         // not tied to a request (startup, config file)
}
```

Ordering guarantee per execution: `ExecutionStarted`, then per statement
`ResultStarted` → `ResultProgress`* → `ResultFinished`, then, at most once and
only when a statement may have changed the schema (4.2), `MetadataInvalidated`,
then `ExecutionFinished`. `RowsWindow` may interleave anywhere after its
`ResultStarted`, and may hold fewer rows than asked while the result is still
filling or at its end. A failed statement still gets `ResultStarted` (with
empty columns) and a `ResultFinished` carrying the database error. Failures
before any statement runs (unknown tab, tab busy, connect failure, empty
script) end the request with `RequestFailed` instead.

Derives and dependencies: `Command` derives `Debug` and `Clone` only
(`SecretString` redacts itself in `Debug` and has no `PartialEq`); `Event` and
the DTOs derive `Debug`, `Clone`, `PartialEq`. **The `serde` derives are
removed** from `Command`, `Event` and the DTOs: there is no serialization
boundary (0.2), and a secret must not become serializable by accident. A
future IPC transport adds serialization deliberately, with secrets handled
explicitly. `commands` gains `secrecy` and `async-channel` and drops `serde`
(declared only where used).

The channel pair lives in `commands`:

```rust
pub fn bridge(command_capacity: usize, event_capacity: usize) -> (UiLink, CoreLink);
pub struct UiLink   { pub commands: async_channel::Sender<Command>, pub events: async_channel::Receiver<Event> }
pub struct CoreLink { pub commands: async_channel::Receiver<Command>, pub events: async_channel::Sender<Event> }
```

Capacities: 256 commands, 1,024 events.

**Why.** UI-allocated ids make every request fire-and-forget with reliable
matching, and "one terminal event per request" lets the UI clear a spinner
without guessing (No Magic). `async-channel` is runtime-agnostic, so `ui` can
await it on GPUI's executor without depending on tokio (rule: tokio stays in
`core` and `app`), and it is already in the dependency tree through the GPUI
stack, so it adds no crate to the binary. Serves Maintainability and
Technological Independence.

**Trade-off.** This refines 0.3: the cross-seam channel is `async-channel`, not
`tokio::sync::mpsc` (tokio channels stay inside `core`, for example
`RowSink`). Dropping serde means an IPC transport later needs its own
serialization work; that is the right place to decide how secrets cross it.

### 11.2 Core runtime structure

**Decision.** `core` exposes one entry point, `Core::new(dependencies)` and
`Core::run(self, link: CoreLink)`, an async function the app spawns on the
tokio runtime. Inside, state is owned by tasks (actors), not shared behind
locks, with two narrow exceptions named below.

```
           CoreLink.commands
                 │
          ┌──────▼───────┐  owns: ConnectionStore, SecretStore,
          │  Dispatcher  │        connections: HashMap<ConnectionId, ConnectionEntry>,
          │  (one task)  │        tabs: HashMap<TabId, TabHandle>
          └─┬────┬────┬──┘
   spawns   │    │    │ sends TabMessage
  ┌─────────▼┐ ┌─▼────▼──────┐
  │ connect /│ │ Tab actor   │ one per open tab; owns Option<Box<dyn Session>>
  │ metadata │ │ (one task)  │ runs Execute / ReleaseSession / Close in order
  │  tasks   │ └─────────────┘
  └──────────┘          all tasks ─────► CoreLink.events (cloned sender)
```

- **Dispatcher.** One task, one loop, `select!` over the command receiver and
  an internal completion channel (connect finished, disconnect finished, tab
  actor exited). It never awaits database I/O itself: anything slower than a
  map lookup is spawned, and the result comes back as an internal message.
  `ConnectionEntry { settings, state, driver: Option<Arc<dyn Driver>>,
  waiting_executes: Vec<Execute>, waiting_children: Vec<LoadChildren> }`.
- **Connect / test / metadata tasks.** Spawned per request, holding an
  `Arc<dyn Driver>` (metadata runs on the pool, 2.2). Short metadata queries
  are never cancelled; a reply that arrives after a disconnect is still sent
  and the UI drops it by `RequestId` (3.2.4).
- **Tab actor.** Owns the tab's session, opened lazily on its first execute
  (2.2) and reopened on the next execute after a `Reset`. Messages:
  `Execute`, `ReleaseSession { ack }` (cancel, drain, `close()`, keep the
  tab), `Close` (same, then release the tab's results, emit `TabClosed`, exit).
  An `Execute` while the tab is running fails with `TabBusy`: the UI disables
  run while a run is in flight, and the Core never queues work the user cannot
  see.
- **Shared exception 1: running slot.** `TabHandle` holds
  `Arc<Mutex<Option<(RequestId, CancellationToken)>>>`, set by the actor for
  the duration of an execution. `Cancel` is served by the dispatcher straight
  from this slot (the actor is busy inside `execute`, so a queued message
  would arrive too late). A cancel for a request that is not running is a
  no-op.
- **Shared exception 2: result store.** `ResultStore =
  Arc<Mutex<HashMap<ResultId, Arc<RwLock<ResultBuffer>>>>>`, where
  `ResultBuffer { columns: Vec<ColumnMeta>, rows: Vec<Vec<Value>> }`. The tab
  actor inserts a buffer **before** emitting `ResultStarted`, so a `FetchRows`
  that follows the event always finds it. The dispatcher serves `FetchRows`
  by cloning the requested rows under a read lock (at most one window, 200
  rows by default). Locks are `std::sync` and never held across an `.await`;
  a poisoned lock maps to an `Internal` error, never a panic.

**Execution flow** (one `Execute` request, inside the tab actor):

1. **Split, always in Core.** `dbased_sql::split_statements(script, dialect)`
   with the dialect from the connection's `DatabaseKind`. `Current` picks
   `dbased_sql::statement_at(&statements, cursor)`: the statement containing
   the cursor, else the closest one before it, else the first after it (the
   same function drives the editor's current-statement highlight, so what is
   highlighted is what runs). `Selection` splits only the selected slice and
   shifts spans back into script offsets. `All` takes every statement. No
   statement found ends the request with `RequestFailed(EmptyScript)`.
   **Only a single `Statement` text ever becomes a `UserSql`**; the raw script
   never reaches a driver (3.2.4). `statement_at` is added to `dbased-sql`
   with this slice.
2. Emit `ExecutionStarted` with the planned spans. Set the running slot.
3. For each statement, in order, with the one request token:
   - Create `RowSink::channel(1_024)`; run `session.execute(sql, sink, token)`
     and the **collector** together with `tokio::join!` (never `select!`, so
     the execute future is never dropped, 1.2 rule 4).
   - The collector reads the sink: on `Columns`, insert the buffer and emit
     `ResultStarted`; on rows, `recv_many` up to 1,024 messages and append them
     under one write lock; emit `ResultProgress` on the first rows and then
     at most every 100 ms; on `Outcome`, stop.
   - Emit `ResultFinished` with the mapped outcome and, when the session
     health changed, `SessionStateChanged`. If the outcome says the session
     was closed, call `close()` on it anyway (3.2.4: callers always close),
     drop it, and emit `Reset`.
   - Stop the script after `Failed` (9.2) or `Cancelled`; continue after
     `Completed` and `Truncated` (a cap is not an error). An `Err` from
     `execute` (session-level failure) stops with `Aborted`. An outcome with
     `extra_statements_discarded` is a splitter bug: logged, reported as an
     `Internal` error event, and covered by tests so it cannot ship.
4. Clear the running slot, emit `ExecutionFinished`.

**Batching and backpressure.** The driver applies the row and memory caps
itself (2.3, `SessionLimits`, from settings; defaults until settings exist).
The collector only appends to memory, so it keeps up with any network rate
and the `RowSink` bound (1,024) only bites if the Core task is starved. The
UI never receives rows by push: it gets a coalesced row count (at most 10
`ResultProgress` per second per result) and pulls windows with `FetchRows`
for the visible range (6.3). Event sends follow one rule: **progress events
use `try_send` and are dropped when the event channel is full** (the next
progress or `ResultFinished` carries the truth); every other event uses
`send().await`. A stalled UI therefore never stalls a database read through
progress, and request-reply traffic is bounded by what the UI asks for.

**Results lifetime.** A result buffer lives until `ReleaseResult` or until its
tab closes. The UI decides which result tabs to keep (pinning, 9.2) and
releases the rest when it replaces them. Caps are per result (2.3); a total
budget across results is not in this slice (see Open decisions).

**Connections.** `Connect` with `PasswordSource::Saved` reads the keychain on
`spawn_blocking` (5.1), and only for a connection whose `password_saved` is
true: a leftover entry is never sent. No saved password, or a locked or unavailable store,
ends the request with `PasswordRequired` so the UI can prompt and resend with
`Typed`; a store that could not be read is also reported as an `Error` event of
kind `SecretStore`, so the prompt has its reason. `Execute` on a tab whose connection is disconnected **connects
first** with the saved password: the execute waits in `waiting_executes`, the
UI sees `ConnectionStateChanged { Connecting }`, and a connect failure ends
the execute with that error (the state change is visible, so this is not
hidden magic).

**Metadata while connecting** *(2026-12)*. A `LoadChildren` that arrives
while its connection is `Connecting` (the explorer sends it right after
`Connect` when a disconnected connection is expanded; an auto-connect or an
explicit `Connect` already running counts too) waits in `waiting_children`.
On success it loads, after the state change and the connect's own terminal
event. If the attempt fails, panics or meets a shutdown, it ends once with
`RequestFailed` carrying the attempt's error; deleting the connection ends
it with `UnknownConnection`. On a `Disconnected` connection with no attempt
running it still fails at once with `Connection` ("the connection is not
open"): metadata never starts a connect. The rule lives in the dispatcher,
so it holds for every driver and the UI needs no retry. `ExportCsv` does not
wait.

`Disconnect` sends `ReleaseSession` to every tab of the
connection, waits for all acks (cancel uses the pool, so the pool must
outlive the sessions), then calls `Driver::close()`, emits `Disconnected` and
`RequestCompleted`; tabs stay open with `SessionState::NotOpen`.
`DeleteConnection` disconnects, closes the connection's tabs (`TabClosed`
each), removes the entry and the keychain secret, then emits
`ConnectionsChanged`; the UI asks the user before sending it. `TestConnection`
connects a throwaway driver, runs nothing else, and closes it. The default
connector serves both Postgres and MySQL connections.

**Shutdown.** The command channel closing (every `UiLink` sender dropped) is
the shutdown signal; there is no `Shutdown` command to forget. The dispatcher
then disconnects every connection as above (cancel, drain, `close()` on every
session, then `Driver::close()` on every pool) and returns. Shutdown is the
only path out of `Core::run`, so `close()` is never skipped by a normal exit.

`Driver` gains `async fn close(&self)` (closes the pool). The general
`JobRegistry` of 3.1 is not built in this slice: the running slot is the job
state of an execution, and metadata requests are not cancellable. It arrives
with export (3.3), the first job that is neither.

Persistence in this slice: `ConnectionStore` (the `[[connections]]` table of
the TOML config file, 5.2, atomic replace, path injected) and a
`SecretStore` trait (`get`, `set`, `delete` keyed by `ConnectionId`) with a
keyring implementation (5.1) and an in-memory one for tests. Both are
injected through `CoreDependencies`; nothing is a process-wide default.

**Errors (3.4).** `CoreError` stays the single error enum and grows the
service variants: `PasswordRequired`, `UnknownConnection`, `UnknownTab`,
`TabBusy`, `EmptyScript`, `Storage(String)`, `SecretStore(String)`,
`Internal(String)`. `ErrorKind` in `commands` has one variant per `CoreError`
variant, and one function in `core`, `fn error_info(&CoreError) -> ErrorInfo`, is
the only mapping. Messages
come from `Display`, which never includes secrets or user SQL (`UserSql` does
not print, 1.2).

**Implementation deviations (execution review, 2026-11).** The code differs
from the description above in these points, all deliberate and covered by
tests:

- **The dispatcher claims the running slot**, not the tab actor. It plans
  the statements and claims the slot when it accepts the `Execute`, so a
  second `Execute` or a `Cancel` that arrives before the actor starts already
  sees the tab as busy.
- **Planning moves to the dispatcher.** Splitting and target selection run
  before the slot is claimed or any auto-connect starts, so an empty script
  or a bad range fails at once with `RequestFailed(EmptyScript)` (or
  `Configuration` for a `Selection` range that is not valid in the script)
  and never connects.
- **Cancel before start.** A `Cancel` that lands after the dispatcher
  accepted the request but before the first statement runs ends it with
  `ExecutionStarted` then `ExecutionFinished(Cancelled { statement: 0 })`,
  with no result events, keeping one terminal event per request.
- **`ResultBuffer` holds rows only.** Columns travel once in
  `ResultStarted` and are not kept in the store; `FetchRows` returns rows.
- **`StatementSpan.index` counts within the plan** (0 for the first planned
  statement), not within the whole script. With `Current` or `Selection`,
  index 0 is the first statement that runs.
- **`Disconnected` is emitted before the sessions finish closing.** The
  dispatcher marks the connection disconnected and emits
  `ConnectionStateChanged { Disconnected }` immediately; `RequestCompleted`
  follows once every session and the pool are closed. A `Disconnect` while a
  connect is still running abandons it: the attempt and everything waiting for
  it fail with `Connection`, then the `Disconnect` completes. Opening a
  connection or a session gives up after 15 s with `Timeout`, and `Cancel`
  ends the wait for a tab's session.
- **MySQL `Selection` loses a `DELIMITER` above the selection.** The
  selected slice is split alone, so a `DELIMITER` directive earlier in the
  script does not apply to it; select the directive too, or run the whole
  script.

**Why.** One owner per piece of state, with messages between owners, needs no
locks except the two named, and makes ordering explicit (the dispatcher never
waits on a database, a tab never runs two things at once, which is the
session model of 2.2 and 9.1). Splitting in the Core turns "never send a
multi-statement string to `raw_sql`" from a caller convention into a
property of the only code path that builds `UserSql` from a script. Pull-based
windows keep bulk rows in Core memory (6.2) and keep event volume
independent of row rate. Serves Performance, No Magic, Maintainability.

**Trade-off.** Two shared structures under locks instead of pure message
passing; accepted because routing `Cancel` and `FetchRows` through a busy
actor would make cancel late and scrolling stall during a long statement.
Auto-connect on execute is a small state machine in the dispatcher.
Per-result caps allow several large results to coexist in memory.

### 11.3 App wiring

**Decision.** `app` builds the multi-thread tokio runtime, creates the bridge,
spawns the Core on the runtime, and hands the UI end to GPUI:

```rust
fn main() -> ExitCode {
    let runtime = /* tokio multi-thread runtime; error → ExitCode::FAILURE */;
    let (ui_link, core_link) = dbased_commands::bridge(256, 1_024);
    let core = /* Core::new(CoreDependencies { config path (etcetera), keyring SecretStore, settings }) */;
    let core_task = runtime.spawn(core.run(core_link));
    dbased_ui::run(ui_link);                       // returns when GPUI quits
    // UiLink was dropped with the GPUI app: the Core sees the closed channel and shuts down.
    runtime.block_on(tokio::time::timeout(SHUTDOWN_BUDGET, core_task));
    ExitCode::SUCCESS
}
```

The parking thread in today's `main` goes away: a multi-thread runtime runs
spawned tasks on its own workers without `block_on`. `SHUTDOWN_BUDGET` is the
drain timeout plus a margin (12 s by default); after it the process exits and
the servers see the sockets close.

In `ui`, `run(link)` stores the command sender in a `CoreClient` entity (it
also allocates `TabId` and `RequestId`) and starts one foreground task that
awaits `link.events.recv()`, then drains whatever else is ready with
`try_recv`, and applies the whole batch in one `update` (one notify per batch,
not per event). The UI sends with `try_send`, never blocking; a full command
channel shows "the Core is not responding" instead of freezing. `ui` still
does not depend on `core`; `cargo tree` checks are unchanged.

**Why.** Keeps tokio and sqlx out of `ui` and keeps `app` a dozen lines of
wiring (1.3). Closing the channel as the shutdown signal works whatever the
platform does on quit. Serves Technological Independence and UX (the UI never
blocks).

**Trade-off.** Whether GPUI's `run` returns after quit may differ by
platform (verify on macOS and Windows when those targets are first built).
Where it does not return, the process exits without the clean shutdown and
the servers see the sockets close, as after a crash. The fix, if needed, is a
quit hook in `ui` that drops the `UiLink` and waits, within the same budget,
for a "Core stopped" signal that `app` passes in.

### 11.4 Fake Core for UI development and tests

**Decision.** A channel-level fake, not a trait. `commands` gets a `fake`
cargo feature with `FakeCore`, a **pure, synchronous state machine**:
`fn handle(&mut self, command: Command) -> Vec<Event>`, plus a
runtime-agnostic `async fn serve(self, link: CoreLink)` loop. It holds two
fake connections with a small fixed catalog and answers every command with
the same event sequences and ordering guarantees as the real Core (11.1).
Scripts drive behavior by plain text, so UI tests read naturally:

- `select <n>` → one result with fixed columns and `n` rows computed on
  demand from the row index (deterministic values covering every `Value`
  variant, nothing stored), served by `FetchRows` like the real buffer; `n`
  up to the 5,000,000 rows of Part 10.
- `fail` → a `Failed` result with a `DatabaseError` carrying a position.
- `sleep` → the statement stays running until `Cancel`, then `Cancelled`.
- `begin` / `start transaction` → the session state becomes `InTransaction`
  until `commit`, `rollback` (not `rollback to`) or a disconnect.
- several statements → split with `dbased-sql` (an optional dependency
  enabled by `fake`), one result each, stopping at `fail`.

`LoadChildren` on a disconnected connection fails with `Connection`, as in
the real Core. The fake connects within the `Connect` command, so a load
sent right after it finds the connection open and never has to wait (11.2).

No timers: time never passes inside the fake, so `#[gpui::test]` runs stay
deterministic (7.1). UI tests construct the bridge, run `serve` on the test
executor, and drive the real UI. For manual UI work, `app` has a `fake-core`
cargo feature (off by default, never in release builds) that serves
`FakeCore` instead of starting the real Core.

**Why.** A fake at the channel exercises exactly the seam the UI uses, so the
UI cannot depend on anything the real Core does not provide. A pure state
machine needs no runtime and is trivially deterministic. Putting it in
`commands` lets `core` run the same scripted command sequences against both
and compare event shapes (a contract test), which keeps the fake honest.

**Trade-off.** The contract crate carries a test double behind a feature, and
the fake must be kept in step with Core behavior; the contract test is what
catches drift.

### 11.5 Implementation plan

Each step is one pull request, reviewable alone, with its acceptance tests.
Steps 2 and 3 can run in parallel with the UI shell once step 1 is merged.

1. **Contract.** Ids, DTOs, `Command`, `Event`, `ErrorKind` / `ErrorInfo`,
   `bridge()`; drop serde, add `secrecy` and `async-channel` to `commands`.
   *Tests:* `Debug` of a `Command` with a typed password does not contain it;
   bridge round trip; closing every sender ends the receiver. `cargo tree`
   rules hold.
2. **Fake Core** (`fake` feature). *Tests:* table-driven scripts →
   expected event sequences (ordering guarantee, one terminal event per
   request, `RowsWindow` bounds at start, middle and end, `sleep` + `Cancel`,
   `fail` with position, `TabBusy`).
3. **Service skeleton: connections and metadata.** `Core::run`, dispatcher,
   `ConnectionStore` (TOML, atomic write) and `SecretStore` (in-memory
   implementation), Save / Delete / Test / Connect / Disconnect, `LoadChildren`,
   `Driver::close()`, `CoreError` service variants and the single error
   mapping, shutdown on channel close. *Tests:* unit tests with a hand-written
   fake `Driver` (Part 7): CRUD round trip through a temp-dir config file,
   `PasswordRequired` path, metadata replies, every `CoreError` variant maps
   to its `ErrorKind`; integration (Postgres): connect, list schemas and
   tables, disconnect closes the pool.
4. **Execution.** Tab actors, `statement_at` in `dbased-sql`, splitting,
   result store, collector batching, `FetchRows`, `ReleaseResult`, `Cancel`,
   `CloseTab`, auto-connect on execute, session state events. *Tests:* fake
   `Session` (scripted outcomes, counts `close()` calls): two statements give
   two results in order; `Current` runs only the statement under the cursor;
   stop after `Failed`, continue after `Truncated`; cancel stops the script;
   closing a tab mid-run drains and calls `close()`; dropping the command
   sender with running tabs calls `close()` on every session; progress events
   are dropped, not awaited, when the event channel is full. Integration
   (Postgres): `SELECT 1; DROP TABLE t` with `Current` on the first statement
   leaves `t` in place; cancel of `pg_sleep` in a script; error position
   maps into the script.
5. **Keyring and app wiring.** Keyring `SecretStore` (5.1), config path via
   `etcetera`, `main` as in 11.3, `ui::run(link)` with the event pump and
   `CoreClient`, the `fake-core` feature. *Tests:* contract test (same
   scripts against `FakeCore` and the real Core with fake drivers, same event
   shapes); manual: the app starts, connects to the dev compose Postgres, runs
   a script, quits cleanly (sessions gone from `pg_stat_activity`).

Then, outside this plan: metadata cache and DDL invalidation (4.2), session
idle timeout (2.2), the MySQL driver (done, 2026-12), history, and
*(revised 2026-12)* the SQLite driver (Part 12).

---

## Part 12 — SQLite driver *(new 2026-12)*

**Product decision (2026-12).** SQLite is an MVP target database alongside
PostgreSQL and MySQL. It is built after csv-export and mysql-driver were
merged into the app, which is done (2026-12). It is unrelated to the internal
history store (5.2), which keeps its own module and options.

Everything not named here carries over unchanged: the `Driver`, `Session`
and `Canceller` traits (2.1), sessions per tab outside the pool (2.2), one
statement per `raw_sql` call after splitting in the Core (1.2, 9.2, 11.2),
the caps and the Core buffer (2.3), the `Value` enum (2.5), the cancel policy
of 3.2 items 2 to 5, the error shape (3.4), the export pipeline (3.3) and the
event contract (11.1). All sqlx facts below were checked in the pinned
sources (sqlx-sqlite 0.9.0, libsqlite3-sys 0.37.0 with SQLite 3.51.3).

### 12.1 Build: bundled SQLite

**Decision.** Keep the bundled SQLite that sqlx already builds, and narrow
the workspace sqlx feature from `sqlite` to `sqlite-bundled`.

Facts: sqlx 0.9.0's `sqlite` feature is `sqlite-bundled` +
`sqlite-deserialize` + `sqlite-load-extension` + `sqlite-unlock-notify`. The
workspace manifest already enables `sqlite`, so `libsqlite3-sys` (with
`bundled`, compiled with `cc`) is already in `Cargo.lock`: no new crate. The
bundled build sets `SQLITE_DEFAULT_FOREIGN_KEYS=1` and enables FTS3/FTS5,
JSON, RTREE, column metadata and the extension-loading C API. sqlx turns
that API on only while it loads extensions listed in the connect options;
DBased lists none, so `load_extension()` from user SQL stays disabled.
Deserialize and unlock-notify (shared cache) are unused. `sqlite-unbundled`
links the system library instead and needs bindgen (clang) and
`libsqlite3-dev` at build time.

**Why.** One SQLite version on every OS, so metadata can rely on
`pragma_table_list` (3.37) and users get `RETURNING`, `STRICT` and JSONB
everywhere. No new build prerequisite (a C compiler is already required).
Declaring only the features used follows the dependency rule.

**Trade-off.** A clean build compiles `sqlite3.c` once, and the binary
carries the library. SQLite security fixes arrive only through a
`libsqlite3-sys` upgrade, which is done deliberately like the sqlx pin and
watched through `cargo deny` advisories.

### 12.2 Connection model and contract changes

**Decision.** A SQLite connection is a file path plus a read-only flag. It
has no host, port, user, database name, TLS mode or password.

`commands` changes (replacing the flat `ConnectionSettings` of 11.1):

```rust
pub enum DatabaseKind { Postgres, MySql, Sqlite }     // dialect and labels
pub enum ServerKind { Postgres, MySql }

pub struct ConnectionSettings { pub name: String, pub endpoint: Endpoint }
pub enum Endpoint { Server(ServerEndpoint), File(FileEndpoint) }
pub struct ServerEndpoint {
    pub kind: ServerKind, pub host: String, pub port: u16,
    pub user: String, pub database: String, pub tls: TlsMode,
}
pub struct FileEndpoint { pub path: PathBuf, pub read_only: bool }

impl ConnectionSettings {
    pub fn kind(&self) -> DatabaseKind;        // derived, never stored twice
    pub fn needs_password(&self) -> bool;      // false for File
}

// ResultOutcome gains one field (12.5):
pub transaction_rolled_back: bool,
```

The endpoint enum makes "a SQLite connection with a TLS mode" or "a
Postgres connection without a host" unrepresentable; the only `match` on it
is in the connector. `Command` and `Event` are unchanged, except
`CreateDatabaseFile` (OPEN-11).

Rules:

- **Path.** Absolute, valid UTF-8 (the TOML file stores it as a string),
  not empty, not `:memory:`, and not starting with `file:` (sqlx always
  opens with `SQLITE_OPEN_URI`, so such a string would be read as a URI).
  The Core validates on Save, Test and Connect (`Configuration`); the
  dialog runs the same checks for inline errors. In-memory databases are
  out of the MVP (OPEN-10).
- **Create if missing: never on Test or Connect.** A typo must not create
  an empty database that then looks valid. A missing file fails with a
  `Connection` error naming the path. Creating a file is only an explicit
  action (OPEN-11).
- **Read-only** opens the pool and every session with
  `SQLITE_OPEN_READONLY`; writes fail with SQLite's own error. The explorer
  shows a read-only badge, and editing (2.6) is disabled for such a
  connection when it lands.
- **No password.** For a file endpoint, Connect, Test and the auto-connect
  of 11.2 never read the keychain and never return `PasswordRequired`;
  `PasswordSource` is ignored; `SaveConnection` with `PasswordUpdate::Save`
  fails with `Configuration` (it can only be a UI bug); `password_saved` is
  always false. `DriverConnector::connect` takes `Option<SecretString>`.
- **Connect validates the file.** SQLite opens lazily, so a file that is not
  a database (`SQLITE_NOTADB`) or cannot be read fails only at the first
  read. `connect` opens one direct connection and runs
  `SELECT count(*) FROM sqlite_schema` before building the lazy pool, like
  the eager first connection of the Postgres driver (3.2.4).
- **Config file.** A `[[connections]]` record gains `kind = "sqlite"`,
  `path` and `read_only`; the server fields become optional in the record
  and required by kind when loading. Existing files load unchanged.

Connection dialog (`ui`): the driver selector gains SQLite. For SQLite it
shows a path field with **Browse…** (`App::prompt_for_paths`), a
**Read-only** checkbox and **Create new file…** (OPEN-11)
(`App::prompt_for_new_path`), and hides host, port, user, database, TLS
and password. On Linux the file prompt goes through the XDG desktop portal
and may fail where none runs; the typed path field is the fallback. The
password prompt never opens for a SQLite connection, and the explorer shows
the file name as the connection detail.

**Why.** A file is the whole identity of a SQLite database, so asking for
anything else would be noise (Simplicity, UX). Never creating files
implicitly is No Magic.

**Trade-off.** Every user of `ConnectionSettings` changes once (store,
dispatcher, connector, FakeCore, dialog, tests), a mechanical, compiler-led
change done in one step.

### 12.3 Sessions, pool and connect options

**Decision.** The model of 2.2 holds: each saved SQLite connection has a
small lazy `SqlitePool` (max 2) for metadata and other stateless work, and
each editor tab gets a dedicated `SqliteConnection` outside the pool. SQLite
session state is per connection exactly as on a server (temp tables,
`PRAGMA` values, `ATTACH`, an open transaction), so the reasons of 2.2
apply. `SessionId` is a process-local counter, since there is no backend id.

Connect options, built with the typed `SqliteConnectOptions` builder:
`filename`, `read_only`, `create_if_missing(false)`, `busy_timeout(5 s)`,
`statement_cache_capacity(0)` on sessions (the header prepare of 12.8 would
otherwise cache every user statement), foreign keys on (sqlx's default,
OPEN-12). Left at sqlx's defaults on purpose: no `journal_mode` (sqlx sets
none), no `optimize_on_close`, no extensions, private cache, no `immutable`.
**DBased never changes the user's file on its own:** no journal-mode
switch, `VACUUM`, `PRAGMA optimize` or checkpoint unless the user runs it.

Consequences, stated rather than hidden: `ATTACH` and temp objects created
in a tab live on that tab's connection and do not appear in the explorer
(the pool's connection does not see them); export runs on its own
connection (3.3) and sees only committed data.

**Why.** The same session semantics as the server databases, so the UI and
the service layer need no SQLite case. Serves UX and No Magic.

**Trade-off.** Several connections to one file inside DBased compete for
SQLite's single writer lock (12.6).

### 12.4 Cancellation: in-process interrupt

**Facts (sqlx-sqlite 0.9.0).**

- sqlx exposes no wrapper for `sqlite3_interrupt`. The only route to it is
  `SqliteConnection::lock_handle()` → `LockedSqliteHandle::as_raw_handle()`
  (a `NonNull<sqlite3>`) plus a direct `libsqlite3_sys` call, which needs
  `unsafe`. The workspace forbids `unsafe_code`, so this route is **not
  used**. It would not work anyway: `lock_handle` waits until the worker
  thread is idle, so it cannot be taken while a statement runs.
- A safe route exists: `LockedSqliteHandle::set_progress_handler(num_ops,
  callback)`, a safe method (sqlx owns the FFI). SQLite calls the callback
  every `num_ops` virtual machine instructions, also during prepare; when it
  returns `false`, the statement ends with `SQLITE_INTERRUPT`. The handler
  stays installed for the life of the connection.

**Decision.** When a session (or an export session) opens, the driver
takes `lock_handle()` once, while the connection is idle, and installs a
progress handler every 1,000 instructions that returns
`!interrupt.load(Ordering::Relaxed)` on an `Arc<AtomicBool>` owned by the
session. The session's `Canceller` sets that flag (no side connection: the
database is in-process); `CancelHandle` and its "connection still held" rule
are reused as they are. The session clears the flag before each statement,
probe and health check, then checks the request token, in that order, so a
cancel is never lost and never hits the next statement. Everything after
the interrupt follows 3.2: keep reading until the terminal result, record
`Cancelled` as a Core fact, health check with `SELECT 1`, keep the session.

**Limits, measured by the tests in 12.12:**

- Latency is the next callback (microseconds) for normal VM work.
- A statement waiting for a lock is not interruptible: SQLite's default busy
  handler only sleeps and checks neither the progress handler nor the
  interrupt flag (verified in the 3.51.3 source). The wait ends at the busy
  timeout, so **the busy timeout (5 s) must stay below the drain timeout
  (10 s)**; then a drain always finishes.
- A few internal loops check only the `sqlite3_interrupt` flag, not the
  progress handler: the whole-table `count(*)` fast path and WAL checkpoint.
  `SELECT count(*) FROM huge_table` runs to its end before the cancel is
  seen.
- An interrupted write inside an explicit transaction makes SQLite roll back
  the whole transaction; an interrupted read-only statement leaves it
  intact (`sqlite3VdbeHalt`). 12.5 handles the consequence.
- A cancel that arrives late in a short write may find no further callback:
  the result is `Cancelled` with no error and **the write may have taken
  effect** (3.2 item 5).

**Why.** Real cancellation without `unsafe` and without dropping futures.
Serves Performance, UX and the code rules.

**Trade-off.** One atomic load per 1,000 instructions, and the latency gaps
above. If sqlx later exposes a safe interrupt, the driver switches to it;
`unsafe` in DBased's crates stays forbidden.

### 12.5 Transaction state and implicit rollback

**Facts.** sqlx's `Connection::is_in_transaction` counts only its own
`Transaction` API (never used on sessions, 3.2), not a user's `BEGIN`.
`sqlite3_get_autocommit` is reachable only through `unsafe`.

**Decision.** The session tracks Idle / InTransaction / Unknown like the
Postgres driver (3.2.4), with a SQLite probe built from DBased's own static
SQL: run `BEGIN`. Success means the session was idle, and the driver runs
`ROLLBACK` at once (a deferred `BEGIN` takes no lock, and the pair changes
neither `changes()`, `last_insert_rowid()` nor `total_changes()`). An
`SQLITE_ERROR` ("cannot start a transaction within a transaction") means
inside. An I/O failure closes the session.

The probe runs after a statement whose leading keyword can change the state
(anything but `SELECT`, `INSERT`, `UPDATE`, `DELETE`, `REPLACE`, `WITH`,
`VALUES`, `CREATE`, `DROP`, `ALTER`, `PRAGMA`, `EXPLAIN`, `ANALYZE`,
`REINDEX`, `ATTACH`, `DETACH`, `VACUUM`), and after **every** statement that
did not complete, because SQLite errors can roll back a transaction by
themselves (an interrupted write, `SQLITE_FULL`, I/O errors, `ON CONFLICT
ROLLBACK`). It costs two in-process calls.

Uses:

1. The 3.2.4 policy applies unchanged: a Core-initiated stop (row or memory
   cap, consumer gone) inside a transaction, or on a statement that is not
   clearly read-only, drains and discards instead of interrupting; an
   explicit user cancel interrupts.
2. **Implicit rollback is reported.** When the state was InTransaction
   before a statement and Idle after it, and the statement was not
   `COMMIT`, `END`, `ROLLBACK` or `RELEASE`, the outcome carries
   `transaction_rolled_back: true` (driver `StatementOutcome` and contract
   `ResultOutcome`), and the result tab says that SQLite rolled back the
   open transaction. Postgres reports `TransactionAborted` after an error
   inside a transaction and sets the flag when a `COMMIT` or `END` of it only
   rolls back; MySQL sets it on a deadlock (1213).

SQLite has no aborted-transaction state, so `TransactionAborted` never
appears for it.

**Limit (found by the driver, 2026-12).** A `COMMIT` that fails and makes
SQLite roll the transaction back (a full disk, an I/O error) is not flagged
as an implicit rollback, because ending keywords are excluded from the rule.
The statement still reports its own error.

**Why.** A user cancel that silently discards a whole transaction is the
worst kind of magic; SQLite does it by design, so DBased must say so.
Serves No Magic and data safety.

**Trade-off.** A probe after non-plain or unsuccessful statements, and one
contract field.

### 12.6 Locking: busy timeout and WAL

**Decision.**

- Busy timeout 5 s (sqlx's default) on the pool and every session.
  `SQLITE_BUSY` ends the statement as a normal failure with SQLite's message
  and a hint naming the usual causes (another DBased tab, the explorer, or
  another program holds the lock). Nothing is retried silently.
- Inside DBased each tab is its own connection, so a tab holding an open
  write transaction makes other tabs' writes wait and then fail with
  `SQLITE_BUSY`; in rollback-journal mode a committing or cache-spilling
  writer briefly blocks readers too, including explorer metadata. That is
  SQLite's concurrency model, shown and not worked around.
- **The journal mode is never changed.** WAL persists in the file and
  affects every other program that opens it. A file already in WAL gets
  concurrent readers and a writer for free. WAL needs write access to the
  `-wal` / `-shm` files even for a read-only connection; where that is
  impossible (read-only media) the open fails with SQLite's error
  (`immutable` mode is Later).

**Why.** A client must not change how other programs see a file (No Magic),
and a lock wait must be bounded and explained (UX).

**Trade-off.** Users who want concurrency switch to WAL themselves
(`PRAGMA journal_mode = WAL` in a tab).

### 12.7 Values, column metadata and errors

**Decision.** The storage class of each cell picks the `Value` variant:
`NULL` → `Null`, `INTEGER` → `Int` (always fits `i64`), `REAL` → `Float`,
`TEXT` → `Text`, `BLOB` → `Bytes`. The declared type never changes the
variant: a `1` in a `BOOLEAN` column stays `Int`, text in a `DATETIME`
column stays `Text`, because SQLite stores no booleans or dates and DBased
shows what is stored. Mixed storage classes in one column are normal and
each cell keeps its own. `TEXT` that is not valid UTF-8 becomes `Bytes`
(hex), never an error or a lossy replacement. Floats use Rust's shortest
round-trip form (`0.1 + 0.2` shows `0.30000000000000004`, where the sqlite3
shell rounds to 15 digits).

Raw access: `try_get_raw` and `ValueRef::type_info()`, which for a non-NULL
value is that value's storage class, then `try_get_unchecked` as `i64`,
`f64`, `String` or `Vec<u8>` (`Vec<u8>` also after a failed UTF-8 decode).
The value-matrix test proves the fallback path.

Column metadata: sqlx derives column types from the declared type only
coarsely (`INTEGER`, `TEXT`, `REAL`, `BLOB`, `BOOLEAN`, `DATE`, `TIME`,
`DATETIME`) and reports `NULL` for expressions and for declared types it
does not recognize (`DECIMAL(10,2)`). The driver maps `NULL` to an empty
type name; the exact declared type is shown in the explorer (12.10).
`nullable` is `None`.

`rows_affected`: sqlx reports `sqlite3_changes()`, which is the count of
the connection's **last** `INSERT` / `UPDATE` / `DELETE`, not of this
statement (stale after DDL). The driver reports it only for statements
without result columns whose leading keyword is `INSERT`, `UPDATE`,
`DELETE` or `REPLACE`; otherwise `None`.

Errors: SQLite has no SQLSTATE. `DatabaseError.sqlstate` carries the
extended result code as decimal text (`2067` is a unique-constraint
violation), `position` is `None` (sqlx exposes no error offset), and the
driver fills `hint` for busy (5 and its extended codes) and read-only (8)
errors. Interrupt (9) is the cancel outcome. `WorkerCrashed`, I/O errors,
`SQLITE_CORRUPT` (11) and `SQLITE_NOTADB` (26) lead to the health check and,
when it fails, to a session reset.

**Why.** Faithful values over pretty ones (2.5, No Magic).

**Trade-off.** Dates and booleans look like the text and integers they are.
Grid formatting by declared type is a possible later refinement in `ui`,
never in the stored value.

### 12.8 Execution differences

**Decision.** Headers always come first: the session prepares the
statement (`Executor::prepare`, which runs nothing) and sends `Columns`
before executing it, inside or outside a transaction, since preparing
touches no transaction state in SQLite. A prepare failure is the
statement's error and the statement is not run. Execution then uses
`raw_sql` with `fetch_many` as on the other drivers. `raw_sql` on SQLite
also runs every statement in a string, so splitting in the Core (11.2)
remains the guard; the dialect is `Dialect::Sqlite`.

Found while building the driver (2026-12):

- Preparing is not entirely free of effects: SQLite applies some `PRAGMA`
  statements while preparing them, so such a pragma takes effect even if the
  run is stopped right after.
- A statement containing a NUL byte is refused before it reaches SQLite, which
  would stop parsing there without consuming it, and sqlx would retry forever.

**Why.** Prepare is local and cheap here, so the Postgres compromise
(headers early only outside a transaction, 3.2.4) is not needed.

**Trade-off.** Each statement is parsed twice, a cost of microseconds.

### 12.9 Scanner dialect

**Decision.** `dbased-sql` has `Dialect::Sqlite`, following SQLite's own
`tokenize.c`:

- `--` starts a comment with no whitespace rule; `/* */` does not nest and
  `/*! */` is an ordinary comment; no `#` comments; an unterminated block
  comment runs to the end.
- `'...'` strings with `''` escapes, no backslash escapes and no `E''` form.
  `X'..'` blob literals are one string token that ends at the first quote.
- Quoted identifiers: `"..."`, `` `...` `` and `[...]` (no escape, ends at
  the first `]`), so `[a;b]` never splits.
- Numbers include `1.`, and trailing word characters stay in the number
  token. A byte order mark is whitespace. SQLite has its own operator table,
  so `<@x` is `<` followed by a parameter. `]`, `{`, `}`, `#` and `^` are
  unknown tokens.
- `$` never starts a dollar quote. Parameters are `?` (anonymous), `?NNN`
  (numbered) and `:name`, `@name`, `$name` (named); they are tokenized now so
  they never break other tokens, and binding them stays in 9.3. A name may
  start with a digit, contain `::` and end in a `(...)` suffix without
  whitespace (Tcl variables). `:a`, `@a` and `$a` are **distinct**
  parameters: the reported name drops the prefix, so binding must key on the
  full marker text.
- The only compound body is `[EXPLAIN [QUERY PLAN]] CREATE [TEMP | TEMPORARY]
  TRIGGER`, and its end follows the state machine of `sqlite3_complete`: only
  `; END ;` ends it (comments and whitespace aside). `BEGIN` and `CASE ...
  END` are not counted, so columns named `begin` or `end` do not confuse the
  split. There is no `BEGIN ATOMIC`, `END IF` or `DELIMITER`. A bare `BEGIN;`
  or `END;` is a transaction statement.

**Why.** Matching the engine's own rules means the splitter cuts a script
where SQLite would, including on half-typed input. Serves No Magic.

**Trade-off.** An unfinished trigger swallows the rest of the script until a
`; END ;` appears, exactly as in the `sqlite3` shell.

Tests: table-driven cases for each rule and the lossless round trip. The
differential oracle against `sqlparser`'s `SQLiteDialect` (2.7) is not built
yet. 4.2 will use the same `sqlparser` dialect when it lands.

### 12.10 Metadata

**Decision.** Metadata runs on the pool with static SQL and bound values
(no identifier quoting needed):

| Trait method | SQL |
|---|---|
| `list_schemas` | `pragma_database_list` without `temp` (in practice `main`) |
| `list_tables` | tables of `main.sqlite_schema`, virtual ones included, without `sqlite_%` and shadow tables (14.3) |
| `list_views` | views of `main.sqlite_schema` |
| `list_columns` | `pragma_table_xinfo(?table, ?schema)` without hidden virtual-table columns, by `cid`, with the exact declared type |
| `list_routines` | empty: SQLite has no stored functions or procedures |

The explorer keeps the uniform connection → schema → table shape, with the
single `main` node expanded automatically. Indexes and triggers are not in
the MVP explorer. Identifiers are quoted with `"`, doubled when embedded, as on
Postgres. For table browse and editing (2.4, 2.6,
not built yet for any driver), rowid tables raise OPEN-13.

### 12.11 CSV export

No SQLite-specific code. `open_export_session` opens a dedicated uncapped
connection with its own interrupt flag (12.4), the encoder of 3.3 writes
the values of 12.7, and cancel works as for a session. The export sees only
committed data, and a writer holding the lock can make it wait up to the
busy timeout, then fail with the 12.6 message.

### 12.12 Fake Core and tests

- **FakeCore** gains a third fake connection, "Local SQLite", with a file
  endpoint it never opens, a catalog with one `main` schema, and the SQLite
  dialect for splitting. Its scripts are unchanged.
- **Driver tests need no Docker.** They run in the default suite
  (`cargo test`, `cargo nextest run`), not behind `integration`, each on its
  own file in a `tempfile` directory (already a dev-dependency). Lock tests
  use two connections on one file with a short busy timeout. Cancel tests
  use an endless CPU-bound query, for example
  `WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c)
  SELECT max(x) FROM c`.
- **Contract test over a real driver.** The FakeCore-versus-real-Core
  scenarios (11.4) also run against the real Core with the SQLite driver,
  giving the first end-to-end Core test in the default suite.

### 12.13 Implementation plan

Precondition, met (2026-12): csv-export and mysql-driver are merged into
the app and MySQL is wired. One pull request per step, each with its
acceptance tests:

1. **Scanner dialect** (`dbased-sql`). *Done (2026-12).* *Tests:*
   table-driven splits for every rule of 12.9 (`[a;b]`, backticks, `--x`
   as a comment, non-nesting comments, no backslash escapes, `$a$` not a quote, `?NNN` / `@a` / `$a`
   as parameters, trigger bodies with `CASE ... END` and columns named
   `begin` / `end`, `CREATE TEMP TRIGGER IF NOT EXISTS`, bare `BEGIN;` and
   `END TRANSACTION;`); `statement_at` on a trigger body.
2. **Contract, store and connector.** *Done (2026-12).* `Endpoint`, `DatabaseKind::Sqlite`,
   `ResultOutcome.transaction_rolled_back` (always false for now),
   `DriverConnector` with `Option<SecretString>`, the no-password paths in
   the dispatcher, path validation, the TOML record, FakeCore's SQLite
   connection; `ui` compiles with SQLite not yet selectable. *Tests:* TOML
   round trip for both endpoints and an old-format file loading unchanged;
   Connect and Test of a file endpoint with `PasswordSource::Saved` never
   call the `SecretStore` (counting fake); `PasswordUpdate::Save` on a file
   endpoint fails with `Configuration`; each invalid path fails with
   `Configuration`; FakeCore splits with the SQLite dialect.
3. **Driver: connect, metadata, execute, values, errors**, and the
   `sqlite-bundled` feature. *Done (2026-12).* *Tests (no Docker):* missing file fails and
   creates nothing; a text file fails with not-a-database at connect;
   read-only rejects an `INSERT`; metadata lists tables, views, virtual
   tables and exact declared types, and hides `sqlite_%`; value matrix
   (one column holding each storage class, invalid UTF-8, `i64` limits,
   float round trip); headers for an empty result; `rows_affected` after
   DDL is `None`; a two-statement string is rejected by the split guard;
   `cargo tree -e features` shows no `sqlite-load-extension`.
4. **Cancel, caps, transaction state, locking.** *Done (2026-12).* *Tests:* cancel of the
   endless query returns `Cancelled` within 100 ms and the session passes
   its health check; cancel before start; a row cap outside a transaction
   interrupts, inside one drains and keeps the transaction; a user cancel of
   a long `INSERT ... SELECT` inside `BEGIN` reports
   `transaction_rolled_back`; probe results after `BEGIN`, `SAVEPOINT`,
   `RELEASE`, `COMMIT`, `END` and a failed statement; `last_insert_rowid()`
   and `changes()` are unchanged by the probe; `SQLITE_BUSY` with the hint
   after the busy timeout when another connection holds `BEGIN IMMEDIATE`.
5. **Wiring and export.** *Done (2026-12).* `DefaultConnector`, `open_export_session`, the
   contract test over the real SQLite Core. *Tests:* contract scenarios
   pass; export of 200,000 rows and a cancelled export (partial file
   removed); closing a tab mid-statement interrupts and closes.
6. **UI.** *Done (2026-12); the manual run on a real file is pending.* Dialog fields, file prompts, read-only badge, file name in the
   explorer, the rolled-back notice in the result tab, `main` expanded
   automatically. *Tests:* `#[gpui::test]` for switching the driver to
   SQLite (server fields hidden, path validation inline), saving sends a
   file endpoint, connecting never opens the password prompt; manual run on
   a real file.

---

## Part 13 — Simple row editing (MVP) *(new 2026-12)*

The MVP item "Simple row editing", built on 2.4 (table browse) and 2.6
(three-tier row identity). 2.6 stays the policy; this part is the
mechanism: how a table is opened for browsing, how each driver identifies
a row, which values can be edited, how changes are staged, previewed and
applied, and what crosses the `commands` contract.

**In scope.** Opening a table or view from the explorer in a browse tab;
continuous scroll over it; editing cells, inserting rows and deleting rows
of **one table**; a preview of the generated SQL; applying all staged
changes in one transaction with affected-row checks.

**Out of scope (Later).** Editing ad-hoc results (2.6); sorting and filtering
a browse (2.4 point 2 already fixes the tiebreaker for when they land);
editing views, virtual tables and binary values; a persisted virtual key
(2.6); multi-row paste; a record (form) view; undo beyond reverting staged
changes; cancelling a running apply. *(Restoring browse tabs joined the MVP,
18.4.)*

Everything not named here carries over: pool for stateless work (2.2), the
caps of 2.3, the `Value` model (2.5), the error shape (3.4), one terminal
event per request (11.1), the dispatcher that never awaits database I/O
(11.2), and the SQLite rules of Part 12.

### 13.1 Browse mode: entry and loading

**Decision.**

- **Entry.** Double-click or `Enter` on a table or view in the explorer, or
  the palette command "Open Table…" on the selected node, opens a **browse
  tab** in the center dock, titled `schema.table`. A browse tab is not an
  editor tab: it has no session (2.2) and runs nothing typed by the user.
  Opening a table that already has a browse tab on that connection focuses
  it. *(Revised 2026-12.)* The saved session remembers its table, never its rows
  or staged edits (18.4).
- **MySQL `ENUM` and `SET` keys** sort by their number but compare with a
  string as text, so the keyset condition compares `column + 0` with the
  number of the last value. That condition cannot seek in the index.
  *(2026-12.)*
- **Shape first.** The Core describes the table (columns in table order,
  declared types, nullability, defaults, generated and identity columns, the
  row identity of 13.2) on the pool, then loads the first portion.
- **MySQL pool connections set `autocommit = 1`**, so a server configured
  without it cannot serve a browse or the explorer from an old snapshot. Tab
  sessions keep the server's setting. *(2026-12.)*
- **Loading.** Keyset pagination on the row identity, as 2.4 decides:
  `ORDER BY` the key columns, `WHERE (k1, k2, …) > (…)` from the last loaded
  row, `LIMIT portion + 1` (the extra row only tells whether more exist).
  Portion size is the shared 200-row setting. Tables and views with no row
  identity page with `LIMIT` / `OFFSET` (Postgres tables order by `ctid`,
  2.4 point 3); rows may repeat or be skipped there if the table changes
  between portions, which the UI does not hide.
- **Buffer.** Loaded rows live in the Core's result store (11.2) under a
  `ResultId`, so the grid pages them with `FetchRows` exactly like a query
  result (6.3). Loading more is an explicit `BrowseMore` command the grid
  sends when the visible range nears the end of the loaded rows; nothing
  loads on its own. The 2.3 caps apply to the accumulated rows; reaching
  one ends the browse with "cap reached" (refine or export instead).
- **MySQL `FLOAT` is the exception:** the browse reads it widened to
  `DOUBLE` (`CAST(c + 0e0 AS CHAR)`) and matches it as such, because the
  server renders a `FLOAT` with about six digits, which hit the wrong row on
  a key and missed conflicts. A browse therefore shows `0.10000000149011612`
  where `SELECT *` shows `0.1`. *(2026-12.)*
- **Values: one rendering for ad-hoc and browse.** Browse statements carry
  bound values, so on Postgres and MySQL they run on the extended / binary
  protocol, whose decoding differs from the text protocol of ad-hoc SQL
  (2.5). To keep one value pipeline, the browse `SELECT` casts every
  non-binary column to its text rendering (`CAST(c AS text)` on Postgres,
  `CAST(c AS CHAR)` on MySQL; binary columns stay raw), and the driver
  decodes it with the same text decoder as ad-hoc results, keyed by the
  column's catalog type instead of the result's type (domains resolved to
  their base type). SQLite needs no cast: storage classes decode as in
  12.7. The rule this must satisfy, tested on the 2.5 type matrix: **a cell
  shows the same `Value` in a browse as in `SELECT * FROM t`.** The cast
  form is pinned by that test, not by this text. *(Settled 2026-12.)*
  Postgres reads `text`, `varchar`, `bpchar`, `name` and `bytea` raw
  (a cast would change nothing, and `bpchar` padding must survive) and
  casts the rest with `CAST(c AS text)`; `CAST(bool AS text)` renders
  `true` / `false`, so the browse decoder reads that form (the extended
  protocol's own `t` / `f` never reaches it). The keyset and `ORDER BY`
  name key columns as `"table"."column"`: an unqualified name would
  match a cast select item of the same name and sort `n` as text.
- **One request at a time per browse.** `BrowseMore`, `PreviewChanges` and
  `ApplyChanges` on a browse with a request in flight fail with
  `BrowseBusy`; the UI disables those actions meanwhile. This keeps a
  reload after apply from racing an append.
- **Connection state.** A browse needs its connection open; there is no
  auto-connect (the explorer that opened it was connected). After a
  disconnect, loaded rows stay readable and staged changes stay in the UI;
  `BrowseMore` and `ApplyChanges` fail with the `Connection` error of
  `LoadChildren` ("the connection is not open") and the UI offers Connect.
  `Disconnect` waits for a running apply to finish (bounded by the lock
  timeout of 13.6) before closing the pool; it never interrupts one. A page
  still being read is another matter: `CloseBrowse`, `Disconnect` and
  `DeleteConnection` cancel its query on Postgres and MySQL (on SQLite it
  reads to the end).
  `DeleteConnection` closes the connection's browses (`BrowseClosed`).
- **A save that changes where the connection leads** (kind, host, port,
  user, database, file path or read-only flag; not the name) closes the open
  connection exactly like `Disconnect`, so no tab,
  explorer node or export keeps running on the old target, and marks its
  browses stale (`BrowseStale`). A change of TLS mode closes it too, so
  nothing goes on in plaintext, and leaves the browses as they are. A stale browse keeps its rows readable;
  `BrowseMore`, `PreviewChanges` and `ApplyChanges` fail with
  `StaleBrowse` until it is opened again. A connect attempt that was
  running with the replaced settings fails instead of being installed.
  Because closing rolls open transactions back, the UI refuses such a save
  while a tab of the connection holds one. *(2026-12.)*

**Why.** A browse is stateless work, so it belongs on the pool (2.2) and
needs no session. Reusing the result store and `FetchRows` gives the grid
one data path for both modes. Explicit "load more" keeps work visible (No
Magic). Serves Performance and UX.

**Trade-off.** Casting to text in the browse `SELECT` costs server CPU per
cell and hides the result's own type names, which the catalog replaces.
Keyless tables page with `OFFSET`, slower on deep scroll (2.4).

### 13.2 Row identity per driver

**Decision.** `describe_table` returns one row identity per table, chosen in
this order. It is tier 1 of 2.6 when found, tier 2 (read-only until the
all-columns opt-in) when not.

| | Postgres | MySQL | SQLite |
|---|---|---|---|
| 1 | primary key | primary key | primary key (always present in `WITHOUT ROWID` tables) |
| 2 | unique index: not partial, no expressions, every column `NOT NULL`, valid and ready; fewest columns, then name | unique index: no functional key parts, every column `NOT NULL`; fewest columns, then name | unique index: not partial, no expressions, every column `NOT NULL`; fewest columns, then name |
| 3 | none (tier 2) | none (tier 2) | `rowid`, for rowid tables (OPEN-13 recommendation) |
| never | views, foreign tables | views | views, virtual tables |

Rules:

- **MySQL `TIMESTAMP` identifies a row only in a fixed time zone.** It is an
  instant shown as local time, so two rows an hour apart read the same when
  the clock goes back, and an edit would hit the wrong one. Unless the
  session time zone is a fixed offset or UTC, keys with a `TIMESTAMP` column
  are not identities, and a table with a `TIMESTAMP` column and no other
  identity is read-only. A `SYSTEM` zone is trusted only when the server calls
  it `UTC`: it reports a mere abbreviation, and `GMT` is also London in winter.
  Named zones are not trusted even if they have no
  daylight saving today. *(2026-12.)*
- **Nullable unique indexes are not identities**: several rows may hold
  `NULL` there, so a match could not be exact.
- **SQLite `rowid`** is selected as a hidden column (whichever of `rowid`,
  `_rowid_`, `oid` is not shadowed by a real column; if all three are, the
  table has no identity). Because `VACUUM` may renumber rowids of a table
  without an `INTEGER PRIMARY KEY`, a `rowid` identity is **always combined
  with a full-row match** (13.5): an edit can never land on a renumbered
  row, it fails as a conflict instead. If OPEN-13 is decided against the
  recommendation, such tables fall to tier 2 and the table above loses
  row 3.
- **SQLite primary keys that may hold `NULL`** (a `PRIMARY KEY` of a rowid
  table that is not `INTEGER PRIMARY KEY` and has no `NOT NULL`) are not an
  exact identity, so they fall through to tier 2 and then to the `rowid`,
  like a nullable unique index. *(Deviation from the table above, which
  lists the primary key as always tier 1.)*
- **Tier 2 is read-only for inserts too.** Every change set needs a key
  mode, and `Identity` is refused on a table without an identity, so even
  an insert into a keyless table waits for the all-columns opt-in.
- **Postgres `ctid`** orders keyless pages (13.1) but is never an identity:
  it changes on every update.
- **A Postgres table with inheritance children has no identity:** its
  primary key does not hold across them. Each row is loaded with its
  `tableoid`, and an all-columns match includes it, so an edit cannot land on
  a look-alike in another table. Keyless tables (partitioned ones too) order
  by `tableoid, ctid`. A child attached while the browse is open is not
  noticed. *(2026-12.)*
- **Read-only browses**, whatever the identity: views (MVP), virtual and
  foreign tables, SQLite connections opened read-only (12.2), and MySQL
  tables whose engine is not InnoDB, NDB or RocksDB (MyISAM, MERGE and the
  like ignore `ROLLBACK`, so a stopped apply would stay half written;
  partitioned InnoDB tables are fine). A trigger that writes into such a
  table from an InnoDB one is not detected. The
  reason travels in the contract so the UI can say it.
- **Tier 3, all-columns key (2.6).** Offered only when the identity is
  none and the browse is not read-only otherwise. The user turns it on per
  browse tab after a warning; it is not persisted and resets when the tab
  closes. Every `UPDATE` and `DELETE` then matches every column's loaded
  value (13.5), and the 13.6 count check rolls back anything but one row.

**Why.** Each rule keeps the `WHERE` of an edit pointing at exactly one row
the user saw. Serves data safety and No Magic.

**Trade-off.** Tables whose only unique index allows `NULL` stay read-only
by default, as 2.6 intends. The full-row match on SQLite rowid tables makes
those edits fail when another program changed any column of that row since
it was loaded, which is the safe direction.

### 13.3 Editable values

**Decision.** The user edits **text**; the server, not DBased, converts it
to the column's type, with the same rules as a typed SQL literal. The Core
never parses dates, numbers or JSON.

- **Edit actions per cell:** type a value, **Set NULL** (distinct from the
  empty string), and, in a new row only, **Default** (the column is left
  out of the `INSERT`). A new row starts with every cell at Default.
- **Initial text** is the cell's full value, not its grid display (the grid
  cache holds truncated, single-line text, 6.3): starting an edit fetches
  that row with a one-row `FetchRows`. The editor preserves line breaks.
- **MySQL specifics:** `ZEROFILL` columns are matched as numbers, `BIT`
  keys and values are bound as integers, and a `TINYINT(1)` accepts `true`
  and `false` as well as `1` and `0`. *(2026-12.)*
- **Read-only columns** (the cell cannot be edited, the column is left out
  of inserts): generated columns (Postgres `GENERATED ALWAYS AS … STORED`,
  MySQL `VIRTUAL` / `STORED GENERATED`, SQLite hidden columns 2 and 3 of
  `table_xinfo`), Postgres `GENERATED ALWAYS AS IDENTITY`, **binary
  columns** (Postgres `bytea`, MySQL `BINARY`, `VARBINARY`, `BLOB` family,
  `BIT`) and MySQL spatial types. On SQLite, where types are per cell, a
  cell holding a `BLOB` is read-only (its row can still be deleted).
  Binary editing is OPEN-16. Binary columns still serve as key columns
  (a `BINARY(16)` UUID key works).
- **Everything else is editable as text,** including types the `Value`
  model leaves as `Unknown` (arrays, intervals, ranges, enums, MySQL
  `BIGINT UNSIGNED` beyond `i64`), because the server parses the text.
- **Binding per driver** (values are always bound, never interpolated,
  1.2 rule 1):

| | Postgres | MySQL | SQLite |
|---|---|---|---|
| assigned value (`SET`, `VALUES`) | text, `CAST($n AS t)` | text, no cast: the column's own assignment conversion applies | text, so the column's affinity converts it; a column without affinity gets `INTEGER` / `REAL` for a canonical number and `TEXT` otherwise |
| key match | `k = CAST($n AS t)` | `k = CAST(? AS ct)`; binary keys bind bytes | `k IS ?` with the loaded storage class |
| value match (13.5) | `CAST(c AS text) IS NOT DISTINCT FROM CAST(CAST($n AS t) AS text)` | `CAST(c AS CHAR) COLLATE utf8mb4_0900_bin <=> CAST(CAST(? AS ct) AS CHAR)`; binary columns `c <=> ?` with bytes | `c IS ?` with the loaded storage class |

  `t` is the Postgres type **without its modifier**
  (`format_type(atttypid, NULL)`), so the column's own assignment rules
  still apply: a too-long `varchar(10)` value fails instead of being cut by
  the cast. `ct` is the MySQL `CAST` target derived from the column type
  (`SIGNED` / `UNSIGNED` for integers, `DECIMAL(p,s)`, `DATETIME(n)`,
  `DATE`, `TIME(n)`, `DOUBLE` (also for `FLOAT`), `JSON`; string types are compared
  without a cast, under their own collation). MySQL compares a string with
  a number as `DOUBLE`, which is wrong above 2^53, hence the cast; it is
  not applied to assignments because a `DECIMAL(p,s)` cast clips with only
  a warning. The value match compares **renderings**, normalized through
  the type, so it works for types without an equality operator (Postgres
  `json`, `point`) and for floats rendered differently by Rust and the
  server. The connection charset is utf8mb4 (sqlx's default). Each form
  is pinned by the type-matrix integration tests of 13.11.

  *(Settled 2026-12, by those tests.)* Postgres: `format_type(…, NULL)`
  gives `character` and `bit`, which `CAST` reads as `char(1)` and
  `bit(1)` and silently truncates, so the cast target maps them to
  `bpchar` and `bit varying` (and their array forms); domains, nested ones too, resolve to
  their base type without a modifier, so the assignment into the column
  still raises `22001` instead of the cast cutting the value. MySQL: the value match compares under `utf8mb4_0900_bin`,
  a `NO PAD` collation, because `utf8mb4_bin` is `PAD SPACE` and would call
  `'abc '` equal to `'abc'`; an unsigned `BIGINT` key casts to
  `DECIMAL(20,0)`, since `CAST(? AS UNSIGNED)` saturates a bound string above
  2^63 - 1 in a prepared statement; `TINYINT(1)` decodes as boolean like the
  result set names it; `STRICT_ALL_TABLES` makes an out-of-range value fail
  (`1264`) instead of clipping. SQLite: typed text binds as `TEXT` wherever the column has an affinity
(`TEXT`, `INTEGER`, `REAL`, `NUMERIC`), which then converts it as it would a
literal; guessing the class in DBased stored `3e25` typed into a text column
as `3.0e+25`. Only a column without affinity (no declared type, `BLOB`,
`ANY`) takes `INTEGER` or `REAL`, and only for the canonical spelling of that
number (`7`, `1.5`, never `007`, `1e3` or `-0`), so a cell edited to its own
text keeps its value; a column that holds the text `'7'` becomes the integer
`7` when its cell is set to `7`, a known limit of binding without the cell's
stored class. *(Revised 2026-12.)*

**Exact matching under collations.** A key match keeps the plain term, so
the index is used, and adds the exact one: `COLLATE BINARY` on SQLite,
`COLLATE "C"` on the text rendering on Postgres (which also covers
nondeterministic collations) and `utf8mb4_0900_bin` on MySQL string keys.
Value matches are exact in the same way. SQLite keyset paging orders and
compares each key column under the collation of the index that makes it
unique, which can be stricter than the column's own. *(2026-12.)*

**Why.** The text the server renders is the text it parses back, so typing
over it is lossless without DBased knowing every type, and errors come from
the server with its own message. Serves Simplicity and No Magic.

**Trade-off.** No date pickers or typed widgets in the MVP. In a SQLite
column without affinity the text `007` stays text but `7` becomes an
integer, as an SQL literal would. A text-rendering comparison cannot use an index; it
only ever runs next to an indexed key match, or on keyless tables, which
are small by assumption (2.4).

### 13.4 Staged changes

**Decision.** Edits are **staged in the UI** and sent as one change set;
nothing is written until Apply.

- The browse's UI state holds, per tab: edited cells per loaded row (row
  index into the browse buffer, column index, `EditValue`), rows marked for
  deletion, and new rows in creation order. Row indexes are stable while
  changes are staged: only `BrowseMore` changes the buffer, and it only
  appends.
- **Collapsing:** editing a cell back to its loaded value removes that edit;
  deleting an edited row drops its edits; deleting a new row removes it;
  editing a new row changes its insert. So a row appears at most once in a
  change set.
- **Display:** edited cells are highlighted, deleted rows are struck
  through, new rows are pinned **above** the loaded rows (appends from
  `BrowseMore` never move them), and the tab title and status bar show a
  count of pending changes.
- **Revert row** and **Discard all** undo staging. Closing a browse tab,
  quitting the app and deleting its connection ask before dropping staged
  changes (9.1).
- The Core is stateless about staging: preview and apply both receive the
  full change set, and the Core reads the loaded (original) values from its
  own buffer, never from the UI.

**Why.** Staging is a UI concern (6.2); SQL generation needs driver
knowledge and the original values, both in the Core (Part A, Core
Independence). Sending the whole set twice keeps the Core free of
per-tab editing state and makes preview and apply the same function of
the same input.

**Trade-off.** A large change set crosses the channel twice (preview and
apply). It is in-process and small next to a result window.

### 13.5 Generated SQL and preview

**Decision.** One statement per change, built by the Core from its
identifiers (`quote_identifier`) and placeholders; never `UserSql`.

- `UPDATE t SET c = <assigned>, … WHERE <identity match> [AND <value
  match of each edited column>]`
- `DELETE FROM t WHERE <identity match> [AND <value match of every other
  column>]`
- `INSERT INTO t (c, …) VALUES (<assigned>, …)`; a row left entirely at
  Default is `INSERT INTO t DEFAULT VALUES` (Postgres, SQLite) or
  `INSERT INTO t () VALUES ()` (MySQL).

The identity match is the key match on the key columns (13.2). With a
SQLite `rowid` identity or the all-columns opt-in it is the value match of
**every** column (plus `rowid` for SQLite). The extra value match of the
edited columns on `UPDATE` is the conflict check of 13.6 (OPEN-15).

**A delete matches the whole loaded row,** not only its key: removing a row
also discards whatever someone else just wrote into any column, so any
difference is a conflict. No column is left out: each type compares through
its text rendering or its bytes. On MySQL, dates and times compare with the
loaded text itself (zero dates cannot be cast back under strict mode) and
`YEAR` as a number; on SQLite, a value loaded as bytes compares the
column's bytes, since text that is not valid UTF-8 is loaded that way. Text
that had to be decoded lossily (a Postgres `SQL_ASCII` database, a
mismatched MySQL column charset) never matches, so such a row is refused
rather than deleted. *(Decided by the product owner, 2026-12.)*

SQLite writes `UPDATE OR ABORT` and `INSERT OR ABORT`: a constraint declared
`ON CONFLICT REPLACE` would otherwise delete another row without a word.
*(2026-12.)*

A MySQL preview with a backslash in a literal opens with a comment saying the
literals assume default backslash escapes. SQLite page queries qualify every
column, so a column renamed during the browse is an error rather than its old
name read as a string. *(2026-12.)*

*(Revised 2026-12.)* On a connection that confirms writes, Apply opens this preview
first and only its button applies, not `Enter` (16.3, OPEN-24).

**Execution order** is deletes, then updates, then inserts, each group in
change-set order, so "delete the row with key 5, insert a new row with key
5" works. Change indexes in events refer to positions in the change set as
sent.

**Preview** (`PreviewChanges`) returns the same statements with values
rendered as literals, wrapped in `BEGIN;` … `COMMIT;`, with a `-- expects
1 row` comment on each statement. Preview and apply share one builder: it
produces a template plus values, and preview renders the values while
apply binds them, so they cannot drift. The preview is valid SQL under
default server settings, for reading and copying; what runs is the bound
form. The browse tab shows it in a read-only editor with a **Copy** action
and an **Apply** button.

**Why.** 2.6 promises previewable SQL; literals read better than `$1`
lists, and a single builder keeps that promise honest. Serves No Magic and
Hidden Power.

**Trade-off.** Two renderings (literal and bound) of one template; the
builder's snapshot tests cover both.

### 13.6 Apply: transaction, verification and conflicts

**Decision.** `ApplyChanges` runs the whole change set as **one
transaction** on one pool connection, all or nothing:

1. **Validate** the change set against the browse (13.7): read-only browse,
   key mode not allowed, row index not loaded, column not editable,
   `Default` outside an insert, a row named twice, an empty set. Any
   violation fails the request with `InvalidChange` before any SQL runs
   (these are UI bugs, not user errors).
2. **Begin.** Postgres: `BEGIN`, then `SET LOCAL lock_timeout = '5s'`.
   MySQL: `SET SESSION innodb_lock_wait_timeout = 5` and `SET SESSION
   sql_mode` with `STRICT_ALL_TABLES` added, then `BEGIN`; because this
   changes session state, the connection is **detached from the pool and
   closed** afterwards (3.2 item 4: pool connections never carry state).
   SQLite: `BEGIN IMMEDIATE` (takes the write lock up front, so a busy
   database fails at once with the 12.6 hint instead of after some
   statements); the busy timeout (5 s) bounds the wait.
3. **Run each statement and check `rows_affected` is exactly 1.** All three
   drivers report matched rows: Postgres and SQLite count rows matched by
   the `WHERE`, and sqlx's MySQL client sets `CLIENT_FOUND_ROWS`
   (checked in sqlx-mysql 0.9.0), so an `UPDATE` that sets a value to
   itself still counts 1. The first statement that errors or counts
   anything else stops the apply.
4. **Commit,** or `ROLLBACK` on any stop. A failed `ROLLBACK` or an I/O
   error closes the connection instead of returning it. A `COMMIT` that
   fails (for example a deferred constraint) is reported against no
   single change.
   **A lost answer is not a failure.** When the `COMMIT` was sent and no
   answer says what happened (the connection dropped, the server is shutting
   down or killed the session, a SQLite I/O error, a crash of the apply
   task), the outcome is `Unknown`: saying "failed" would invite a retry that
   duplicates an insert. The browse becomes stale (13.1), and the UI keeps
   the staged edits visible, says the outcome is unknown and asks for a
   Refresh before another apply. *(2026-12.)*
5. **Reload.** After a commit, the Core reloads the browse from its first
   portion up to the number of rows that were loaded (capped as in 13.1),
   replacing the buffer under the same `ResultId`, then sends the terminal
   event. The UI drops its window cache and refetches the visible range.

Outcomes, all reported in the terminal `ChangesApplied`:

- **Applied:** counts of updated, inserted and deleted rows. If the reload
  fails, the outcome still says Applied (the data is committed) and carries
  the reload error; the tab offers Refresh.
- **Conflict, 0 rows:** "the row was deleted or changed since it was
  loaded" (a trigger that skips the row looks the same, and the message
  says so). The staged changes stay, the conflicting row is marked, and
  the user can revert that row and apply the rest, or Refresh, which asks
  to discard every staged change first (row indexes do not survive a
  reload).
  An insert that writes no row is worded as such, since nothing was deleted
  or changed. A SQLite database that is busy at `BEGIN IMMEDIATE` fails the
  request (`RequestFailed`, with the busy hint): no transaction started.
- **Conflict, more than 1 row:** only possible with the all-columns key or
  a full-row match: "N rows match; this row cannot be told apart from
  others". Rolled back.
- **Database error:** the server's error (constraint, type, permission,
  lock timeout with a hint naming open transactions in editor tabs),
  attached to its change and cell when the column is known.

Nothing is cancellable in the MVP: each statement waits at most the lock
timeout, and a set of edits a person made by hand is small.

**Why.** All or nothing means the table never holds half of what the user
meant, and the exact-one check turns every surprise (deleted row, changed
value, duplicate rows) into a visible rollback instead of a silent wrong
write; 2.6 asks this for tier 3, and here it applies to every statement.
Reloading instead of patching the buffer shows server-side effects
(defaults, triggers, sequences, generated columns, normalized values) and
puts inserted rows in their key order, with no per-driver read-back
(`RETURNING` would come back in binary format on Postgres, and MySQL has
none). Serves data safety, No Magic and Simplicity.

**Trade-off.** A reload re-reads every loaded row; on a browse scrolled
deep this costs a few round trips and moves rows by the number inserted.
Edits are committed on a pool connection, independent of any transaction
open in an editor tab, and wait for (or time out on) its locks. The 5 s
lock timeout is fixed in the MVP.

### 13.7 Contract additions (`commands`)

```rust
pub struct BrowseId(pub u64);                   // allocated by the UI, process lifetime

pub struct TableName { pub schema: String, pub name: String }

pub struct BrowseInfo {
    pub result: ResultId,                       // rows are read with FetchRows
    pub columns: Vec<BrowseColumn>,             // table order
    pub identity: RowIdentity,
    pub read_only: Option<BrowseReadOnly>,      // None: editable (tier 1) or tier 2 when identity is None
}
pub struct BrowseColumn {
    pub meta: ColumnMeta,                       // name, declared type, nullable
    pub has_default: bool,
    pub read_only: Option<ColumnReadOnly>,
}
pub enum RowIdentity {
    PrimaryKey { columns: Vec<u32> },
    UniqueIndex { name: String, columns: Vec<u32> },
    RowId,                                      // SQLite, 13.2
    None,                                       // tier 2; AllColumns may be chosen
}
pub enum BrowseReadOnly { View, VirtualTable, ForeignTable, ReadOnlyConnection, InexactKey, NonTransactional }
pub enum ColumnReadOnly { Generated, IdentityAlways, Binary, Unsupported }

pub struct LoadedRows { pub count: u64, pub end: BrowseEnd }
pub enum BrowseEnd { MoreAvailable, EndOfTable, CapReached }

pub enum KeyMode { Identity, AllColumns }
pub struct ChangeSet { pub key: KeyMode, pub changes: Vec<RowChange> }
pub enum RowChange {
    Update { row: u64, cells: Vec<CellEdit> },  // row: index in the browse buffer
    Insert { cells: Vec<CellEdit> },            // columns not named take their default
    Delete { row: u64 },
}
pub struct CellEdit { pub column: u32, pub value: EditValue }
pub enum EditValue { Text(String), Null, Default }

pub struct ChangeCounts { pub updated: u64, pub inserted: u64, pub deleted: u64 }
pub enum ApplyOutcome {
    Applied { counts: ChangeCounts, rows: Option<LoadedRows>, reload_error: Option<ErrorInfo> },
    RolledBack { change: Option<u32>, reason: ChangeRejection },   // None: the COMMIT failed
    Unknown { error: ErrorInfo },               // 13.6: the COMMIT may or may not have happened
}
pub enum ChangeRejection { Conflict { matched: u64 }, Database(DatabaseError) }
```

Commands:

```rust
OpenBrowse     { request: RequestId, browse: BrowseId, connection: ConnectionId, table: TableName },
BrowseMore     { request: RequestId, browse: BrowseId },
CloseBrowse    { browse: BrowseId },                    // frees the buffer; no reply needed
PreviewChanges { request: RequestId, browse: BrowseId, changes: ChangeSet },
ApplyChanges   { request: RequestId, browse: BrowseId, changes: ChangeSet },
```

Events (each the terminal event of its request, or `RequestFailed`):

```rust
BrowseOpened   { request: RequestId, browse: BrowseId, info: BrowseInfo, rows: LoadedRows },
BrowseRows     { request: RequestId, browse: BrowseId, rows: LoadedRows },   // BrowseMore
ChangesPreview { request: RequestId, browse: BrowseId, sql: String },
ChangesApplied { request: RequestId, browse: BrowseId, outcome: ApplyOutcome },
BrowseClosed   { browse: BrowseId },                    // DeleteConnection closed it
BrowseStale    { browse: BrowseId },                    // 13.1: only a new OpenBrowse helps
```

`ErrorKind` and `CoreError` gain `UnknownBrowse`, `BrowseBusy`,
`StaleBrowse` and `InvalidChange`. A conflict or a database error during apply is **not** a
`RequestFailed`: the request did what it was asked (try, and roll back
when unsafe), and `ChangesApplied` carries the change index the UI needs.
`RequestFailed` is for everything before the transaction starts: unknown
browse, busy, invalid change set, connection not open, connect or
describe errors. `OpenBrowse` reusing a live `BrowseId` replaces it
(Refresh); `CloseBrowse` for an unknown id is a no-op. Derives follow
11.1 (`Debug`, `Clone`, `PartialEq` on events and DTOs).

**Why.** Same id discipline as 11.1 (UI-allocated, no round trip), and one
terminal event per request keeps spinners honest. Reusing `ResultId` and
`FetchRows` avoids a second paging path. Serves Maintainability.

**Trade-off.** Seventeen new types in the contract. All are plain data.

### 13.8 Core responsibilities

- **Dispatcher** keeps `browses: HashMap<BrowseId, BrowseEntry>` with the
  connection, `TableName`, the described table, the `ResultId`, the paging
  cursor (last key values, or an offset), the SQLite hidden `rowid` per
  loaded row, and a busy flag. Each request is a spawned task holding an
  `Arc<dyn Driver>` (11.2); its completion clears the busy flag. Disconnect
  waits for running applies like it waits for exports.
- **Driver trait** gains, per driver:
  - `describe_table(&TableRef) -> TableShape` (13.2, 13.3 column facts);
  - `fetch_browse_page(&TableShape, &PageCursor, limit) -> Vec<BrowseRow>`;
  - `apply_edits(&EditPlan) -> ApplyReport` (13.6 steps 2 to 4; the only
    method that writes);
  - an `EditDialect` (pure, no I/O): placeholders, the assigned / key /
    value match forms of 13.3, the default-values insert, and literal
    rendering for preview.
- **Pure modules in `core`** (no driver, no I/O, unit-tested): change-set
  validation, ordering, and the generic statement builder that turns a
  `ChangeSet` plus the loaded rows into an `EditPlan` (statements, binds,
  expected count 1) through an `EditDialect`. One builder, three dialects:
  composition rather than three copies of `UPDATE` assembly.
- **Never `UserSql`.** Every browse and edit statement is DBased's own SQL
  (1.2 rule 1). Fixed statements (`BEGIN`, `SET LOCAL …`) are
  `&'static str`; statements with identifiers are assembled with sqlx's
  `QueryBuilder` (`push` for fixed text and quoted identifiers,
  `push_bind` for every value), which wraps its own text for sqlx
  (checked in sqlx-core 0.9.0). DBased code therefore still applies
  `AssertSqlSafe` only to `UserSql`, and no value is ever interpolated.

### 13.9 UI responsibilities

- **Explorer:** the open gesture and palette command of 13.1; a key icon on
  key columns in the column list is Later.
- **Browse panel** (center dock): toolbar with Refresh, Add Row, Delete
  Row, Set NULL, Preview, Apply, Discard; a banner when read-only, naming
  the reason, and for tier 2 the **Edit using all columns as key…** action
  (a confirmation that states it may match several rows and that such
  edits are rolled back); key column headers marked; the pending-change
  count; conflict and error markers on the affected row and cell.
- **Grid:** the same virtualized `Table` and window cache as results
  (6.3), with new rows pinned on top and the staged overlay applied at
  render time (still O(1) per cell: one map lookup). The cell editor is our
  element, rendered by `render_td` for the active cell. Whether the pinned
  Table offers cell-level focus is verified in step 5; if not, the panel
  tracks the active cell itself.
- **Keyboard:** `Enter` / `F2` or typing starts an edit, `Escape` cancels
  it, `Enter` / `Tab` commits it to the staging; Apply is `Ctrl+S` in the
  browse context; every action is in the registry and the palette (9.4).
- **State** (`ui::state`): `BrowseState` per tab with the info, loaded-row
  count and staging of 13.4, pure and tested without GPUI; it produces the
  `ChangeSet` in canonical order.

### 13.10 FakeCore and tests

- **FakeCore** browses its catalog with fixed shapes: `public.users`
  (primary key `id`), `public.orders` (unique index, no primary key),
  `sales.invoices` (no identity, tier 2), `public.active_users` (view,
  read-only). Rows are computed from the row index as for `select <n>`;
  applied changes go to an overlay (edited cells, deleted indexes,
  appended inserts) that the reload reads, so the UI sees its edits
  persist. Scripted text values drive outcomes: a cell set to `conflict`
  rejects with `Conflict { matched: 0 }`, `duplicate` with `matched: 2`,
  `fail` with a `DatabaseError`, and `lost` ends with an unknown outcome. Preview returns a deterministic text.
  *(2026-12.)* Two choices made while building it: `public.sleep`, a table
  the explorer does not list, keeps its `BrowseMore` in flight until the
  browse or the connection is closed, so `BrowseBusy` can be exercised
  without timers; and the reload after an apply loads the larger of the
  previously loaded row count and one portion (200).
- **Contract test** (11.4) gains browse scenarios: open, more, preview,
  apply success, apply conflict, busy, invalid change set. *(2026-12.)*
  Done for Postgres in `crates/core/tests/contract.rs` (feature
  `integration`): the same script of open, more to the end, reopen,
  preview, apply, insert, every invalid change set, opening a keyless table
  and a view, a missing table and a closed browse runs against FakeCore and
  the real Core and the event shapes must agree. Conflicts and `BrowseBusy`
  need a second writer or a held lock, which the fake scripts differently,
  so the per-driver integration tests cover them instead. FakeCore and the
  Core agree that an update with no cells, or a column named twice in one
  change, is `InvalidChange`.
- **Snapshots are plain assertions.** The workspace has no `insta`, so the
  builder tests (`crates/core/src/browse/tests.rs`) compare literal SQL
  strings; the per-driver integration tests also run the preview text
  against a real server.

### 13.11 Implementation plan

Postgres and MySQL first. SQLite parts land with or after 12.13 step 3
(its driver); each step below says which. One pull request per step.

1. **Contract and FakeCore.** *Done (2026-12); the real Core answers the
   browse commands as not implemented until step 2.* The 13.7 types, commands, events and error
   kinds; FakeCore browse and apply. *Tests:* table-driven FakeCore
   sequences (one terminal event each; `BrowseBusy` while a `BrowseMore`
   is in flight; invalid change sets rejected; conflict and duplicate
   scripts; reload reflects applied edits); `Debug` and derives compile.
2. **Describe and browse (Postgres, MySQL).** *Done (2026-12), SQLite
   included.* `describe_table`,
   `fetch_browse_page`, the dispatcher's browse entries, `OpenBrowse`,
   `BrowseMore`, `CloseBrowse`, caps. *Tests (integration):* identity choice
   for primary key, composite key, unique index with and without nullable
   columns, partial and expression indexes ignored; keyset over a composite
   key returns every row once in order across portions; keyless table pages
   with `OFFSET`; view is read-only; generated and identity-always columns
   flagged; **browse values equal ad-hoc values over the 2.5 type matrix**;
   `BIGINT` keys above 2^53 page correctly on MySQL.
3. **Builder and preview.** *Done (2026-12), all three dialects.* Validation, ordering, the generic builder, the
   Postgres and MySQL `EditDialect`s, `PreviewChanges`. *Tests (unit,
   `insta` snapshots):* update, insert, default-values insert and delete
   per dialect, quoting of odd identifiers, literal escaping (quotes,
   backslashes, line breaks), the all-columns form, execution order, every
   `InvalidChange` case.
4. **Apply (Postgres, MySQL).** *Done (2026-12), SQLite included.* `apply_edits`, `ApplyChanges`, reload.
   *Tests (integration):* update, insert and delete round trip; a row
   deleted by another connection gives `Conflict { matched: 0 }` and leaves
   the other changes unapplied; an edited column changed by another
   connection gives a conflict; all-columns key on two identical rows
   gives `matched: 2` and rolls back; a constraint violation reports its
   change; a row locked by another transaction fails after the lock
   timeout with the hint; MySQL strict mode rejects an out-of-range value
   instead of clipping it, and the apply connection is not returned to
   the pool; setting a value to itself counts 1 on MySQL; a too-long
   `varchar(10)` value fails on Postgres; type matrix: editing each
   editable type to its own text leaves the stored value unchanged.
5. **UI, read-only browse.** *Done (2026-12).* Explorer entry, browse panel, grid, load more,
   read-only banners, Refresh, against FakeCore. Can start after step 1.
   *Tests (`#[gpui::test]`):* double-click on a table opens one browse tab,
   a second double-click focuses it; scrolling to the end sends one
   `BrowseMore`; the view shows its read-only reason.
6. **UI, editing.** *Done (2026-12); choices in the note after 13.11.* Cell editor, Set NULL, Default, add and delete rows,
   staging and collapsing, preview dialog, apply, conflict and error
   markers, the all-columns opt-in, the close guard. *Tests:* pure
   `BrowseState` tests for every collapsing rule and the canonical change
   set; `#[gpui::test]`: typing in a cell and pressing `Enter` stages it,
   `Escape` does not; `Ctrl+S` sends `ApplyChanges`; a `conflict` result
   marks the row and keeps the staging; closing with pending changes asks.
7. **SQLite** (after 12.13 step 3). *Done (2026-12) with steps 2 to 4.*
   `describe_table` with the `rowid` rule,
   paging, its `EditDialect` and `apply_edits` with `BEGIN IMMEDIATE`.
   *Tests (no Docker):* `rowid` identity on a table without a key, shadowed
   `rowid` names fall to tier 2; `WITHOUT ROWID` uses its key; a row whose
   rowid was reused after `VACUUM` is rejected by the full-row match; the
   numeric binding rule in a column without affinity and in a `STRICT`
   table; a `BLOB` cell is read-only; a read-only connection gives a
   read-only browse; `SQLITE_BUSY` from `BEGIN IMMEDIATE` while another
   connection writes.

*(2026-12, step 6.)* Choices made while building the editing UI, where 13.4 and
13.9 left room:

- **Starting an edit** (Enter, F2, double click, or typing on a selected cell)
  fetches the row with a one-row `FetchRows`, unless the row already has staged
  edits (their loaded values are kept). Typing starts the edit seeded with what was
  typed; the fetched answer opens the field. A new row's cells need no fetch.
- **The field** is a multi-line text field; `Enter` commits, `Shift+Enter` inserts a
  line break, `Escape` cancels, and leaving the field (click elsewhere, Apply)
  commits. `Tab` is not bound to commit: it keeps its meaning inside the field. A
  field that was opened and left untouched changes nothing, so opening a `NULL`
  cell and pressing `Enter` does not turn it into an empty string.
- **Collapsing** compares the new text with the loaded value as text (booleans as
  `true` / `false`), so a staged cell put back to its loaded text is unstaged.
- **Binary cells** (SQLite `BLOB`) refuse an edit with a notice; binary and generated
  columns refuse it from the column flags. `Set NULL` on a `NOT NULL` column is
  refused in the UI with a notice; `Default` outside a new row likewise.
- **Marks:** a rejected change marks its row (cell borders) and its message is the
  status line; the contract carries no column for a database error, so the whole
  row is marked, not a cell. Editing or reverting the row clears its mark; a new
  apply clears all marks first.
- **Row selection** for Delete, Revert and Set NULL is the grid's selected cell
  (cell selection is on, the row header is off). Deleting a deleted row does nothing;
  Revert row undoes it.
- **New rows** are numbered by creation order and pinned on top; a new row's
  grid index shifts every loaded row's, which the grid maps with the new-row count.
- **Close guard:** Ctrl+W and the palette ask "Discard and close"; the tab's own
  close button is hidden while changes are staged, because the dock offers no hook to
  intercept it. Refresh asks "Discard and reload". The Apply / Discard / Cancel
  choice of 13.4 is reduced to a discard confirmation; Apply stays one keystroke
  away. Quitting the app is not guarded yet.
- **Apply** (Ctrl+S, the Apply button, or the preview dialog's Apply) commits an open
  field first, asks for no confirmation, and every edit, add, delete and discard is
  refused while any request of the browse is in flight.
- **Discard all** asks nothing.
- **Preview** opens a dialog with the SQL, a Copy button, Apply and Close.
- **After a commit** the grid drops its window cache and refetches the visible
  range; the status line reports the counts. A reload that failed is shown in the
  status line and the tab offers Refresh.

---

## Part 14 — Global search: one box for commands and objects *(new 2026-12)*

Turns "Command Palette" and "Search" of Part A into one mechanism: a box
opened with `Ctrl+K` or `Ctrl+P` that finds commands, open tabs, connections,
schemas, tables, views and routines. It replaces the command palette dialog
and serves UX First (keyboard-first, no tree to expand), Performance First
and No Magic. Not in the first version: columns (OPEN-18), names of
disconnected connections (OPEN-19), search inside data, query history,
recents kept across restarts.

### 14.1 The box

**Decision.** One dialog, one list, one prefix.

| Key | Opens |
|---|---|
| `Ctrl+K`, `Ctrl+P` | The box, empty: everything is searched |
| `Ctrl+Shift+P` | The same box with `>` typed: commands only |

- **`>` is the only prefix.** Deleting it turns the box into the full search;
  typing it first turns it into the command list. `Ctrl+Shift+P` therefore
  keeps its meaning. With `>`, unavailable commands are listed disabled, as
  today; without it they are left out.
- **One flat ranked list** once something is typed, not one group per kind, so
  the best match is always the first row and `Enter` is predictable. Each row
  shows the kind's icon (the explorer's), the name with the matched letters
  highlighted, and a muted detail on the right: `schema · connection` for
  objects, the connection for schemas and tabs, the endpoint and
  "not connected" for connections, the shortcut for commands. The icon has a
  tooltip naming the kind.
- **Empty box:** groups **Recent** (up to 5), **Open tabs** (up to 10),
  **Connections** (up to 10), then **Commands** (all available ones, in registry
  order), so the box also teaches what exists. Recent holds the last objects
  opened in a browse tab or picked in the box, in memory, for this session; an
  object whose connection is not connected is not listed.
- **At most 50 rows** are shown for a query. The footer says "50 of 3,250" when
  there are more.
- `Esc` clears the text, then closes (the `Command` component's behavior); a
  `>` with nothing after it closes at once, since the user did not type it.
  Closing returns the focus to where it was.
- A visible entry at the right end of the title bar, before the window buttons, or of
  the menu row under a system title bar (icon, "Search", `Ctrl+K`)
  opens the box, and the View menu lists it.

*Keys, checked in the pinned sources (gpui-base and gpui-component 0.9.1,
gpui-pre 0.3.12).* Neither crate binds `Ctrl+K`, `Ctrl+P` or their Cmd forms,
in inputs, editor, lists or dialogs, so nothing upstream is lost. All three
shortcuts use the registry's `ANYWHERE_IN_WORKSPACE` contexts, so they work in
the editor and the grid, and not while another dialog is open. The one
conflict is ours: 9.4 planned the chord `Ctrl+K Ctrl+D` (skip occurrence).
GPUI holds a key that both is a binding and starts a chord for 1 second
(`PENDING_INPUT_TIMEOUT`) when the chord was bound last, and never reaches
the chord when it was bound first. **`Ctrl+K` therefore never starts a chord in
the default preset**, and skip occurrence gets a single-stroke default when it
is built (OPEN-17).

*Registry.* `Shortcut` gains `alternates: &'static [&'static str]`, bound like
`keys` but never shown; `ActionId::Search` ("Search everything") has `Ctrl+K`,
the keystroke the entry and the menu show, with the alternate `Ctrl+P`. `ActionId::CommandPalette` stays. Neither is
listed in the box. The uniqueness test covers alternates.

**Why.** VS Code users expect exactly this split, and one box means one thing to
learn. A second prefix per kind (`#`, `@`) would be syntax to memorize for what
ranking and icons already do.

**Trade-off.** A command and a table can compete for a word such as "run"; the
table wins a tie (14.4), and `Ctrl+Shift+P` is the unambiguous way to a command.

### 14.2 What is searched

| Kind | Source | Searched text |
|---|---|---|
| Command | action registry | title |
| Editor tab | UI state | tab title |
| Browse tab | UI state | table name, `schema.table` |
| Connection | UI state, connected or not | connection name; its environment and folder are shown, not searched (16.2, 17.2) |
| Schema | name index | schema name |
| Table, view (materialized too) | name index | name, `schema.name` |
| Function, procedure | name index | name, `schema.name`; overloads are one row |

- **All connected connections** are searched together, not only the active
  one; the active tab's connection wins ties. A table that has an open browse
  tab is listed once, as the tab.
- **A disconnected connection appears only as itself**, marked "not connected";
  its objects are not searched, and the footer says so ("2 connections are not
  connected"). Typing never connects anything (No Magic).
- **System schemas are left out**, by the same rule as the explorer (4.1).
- **No columns in the first version.** In the test catalogs (14.3) they
  multiply the entries by about ten: 505,000 columns against 55,000 objects on
  Postgres, 800 ms and 16 MB of names instead of 60 ms and 1.5 MB. They also
  bury the answer: `id` matches every table. A column search is worth having as
  its own scoped query later (OPEN-18).

### 14.3 Where the names come from: a name index per connection

**Decision.** The UI keeps a compact **name index** per connected connection,
loaded whole by one Core request the first time the box needs it. Typing never
touches the database.

- **Load on demand.** Opening the box sends `LoadObjectNames` for every
  connected connection with no index, or a stale one, and no load in flight.
  Connecting still loads nothing but schemas (4.1). A connection that becomes
  connected while the box is open is loaded then.
- **At most one load per connection is in flight**, so at most one of the
  pool's connections (2.2) is busy with it, for one short burst.
- **The SQL editor loads it too** *(Part 15)*: an active editor tab on a
  connected connection loads a missing index, and an edit there reloads a stale one
  (15.3). Same index, same single load in flight.
- **Invalidation.** `MetadataInvalidated` (4.2) and the manual "Refresh
  metadata" mark the index stale. A stale index stays searchable and is
  reloaded when the box is next opened, or at once if it is open: a migration
  of 200 statements costs one reload, not 200. If the mark arrives during a
  load, the answer is used but stays stale, and is loaded again by the same rule.
- **Disconnecting drops the index**, like the explorer's metadata. A late answer
  is ignored by its `RequestId`.
- **Cap: 100,000 objects per connection** (tables, views and routines). Past it
  the event says `truncated` and the footer says "Only the first 100,000 names
  of `<connection>` are searched".

*Compared with a catalog query per keystroke* (debounced, cancelled,
`LIMIT 50`), measured on 50,000 tables, 5,000 views and 5,000 functions in 20
schemas (one schema in SQLite). Local Postgres 17 and MySQL 8.4 in throwaway
containers on tmpfs; SQLite file, timed with 3.40.1. Times include fetching:

| | Index load, tables and views | Index load, routines | One keystroke query | All columns |
|---|---|---|---|---|
| Postgres 17 | 60 ms (180 ms with `ORDER BY`, which spilled to disk) | 21-27 ms | 37-47 ms | 800-840 ms |
| MySQL 8.4 | 180-230 ms | 10-20 ms | 20-40 ms | 1.0-1.1 s (3 columns per table) |
| SQLite, schema already read | 50-70 ms | none | 12-15 ms | not measured |
| SQLite, first statement of a connection | 3.2-5.8 s | none | 3.4-4.7 s | not measured |

| Concern | Query per keystroke | Name index (chosen) |
|---|---|---|
| Slow link | A round trip per pause in typing | One transfer, then none: about 2.6 MB for 55,000 names, 2 s at 10 Mbit/s (computed) |
| Pool | A pool connection per search per connection, plus a side connection to cancel each stale one (3.2) | One pool connection, once |
| Several connections | N queries per pause, answers arrive one by one and reorder the list | One local search |
| Ranking and fuzzy | Only what `LIKE` can say; three dialects | One matcher (14.4) |
| Huge catalogs | Scales with the server | Capped at 100,000, and says so |
| Freshness | Always current | As fresh as the explorer (4.2) |
| Core rules | Every keystroke needs a cancel; a sqlx future must not be dropped (1.2) | Nothing to cancel |

**Why.** A keystroke query is affordable for the server, but it pays latency,
pool use and cancellation on every pause to get worse ranking. The index pays
once, is about 1.5 MB of names, and fits the existing rule that the UI holds
metadata and the Core caches none (4.2).

**Trade-off.** The first search on a large database waits for the load, with
commands, tabs and connections usable meanwhile. Objects created by another tool
are missing until a refresh, the same limit as the explorer.

**Queries.** Static SQL on the pool, no `ORDER BY` (the box ranks). `LIMIT` is the
cap plus one, which tells whether there were more. Schemas come from the existing
`list_schemas`, so empty schemas are found too.

Postgres, relations then routines:

```sql
SELECT n.nspname, c.relname, c.relkind IN ('v', 'm')
FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
WHERE c.relkind IN ('r', 'p', 'v', 'm')
  AND n.nspname <> 'information_schema' AND n.nspname NOT LIKE 'pg\_%'
LIMIT $1;

SELECT DISTINCT n.nspname, p.proname, p.prokind = 'p'
FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace
WHERE n.nspname <> 'information_schema' AND n.nspname NOT LIKE 'pg\_%'
  AND NOT EXISTS (SELECT 1 FROM pg_depend d
                  WHERE d.classid = 'pg_proc'::regclass AND d.objid = p.oid
                    AND d.deptype IN ('e', 'i'))
LIMIT $1;
```

MySQL (casts as in the driver's other catalog queries):

```sql
SELECT CAST(TABLE_SCHEMA AS CHAR), CAST(TABLE_NAME AS CHAR), TABLE_TYPE = 'VIEW'
FROM information_schema.TABLES
WHERE TABLE_SCHEMA NOT IN ('information_schema', 'mysql', 'performance_schema', 'sys')
  AND TABLE_TYPE IN ('BASE TABLE', 'VIEW')
LIMIT ?;

SELECT CAST(ROUTINE_SCHEMA AS CHAR), CAST(ROUTINE_NAME AS CHAR), ROUTINE_TYPE = 'PROCEDURE'
FROM information_schema.ROUTINES
WHERE ROUTINE_SCHEMA NOT IN ('information_schema', 'mysql', 'performance_schema', 'sys')
  AND ROUTINE_TYPE IN ('FUNCTION', 'PROCEDURE')
LIMIT ?;
```

SQLite (no routines):

```sql
SELECT name, type = 'view',
       CASE WHEN type = 'table' AND rootpage = 0 THEN sql END   -- set for a virtual table
FROM main.sqlite_schema
WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite!_%' ESCAPE '!';
```

- **SQLite does not use `pragma_table_list`**, here, in the explorer (12.10) or in
  `describe_table` (13.2). That one reads the kind from `sqlite_schema` and `WITHOUT ROWID` from
  the primary-key index, the only index whose `index_xinfo` has no rowid column (`cid = -1`).
  On its first use in a connection that pragma resolves every view and restarts
  its scan of all tables after each one, so it is quadratic: 20 to 24 s for this
  catalog, against 3.2 to 3.8 s for `sqlite_schema` in the same run. The bundled
  3.51.3 still has that code. `sqlite_schema` does not mark shadow tables, so the
  driver reads the module of each virtual table and drops the table `V_suffix`
  for the suffixes that module owns (FTS3/4, FTS5, R-Tree). The names are read
  without `LIMIT`, since shadow tables are dropped after the query and SQLite
  already holds the whole schema in memory.
- The seconds of a first SQLite statement are SQLite reading the whole schema;
  any statement pays them once per connection.
- **Permissions, verified.** Postgres' `pg_class` lists every object whatever the
  role may read (a role without grants saw all 50,000 tables;
  `information_schema.tables` showed it none), so the box can list a table that
  then fails to open, exactly as the explorer does; the browse tab shows the
  server's error. MySQL filters by privilege itself: a user granted one schema saw
  only that schema's objects.

### 14.4 Matching and ranking

**Decision.** One pure matcher in `ui` (`state/matcher.rs`) for every kind. It
replaces `state/fuzzy.rs`, whose tests it must keep passing.

*Normalizing.* Query and names are lowercased (Unicode, no accent folding); case
never matters. White space in the query is dropped, so `order item` finds
`order_item`. Underscores are ordinary characters that can be typed or skipped.

*Tiers*, best first. A word start is the first character, or one after a
character that is neither a letter nor a digit:

| Tier | Meaning | Example |
|---|---|---|
| Exact | the whole name | `orders` → `orders` |
| Prefix | the name starts with it | `ord` → `orders` |
| WordStart | contained, at a word start | `item` → `order_item` |
| WordRuns | in order, every run starting at a word start | `oi`, `ordit` → `order_item` |
| Inside | contained anywhere else | `oi` → `invoice` |
| Scattered | in order, anywhere | `odtm` → `order_item` |

Runs are found greedily: continue the current run if the next character matches,
else jump to the next word start with that character, else to its next
occurrence. No backtracking.

*Order.* By tier; then recent objects first; then kind (tab, table or view,
connection or schema, routine, command); then position (WordStart, Inside) or
number of runs (WordRuns, Scattered); then shorter name; then name; then the
active connection first; then connection and schema name. The order is total, so
the same text always gives the same list.

*`schema.table`.* When the query has a dot, the part before the first dot must
match the schema (any tier) and the part after it the object name; the tier is
the name's. `sales.` lists the objects of the matching schemas. Tabs that are not
browse tabs, connections, schemas and commands are matched against the whole
text, dot included.

*Highlight.* The matched ranges are computed only for the rows shown, on the
original name, and drawn with `StyledText::with_highlights`.

*Index layout.* Per connection: the names as received, one lowercased text buffer
with a byte range and a schema number per entry, and the lowercased schema names.
A schema is matched once per query, not once per table. The index is built on
GPUI's background executor when the event arrives and then swapped in.

**Performance budget: p50 under 5 ms and p99 under 16 ms for 50,000 names on the
UI thread, release build.** The search therefore runs synchronously on each
change, with no debounce and no stale answers. A prototype of this algorithm,
keeping the best 50 with `select_nth_unstable`, on a desktop CPU that was busy with other
work (single p99 peaks reached 16 ms, so the budget test needs a quiet machine):

| | 50,000 names | 200,000 names |
|---|---|---|
| This matcher, p50 by query | 2.2-4.8 ms | 6-14 ms |
| Today's `fuzzy.rs` | 45-111 ms | not measured |
| Building the index (background) | 18 ms | 64-74 ms |

*Measured on the implementation* (50,000 names, 16 threads, machine not fully
idle): p50 0.9-4.7 ms and p99 under 8 ms for eleven of the benchmark's twelve
queries; `tsy`, scattered over most names, is over the p50 budget at 7.3 ms
(p99 7.6 ms). On an idle machine with the current release profile *(2026-12-26)*
it takes 5.3 ms (p99 5.5) and the other eleven 0.7 to 3.8 ms; left as it is.

*@TODO:* move the search to the background executor, dropping answers for old
text, if real use passes 200,000 names over all connections.

**Why.** Tiers are explainable ("starts with" beats "contains"), unlike a single
score, and cheap: most names fail on the first scan.

**Trade-off.** Greedy runs can miss the best alignment of an odd abbreviation; it
still matches, one tier lower. No typo tolerance.

### 14.5 What Enter does

| Row | `Enter` | `Ctrl+Enter` (Cmd on macOS) |
|---|---|---|
| Command | run it, as today | none |
| Tab | focus it | none |
| Table, view | open its browse tab, or focus the open one (13.1) | insert the name |
| Schema | reveal in the explorer, expanded | insert the name |
| Function, procedure | reveal in the explorer (the first overload) | insert the name |
| Connection, connected | reveal in the explorer, expanded | none |
| Connection, not connected | connect (password prompt as usual) and reveal | none |

- The box closes first, then the action runs, so an action that moves the focus or
  opens a dialog wins (the palette's rule today).
- **Insert the name** replaces the selection of the active editor with the
  qualified name (`EditorState::replace`, one undo step) and focuses the editor. It is
  offered, with a hint in the footer, only when an editor tab **of the same
  connection** is active: a name from another database would be a silent mistake.
- **Quoting.** `dbased_sql::quote_if_needed(name, dialect)`, new and pure: a name is
  written bare when it is `[a-z_][a-z0-9_]*` (upper case too on MySQL and SQLite) and
  not a reserved word, else quoted with doubled quotes (`"` or a backtick on MySQL).
  Reserved words are one list for all dialects, since extra quotes are harmless:
  Postgres' `pg_get_keywords()` with `catcode` `R` or `T` (101), MySQL's
  `information_schema.KEYWORDS` with `RESERVED = 1` (259), and SQLite's documented
  keywords. Names are written `schema.name`; SQLite's `main` is left out.
- **Reveal** is new in `ExplorerModel`: `reveal(target)` expands the ancestors,
  sending the usual `LoadChildren` for what is not loaded, and remembers the target;
  each `ChildrenLoaded` continues it, and once the row exists it is selected,
  scrolled to and focused. A click or key in the tree, another reveal, or a failed
  load ends it. A target missing from the loaded list ends it with the notice
  "`name` no longer exists" and marks the index stale.
- `Ctrl+Enter` is bound in the context `SearchBox > Input`, deeper than the input's
  own secondary Enter.

### 14.6 Contract additions (`commands`)

```rust
pub enum ObjectKind { Table, View, Function, Procedure }
pub struct ObjectName { pub kind: ObjectKind, pub name: String }
pub struct SchemaObjects { pub schema: String, pub objects: Vec<ObjectName> }   // may be empty
pub struct ObjectNames {
    pub schemas: Vec<SchemaObjects>,
    pub truncated: bool,                     // the cap was reached; which names are missing is unspecified
    pub routines_error: Option<ErrorInfo>,   // tables and views are complete, routines are missing
}                                            // 15.6 adds `search_path`

// Command
LoadObjectNames { request: RequestId, connection: ConnectionId },
// Event: the terminal event of LoadObjectNames when it did not fail
ObjectNamesLoaded { request: RequestId, connection: ConnectionId, names: ObjectNames },
```

- **One terminal event** (11.1): `ObjectNamesLoaded` or `RequestFailed`. No progress
  events: one message moves the vector without copying it.
- **No search command and no cancel command.** Searches are local, so none can be
  stale. A load is a short metadata query, never cancelled (11.2), and stays useful
  after the box closes.
- **Core.** The dispatcher spawns it like `LoadChildren`, through a new
  `Driver::object_names(limit) -> Result<ObjectNames, CoreError>`: schemas, relations,
  routines, one after another, so one pool connection at a time. Routines get what is
  left of the cap, and are skipped when nothing is. A failure of the first two fails the
  request; a failure of the routines alone goes to `routines_error`. The limit is a
  constant of `commands`, `OBJECT_NAME_LIMIT = 100_000` (the fake and the UI's
  footer need it too), passed in so tests can lower it.
- **State rules.** An unknown connection fails with `UnknownConnection`; one that is not
  connected fails with `Connection`. It does not wait for a connect in progress, unlike
  `LoadChildren`: the UI sends it only for connected connections.
- **FakeCore** builds the answer from its catalog and overlay (the same source as
  `LoadChildren`, so `create table x` then a reload finds `x`), with overloads
  collapsed. Two constructors for tests: `with_generated_tables(count)` adds a schema
  `generated` to each server connection, visible to `LoadChildren` too, and sets
  `truncated` past the cap; `with_failing_object_names(connection)` answers
  `RequestFailed`.

### 14.7 Loading, partial and failed states

The list always shows what is known. The footer has one status line, the first that
applies:

| State | List | Status line |
|---|---|---|
| First load running | commands, tabs, connections, loaded indexes | "Loading names of `prod`…" and the input's spinner |
| Load failed, no index | the same | "Names of `prod` could not be loaded: message" |
| Reload failed | the old names | "Names of `prod` may be outdated: message" |
| `routines_error` | all but its routines | "Functions of `prod` could not be loaded: message" |
| Truncated | what is indexed | "Only the first 100,000 names of `prod` are searched" |
| Some connections not connected | as above | "2 connections are not connected" |
| No connections saved | commands, "New connection" first | none |
| Nothing matches | "No matches" and the text searched | as above |

- A failed load is retried when the box is next opened, not in a loop.
- **Connection lost.** The names stay until the connection is reported disconnected;
  `Enter` opens the browse tab, which shows its own error (13.1). When the event
  arrives while the box is open, the rows of that connection disappear.
- **Late rows never steal Enter.** `Command` keeps its highlight by position, not by
  item. When the list changes without a change of text, the box selects the previously
  highlighted item again by identity if the user had moved the highlight; otherwise the
  first row stays highlighted.
- `Command` lays out every row whenever its rows change, not only the visible ones. The
  50-row cap is what keeps that cheap, so it is not to be raised without measuring.

### 14.8 Implementation plan

One pull request per step. After step 1, C and U can run in parallel; the UI works
against FakeCore. File names are those of today; follow any later move.

1. **Contract and FakeCore.** 14.6 types, command, event and fake; the real Core answers
   `NotImplemented` until C1. *Tests:* one terminal event per request; the overlay is
   reflected; overloads collapsed; not connected and unknown connections fail; both
   constructors.
2. **C1, Core.** `Driver::object_names` for the three drivers and the dispatcher handler.
   *Tests:* unit, with the scripted driver: `routines_error`, relations failing, the cap.
   SQLite (no Docker): tables, views, a virtual table without its shadow tables, a
   broken view does not fail the load, truncation with a limit of 2. Integration,
   Postgres and MySQL: names in two schemas, an empty schema, a materialized view and a
   partitioned table (Postgres), overloads as one entry, extension functions absent,
   system schemas absent, MySQL privileges filter. The contract test compares shapes with
   FakeCore.
3. **C2, `dbased-sql`.** `quote_if_needed` and the reserved words. *Tests:* `user` and
   `order` are quoted, `users` is not, mixed case per dialect, embedded quotes, a leading
   digit, an empty name.
4. **U1, matcher and index** (pure). *Tests:* the tier table above; today's `fuzzy.rs`
   tests; `schema.table`, `sales.`; total order; non-ASCII names and highlight ranges;
   an ignored benchmark test with 50,000 names that asserts the budget in release.
5. **U2, the box** (after U1). `search_box.rs` replaces `command_palette.rs`; registry
   alternates, the three shortcuts, the empty state, index life cycle, status line,
   `Enter` for commands, tabs, tables, views and disconnected connections. *Tests
   (`#[gpui::test]`, real keymap):* the acceptance list below.
6. **U3, reveal and insert** (after U2; insert needs C2). `ExplorerModel::reveal`,
   `Ctrl+Enter`. *Tests:* reveal through unloaded levels, reveal of a routine, a click
   ends a pending reveal, a missing target; insert with quoting, not offered for another
   connection.

**Acceptance tests** (FakeCore, U2 unless marked):

- `Ctrl+K` and `Ctrl+P` open the same empty box from the editor, the grid and the
  explorer, at once (no chord delay); `Ctrl+Shift+P` opens it with `>` and lists every
  command, and all existing palette tests pass.
- Connect, open the box, type `ord`, `Enter`: the browse tab of `public.orders` opens
  without the explorer ever being expanded. Doing it again focuses the same tab.
- `sales.inv` finds `invoices`, and `public.inv` does not.
- With two connected connections, `users` is found in both, the active one first.
- Opening the box twice sends one `LoadObjectNames` per connection; after
  `create table audit` the next opening sends one more and finds it; typing sends none.
- A disconnected connection is found by name, `Enter` connects it, and its tables are
  found on the next opening; a missing saved password shows the prompt.
- A failed load shows the status line, commands still run, and reopening retries.
- Disconnecting while the box is open removes its rows; a late answer is ignored.
- Rows arriving after the user moved the highlight do not change the highlighted item.
- Reveal (U3): `Enter` on `order_total` expands `public` and Functions and selects it.
- Manual: a real 50,000-table database, typing without a dropped frame.

---

## Part 15 — Autocomplete of tables and columns (MVP) *(new 2026-12)*

Offers table and column names while the user types SQL. Two hard requirements
from the product owner decide everything below: **it always appears when it
should**, and **typing never waits for the database**. Serves Performance
First, UX First and No Magic. It reuses Part 14's name index and matcher.
Not in the first version: keywords and functions (OPEN-21), temporary tables,
join conditions from foreign keys, `*` expansion, snippets, routine bodies.

The shape in one paragraph: each edit runs one synchronous, pure computation on
the UI thread: scanner → context → candidates from memory → ranked rows. The
popup is updated in the same update as the edit, before the next frame. The
database is only used beside it, to fill the memory the computation reads.

### 15.1 When it opens, and the keys

**Decision.** The popup opens by itself after an edit when **all** hold:

- the edit inserted one typed character at one cursor. Pasting, undo, redo and
  accepting do not open it. `InputEditsEvent` gives the length of the edit, and one
  edit per cursor when there are several; undo and redo are seen with
  `capture_action`. A composed input method commit is reported as a replacement of
  the whole text, so it only updates an open popup;
- the cursor is at the end of a word with at least one character, or right
  after a `.` that follows a name;
- the context (15.2) takes a table or a column;
- there is a row to show, or a reason why there is none (15.5).

Deleting updates an open popup, also when it goes back to the `.`, and never opens a
closed one.

**It never opens by itself** in strings, comments, dollar quotes, numbers and
parameters (`:name`); where a new name is being written (an alias, `AS x`, a CTE
name, `CREATE TABLE x`, a type after `::`); after a complete expression, where only a
keyword or an alias can follow (`where a = 1 an`); and when the word is a reserved
word that no candidate is named exactly.

| Key | Popup with rows | Popup with only a reason, or closed |
|---|---|---|
| `Ctrl+Space`, also `Ctrl+I` | nothing | opens it for the word at the cursor, even empty |
| `Tab` | accepts the highlighted row, or the first when none is | indents, as today |
| `Enter` | accepts **only a highlighted row** (below), else a line break | line break |
| `Up` / `Down` | move the highlight, stopping at the ends | move the cursor |
| `Esc` | closes, and nothing else | closes a reason; when closed, as today |
| Any other typed character | typed; the popup follows the word or closes | typed |
| `Ctrl+Enter`, `Alt+Up/Down`, other shortcuts | close it, then act; never accept | act |

*Enter never accepts by accident.* A row is highlighted without the user's help only
when at least one character is typed and the first row matches at a word start (tiers
Exact to WordRuns, 14.4). So nothing is highlighted right after a `.`, after
`Ctrl+Space` on an empty word, or when the best match is only Inside or Scattered;
`Down` highlights. When accepting would change nothing (the word is already what
would be inserted), `Enter` is a line break. Space, `,`, `(`, `;` and `=` never accept.

*Esc* also keeps the popup closed for that word: it opens again for the next word, after
a `.`, or on `Ctrl+Space`. While a query runs, `Esc` closes an open popup first and
cancels on the next press.

*Closing.* Moving the cursor out of the word, a selection, losing focus, a click, the word
scrolling out of view, switching tabs. The editor has no cursor event, so the panel
observes the editor entity and compares `cursor()` with the last one it saw.

*Undo.* Accepting is one undo step that gives back the typed text with the cursor after
it, and never merges with typing before or after it (15.7).

*Several cursors.* Not offered: accepting would drop the extra ones (upstream has no public
multi-cursor edit). It is the one deliberate silence; `Ctrl+Space` works and leaves one
cursor.

`Ctrl+Space` is the convention, but input methods (fcitx) and macOS often take it, hence the
alternate, which is VS Code's too. Neither is bound upstream in 0.9.1. `Ctrl+Space` is the
registry action "Suggest names"; the alternate is bound beside the popup's keys, so it moves
to `Shortcut.alternates` (14.1) when that exists.

**Why.** An automatic popup is only trusted if the keys keep their usual meaning whenever the
user did not ask for the list. One rule ("Enter takes what is highlighted") is explainable.

**Trade-off.** After `u.` the first column needs `Tab`, or `Down` then `Enter`.

### 15.2 The context: a tolerant finder in `dbased-sql`

**Decision.** A pure function reads the tokens of the current statement, before **and after**
the cursor (`select | from users` needs the part after), in one pass with a stack of
parentheses. No grammar, no error, no `sqlparser` (it returns nothing for half-typed SQL, 2.7).

```rust
pub fn completion_context(statement: &str, cursor: usize, dialect: Dialect) -> CompletionContext;

pub struct CompletionContext {
    pub place: Place,
    pub word: Span,                // what accepting replaces, quotes included; empty at the cursor
    pub typed: String,             // the word before the cursor, without its opening quote
    pub quoted: bool,              // the user opened a quote
    pub qualifier: Vec<Name>,      // `a.` or `a.b.`
    pub scopes: Vec<Scope>,        // innermost first
    pub ctes: Vec<Cte>,            // the `WITH` names visible at the cursor
    pub listed: Vec<Name>,         // columns a `TargetColumn` list already names
}
pub enum Place { Never(Silence), Table, Column, TargetColumn, NewName, Unknown }
pub enum Silence { String, Comment, Number, Parameter }
pub struct Cte { pub name: Name, pub outputs: Vec<Output> }
pub struct Scope { pub relations: Vec<Relation> }
pub struct Relation { pub alias: Option<Name>, pub source: Source }
pub enum Source { Table { schema: Option<Name>, name: Name }, Query(Vec<Output>) }  // CTE or subquery
pub enum Output { Column(Name), AllOf(Option<Name>), Relations(Vec<Relation>) }      // `*`, `u.*`, what they read
pub struct Name { pub text: String, pub quoted: bool }
```

| Cursor | Place | Offered |
|---|---|---|
| after `FROM`, `JOIN`, `INTO`, `UPDATE`, `DELETE FROM`, a comma in `FROM`; `ALTER` / `DROP` / `TRUNCATE TABLE` | `Table` | CTEs, tables and views, schemas |
| `SELECT` list, `WHERE`, `ON`, `HAVING`, `GROUP BY`, `ORDER BY`, `RETURNING`, function arguments, `CASE`, right of `SET x =` | `Column` | columns in scope, then aliases |
| `INSERT INTO t (`, `ON CONFLICT (`, left of `=` in `SET` | `TargetColumn` | columns of the target not listed yet |
| `JOIN b USING (` | `TargetColumn` | columns both sides have |
| after `x.` | as above | columns of `x` if it is an alias, table or CTE in scope; else the tables of schema `x` |
| `excluded.` in `ON CONFLICT` | `Column` | columns of the target |
| after a table, an alias or a whole expression; `AS` | `NewName` | nothing |
| a statement the finder does not know | `Unknown` | nothing unqualified; `x.` works |

`Ctrl+Space` in `NewName` and `Unknown` offers everything known (tables, and columns in scope):
the finder can be wrong, the user asked. In `Never` it says why there is nothing.

`Never` says what the cursor is inside of, so that 15.5 can name it without lexing again. The
CTEs are listed apart because `with x as (...) select x.` has no relation to hold `x`, and a
`Table` position offers them. In `TargetColumn`, one relation is the target and `listed` holds
what to leave out; several relations are the sides of `USING`, the joined one last. `excluded`
is added to the scope only when it is the qualifier, or every target column would be listed
twice.

*Which statement.* The one `split_statements` gives at the cursor; after a terminator, a new
empty one. Completion then cuts softer than execution does (2.7): a second `SELECT` at the same
level, with no set operator between, starts anew, so a half-typed `select |` above another query
does not take its tables. A wrong guess here costs a poor list, not a wrong run.

*Rules the finder must hold*, each one a required test. A prototype run on over 50 cases missed
the first, second and fifth:

- **A dot at the cursor ends the name.** In `select u.| from users u` the next word is the clause
  `from`, not a column called `from`. This is the most common state of all.
- **An unterminated quoted name ends at the cursor**, or `select "Na| from t` swallows its `from`.
- **The table being typed is not a relation yet**: `from us|` must not ask for `us`.
- `UNION`, `INTERSECT` and `EXCEPT` start a new branch: relations are not shared, CTEs are.
- A target is visible in its own column list, `SET`, `WHERE` and `RETURNING`, not in the
  `VALUES` or `SELECT` of an `INSERT`.
- A subquery sees the scopes around it (correlation), innermost first; a CTE is visible in later CTEs.

*Subqueries and CTEs* give the names in their select list: `a`, `t.a`, `expr AS a`, a CTE column
list `x(a, b)`, and `*` as the columns of what they read. An unnamed expression gives nothing.

**Deliberately not understood:** bodies of routines, triggers and `DO` blocks; columns of table
functions; `LATERAL` order; `NATURAL` merging; window names; output aliases in `ORDER BY`;
`MERGE` beyond its two tables; the client meaning of parameters. The fallback is always the
same: relations found anywhere in the statement stay usable through `x.`, unqualified text is
`Unknown`, and `Ctrl+Space` offers everything.

**Cost, measured** (release build, desktop CPU busy with other work): 0.13 ms for a statement of
2.8 KB; `split_statements` 0.16 ms for 16 KB, 2.9 ms for 256 KB, 11.6 ms for 1 MB, 58 ms for 5 MB.
So up to 256 KB the script is split on every edit. Above, the panel remembers where the current
statement starts and calls `statement_from(script, start, cursor, dialect)`, which
returns what `statement_at` answers over the whole split, reading only from `start` to that
statement's end; the start is found by one whole split on the UI thread, and again
when the cursor leaves the statement, or on every edit when the script uses MySQL's
`DELIMITER`.
*@TODO:* find the start on the background executor if scripts above 256 KB are common.

**Why.** The same lexer as execution, so what is completed is what runs; pure, so it is testable
as a table.

**Trade-off.** A heuristic we own. Its errors are bounded: a missing or extra row, never a wait or a
changed text.

### 15.3 Where the names come from

**Decision.** Table names: the name index (14.3), whole. Columns: **per table, loaded as soon as the
statement names it**, in batches, kept in the UI. Nothing is asked for by a keystroke as such.

*Tables.* The index is loaded when an editor tab is active and its connection is connected, not
at the first `FROM`: by then the 60 to 230 ms have passed. A stale index is reloaded at the next
edit in such a tab, at most one load in flight, so 200 migration statements still cost one. The box
and the editor share one index and one life cycle; whichever is built first builds it.
Connecting without an editor tab still loads only schemas (4.1).

*System schemas* are not in the index, yet `information_schema.tables` is everyday SQL. Their names
(`information_schema`, `pg_catalog`; on MySQL also `mysql`, `performance_schema`, `sys`) are offered
last among the schemas, and `x.` on one loads its tables once with the existing
`LoadChildren { Schema }`. MySQL's `list_views` must then also accept `SYSTEM VIEW`, the type of all
78 tables of its `information_schema`.

*Columns, compared.* Local servers in throwaway containers on tmpfs; server time, fetching included,
except MySQL (server time only). Postgres 17: 20,000 tables, 200,000 columns; MySQL 8.4: 10,000 and
100,000; SQLite 3.40.1 file: 20,000 and 200,000.

| | 1 table | 5 tables | 20 tables | 50 tables | All columns |
|---|---|---|---|---|---|
| Postgres | 0.4-1.8 ms | 0.7 ms | 1.0 ms | 1.7 ms | 280-310 ms |
| MySQL, `JSON_TABLE` join | 1.0-1.1 ms | 1.4 ms | 3.3 ms | 5.6 ms | 890 ms |
| MySQL, `(schema, name) IN (...)` | 0.6-1.0 ms | 14 ms | 18 ms | 21 ms | |
| SQLite, schema already read | 0.1-0.4 ms | 0.4-0.6 ms | 1.1 ms | 2 ms | 580-670 ms |

| Concern | Bulk load | Per table, ahead of time (chosen) |
|---|---|---|
| First use | Seconds on a slow link: tens of MB for 500,000 columns (computed) | One round trip, usually over before the alias is typed |
| Memory | Everything, for the few tables in use | What the statements name |
| After `ALTER TABLE` | Reload everything | Reload the tables on screen |
| Truncated index | Columns missing too | Works for any table that is named |

- **What is asked for:** every table named in the current statement whose name the cursor has left,
  resolved as below, that is neither held nor in flight. `from users |` already asks, so
  `where u.` finds the answer waiting. Moving the cursor into another statement asks nothing
  until its first edit or `Ctrl+Space`: computing on every arrow key is not worth that round trip.
- **Batching.** One `LoadColumns` per connection in flight, up to 50 tables; what is needed
  meanwhile goes in the next one, sent when the answer arrives. No debounce: typing inside a word
  names no new table.
- **Pool.** So autocomplete holds at most two pool connections, one for names and one for columns,
  briefly. A running query does not matter: it is on its tab's own session (2.2). Verified: an
  open `ALTER TABLE` transaction (Postgres) and an `ALTER` waiting for a metadata lock (MySQL)
  do not block the column query. An exclusive SQLite writer does, even with the schema already
  read: the load fails after the 5 s busy timeout and typing goes on with a reason (15.5).
- **Cache** (UI, per connection): `(schema, table)` → columns, or "not found". Dropped on
  disconnect. At most 1,000 tables, least recently used out first.
- **Invalidation.** As 4.2: `MetadataInvalidated` and the manual refresh mark all entries stale. A
  stale entry is still offered and is reloaded when the statement being edited names it. "Not
  found" entries are dropped at once. An answer to a request older than the mark is used and stays
  stale.
- **A failed load** is retried on `Ctrl+Space`, on the next statement that needs the table, or after
  10 s at the next edit; never in a loop.

*Resolving an unqualified name:* a CTE of that name; else, along the **search path**, the first schema
that has it in the index; else, if exactly one schema has it, that one; else it is asked for in each
schema of the path (plus `pg_catalog` on Postgres), which covers a truncated or missing index. Names
compare exactly after the dialect's folding (Postgres lowercases unquoted names), then ignoring case.

*Search path and current database.* They belong to the tab's session (2.2), so the pool cannot see
them change.

- The default comes with the index: `ObjectNames.search_path`, from `current_schemas(false)`,
  `DATABASE()` or `main`.
- A tab's own path is reported by its actor: `dbased_sql::SearchPathTracker`, fed with each executed
  statement like `SchemaChangeTracker` (4.2), says when it may have changed. On MySQL the text is
  enough: a completed `USE x`. On Postgres (any statement naming `search_path`, `SET SCHEMA`,
  `SET ROLE`, `SET SESSION AUTHORIZATION`, their `RESET`s, `RESET ALL`, `DISCARD ALL`, and the end
  of a transaction after one of these) the actor runs `SHOW search_path` on the session, once
  per execution and before `ExecutionFinished`, and sends `SearchPathChanged`.
- It must be `SHOW`: verified, a `SELECT current_schemas(false)` inside the user's transaction makes a
  later `SET TRANSACTION ISOLATION LEVEL` fail, and `SHOW` does not. `"$user"` is replaced by the
  current role (`SHOW role`, or `SHOW session_authorization` when that is `none`), which is what the
  server resolves it to after `SET ROLE`. In an aborted transaction it is skipped until the
  `ROLLBACK`.
- A session that closes or resets goes back to the default, with no `SearchPathChanged`: the UI
  drops the tab's path on `SessionState::NotOpen` or `Reset`. `set_config()` inside other SQL is
  missed unless its text names `search_path`; then ranking and qualification are off, not the names.

*Temporary tables* live in the tab's session, invisible to the pool, and are not offered: asking
the session would mean queries inside the user's transaction or waiting for a running one. Aliases
and CTEs still work, and the popup says the table was not found. *@TODO:* describe them from the
session after a `CREATE TEMP TABLE`.

**Why.** Names must be complete to be searched, columns are only ever needed for tables already
named. The table is always typed before its columns are, or completed when the cursor returns.

**Trade-off.** Before `FROM` is written there are no columns to offer: `select na|` alone opens
nothing, and `Ctrl+Space` says why.

**Queries** (static SQL, on the pool):

```sql
-- Postgres; columns of system relations and materialized views included
SELECT wanted.schema_name, wanted.table_name, a.attname, format_type(a.atttypid, a.atttypmod), NOT a.attnotnull
FROM unnest($1::text[], $2::text[]) AS wanted(schema_name, table_name)
JOIN pg_namespace n ON n.nspname = wanted.schema_name
JOIN pg_class c ON c.relnamespace = n.oid AND c.relname = wanted.table_name
JOIN pg_attribute a ON a.attrelid = c.oid
WHERE c.relkind IN ('r', 'p', 'v', 'm', 'f') AND a.attnum > 0 AND NOT a.attisdropped
ORDER BY c.oid, a.attnum;

-- MySQL 8.0+; the parameter is a JSON array of [schema, table] pairs
SELECT CAST(c.TABLE_SCHEMA AS CHAR), CAST(c.TABLE_NAME AS CHAR), CAST(c.COLUMN_NAME AS CHAR),
       CAST(c.COLUMN_TYPE AS CHAR), c.IS_NULLABLE = 'YES'
FROM JSON_TABLE(?, '$[*]' COLUMNS (s VARCHAR(64) CHARACTER SET utf8mb3 PATH '$[0]',
                                  t VARCHAR(64) CHARACTER SET utf8mb3 PATH '$[1]')) wanted
JOIN information_schema.COLUMNS c ON c.TABLE_SCHEMA = wanted.s AND c.TABLE_NAME = wanted.t
ORDER BY c.TABLE_SCHEMA, c.TABLE_NAME, c.ORDINAL_POSITION;
```

SQLite runs the driver's existing `list_columns` once per table (50 took 3 ms, in process); a
table it cannot read, such as a view over a dropped table, is left out like a missing one.

The Core asks each table once. The MySQL query answers with the asked spelling, and its `wanted`
columns take the catalog's character set: with the default `utf8mb4` the comparison ignored case,
and `Users` was answered with the columns of `users`.

### 15.4 Candidates and ranking

**Decision.** Part 14's matcher and tiers, over candidates in groups. Order: tier; then group; then
the order below; then shorter name; then name. With nothing typed, tier is equal and the group and its
order decide. At most 100 rows; Scattered matches only when there is nothing better.

| Place | Groups, in order | Order inside |
|---|---|---|
| `Table` | CTEs; tables and views on the search path; other schemas' tables; schemas; system schemas | tables already in the statement last; name |
| `Column` | columns of the innermost scope; columns of outer scopes; aliases and tables in scope | relation order in the statement, then column position |
| `TargetColumn` | columns of the target | column position |

Keywords and functions are not offered (OPEN-21). The list then means one thing, names from *this*
database, opens less often, and `Enter` is safer; keywords are short and need no lookup. Built-in
functions would need a catalog per dialect and version.

*What is inserted.*

- **Tables:** the bare name when the search path finds that very table first, else `schema.name`. Only
  the name when the schema is already typed.
- **Columns:** bare when one relation in scope has that name; when several do (a self join, `id`), one
  row per relation, inserted as `u.id` and showing its relation. Columns still loading cannot be
  counted; a bare insert is then the user's to qualify.
- **Schemas and aliases** (as rows) insert `name.` and the popup continues with their content.
- **No alias is ever added** after a table, and no space, comma or parenthesis (No Magic).
- **Quoting:** `dbased_sql::quote_if_needed` (14.5) on each part, catalog case kept. If the user
  opened a quote, the name is always quoted and the editor's automatic closing quote is replaced.
  In MySQL a `"` starts a string, so only a backtick counts.
- Accepting in the middle of a word replaces the whole word; only the part before the cursor is
  matched.

*Rows:* kind icon with a tooltip (as in the explorer), the name with the matched letters
highlighted, and muted on the right the column type (and the relation when there are several) or
the table's schema.

### 15.5 What the user sees when names are missing

**Decision.** The popup's last line is a status, shown under the rows or alone. **Alone it opens by
itself only where a name is certainly expected** (`Table`, or after `x.`), and in `Column` while a
table in scope is loading; everywhere else only `Ctrl+Space` shows it. Alone it takes no key but
`Esc`.

| State | Status |
|---|---|
| Names loading, no index | "Loading names of `prod`…" |
| Names failed | "Names of `prod` could not be loaded: message" |
| Index or columns stale and the reload failed | "Names may be outdated: message" |
| Index truncated and nothing found | "Only the first 100,000 names of `prod` are known" |
| Columns loading | "Loading columns of `users`…" |
| Columns failed | "Columns of `users` could not be loaded: message" |
| Table not found | "`tmp_x` was not found (temporary tables are not listed)" |
| `x.` is nothing known | "`x` is not a table, alias or schema here" |
| Not connected | "Not connected: only names in this statement are known" |
| `Ctrl+Space`, no table yet | "No table in this statement yet" |
| `Ctrl+Space` in a string, comment, number | "No names inside a string" (comment, number) |
| `Ctrl+Space`, nothing matches | "No match for `xyz`" |

- Typing in a disconnected tab never connects (OPEN-22); aliases, CTEs and subquery columns still
  work, since they come from the text.
- An automatic popup whose text matches nothing closes: that is an answer, not a silence.
- **Late rows never move anything.** When an answer arrives with the popup open, its rows are
  added **below** the existing ones, the highlight stays on its item, and if nothing was highlighted
  nothing becomes so. The next typed character ranks everything together. A status-only popup is filled
  the same way, with nothing highlighted.
- **The popup does not move while a word is typed.** It is anchored to the start of the word, has a
  fixed width (420 px, less in a narrow window), and chooses its side once, when it opens: below if
  eight rows fit in the window, else above.

### 15.6 Contract additions (`commands`)

```rust
pub struct ColumnInfo { pub name: String, pub type_name: String, pub nullable: bool }
pub struct TableColumns { pub table: TableName, pub columns: Vec<ColumnInfo> }

// Command
LoadColumns { request: RequestId, connection: ConnectionId, tables: Vec<TableName> },
// Events
ColumnsLoaded { request: RequestId, connection: ConnectionId, tables: Vec<TableColumns> },  // terminal
SearchPathChanged { tab: TabId, schemas: Vec<String> },   // not a request's answer; before ExecutionFinished
// Added to ObjectNames (14.6)
pub search_path: Vec<String>,
```

- **A table that was asked for and is not in the answer does not exist** or is not visible. It is not an
  error, and one missing table does not fail the others. `TableName` in the answer is spelled as
  asked.
- One terminal event: `ColumnsLoaded` or `RequestFailed`. Unknown and not connected connections fail as
  in 14.6. Never cancelled (11.2).
- **Core.** The dispatcher spawns it like `LoadChildren`, through
  `Driver::columns_of(&[TableRef]) -> Result<Vec<(TableRef, Vec<Column>)>, CoreError>`. The default
  implementation loops over `list_columns` and skips empty answers. `Session::search_path()` returns
  `Ok(None)` by default and is implemented by Postgres.
- **FakeCore** answers from the catalog and overlay of `LoadChildren { Table }`; tables of
  `with_generated_tables` get ten columns. It sends `SearchPathChanged` for `set search_path to a, b`
  and `use a`; its default path is `public` (`main` for SQLite). It reads no other form of setting
  the path, so after `set schema` or `set local` it reports the path it had, and `rollback` restores
  the path the transaction began with.
  `with_failing_columns(connection)` answers `RequestFailed`. It never delays: tests of late
  answers call `FakeCore::handle` themselves and hold its events back.

### 15.7 The popup: ours, on top of the upstream editor

**Decision.** An own popup in `ui`, drawn by `EditorPanel`. No `CompletionProvider`, no fork.

*Checked in the source of gpui-base and gpui-component 0.9.1 and gpui-pre 0.3.12:*

| Need | `CompletionProvider` and its menu |
|---|---|
| Opens in the same frame | No. Every edit closes the menu, and the answer, even a ready one, is applied by a spawned task. `present_completion_items` is synchronous and public, but goes to the same menu |
| Keep the highlighted item | No. Each new list selects row 0; the menu type is private, so the host can neither read nor set the selection |
| Nothing highlighted | No. Row 0 is always selected, and `Enter` and `Shift+Enter` accept it |
| `Tab` accepts | No. Only `Up`, `Down`, `Enter`, `Escape` reach the menu; `Tab` indents (it accepts only inline ghost text) |
| Loading or error line | No. An empty list closes it; a fake item could be accepted |
| Icons | No. Label and an italic detail; `kind` is ignored |
| Stable position | No. Anchored to the caret, so it slides with each letter; never flips above, so it leaves the window at the bottom |
| Ordering, filtering | Host's job: the list is shown as given (`sort_text` and `filter_text` do not sort or filter) |
| Highlight of matched letters | Yes, `set_completion_highlighter` |

Working around the first five would replace the menu anyway.

*What the editor gives us, all public:*

- `InputEditsEvent` then `InputEvent::Change`, delivered in the same flush as the edit, before the
  next frame. The computation runs in that handler.
- `range_to_bounds(word_start..word_start)`: window bounds of the word, from the last painted frame.
  Right after a `.` the word's start is not painted yet, so the closest painted character before
  it on the line stands in. None at all closes the popup.
- **Keys.** The panel wraps the editor in the key context `Suggesting` while the popup has rows (plus
  `SuggestingReason` when it has only a status) and binds `Suggesting > Input` for `tab`, `enter`,
  `up`, `down`, `escape`, and `SuggestingReason > Input` for `escape`. They match at the same depth as
  the editor's own bindings and `Running > Input`, and the last bound wins a tie, so they are bound
  after the registry's. An `Enter` that does not accept calls `cx.propagate()`, and the editor's
  own binding runs next.
- **Accepting:** `set_selected_range(cursor..cursor)`, then gpui's
  `EntityInputHandler::replace_text_in_range(Some(word), name)`, then `set_selected_range` at the new
  cursor. The calls around it close the undo steps before and after (a move ends typing coalescing);
  without them an accept after `u.` merges with the dot and with what is typed next. The trait takes
  UTF-16 offsets (`RopeExt::offset_to_offset_utf16`). Not `replace()` on a selected word: undo would
  leave the word selected, and the next letter would erase it.

*Drawing.* `deferred(anchored().attach(word_bounds, corner))` with a `uniform_list` of at most eight
visible rows, so 100 rows cost eight. The mouse accepts on click; hovering does not move the
highlight. Focus never leaves the editor.

**Why.** Six of nine needs are missing, and they are the two hard requirements. The popup is a small
list; the hard parts (context, ranking, data) are ours in either case.

**Trade-off.** We own about 300 lines of popup. Inside `ui`, behind the editor interface of 6.1.

*@TODO:* propose upstream a public cursor event and a multi-cursor edit (OPEN-6 has the same need).

### 15.8 Latency budget

**From the edit event to the rows ready to draw, on the UI thread, release build:**

| Case | p50 | p99 |
|---|---|---|
| Typical: 16 KB script, 2,000 tables, 5 tables in the statement | under 1 ms | under 3 ms |
| Worst supported: 256 KB script, 50,000 tables, table position | under 8 ms | under 16 ms |
| Columns: 256 KB script, 30 tables of 100 columns in scope | under 4 ms | under 8 ms |

The worst case adds up measured parts: splitting (2.9 ms), context (0.13 ms) and the matcher
on 50,000 names (2.2 to 4.8 ms, 14.4). If it is missed: when a word only grew, search only the previous matches.

*Measured* (release, 16 threads, load average about 13), p50 / p99: typical 0.42 / 0.47 ms; worst
6.5 / 9.6 ms as many statements and 7.6 / 11.5 ms as one; columns 0.68 / 1.2 ms. At a load average
of 20 or more the p99 goals are missed.

*Enforced by two tests.*

- **By structure, in every run:** a `#[gpui::test]` types a character and asserts the popup's rows
  *before* `run_until_parked`, with no Core serving the channel. Any wait, task or debounce fails it.
- **By time:** an ignored test like 14.8's, run in release on a quiet machine, asserts the table above
  over 1,000 edits through the pure entry point `suggest(cursor, &mut statement_start, &Sources) -> Suggestions`.

The scripts are not copied more than once per edit: `EditorState::value()` builds a new string, so the
handler takes it once and passes it down.

### 15.9 Implementation plan

One pull request per step. File names are those of today; follow any later move.

| Step | Needs | Parallel with |
|---|---|---|
| A1 contract and fake | 14.8 step 1 | A2 |
| A2 context finder | nothing | A1, A3, A5 |
| A3 Core: columns | A1 | A2, A4, A5 |
| A4 Core: search path | A1, 14.8 C1 | A2, A3, A5 |
| A5 popup shell | nothing | A2, A3, A4 |
| A6 suggestions | A1, A2, 14.8 U1 and C2 | A3, A4 |
| A7 wiring | A5, A6 | A3, A4 |

1. **A1, contract and FakeCore** (15.6). The real Core answers `NotImplemented` until A3. *Tests:* one
   terminal event; a missing table is left out; overlay tables; path events before
   `ExecutionFinished`; unknown and not connected connections fail.
2. **A2, `dbased-sql`:** `completion_context`, `statement_from`, `SearchPathTracker`. *Tests:* one row
   per line of the table in 15.2 and per rule under it, each for the three dialects where they
   differ; every prefix of ten real queries never panics and keeps byte offsets on character
   boundaries; `statement_from` equals `split_statements` for every cursor of the splitter's own
   test scripts.
3. **A3, Core:** `columns_of` for the three drivers, the handler, MySQL's `SYSTEM VIEW`. *Tests:* SQLite
   without Docker; integration on Postgres and MySQL: a batch over two schemas, a missing table, a view,
   a materialized view, `information_schema.tables`, `pg_class`, mixed case and quoted names, an open
   `ALTER TABLE` elsewhere does not block it. Contract test against FakeCore.
4. **A4, Core:** default path in `object_names`, `Session::search_path`, the actor's event. *Tests:*
   `SET`, `SET LOCAL` then `ROLLBACK`, `"$user"`, `USE`, an aborted transaction; after `BEGIN; SET
   search_path ...` a `SET TRANSACTION ISOLATION LEVEL` still works; other statements run no extra
   query.
5. **A5, popup shell:** `editor_panel/suggestions.rs`, fed with fixed rows. *Tests (`#[gpui::test]`, real
   keymap):* every cell of the key table in 15.1; accept then undo gives the typed text and an empty
   selection; accept after `u.` undoes alone; the side is chosen once; late rows go below and keep the
   highlight; `Esc` with a running query.
6. **A6, suggestions** (pure, `state/suggest/`): column store with batching, stale and LRU rules,
   resolution, ranking, inserted text, status line, the timed test. The name index gains an exact lookup
   by lowercased name, built with it in the background.
7. **A7, wiring:** edit handler, index life cycle for editor tabs, loads, registry action, structural
   test. *Tests:* the list below.

**Acceptance tests** (FakeCore, A7):

- Connect, open a tab, type `select * from us`: `users` is highlighted; `Enter` inserts it; typing
  ` u where u.` lists `id, email, nickname` with nothing highlighted; `em` and `Tab` give `u.email`.
- `select | from users`: typing `ni` offers `nickname`.
- `from inv` inserts `sales.invoices`; after `set search_path to sales` it inserts `invoices`.
- `from users a join users b on ` then `id` offers `a.id` and `b.id`.
- `insert into users (id, ` offers `email` and `nickname`, not `id`.
- `with x as (select id, total from orders) select x.` offers `id` and `total`, also when
  disconnected.
- Two statements without a terminator, split by a blank line: only the current one's tables count.
- In `'us`, `-- us`, `:us`, `1`, and after `from users ` nothing opens; `Ctrl+Space` there says why, or
  offers everything in `NewName`.
- `select 1` and `Enter` is a line break; so is `from users` and `Enter`.
- Typing 200 characters sends one `LoadObjectNames` and one `LoadColumns` per new table, none per
  keystroke.
- A held-back answer: "Loading columns of `users`…" shows, typing goes on, then the rows appear in
  place; with the popup closed they are there at the next letter.
- `alter table users add x int` marks columns stale; the next edit naming `users` reloads once.
- Failed names and failed columns show their message; `Ctrl+Space` retries.
- `drop table`, disconnect and closing the tab leave no popup and ignore late answers.
- Manual: `information_schema.` on real servers; a remote database with 200 ms latency; ibus and fcitx
  with `Ctrl+Space`; 50,000 tables without a dropped frame.

---

## Part 16 — Connection Environments *(new 2026-12)*

Goal: always know which server a statement is about to reach, and never write to
production by accident. Decided by the product owner: optional environments with a
name and a color, shown wherever the user works, and a confirmation before a
possible write on Production.

### 16.1 The environment of a connection

**Decision.** A connection has no environment, or one of Development, Staging,
Production, or a custom one with its own name and color.

- Existing connections have none until the user chooses.
- A custom name is 1 to 24 characters after trimming. The three built-in names are
  translated (6.6); a custom name is shown as typed.
- The color of a custom environment comes from a fixed list of eight, not a free
  value. Development is green, Staging yellow, Production red.
- Custom environments belong to their connection; there is no shared list. The form
  offers the custom ones already used by other connections, so they are typed once.
- **"Ask before running a statement that may write"** is a checkbox on every
  connection, with or without an environment. Choosing Production turns it on;
  choosing anything else turns it off; the user can then change it.
- Saving either field never reconnects and never resets an open session. It applies
  from the next run.

```toml
[[connections]]
name = "Orders"
environment = "production"  # or { name = "QA", color = "purple" }; absent: none
confirm_writes = false      # only written when it differs from the environment's default
```

**The file is read towards safety.** A text that is not one of the three names (a
typo such as `"prod"`) becomes a custom environment with that name, gray, with the
confirmation **on**. An unknown color is gray. Neither blocks loading.

**Why.** A fixed palette is the only way to promise contrast in both themes.
Serves UX and Simplicity.

**Trade-off.** Renaming a custom environment used by three connections takes three
edits.

### 16.2 Where it shows

**Decision.** One component, `environment_badge`: a small filled square and the
**name in the same color**, never a color alone.

| Place | How |
|---|---|
| Explorer | after the connection name, on its row only |
| Editor tab and browse tab | before the title; the name is cut at 80 px, whole in the tooltip |
| Connection selector | on the button and on every entry of its list |
| Status bar | before the connection name; Production is filled, with the page background as text color |
| Search box (Part 14) | on connection rows |
| Confirmation, preview, export dialogs | beside the connection name |

| Color | Dark | Light |
|---|---|---|
| red | `#F07178` | `#B3261E` |
| orange | `#FF8F40` | `#A04400` |
| yellow | `#E6B450` | `#7A5700` |
| green | `#AAD94C` | `#4A6A00` |
| teal | `#95E6CB` | `#00695C` |
| blue | `#59C2FF` | `#1A5FA8` |
| purple | `#D2A6FF` | `#7A3FB5` |
| gray | `#9AA3B2` | `#565D69` |

Computed against the page, sidebar, tab bar, popover, secondary, hover and selected
row colors of both Ayu themes, the lowest contrast is 5.09:1 in dark and 5.23:1 in
light. A unit test keeps every pair at 4.5:1 or more.

*(Implemented.)* A Production tab, editor or browse, also has a 2 px rule in the
environment's color across its top, so it cannot be taken for another even with the
badge out of sight. A server connection's explorer row with a badge leaves the engine
out (it stays in the icon's tooltip), so the name is not cut to make room for it.

*Library fact (gpui-base 0.9.1).* The tab bar draws `tab_name()` as plain text when
it is `Some`, and the panel's `title()` element otherwise. A tab with an environment
returns `None` there and draws badge and title in `title()`.

### 16.3 When it asks

**Decision.** On a connection with the confirmation on:

| Action | Asks |
|---|---|
| Statement for which `is_clearly_read_only` is true | no |
| Plain transaction control: `BEGIN`, `START TRANSACTION`, `COMMIT`, `END`, `ROLLBACK`, `SAVEPOINT`, `RELEASE` | no |
| Any other statement, inside a transaction or not | yes, each run |
| Run all, or a selection of several statements | **once**, listing every statement that may write |
| Row edits, Apply (13.6) | yes: the SQL preview is the question |
| CSV export of a statement that may write | yes: the question the export already asks (3.3) |
| Browse, explorer, search and autocomplete queries | no, they only read |

- `dbased_sql::needs_write_confirmation(statement, dialect)` holds the first three
  rows. Transaction control is a whitelist of whole statements: only those words with
  their standard modifiers (`WORK`, `TRANSACTION`, isolation levels, `READ ONLY`,
  `READ WRITE`, `DEFERRABLE`, MySQL's `WITH CONSISTENT SNAPSHOT` and `RELEASE`, SQLite's
  `IMMEDIATE`, `DEFERRED` and `EXCLUSIVE`,
  `AND CHAIN`, `TO`, a savepoint name). `COMMIT PREPARED` and anything else asks. It
  is safe to skip because every write inside the transaction already asked.
- A MariaDB `/*M! ... */` comment asks too: the server runs its body.
- `SET`, `USE`, `CALL`, `EXPLAIN ANALYZE` of a write, and statements the scanner does
  not understand all ask: doubt counts as a write.
- A run that waited for a password is not asked about twice: the answer travels with
  the command.

**Honest limit.** `is_clearly_read_only` reads words. A `SELECT` that calls a
function that writes passes without a question. The confirmation prevents accidents;
it is not a permission. The checkbox's help text says so and recommends a read-only
database user.

**Against dialog fatigue.** Reads never ask, transaction control never asks, a script
asks once, and an export or an Apply never adds a second dialog. There is no "do not
ask again" in the dialog, and no "for the next minutes": the only switch is the
connection's own checkbox, a deliberate act away from the moment of running.

### 16.4 The dialog

**Decision.**

- Title: "Run on Production?" with the environment's name, or "Run on `<connection>`?"
  without one. Then badge, connection name and database.
- One statement: its text in the editor font, scrollable. Several: "3 of 12
  statements may write", then those three in order, each with its line number. At most
  10,000 characters per statement and 100 statements are drawn; past that the dialog
  says how much more there is, never hiding it.
- Buttons: **Cancel** and **Run** ("Run 12 statements"). Cancel has the focus.
- **`Enter` never runs the statement while the dialog has its initial focus**; `Esc`
  cancels. Running takes a click, or `Tab` to the Run button and `Space`. `Ctrl+Enter`
  does nothing there, so running twice in a hurry confirms nothing.
- Cancel changes nothing: the previous results, the cursor and the focus stay.

*Library fact, verified.* gpui-base binds `Enter` to `Confirm` in every dialog, so `Enter` on
a button of the footer confirmed. Since 1.1.0 it unbinds `Enter` around a dialog's body and then
confirms any `Enter` no binding took, even with a button focused *(2026-12, U1)*.
`crates/ui/src/modal.rs` binds `Enter` in both contexts to an action of its own, so the library
never sees it, and presses the focused button with the `Space` a button also answers to; the
click still comes as `Enter` is released. For every dialog of the app:

- `Enter` presses the focused button. A text field still answers its dialog.
- A question opens on Cancel (or Close), visibly; a dialog with one button opens on it,
  except the news of lost changes, which opens by itself and must not vanish under an Enter being typed.
  Settings closes with `Escape`.
- Run, Run and save, Commit, Roll back, Apply on a confirming connection (13.5) and
  "Export anyway" ignore `Enter`: they take a click or `Space`.

### 16.5 Where it is enforced: both sides

**Decision.** The UI asks; **the Core refuses** what was not confirmed.

- The UI asks *before* `UiState::start_run`, because that call already drops the old
  results. It uses the same functions as the Core. The answer is kept with the run, so
  the replay after a password prompt carries it.
- `Execute`, `ApplyChanges` and `ExportCsv` gain `confirmed: bool`. When the
  connection asks, the statement needs it and `confirmed` is false, the Core answers
  `RequestFailed` with `ErrorKind::WriteNotConfirmed`, before it claims the tab, opens
  a session or connects. For `Execute`, one such statement refuses the whole run.
- Both sides must choose the same statements. The selection now in the Core's
  `plan_statements` moves to `dbased_sql::statements_in(script, scope, dialect)`.
- The UI shows the refusal as an error of the run ("not run: confirm it first"). It can
  only happen if the setting changed at that very moment; running again asks.

**Why.** A check only in the UI is lost by the next feature that forgets it (a new
menu entry, saved queries, a plugin). In the Core, forgetting it fails safely, and the
rule is testable without a window. Serves Core Independence.

**Trade-off.** The script is split twice on such a connection, about 3 ms for 256 KB,
only when running. `confirmed` is a promise by the caller, not a proof.

### 16.6 Contract additions (`commands`)

```rust
pub enum EnvironmentColor { Red, Orange, Yellow, Green, Teal, Blue, Purple, Gray }

pub enum Environment {
    Development,
    Staging,
    Production,
    Custom { name: String, color: EnvironmentColor },
}

pub struct ConnectionSettings {
    pub name: String,
    pub endpoint: Endpoint,                // as today
    pub environment: Option<Environment>,
    pub confirm_writes: bool,              // already resolved, never "default"
}

// Execute, ApplyChanges and ExportCsv gain:
    pub confirmed: bool,

// ErrorKind gains:
    WriteNotConfirmed,
```

`same_target` ignores both new fields. `ConnectionSettings::new(name, endpoint)` gives
none and `false`, so the many constructions in tests change once. `SaveConnection`
refuses an empty or too long custom name with `Configuration`.

**FakeCore.** The same check with the same `dbased-sql` functions, and
`FakeCore::with_production()`: one Production and one Staging connection.

**Acceptance tests** (FakeCore, real keymap, unless marked):

- An old `config.toml` loads with no environment and nothing asks.
- Choosing Production ticks the checkbox; unticking it is kept after a restart; the
  file then has `confirm_writes = false`.
- `environment = "prod"` in the file shows "prod" in gray and asks.
- On Production: `select 1` runs at once; `update` asks; `Enter`, `Ctrl+Enter` and
  `Esc` send no `Execute`; the old results are still there after Cancel; `Tab`,
  `Space` sends one with `confirmed: true`.
- `begin; select 1; commit` does not ask; `begin; delete ...; commit` asks once and
  lists only the `delete`; a `delete` run alone inside that transaction asks.
- A run that needs a password asks for the confirmation once, then the password.
- `Ctrl+S` on staged edits opens the preview; its button applies; `Enter` does not.
- The badge is in the explorer, the tab, the selector and the status bar, in both
  themes and languages; the contrast test passes.
- Core, contract test: each of the three commands with `confirmed: false` fails with
  `WriteNotConfirmed`, and SQLite shows that nothing ran.

---

## Part 17 — Explorer Folders *(new 2026-12)*

Goal: keep many connections in order. Folders group connections; they mean nothing
to the database.

### 17.1 Model and order

**Decision.** One level of folders, holding only connections.

- The root lists **folders first, then the connections without a folder**. Both, and
  the connections inside a folder, are in the user's own order. New ones go last.
- A name is 1 to 60 characters after trimming, unique without regard to case.
- Deleting a folder moves its connections to the end of the root, in their order. It
  never deletes a connection. It asks nothing, except that a folder with connections
  says in the menu entry what happens: "Delete folder (keeps connections)".
- An empty folder stays, with one muted child row "No connections".

```toml
[[folders]]
id = 1
name = "Client A"
position = 1

[[connections]]
folder = 1      # absent, or a folder that does not exist: the root
position = 2
```

`position` orders siblings; entries without one come after, by id, which is today's
order. A move rewrites the positions of the siblings in the destination.

**Why explicit numbers and not the order of the file.** `toml_edit` prints each table
at its remembered document position, so reordering tables means rewriting those
positions, and comments between them end up beside the wrong connection.

**Collapsed state** is not in `config.toml`: it is where the user left off, so it
belongs to the saved session (Part 18). Without one, folders are open.

### 17.2 Using it

| Action | Mouse | Keyboard and menus |
|---|---|---|
| New folder | right-click on empty space, a folder or a connection | palette and Connection menu, "New Folder" |
| New connection inside | right-click on the folder, "New connection here" | the same, `Shift+F10` or the menu key where it exists |
| Rename | right-click | `F2` on the selected folder |
| Delete | right-click | `Delete` on the selected folder |
| Open, close | click | `Left` / `Right`, `Enter` |
| Move a connection | drag; right-click, "Move to folder" with the list, "No folder" and "New folder…" | palette, "Move to Folder…" |
| Reorder | drag | `Alt+Up` / `Alt+Down` on the selected row, within its siblings |

- Every entry is an action of the registry (6.4), so it is in the palette and in one
  menu. Name entry is a small dialog with one field, like the other dialogs; `Enter`
  accepts it.
- `Alt+Up` and `Alt+Down` are bound in the explorer's context only; in the editor they
  still move lines.

*(Implemented.)* Right-click "Move to folder…" opens the same dialog as the palette
and the menu (arrows and `Enter`, or a click) rather than a submenu: the tree's menu
builder cannot make one, and one list for mouse and keyboard reads the same. No
`Shift+F10` or menu key is bound. A selected folder is no connection, so the
connection actions are off while it is selected.

**Drag and drop.** Only connection rows and folder rows can be dragged.

- Dropping a connection on a folder puts it last in it, also when closed. Dropping on
  the upper or lower half of a connection puts it before or after that one, taking its
  folder. Dropping on empty space puts it last in the root.
- A folder is dropped only before or after another folder.
- The target shows a line between rows, or the folder highlighted. `Esc` cancels.
- Nothing moves on screen until the Core answers, a few milliseconds later. A failure
  shows the notice and leaves the order as it was.
- Dragging a connected connection is safe: a move touches neither its session nor its
  tabs.

*Library facts (gpui-pre 0.3.12, gpui-base 0.9.1).* `on_drag`, `drag_over::<T>`,
`can_drop`, `on_drag_move::<T>` and `on_drop::<T>` are matched by the type of the
dragged value; `on_drag` needs an element with an id. The tree has no drag of its own;
its documentation says to put `on_drag` on the row's content, and a press that starts a
drag is not a click. `App::stop_active_drag` serves `Esc`. A `TreeItem` is a folder
only when it has children, hence the "No connections" row. The list does not scroll by
itself during a drag; the menu covers long lists.

**Search (Part 14).** Folders are not results. A connection row shows its folder as
muted detail, and the folder name is not searched. Revealing an object opens the
folder first.

**The connection selector** lists connections in explorer order, with the folder name
as a muted heading.

### 17.3 Contract additions (`commands`)

```rust
pub struct FolderId(pub u64);              // allocated by the Core, max + 1

pub struct FolderSummary { pub id: FolderId, pub name: String }

// ConnectionSummary gains:
    pub folder: Option<FolderId>,

// Command gains:
SaveFolder { request: RequestId, id: Option<FolderId>, name: String },
DeleteFolder { request: RequestId, id: FolderId },
/// `before: None` means last.
MoveFolder { request: RequestId, id: FolderId, before: Option<FolderId> },
MoveConnection {
    request: RequestId,
    id: ConnectionId,
    folder: Option<FolderId>,
    before: Option<ConnectionId>,
},
// SaveConnection gains, used only for a new connection:
    folder: Option<FolderId>,

// Event::ConnectionsChanged becomes:
ConnectionsChanged { folders: Vec<FolderSummary>, connections: Vec<ConnectionSummary> },
```

- Both lists arrive in display order: folders, and connections by folder, then the
  root. The UI never sorts them. One event for both, so the tree is never drawn with a
  folder missing.
- Each command ends with `ConnectionsChanged`, then `RequestCompleted`; or with
  `RequestFailed`. Unknown ids, a taken or invalid name, and a `before` that is not in
  the destination are `Configuration`; a failed write is `Storage`, and nothing changes
  in memory either.
- **FakeCore** implements all four, and `FakeCore::with_folders()` has two folders (one
  empty) and a root connection.

**Acceptance tests** (FakeCore, real keymap, unless marked):

- Create, rename, delete by menu and by keyboard; a repeated name shows the error in
  the dialog, which stays open.
- Deleting a folder puts its two connections last in the root, still connected.
- Drag a connection into a closed folder, before another one, and to empty space; each
  sends exactly one `MoveConnection`; a drag never toggles or connects.
- `Alt+Down` in the explorer reorders; in the editor it moves the line.
- Reveal opens a closed folder. An empty folder shows its row and can be closed.
- Core: an old file keeps today's order; a move keeps every comment; a reference to a
  missing folder is the root; delete is one write.

---

## Part 18 — Saved Session *(new 2026-12)*

Goal: open DBased and be where you were. **The user must never lose typed SQL**, also
after a crash or a power cut.

### 18.1 What is saved

| Saved | Not saved |
|---|---|
| Editor tabs: text, title, connection, cursor, selection, scroll | Results, messages, undo history |
| Browse tabs: connection and table | Loaded rows and staged edits (13.4) |
| Tab order, the active tab and, since 0.4, the splits (33.7) | |
| Explorer width, results height, whether each is open | Sessions and open transactions |
| Closed folders, expanded explorer nodes | Metadata, search index |
| Window size, position and maximized state | Passwords, ever |
| The last 10 closed editor tabs | |

Closing the window still asks about open transactions and staged edits (9.1). It never
asks about SQL text, because the text is kept.

**The dock's own `dump` and `load` are not used in 0.1.** `DockArea::load` rebuilds
panels through a global registry, and `dump` includes the result tabs, which are not
restored. A list of tabs and two sizes is enough, and does not break when the library
changes its format. The cost is the lost splits.

### 18.2 Storage: plain files

**Decision.** One text file per tab and one small JSON file, not SQLite.

```
<state dir>/dbased/session/     Linux: $XDG_STATE_HOME or ~/.local/state
  1/                            Windows: %LOCALAPPDATA%
    lock
    session.json                everything but the text, with a version number
    tabs/12.sql                 the exact text of one tab, UTF-8
```

| | Plain files (chosen) | SQLite |
|---|---|---|
| One damaged file | loses one tab at most | can lose all |
| Getting text back by hand | any editor | a tool |
| Saving one tab | rewrites that tab | a transaction |
| Several values changed together | order of writes (below) | atomic |
| Startup | reads files | opens and migrates a database |

SQLite stays the plan for query history (5.2), which grows and is searched. A session
is small, and is read whole once.

**Atomic writes.** Write `<name>.tmp`, `sync_all`, rename over the old file; on Linux
also sync the directory. The rename replaces the target on Windows too
(`MoveFileExW` with `MOVEFILE_REPLACE_EXISTING`, in `std::fs::rename`). There, an
antivirus may hold the file for a moment: retry three times, 50 ms apart. A power cut
leaves the old text or the new one, never half of it.

**Order.** Tab texts first, then `session.json`, then deleting files it no longer
names. So a crash in between can leave a text that no list names, which is opened as a
"Recovered" tab, but never a listed tab whose text was not written.

**One module** in `core`, `session`, does all of this with `std`, `serde` and
`serde_json`. The files are read and written only there.

### 18.3 When it is saved

**Decision.**

- **Typing:** 500 ms after the last edit, and at least every 2 s while typing goes on.
  For a text over 1 MB, at least every 10 s.
- **Opening, closing, renaming, rebinding or moving a tab, and folders:** with the same
  500 ms.
- **Only cursor, scroll, sizes, expansion or window:** 5 s after the last change.
- **Losing window focus, and quitting:** at once.

So a crash or a power cut loses at most about 2 s of typing, plus the time of one
write.

**On the UI thread** an edit only marks the tab and starts one timer if none runs; it
never copies the text. When the timer fires, the text is taken as a `Rope` clone
(cheap, shared) and turned into a string on the background executor. The 165 fps goal
is not touched by saving.

**One save at a time.** A save carries every changed text and the layout. While it is
in flight, new changes wait for its answer and then go together. If the channel is
full, the changes stay marked and are retried.

**In the Core,** the session has its own task: a slow `sync_all` must not delay a
query or a cancel in the dispatcher, which awaits its file work inline.

**Quitting.** After the questions of 9.1, the UI sends the last save and closes when it
is answered, or after 1 s. It does not rely on code after GPUI's `run`, which may not
return on every platform (11.3), nor on `on_app_quit`, which GPUI limits to 200 ms. A
quit that skips this (the system shutting down) is covered by the 2 s rule.

**When a save fails** (disk full, no permission) the status bar shows "SQL text is not
being saved: `<reason>`" until a save works. It is retried at the next change and every
30 s. No dialog.

**Size.** A text over 5 MB (the editor's own limit, 6.1) is not saved. Its tab and the
status bar say so at once, and quitting with such a tab asks first: this is the one
case in which text would be lost. The last version under the limit is kept.

### 18.4 Restoring

**Decision.** `app` reads the session before the window opens and passes it to
`dbased_ui::run`, so the first frame already has the tabs, at the right size.

- **Nothing connects.** Restoring sends `OpenTab` for each tab once the connection list
  arrives, which opens no session (11.2). Explorer nodes are remembered and opened when
  the user connects; restore must not use `ExplorerModel::toggle`, which connects.
- **Only the active tab fills its editor.** The others keep their text and fill it when
  first shown, so highlighting twenty scripts does not delay the start. A tab not yet
  filled is not "changed" and keeps its file.
- **A browse tab returns as "Not loaded"** with a **Load** button; `Enter` does the
  same. Load connects if needed, like opening a table.
- The automatic first tab opens only when there is nothing to restore.
- Cursor and scroll are limited to the text. The selection is set first, then the
  scroll offset, which the editor applies at its next layout.
- **A connection is matched by id and name.** DBased does not reuse ids (5.2), but a
  file edited by hand or copied from another machine can,
  and a tab must never return bound to another server. Without a match the tab keeps its
  text and shows "unknown connection", until the user picks one.
- **The window** returns if at least 100 x 100 of it is on a connected display,
  otherwise the default applies. On Wayland only the size and state return: the
  compositor places windows.

**Budget.** Reading 20 tabs of 100 KB under 50 ms; start to first frame stays under
1 s with them. Both are measured in release by an ignored test, like 14.8's.

**Reopen closed tab, `Ctrl+Shift+T`.** The last 10 closed editor tabs that had text,
with their connection and cursor, newest first, also after a restart. They are entries
in the same list with their file kept, so this costs little. It is in the File menu and
the palette, disabled when there are none.

### 18.5 Two windows of DBased, and damaged files

**Two running instances.** Each takes the first numbered directory whose `lock` it can
lock (`File::try_lock`, in std since Rust 1.89), and keeps it locked while it runs. The
system frees the lock when a process dies.

- At startup, other directories that nobody has locked are left over from a second
  instance: their tabs are added after ours, saved in ours, and only then removed there.
  A crash in between duplicates a tab, never loses one. Empty directories and `lock`
  files stay, so that no other process holds a deleted one.
- A second instance started while the first runs therefore begins empty.
- If the disk does not support locks, the first directory is used and it is logged; two
  instances are not protected there.

**Damaged or missing.** Never blocks startup, never deleted silently:

| Found | Result |
|---|---|
| No files | Normal first start |
| `session.json` unreadable | Renamed to `session.broken-<time>.json`; one tab per text file, without connection; a notice with the path |
| A newer version number | Left untouched; this run uses the next free directory; a notice |
| A text that is not UTF-8 | Kept as `<name>.broken`; the tab opens empty with a notice |
| A listed text is missing | The tab opens empty with a notice |
| A text no list names | Opened as "Recovered" |
| Directory cannot be read or created | Starts empty; the "not being saved" status |
| Directory can be read but not written | Tabs and texts are shown; the "not being saved" status. Nothing in it is renamed, rewritten or deleted, and quitting asks |

`.broken` files are never removed by restoring or saving.

### 18.6 Privacy

**Decision.** SQL text can hold secrets, and it is saved in plain text.

- Linux: directories `0700`, files `0600`, set when created. Windows: the user's own
  profile directory, with its inherited permissions.
- The text is never logged. The DTO that carries it has its own `Debug`, which prints
  only the length.
- **Settings, "Keep open tabs and their text between sessions"**, on by default
  (`[session] restore`). Turning it off says what will be deleted, then deletes this
  directory's files and those of directories nobody has locked, `.broken` ones
  included. Open tabs stay open until the app quits, closed tabs are kept in memory
  only, and quitting with text in a tab then asks first.
- If the setting is turned off by editing the file, saved files are neither read nor
  deleted.

**Why not encrypted.** The key would sit in the keychain (5.1), which is missing on
some Linux desktops, and the text would become unrecoverable by hand: the opposite of
the goal.

### 18.7 Contract additions (`commands`)

```rust
pub struct SavedTabId(pub u64);            // allocated by the UI, unique in the session

/// `Debug` prints only the length.
pub struct SavedText { pub tab: SavedTabId, pub text: Arc<str> }

pub struct SavedConnection { pub id: ConnectionId, pub name: String }

pub struct SavedEditor {
    pub id: SavedTabId,
    pub connection: Option<SavedConnection>,
    pub number: u64,                       // "Query N"
    pub anchor: usize,                     // bytes; equal to `cursor` without a selection
    pub cursor: usize,
    pub scroll: (f32, f32),
}

pub enum SavedTab {
    Editor(SavedEditor),
    Browse { connection: SavedConnection, table: TableName },
}

pub struct SavedWindow { pub bounds: Option<(f32, f32, f32, f32)>, pub maximized: bool }

pub struct SessionLayout {
    pub tabs: Vec<SavedTab>,
    pub active: Option<usize>,
    pub closed: Vec<SavedEditor>,          // newest first, at most 10
    pub window: SavedWindow,
    pub explorer: SavedPanel,              // { size: f32, open: bool }
    pub results: SavedPanel,
    pub closed_folders: Vec<FolderId>,
    pub expanded: Vec<SavedNode>,          // connection, then the path of names
}

/// What `app` hands to `dbased_ui::run`.
pub struct RestoredSession {
    pub layout: SessionLayout,
    pub texts: Vec<SavedText>,
    pub notices: Vec<SessionNotice>,       // typed, translated by the UI
    pub saving: bool,                      // the setting, resolved
}

// Command gains, each answered by RequestCompleted or RequestFailed (Storage):
/// Only the changed texts, and always the whole layout.
SaveSession { request: RequestId, layout: Box<SessionLayout>, texts: Vec<SavedText> },
/// Off also deletes the saved files (18.6).
SetSessionSaving { request: RequestId, enabled: bool },
```

- `SavedTabId` is not `TabId`: picking another connection gives a tab a new `TabId`
  (9.1), and its file must stay the same.
- *(2026-12, implemented)* `SavedNode` is a connection and a `MetadataNode`: a path of
  names cannot tell a schema's functions folder from a table. A `SavedPanel` of size
  zero means the default size, and a panel is open by default. `SessionNotice` is
  `ListUnreadable`, `LeftUntouched`, `TextUnreadable`, `TextMissing`, `Recovered` or
  `NotSaving`.
- No serde in `commands`: `core` maps these to its own file types, which are versioned.
- `SaveSession` while saving is off is `Configuration`. A layout that names a text
  never sent is `Internal`: a bug, which the contract test looks for.
- `dbased_core::session::open(directory, restore) -> (SessionStore, RestoredSession)`
  never fails: every problem is a notice. `restore` is `[session] restore`, read with
  `ConnectionStore::restores_session`. `app` gives the store to `CoreDependencies`,
  where it is optional: until restoring exists (E10) `app` gives none and every save
  fails, so no earlier session can be overwritten by a UI that has not read it.
- **FakeCore** keeps the last session in memory, `saved_session()` returns it for a
  second UI in the same test, and `FakeCore::with_failing_session()` refuses saves.

**Acceptance tests** (FakeCore, UI, unless marked):

- Type, wait 500 ms: one `SaveSession` with one text. Typing for 5 s without a pause
  sends at least two; none while one is in flight.
- Restart with three tabs, the second active, cursor and scroll set: all return; no
  `Connect`, `Execute` or `OpenBrowse` was sent; only the active editor is filled.
- Type and quit at once: the text is in the last save.
- A tab whose connection was deleted, or whose id now has another name, returns as
  "unknown connection" with its text.
- Picking another connection keeps the same `SavedTabId`.
- A browse tab returns "Not loaded"; Load connects and loads.
- Close, `Ctrl+Shift+T`: text, connection and cursor return, also after a restart.
- A failing save shows the status and clears after it works. A 6 MB text shows its
  warning, and quitting asks.
- Core, with temporary directories: every row of the table in 18.5; permissions on
  Linux; stopping after each single step of a save and reopening never loses a text
  that was saved before; two stores at once take two directories; a leftover one is
  taken over; `Debug` of a command does not contain the text.
- Manual, Linux and Windows: kill the process while typing; cut the power of a virtual
  machine while typing; two instances; a display unplugged between runs.

**As implemented in the UI** *(2026-12)*:

- Quitting also asks, "Quit and lose the text", when the last save fails, cannot be
  sent, or gets no answer while an earlier failure still stands.
- The switch sends `SetSessionSaving`, not `SaveSetting`: only the former deletes the
  files, and `SaveSetting` has no table for `[session]`.
- The results dock is always saved as open, since nothing lets the user close it.
- Two restored tabs with the same "Query N" number are renumbered. A tab saved without
  a connection (a recovered one) shows "unknown connection".
- A long notice or save warning is cut in the status bar and shown whole on hover.

### 18.8 Implementation plan for Parts 16 to 18

One pull request per step. File names are those of today.

| Step | Needs | Parallel with |
|---|---|---|
| E1 contract and fake | nothing | search U, autocomplete A5, A6 |
| E2 Core: one writer | E1 | E3, E4, all UI work |
| E3 write check | E1 | E2, E4, all UI work |
| E4 Core: session store | E1 | E2, E3, all UI work |
| E5 UI: settings through the Core | E2 | E6, E8 |
| E6 UI: environments | E1 | E5, E8, A5 to A7 |
| E7 UI: confirmation | E3, E6 | E8, E9 |
| E8 UI: folders | E1; after search U3 | E5, E6, E7 |
| E9 UI: session, saving | E1; after search U2 | E7, E8 |
| E10 UI: session, restoring | E4, E9; after autocomplete A7 | E7, E8 |

1. **E1, contract and FakeCore** (5.2, 16.6, 17.3, 18.7) for all three features at once,
   so `command.rs`, `event.rs`, `dto.rs` and `fake/mod.rs` change once. The real Core
   answers `NotImplemented` for new commands, fills defaults and ignores `confirmed`.
   *Tests:* one terminal event per request; FakeCore's side of the lists above.
2. **E2, Core, `config.toml`** (5.2, 16.1, 17.1): `service/store.rs` on `toml_edit`,
   lock, folders, positions, environments, `SaveSetting`, the old `theme` file. *Tests:*
   comments and unknown keys survive every command; two stores in turn lose nothing; an
   invalid file is never written; the Core lists of 16.6 and 17.3.
3. **E3, `dbased-sql` and Core guard** (16.3, 16.5): `needs_write_confirmation`,
   `statements_in`, the check in `execute`, `apply_changes`, `export_csv`. *Tests:* one
   row per rule of 16.3 and dialect; the contract test.
4. **E4, Core, session store** (18.2, 18.5, 18.6) and its task. *Tests:* the Core list
   of 18.7.
5. **E5, UI settings:** `settings/store.rs` only reads; saves go through `SaveSetting`.
6. **E6, UI environments:** `environment.rs` (badge, colors), form, explorer row, tabs,
   selector, status bar.
7. **E7, UI confirmation:** `confirm_write.rs`, and the preview and export dialogs.
8. **E8, UI folders:** tree, dialog, actions, drag and drop.
9. **E9, UI saving:** `state/session.rs` (pure: what changed, when it is due, building
   the layout), timers, status, last save, closed tabs.
10. **E10, UI restoring:** `app/main.rs`, `lib.rs`, "Not loaded" browse tabs, unfilled
    editors, the setting. *Tests:* the timed start.

E5 must ship in the same release as E2: until then two writers remain.

**Files likely to conflict with the search (U1 to U3) and autocomplete (A5 to A7):**

| File | Steps here | Others |
|---|---|---|
| `ui/src/registry.rs`, `menus.rs`, `locales/*.yml` | E6 to E10 | U2, U3, A7: add lines, easy to merge |
| `ui/src/editor_panel.rs` | E6 (title, selector), E9, E10 | A5, A7 |
| `ui/src/explorer_panel.rs`, `state/explorer.rs` | E6 (row), E8 | U3: the reason E8 waits |
| `ui/src/workspace.rs`, `workspace/panels.rs` | E7, E9, E10 | U2, A7 |
| `ui/src/workspace/palette_actions.rs` | E7 (run), E8, E9 | U2 |
| `ui/src/state/ui_state.rs` | E1 (event shape), E7, E10 | U2, A7 |
| `commands/src/*`, `fake/mod.rs` | E1 | none once 14.8 step 1 and A1 are merged |

The search box gains the badge and the folder detail in U2 if E1 is merged by then, else
in E6 and E8.

---

## Part 19 — Table Details and DDL *(new 2026-12)*

Product owner, for version 0.2: see how a table is built, and its DDL, without leaving
the tab that shows its rows. Read-only: nothing here changes the structure, and there is
no "edit" affordance to suggest it *(until 0.5: Part 35)*. Serves UX First and No Magic. Not in the first
version: opening from a name in the editor, comparing two tables, DDL of a whole schema,
foreign tables, sequences and types as objects of their own, an exact row count.

Everything not named here carries over: the pool for stateless work (2.2), one terminal
event per request (11.1), the UI as holder of loaded metadata (4.2), browse tabs (13.1).
The catalog queries were run on Postgres 17.12, MySQL 8.4.10 and SQLite 3.40.1.

### 19.1 Layout and keys

**Decision.** The browse tab of 13.1 gets six views, as plain words in the toolbar row
it already has. No second row, no icons on them, no nested panels.

```
 public.orders  x
 Data  Columns  Indexes  Keys  Triggers  DDL              [reload] [+] [x] [apply]
```

| Key | Does |
|---|---|
| `Alt+1` to `Alt+6` (`Ctrl+1` to `Ctrl+6` on macOS) | that view, with the browse tab active |
| `Enter` or double-click in the explorer | Data, as today |
| `Alt+Enter` in the explorer, right-click "Show Structure" | the same tab, on Columns |
| `Ctrl+C` in a list | the selected cell |
| `Enter` on a foreign key | the other table, on its Keys |

- **The six views never change place and are never hidden**, so a key always means the
  same view and nothing has to be known about the object before it is asked for. One
  that cannot apply says so in a sentence ("A view has no keys of its own").
- The right side shows the actions of the current view: today's buttons on Data, only
  Reload on the lists, and Copy and **Open in New Query** on DDL.
- Each view is an action of the registry (6.4): View menu, palette, tooltips with the
  shortcut. "Keys" has the tooltip "Primary, unique and foreign keys, checks".
- **Switching never loses anything.** Data keeps its scroll, selection and staged
  changes; its label shows their count ("Data (3)"). The keys of row editing work only
  in Data. Each view takes the focus when shown.
- **Data stays lazy too.** A tab opened with `Alt+Enter` sends no `OpenBrowse` until
  Data is shown: the structure of a slow view can be read without running it.
- The lists are the virtualized table of 6.3 with a delegate of their own over rows held
  in memory (not `FetchRows`). Text is selectable by cell, never cut without a tooltip.
- **Routines.** `Enter`, double-click or `Alt+Enter` on a function or procedure opens a
  center tab with only the DDL view, titled `schema.name(arguments)`; opening it again
  focuses it. `Enter` in the search box still reveals (14.5), since a name there may stand
  for several overloads.
- The saved session is unchanged (18.7): a browse tab returns on Data, and a routine tab
  does not return. Nothing typed is lost.

**Why.** A developer looking at rows is one key away from "is there an index on this?".
Fixed places are learned once.

**Trade-off.** Views show two entries of little use to them. Six words need about
420 px; in a narrower tab the action buttons shrink first (labels, then a menu).

### 19.2 What each view shows

| View | Columns of the list | Left out, on purpose |
|---|---|---|
| Columns | position, name, type, nullable, default, key mark (PK, FK), extra (identity, generated with its expression, auto increment, on update, invisible), collation when not the default, comment | storage, statistics target: in the DDL |
| Indexes | name, columns or expressions in order with `DESC`, unique, method, condition, included columns, size (Postgres), state (invalid, invisible), comment; the one behind a key says which | usage counters: they start at an unknown reset |
| Keys, first group "On this table" | kind, name, columns, target or condition, on update, on delete, state (not validated, not enforced) | Postgres 18 named `NOT NULL`: it is in Columns |
| Keys, second group "Referenced by" | table, name, its columns, columns here, on update, on delete | clones on partitions |
| Triggers | name, timing, events, function or body in one line, enabled | internal ones; clones show as "from `parent`" |
| DDL | 19.4 to 19.6 | |

- An empty list says what was looked for: "No indexes". When the database would not say,
  it says that instead (19.7), never "No triggers".
- **SQLite** reports neither `CHECK` constraints nor constraint names nor the expression
  of a generated column through its pragmas. Keys ends with the line "Checks and
  constraint names are only in the DDL". DBased does not parse the text to guess them.
- The full definition of an index or trigger is its tooltip and what "Copy Definition"
  in the right-click menu copies.

**Summary line**, under the toolbar on Columns, where Data has its status line: kind,
comment, owner, engine, partitions ("12 partitions") and, only where cheap:

| | Size | Rows |
|---|---|---|
| Postgres | exact: `pg_table_size`, `pg_indexes_size`; partitioned: the sum of the leaves of `pg_partition_tree` | "about 1.2 M": `reltuples`; -1 on any leaf means never analyzed, shown as "not analyzed yet" |
| MySQL | "about": `DATA_LENGTH`, `INDEX_LENGTH` | "about": `TABLE_ROWS`, a sample that can be far off |
| SQLite | none: `dbstat` reads every page of the table | none: only `COUNT(*)` knows |

An estimate always says "about". **MySQL caches these numbers for a day** and said 0 rows
for a table with 4. The `SET_VAR` hint is refused for this variable (warning 3637), so the
pool sets `information_schema_stats_expiry = 0` when it connects, next to `autocommit`
(13.1). Tab sessions keep the server's value.

**Why.** The lists answer the questions asked daily and the DDL holds the rest, so no
list needs twenty columns. Serves Simplicity.

**Trade-off.** A size without row count on SQLite, and no usage statistics, are asked for
sometimes; both would be slow or misleading.

### 19.3 Loading, refresh and invalidation

**Decision.** One request per view, sent the first time it is shown, answered whole.

- The UI keeps, per tab and view: not asked, loading, loaded, stale (old content kept),
  failed. Nothing is loaded ahead and no count is shown on a label that was not opened.
- **Reload** asks again for the current view only. **`F5`** (Refresh Metadata) and
  `MetadataInvalidated` mark every loaded view of that connection's tabs stale: the
  visible one reloads in place with the explorer's "refreshing…" marker, the others when
  next shown. A newer request supersedes the one in flight, by request id. These are the
  rules of 4.2 applied to one more holder.
- Data is not reloaded by an invalidation: that would drop staged changes and the place
  in the table. This is today's behavior.
- A failed reload keeps the old content, marked "may be outdated".
- After a disconnect the loaded views stay readable and Reload becomes Connect, as on
  Data. After reconnecting they are stale. A stale browse (13.1) makes them stale too, and
  they then load from the new target.
- **No cancel.** Every request is bounded instead: `lock_timeout` 2 s on Postgres (19.7),
  the busy timeout on SQLite (12.6), and on MySQL a 2 s `lock_wait_timeout` for the request,
  restored after (not tried yet; D4 checks it against a waiting `ALTER`).

**Measured** (server side, on a machine under heavy load, so upper bounds):

| | Content | One view | DDL |
|---|---|---|---|
| Postgres | 10,000 tables, 30,000 constraints | 1-3 ms each; "Referenced by" 15 ms, since `pg_constraint` has no index on the target | 11 queries, 18 ms together, 71 ms the first time |
| MySQL | about 2,200 tables with a foreign key each | 1-2 ms; Keys 13 + 16 ms | 0.5 ms |
| SQLite | 5,000 tables, two foreign keys each | under 0.5 ms; "Referenced by" 110-280 ms, since every table is asked | 2-3 ms, after 230-290 ms once per connection to read the schema |

Over a network the round trips dominate: the DDL of a Postgres table takes about 18 of
them, 0.9 s at 50 ms. The independent queries of a view are therefore **not** merged into
one statement now; *@TODO:* do it if a slow link shows the need.

### 19.4 PostgreSQL DDL: rebuilt from the catalog

**Decision.** The Core reads facts, and a **pure builder** turns them into text. The
server prints every part it can print; DBased writes only the frame around it. Running
`pg_dump` was rejected: it must be installed, be at least as new as the server, and
receive the password.

**One transaction per DDL**, on the pool, in this order:

1. Find the object with a plain join on `pg_class` and `pg_namespace`, never
   `'name'::regclass`, which fails without `USAGE` on the schema. A routine is found by
   `pg_get_function_identity_arguments` under the connection's own `search_path`, the one
   the explorer's text was made with.
2. `BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY`, `SET LOCAL search_path = ''` (every
   name then comes out qualified) and `SET LOCAL lock_timeout = '2s'`.
3. `LOCK TABLE ONLY … IN ACCESS SHARE MODE`, before the first query, for tables when
   `has_table_privilege(oid, 'SELECT')`. It is the lock of any `SELECT`: it makes an
   `ALTER TABLE` wait for these milliseconds. Some `pg_get_*` functions read the current
   catalog and not the transaction's snapshot, which is why `pg_dump` does the same.
   Without the privilege, and for views, the read goes on unlocked. A `NULL` where a
   definition was expected fails the request with "changed while it was read".

**What is rebuilt**, in this order. Names arrive quoted by the server (`quote_ident`,
`oid::regclass`), so DBased needs no word list here. Text is quoted by the builder, with
`E'…'` when it holds a backslash.

| Part | Source | Trap found |
|---|---|---|
| Sequences of `serial` columns, before the table; `OWNED BY` after it | `pg_sequence` through `pg_depend` type `a` | a sequence it does not own is only a default |
| `CREATE [UNLOGGED] TABLE` and columns: type, compression, collation, default, `NOT NULL` | `format_type`, `pg_get_expr(adbin)` | collation and storage only when they differ from the type's |
| Identity with sequence name and options; generated columns | `attidentity`, `attgenerated` | descending sequences have other default limits |
| Constraints, inside the table | `pg_get_constraintdef` | **it leaves out index options and tablespace**: a primary key with `fillfactor` needs `ALTER INDEX … SET` |
| Constraints `NOT VALID` | the same | must be an `ALTER TABLE` after the table |
| `INHERITS`, `PARTITION BY`, `USING`, `WITH`, `TABLESPACE` | `pg_inherits`, `pg_get_partkeydef`, `reloptions` | the TOAST table has its own options (`toast.`) |
| Inherited columns | `attislocal` | only what the child changed: default, dropped default, `NOT NULL` |
| Column settings: statistics, options, storage | `pg_attribute` | **drop options starting with `pg_`**: the server keeps its own `pg_attver` there on every column, and DDL cannot set it |
| Indexes not behind a constraint, their options, `CLUSTER`, replica identity | `pg_get_indexdef` | prints `ON ONLY` for partitioned tables, which is right |
| A partition: a full table, then `ATTACH PARTITION` | `pg_get_expr(relpartbound)` | keeps column order and the names of indexes and keys, which `PARTITION OF` would not |
| Extended statistics, rules, triggers | `pg_get_statisticsobjdef`, `pg_get_ruledef`, `pg_get_triggerdef` | enabled state is separate; a clone is not written, unless its state differs from its parent's |
| Row security and policies | `relrowsecurity`, `pg_policy` | |
| Comments on all of the above | `obj_description`, `col_description` | |
| Owner and privileges, tables, columns and owned sequences (OPEN-26) | `aclexplode` of the ACL minus that of `acldefault` | last, under the line `-- Owner and privileges`; also what was **revoked** from the owner; `NULL` means the default |

Views: `CREATE VIEW … WITH (options) AS` and `pg_get_viewdef(oid, true)`; materialized
views add method, tablespace, `WITH NO DATA`, indexes. Triggers, rules, column defaults,
comments and privileges as for tables. Functions and procedures: `pg_get_functiondef`,
then comment, owner and privileges; the body is the original text.

**What it does not include, because it is not part of the table:** the types, functions,
schemas and roles it uses, and its partitions or child tables, which are tables with DDL
of their own. A muted line says it: "Its 12 partitions are separate tables".

### 19.5 Saying what is missing

**Decision.** The answer carries a list of **gaps**: what the object has that the text
does not. Any gap makes the text incomplete, in three places at once:

- a warning band above it: "This DDL is not complete" and one line per gap;
- the text itself, so that a copy or "Open in New Query" cannot lose it:

  ```sql
  -- INCOMPLETE: this does not recreate everything "public"."orders" has. Missing:
  --   index public.orders_bad_idx is invalid in the database
  ```

- the label: "DDL (incomplete)", once loaded.

Without gaps a muted line says where the text comes from: "Rebuilt by DBased from the
catalog" (Postgres), "From SHOW CREATE TABLE" (MySQL), "As stored in the file" (SQLite).

**Gaps are found in two ways**, so that something unknown is not silently skipped:

1. *Known ones*, each with its own query: typed table (`OF type`, written as a plain
   table), invalid index, foreign key checks switched off (`DISABLE TRIGGER ALL`, which
   even `pg_dump` does not write), privileges granted by someone other than the owner,
   security labels, a partition being detached, membership of an extension.
2. *Everything else that belongs to the table.* Postgres records it in `pg_depend`. What
   is left after removing the kinds the builder handles is a gap, named by the server:

   ```sql
   SELECT DISTINCT pg_describe_object(d.classid, d.objid, 0)
   FROM pg_depend d
   LEFT JOIN pg_class c ON d.classid = 'pg_class'::regclass AND c.oid = d.objid
   WHERE d.refclassid = 'pg_class'::regclass AND d.refobjid = $1 AND d.deptype <> 'n'
     AND NOT (d.classid = 'pg_class'::regclass
              AND (c.oid = $1 OR c.relkind IN ('i', 'I', 'S', 't', 'r', 'p', 'f')))
     AND d.classid NOT IN ('pg_type'::regclass, 'pg_attrdef'::regclass,
         'pg_constraint'::regclass, 'pg_trigger'::regclass, 'pg_rewrite'::regclass,
         'pg_policy'::regclass, 'pg_statistic_ext'::regclass)
   ```

   Publications are found this way today, with no code about them.

**Newer servers.** A new major version can add a property to an object the builder already
handles, which `pg_depend` does not show. `NEWEST_PROVEN_MAJOR` is the highest version on
which 19.9 passes, **18 today** *(2026-12, Postgres 18)*. Above it every DDL has the gap
"PostgreSQL 19 is newer than the versions this was checked on" (OPEN-27). Raising it is a
test run, not an opinion, after reading that version's release notes.

**What Postgres 18 changed** *(2026-12, Postgres 18)*. No new privileges, and nothing new
for indexes, triggers or routines.

| Change | DDL | Lists, grid, copies |
|---|---|---|
| `NOT NULL` is a constraint in `pg_constraint` | on the column, named only when the name is not `table_column_not_null`; `NO INHERIT`; a child's own on an inherited column in `CREATE`; `NOT VALID` by `ALTER TABLE` after it; comments | Columns says "not validated"; the grid treats such a column as nullable, so it identifies no row |
| Virtual generated columns, now the default | `VIRTUAL` or `STORED` always written | Columns says which; read-only in the grid; left out of copied `INSERT`s |
| `NOT ENFORCED` checks and foreign keys | printed by the server | Keys says "not enforced" only, though the catalog also says not validated |
| `WITHOUT OVERLAPS`, `PERIOD` | printed by the server | Keys says "temporal"; "Referenced by" does not |

Two new gaps, both about what a table only inherits:

- a constraint whose name or validation `CREATE TABLE ... INHERITS` would not give again: a
  `NOT NULL` named after a parent other than the first that has one, or left `NOT VALID`.
  This also covers an inherited `CHECK` left `NOT VALID`, on every version;
- a virtual column with another expression than its parent's, in a table with checks: the
  server refuses `SET EXPRESSION` there.

The catalog is read the same way on every version: what 18 added is either absent before it
(`contype = 'n'`) or read through `to_jsonb` of the row.

Line breaks in a name are replaced by spaces inside the comment: otherwise a hostile name
would end the comment and become SQL.

**Why.** Incomplete DDL that looks complete is worse than none: it is copied to another
server and the missing part is noticed in production. Serves No Magic.

**Trade-off.** Some warnings are about details a reader may not care for. They are rare
and each names its reason.

### 19.6 MySQL and SQLite DDL

**MySQL.** `SHOW CREATE TABLE`, `VIEW`, `FUNCTION`, `PROCEDURE`: the server's own text,
untouched, also when it does not name the schema. All of them work as prepared
statements. Names cannot be bound, so they are quoted with backticks through
`QueryBuilder` (13.8). `SHOW` output cannot be cast, and the catalog marks some of it as
binary: read it as bytes, then UTF-8.

- **`SHOW CREATE TABLE` does not include triggers.** Each follows with `SHOW CREATE
  TRIGGER`, in `ACTION_ORDER`, which also preserves `FOLLOWS`: the statement prints
  without it. No `DELIMITER` lines: DBased's splitter does not need them (2.7).
- A trigger or routine created under another `sql_mode` than the connection's gets a
  muted note with that mode, since it can behave differently when created again.
- Account privileges are not part of a table in MySQL and are not shown.

**SQLite.** `sqlite_schema`: the text as it was typed, comments included.

```sql
SELECT type, name, sql FROM main.sqlite_schema
WHERE tbl_name = ? COLLATE NOCASE AND sql IS NOT NULL
ORDER BY CASE type WHEN 'table' THEN 0 WHEN 'view' THEN 0 WHEN 'index' THEN 1 ELSE 2 END, rowid
```

Automatic indexes have no text and are left out: the table's text creates them. **The
stored text of an index or view can end in a `--` comment**, so a `;` put right after it
would be commented out; when the last token is a line comment the `;` goes on the next
line. `ALTER TABLE` rewrites the stored text, so it is always current.

### 19.7 Permissions and failures

| Case | What happens | What is shown |
|---|---|---|
| Postgres, any user | the catalog is readable by everyone, even without rights on the table | the view, complete |
| MySQL, no `TRIGGER` right | `information_schema.TRIGGERS` is **silently empty** | Triggers: "The database does not show triggers to this user"; DDL: a gap |
| MySQL, view without `SHOW VIEW` or `SELECT` | error 1142; `VIEW_DEFINITION` is empty | the server's message |
| MySQL, routine the user may only execute | `SHOW CREATE` answers `NULL` | "The database does not show the source to this user" |
| MySQL, "Referenced by" | lists only tables the user can see | the muted line "Only tables you have access to are listed" |
| Postgres aggregate | `pg_get_functiondef` fails | "An aggregate has no source"; its arguments and result |
| Table locked by an `ALTER` elsewhere | sizes, index, trigger and default text **wait for the lock**; after 2 s, `55P03` | "Another session is changing this table", Retry |
| Size alone fails | it is read last, outside the transaction | the rest, without a size |
| Object gone | the undefined-table error of 13.1 | "no longer exists"; old content kept, marked |
| Not connected | `Connection`, at once; never waits for a connect | Connect |

**When MySQL triggers count as visible:** the list is not empty, or `SHOW GRANTS` (which
includes active roles) has `TRIGGER` or `ALL PRIVILEGES` on `*.*`, on this schema or on
this table, and no `REVOKE` line names the schema. A schema pattern counts only if, with
`\_` and `\%` unescaped, it equals the name. Anything else is "not visible": a wrong
warning is harmless, a wrong "No triggers" is not.

### 19.8 Contract additions (`commands`)

```rust
pub enum DetailObject {
    Relation(TableName),                    // table or view; the Core finds out which
    Routine { schema: String, name: String, arguments: String, procedure: bool },
}                                           // `arguments` as in MetadataItemKind
pub enum DetailSection { Columns, Indexes, Keys, Triggers, Ddl }

pub enum Details {
    Columns { summary: ObjectSummary, columns: Vec<ColumnDetail> },
    Indexes(Vec<IndexDetail>),
    Keys { own: Vec<KeyDetail>, referenced_by: Vec<ReferenceDetail>, limits: Vec<DetailLimit> },
    Triggers(Vec<TriggerDetail>),
    Ddl(Ddl),
    Unavailable(DetailUnavailable),         // an answer, not a failure
}
pub enum DetailLimit { ChecksOnlyInDdl, OnlyVisibleTables }
pub enum DetailUnavailable { NotApplicable, TriggersHidden, SourceHidden, Aggregate }

pub struct ObjectSummary {
    pub kind: RelationKind,                 // Table, Partitioned, Partition, View,
                                            // MaterializedView, Virtual
    pub comment: Option<String>, pub owner: Option<String>, pub engine: Option<String>,
    pub partitions: u64,
    pub size: Option<ObjectSize>,           // { table_bytes, index_bytes, exact: bool }
    pub rows: RowEstimate,                  // About(u64), NotAnalyzed, Unknown
}

pub struct Ddl {
    pub sql: String,                        // starts with the INCOMPLETE comment if there are gaps
    pub origin: DdlOrigin,                  // Rebuilt, Server, AsTyped
    pub gaps: Vec<DdlGap>,
    pub notes: Vec<DdlNote>,                // SeparatePartitions(u64), SeparateChildren(u64),
}                                           // SqlMode { object, mode }
pub enum DdlGap {
    NewerServer { major: u32 }, TypedTable { type_name: String }, InvalidIndex { name: String },
    ForeignKeyChecksOff, OtherGrantor, SecurityLabel, DetachPending { parent: String },
    Extension { name: String }, TriggersHidden,
    Other { description: String },          // named by the server
}

// Command
LoadDetails { request: RequestId, connection: ConnectionId,
              object: DetailObject, section: DetailSection },
// Event: the terminal event of LoadDetails when it did not fail
DetailsLoaded { request: RequestId, details: Details },
```

`ColumnDetail`, `IndexDetail`, `KeyDetail`, `ReferenceDetail` and `TriggerDetail` hold the
fields of 19.2 as plain strings, flags and lists. What a sentence is made of (kinds,
states, limits, gaps) is an enum, so the UI translates it (6.6). Text inside the SQL is
English and comes from the Core.

- **Core.** The dispatcher spawns it like `LoadColumns`. `Driver` gains
  `details(&DetailObject, DetailSection) -> Result<Details, CoreError>`, by default
  `NotImplemented`. A routine has only `Ddl`; other sections are `NotApplicable`.
  The Postgres builder is `drivers/postgres/ddl/{facts,build,gaps}.rs`: `build` is pure.
- No environment confirms it (16.3) and it never invalidates metadata: it only reads.
- **FakeCore** answers from its catalog and overlay: `public.users` complete, with a
  primary key, an index, a trigger and `Rebuilt` DDL; `public.orders` a foreign key to
  `users`, so both directions exist; `sales.invoices` an invalid index, so its DDL has a
  gap and the comment; `active_users` a view, Keys `NotApplicable`; the two `order_total`
  overloads different sources; MySQL `TriggersHidden` on `sales.invoices`; SQLite `notes`
  as typed, with `ChecksOnlyInDdl`. `create table x` then a reload finds `x`, and
  `drop table` makes it fail. `public.sleep` never answers until the disconnect, for the
  loading state. `with_failing_details(connection)` answers `RequestFailed`.

### 19.9 The proof: a round trip

**Decision.** The DDL is right if running it in an empty place gives the same object, as
judged by someone else. Integration test, Postgres:

1. Database A gets the shared base (schemas, roles, types, functions, referenced tables)
   and the corpus. Database B gets only the base. Same schema names in both, so the text
   can be compared.
2. For each object, in dependency order: build its DDL in A, split it with `dbased-sql`
   and run it in B, statement by statement.
3. **Same text:** the DDL built in B equals the DDL built in A, byte by byte. This covers
   order, but the builder is blind to what it does not read.
4. **Same judge:** `pg_dump --schema-only -t` of both, from the server's own image, is
   equal as sorted lines without comments and the `\restrict` lines. This is the
   independent check; sorting hides order, which step 3 covers.
5. **No silence:** if step 4 differs, the DDL must have a gap, and each gap of the corpus
   must be reported. A difference without a gap fails the test.

The corpus has, at least once, every row of the table in 19.4 and every gap of 19.5, with
quoted, mixed-case and reserved names, quotes in names and in comments, and a backslash
default. A new Postgres feature enters by adding a line to it.

*Prototype run (2026-12, a script, Postgres 17.12).* 22 tables and views: 17 without gaps,
all equal in steps 3 and 4; 5 with a gap, each reported (typed table, invalid index, other
grantor, publication, foreign key checks off). Three of those five differed in `pg_dump`;
it does not see the other two. The prototype first printed `pg_attver` and a wrong
compression name: comparing the two texts found the first, running it the second.

*Not exercised yet:* the splitting by `dbased-sql` (the script used `psql`), the lock of
19.4 together with the builder, `lz4`, tablespaces, other table access methods, and the
gaps for a newer server, security labels, extensions and a pending detach. D3 covers them;
a rule with several commands in parentheses is the case to watch in the splitter.

**MySQL and SQLite** use steps 1 to 3 and compare the text the server returns: 5 tables
with 2 triggers, and 6 objects of a file with a virtual table, came out identical. MySQL
compares triggers in `ACTION_ORDER`. SQLite runs in the default suite, without Docker.

### 19.10 Implementation plan

One pull request per step. After D1 everything but D7 and D8 can run in parallel.

| Step | Needs | Parallel with |
|---|---|---|
| D1 contract and fake | E1 of 18.8 merged, same files | |
| D2 Postgres lists | D1 | D3 to D6 |
| D3 Postgres DDL | D1 | D2, D4 to D6 |
| D4 MySQL, all | D1 | D2, D3, D5, D6 |
| D5 SQLite, all | D1 | D2 to D4, D6 |
| D6 UI: views and lists | D1; after E10, which adds "Not loaded" browse tabs | D2 to D5 |
| D7 UI: DDL view and routines | D6 | D2 to D5 |
| D8 contract test, manual run | all | |

1. **D1.** 19.8 types, command, event, fake; the drivers answer `NotImplemented`. *Tests:*
   one terminal event per request; the fake's list above; unknown and closed connections.
2. **D2.** `drivers/postgres/details.rs`. *Tests (integration):* each field of 19.2 on the
   corpus of 19.9; composite keys keep their order; clones on partitions are left out of
   "Referenced by"; a user without rights gets the same lists; a table locked by another
   session fails after 2 s, and Columns loads without a size when only the size fails.
3. **D3.** The builder and the gaps. *Tests:* unit, literal text per row of 19.4; the
   comment with a line break in a name; the round trip; a role without `SELECT`; an
   `ALTER TABLE` waits during the read and works after it; functions, overloads, a
   procedure with `BEGIN ATOMIC`, an aggregate.
4. **D4.** *Tests:* the round trip; the rights table of 19.7 with a user per row, one
   through a role; an escaped schema pattern; a table filled just before shows a row
   estimate that is not 0; functional, prefix, invisible, full-text and spatial indexes.
5. **D5.** *Tests:* the round trip; trailing comments; a renamed table; composite foreign
   keys and one without target columns (it means the primary key); a virtual table.
6. **D6.** `browse_panel/{views,details}.rs`, `state/details.rs` (pure). The keys of 19.1.
7. **D7.** `EditorState` with `Editor::readonly` (gpui-component 0.9.1 has it) and SQL
   highlighting, the band, Copy, Open in New Query; `routine_panel.rs`. DDL over the size
   limit of 6.1 is shown without highlighting.
8. **D8.** The scenarios of the contract test (11.4), against FakeCore and SQLite in the
   default suite and Postgres with `integration`; a manual run on the dev databases.

**Acceptance tests** (FakeCore, real keymap, D6 unless marked):

- Open `public.users`, `Alt+4`: one `LoadDetails` for Keys, no other. Back and forth
  sends nothing more. `Alt+1` finds the same row selected and the same staged change.
- `Alt+Enter` in the explorer opens Columns and sends no `OpenBrowse`; `Alt+1` sends one.
- `Alt+Enter` on a table already open focuses its tab and shows Columns.
- `create table audit (…)` in another tab: the visible view reloads once, a loaded hidden
  one when shown, one never opened stays unasked. Data does not reload.
- A failed reload keeps the list and shows "may be outdated"; Reload clears it.
- Disconnect, then `Alt+3`: the loaded list is there, one never loaded offers Connect.
- `Enter` on the foreign key of `orders` opens `users` on Keys.
- A late answer after a newer request, or for a closed tab, is ignored.
- Keys of `active_users` says why it is empty; `Alt+6` still opens DDL.
- `Ctrl+S` on Columns applies nothing, with changes staged on Data.
- D7: `sales.invoices` shows the band and "DDL (incomplete)"; Copy and Open in New Query
  carry the comment, and the new tab runs nothing by itself. `public.users` shows neither.
- D7: the two `order_total` overloads open two tabs with different text.
- D7: typing in the DDL view changes nothing; selecting and `Ctrl+C` work.
- Both languages: every gap, limit and unavailable reason has a text (6.6).

---

## Part 20 — Query History *(new 2026-12)*

For version 0.2: **find SQL I ran before, on any day, and have it back in a tab.** It is
not an audit log (OPEN-29) and not a store of results. Serves UX First. Not in the first
version: favorites and names, export, syncing, filters by date or outcome, results in
the search box (14.2), clearing one connection.

Everything not named here carries over: the state directory and privacy of Part 18, one
terminal event per request (11.1), user SQL split in the Core (11.2). The SQL below was
tried on SQLite 3.40.1 from Python; the bundled one is 3.51.3 (H3 checks it there).

### 20.1 What an entry is

**Decision.** One entry per **run** (one `Execute`), not per statement. A script comes back
as the script it was, and one with 5,000 `INSERT`s is one entry.

| Recorded | Not recorded |
|---|---|
| Run current: the statement. Selection and Run all: that text, trimmed | Row edits (13.6), browse, explorer, search and autocomplete queries: the user did not type them |
| Completed, failed and cancelled runs, once a statement was sent | A run refused before that: no connection, not confirmed (16.3), cancelled first. Its text is still in the tab |
| | CSV export: it repeats a statement that was run |
| | Text over 256 KB, and SQL that seems to hold a password (20.5) |

- **Never cut.** A text is kept whole or not at all: half a `DELETE` could lose its `WHERE`.
- **Facts kept:** start time (UTC), connection id and name, database, duration of the
  whole run, number of statements, outcome and, if it stopped, at which statement; the
  error's message (no detail or hint, at most 1,000 characters). Rows only for a run of one
  statement, returned or affected, as its result tab says.
- **Database:** the connection's; on MySQL the tab's current one when the run starts (the
  one 15.3 follows); on SQLite the file name without its path.
- **Repeats are one entry.** The same text on the same connection (id and name) and
  database updates it: the facts become those of the run that ended last, its count grows,
  and it moves up. Comparison is exact, spaces included.

**Trade-off.** An earlier failure of the same text is overwritten by the later success, and
a statement inside a long script is found as that script, at its place (20.2).

### 20.2 Where it is

**Decision.** A dialog like the search box (14.1), opened with **`Ctrl+Shift+H`** (Cmd on
macOS), the View menu after Search, or the palette ("Query History"). No panel and no
toolbar button: it is used for seconds, and nothing is added to the idle screen.

```
 [ search…                                     ]  [ All connections v ]
   select * from orders where status = 'late'    shop-prod [PROD]  14:03
 ! update customers set region = …               shop-dev          13:58
   -- monthly report  select …                   shop-prod [PROD]  2026-12-24 09:12
 ──────────────────────────────────────────────────────────────────────
   select * from orders
   where status = 'late'
   shop · 1,204 rows · 35 ms · run 12 times
 ──────────────────────────────────────────────────────────────────────
 [Open in New Query] [Copy] [Delete]                      Clear History…
```

- **One line per entry:** a mark only when it failed or was cancelled (with a tooltip), the
  SQL with line breaks and runs of spaces as one space, the connection with its environment
  (16.2), the time. Today shows only the time, other days date and time.
- **Below the list, the highlighted entry:** at most eight lines in the code font, starting
  at the first match, then one line of facts, or the error. A script says "12 statements",
  or "stopped at statement 5 of 12". When a match is further in than the row shows, the
  row starts at the matching line, after "…".
- Width 860 px, limited to the window. The list is upstream's virtualized `List` (6.3),
  with `load_more` for the next page.

| Key | Does |
|---|---|
| typing | searches; the newest entry is highlighted |
| `Up`, `Down` | move |
| `Enter`, click | open in a new query tab, and close the dialog |
| `Ctrl+Shift+C` | copy the whole SQL; the dialog stays |
| `Shift+Delete` | delete the entry, without a question; the next one is highlighted |
| `Tab` | to the connection filter, then the buttons |
| `Esc` | clears the text, then closes |

A right-click on a row has the same three actions. The two keys are bound in
`HistoryDialog > Input`, deeper than the input's own `Shift+Delete`.
`Ctrl+Shift+H` is free in the registry and in the pinned gpui-base and gpui-component;
plain `Ctrl+H` is not, it is the editor's Replace.

**Opening never runs and never connects.** It is `reopen_tab` of 18.4 with a new `SavedEditor`:
the text, the cursor at the first match, else at the start. Running it then asks as any
other run (16.3).

- **The connection is matched by id and name,** the rule of 18.4. Without a match the tab
  says "unknown connection" and the user picks one.
- **Renamed** in DBased: the Core renames its entries too, so they still match. A run that
  was going on meanwhile, or a rename by hand in the file, keeps the old name.
- **Deleted:** its entries stay, muted, and the filter still lists it (OPEN-32).
- **A MySQL `USE` is not repeated:** the tab starts on the connection's database. The line
  of facts shows the one used.

**States.** Empty: "Nothing yet. What you run appears here." No match: "No runs match".
Off: "History is off", with a button to the settings. Failed: the reason and Retry.
Clear History asks first; it is also in the settings, and is not a registry action.

### 20.3 Search

**Decision.** `LIKE`, not FTS5. The text is split at spaces and an entry must contain
every word, anywhere, in any order. `%`, `_` and `\` are escaped; nothing has a special
meaning. At most 500 characters are used. Newest first, always.

| 10,000 entries, median of 7, warm | 5 MB of SQL | 51 MB of SQL |
|---|---|---|
| First or next page, 101 rows, also by connection | 0.1 ms | 0.2 ms |
| One word that matches nothing (reads everything) | 5 ms | 22 ms |
| Two words, the first common, no match | 10 ms | 39 ms |
| Is it a repeat? | 0.01 ms | 0.01 ms |
| Finding what is over the limits | 9 ms | 9 ms |
| One write, p95 | 0.07 ms | 0.06 ms |

An FTS5 index with `trigram`, the tokenizer that finds parts of `order_id`, took
87 MB for 46 MB of text and 4 s to build, and cannot find two letters. The limits of 20.5
make it unnecessary.

**Trade-off.** Upper and lower case are the same only for ASCII letters: `AÇÃO` does not
find `ação`.

- **Pages** hold 100 entries or 1 MB of SQL, whichever comes first, at least one. The next
  page starts after the last entry's (time, id), so entries added meanwhile shift nothing;
  the UI drops an id it already has.
- The UI searches 100 ms after the last key, with **one request at a time**: while one is in
  flight only the newest text waits.

### 20.4 Storage

**Decision.** One SQLite file shared by all running copies of DBased:
`<state dir>/dbased/history/history.db`, beside the session of 18.2. *(This replaces "app
data directory" in 5.2: XDG names history as state, and Windows must not roam it.)*

```sql
create table runs (
  id integer primary key autoincrement,
  ran_at integer not null,               -- start, ms since 1970, UTC
  run_count integer not null default 1,
  connection_id integer not null,
  connection_name text not null,
  database_name text,
  statements integer not null,
  stopped_at integer,                    -- 1-based; null when it completed
  elapsed_ms integer not null,
  rows_returned integer,
  rows_affected integer,
  outcome integer not null,              -- 0 completed, 1 failed, 2 cancelled
  error text,
  size integer not null,                 -- bytes of sql
  sql text not null
) strict;
create index runs_by_time on runs (ran_at desc, id desc, size);
create index runs_by_connection on runs (connection_id, connection_name, ran_at desc, id desc);
create index runs_by_text on runs (connection_id, size, substr(sql, 1, 64));
```

A repeat is found with `connection_id = ? and size = ? and substr(sql, 1, 64) = substr(?, 1, 64)`
and then the full comparison (`database_name is ?`), so no hash is needed. Look-up and write
are one `BEGIN IMMEDIATE` transaction, so two copies cannot both insert it.

- **Pragmas:** `journal_mode = WAL`, `synchronous = NORMAL`, `secure_delete = ON`,
  `busy_timeout` 2 s. WAL is asked for after opening; where the disk cannot do it
  (some network homes) the answer or error is ignored and the default mode stays.
- **Privacy of deletes.** Deleted text was still in the `-wal` file until a checkpoint:
  delete and clear end with `wal_checkpoint(TRUNCATE)`, clear runs `VACUUM` before it.
  In the trial no byte of a deleted text was left in any file after it. If another copy is reading, the checkpoint
  stays incomplete; it is tried again after the next write and on closing.
- **Migrations:** `user_version`, read inside `BEGIN IMMEDIATE`; each version is one step
  forward, in that transaction. sqlx's `migrate` feature is not needed.
- **Queries** use fixed text and bound values through sqlx's `QueryBuilder`, never
  `AssertSqlSafe`. Statement logging is off (`disable_statement_logging`).
- **Permissions:** the directory `0700`; the file is created empty with `0600` before SQLite
  opens it, and `-wal` and `-shm` take the same. Windows: the profile's own, as in 18.6.
- **Local time** comes from SQLite (`strftime(…, 'localtime')`): no date library.

**One task in the Core,** like the session's, owns the only connection and takes jobs in
order from one bounded channel (64). It opens the file at its first job, so startup does
not wait for it.

- **A run is written once, when it ends.** The tab copies the text and uses `try_send`
  just before the terminal event, so a search sent after that event finds the run. It
  never waits: with the channel full the entry is lost, and counts as not saved.
- Waiting runs are written together in one transaction. A failed write is not repeated.
- Everything else (the password check, the setting, the limits) happens in the task.
- **Shutdown:** the dispatcher drops its sender first and each tab drops its own when it
  has ended, so the runs cancelled by quitting are still written.

**What is lost.** Kill DBased, and the runs in progress and those of the last few
milliseconds are missing; nothing written before is. A power cut can also lose the last
runs before a checkpoint, without damage (`NORMAL`). The text itself is in the saved
session (18.3).

**When something is wrong.** A query never fails or waits because of the history.

| Found | Result |
|---|---|
| Damaged, or not a database (`CORRUPT`, `NOTADB`), at any moment | Closed, renamed to `history.broken-<time>.db` with its `-wal` and `-shm`, a new one started; once per run of the app. The dialog says so, with the path |
| The same, but the rename fails (Windows, another copy has it open) | No history until the next start |
| A newer `user_version` | Left untouched; no history in this run |
| Locked for more than 2 s, disk full, no permission | These runs are not saved; a search or delete fails with the reason |
| No state directory | No history; the dialog says why |

A failed write shows only in the dialog, as one line: "The last runs were not saved: disk
full", until a write works. No notice and no status bar text, unlike the session, since
nothing typed is lost. The log gets the reason, never the SQL.

### 20.5 Privacy and limits

**Decision.** On by default, on this computer only, in plain text like the session (18.6).

- **Settings, "Keep a history of what I run"** (`[history] keep`), next to the session's
  switch, with the line "Up to a year. SQL that seems to hold a password is not kept." and
  **Clear History…**. Turning it off says what will be deleted, then writes the setting
  and deletes every entry and all `.broken` files. Clearing deletes the same.
- **The task reads the setting before each write.** So a second copy of DBased, or an
  edit by hand, stops recording at once. An edit by hand deletes nothing. An unreadable
  file keeps the last known value, at first "on" as in 18.6.
- The two switches are independent: a tab and a year of runs are different things to keep.
- **Passwords.** `dbased_sql::may_hold_password(script, dialect)`, pure; comments do not
  count, except MySQL's `/*! … */`, which the server runs; the body of `$$ … $$` is read as
  SQL too. If any statement matches, the
  whole run is left out (OPEN-30):

  | Matches | For example |
  |---|---|
  | the word `IDENTIFIED` | MySQL `CREATE USER … IDENTIFIED BY '…'` |
  | a word or quoted name ending in `PASSWORD`, then optionally `=` (`:=`, `==`) or `(`, then a string | `ALTER ROLE … PASSWORD '…'`, `SOURCE_PASSWORD = '…'`, `where password = '…'` |
  | `SET PASSWORD FOR` an account, then `=` and a string | MySQL `SET PASSWORD FOR 'u'@'h' = '…'` |
  | a string holding `password=` or `pwd=` (spaces allowed), or `://name:secret@` (the name may be empty) | `CREATE SUBSCRIPTION … CONNECTION '…'`, `dblink` |

  *Honest limit:* `insert into users (password) values ('…')` is kept. It prevents
  accidents, it does not find secrets.
- SQL and error text have no `Debug` output but their length, and are never logged.
- **Limits, fixed** (OPEN-31): 90 days since the last run (365 until 2026-12-27, product owner), 10,000 entries, 50 MB of SQL.
  The oldest go first, at the first write after a start and then every 100 writes.

**Why no setting for the limits.** Nobody should have to think about them. Simplicity.

### 20.6 Contract additions (`commands`)

```rust
pub struct HistoryId(pub i64);

/// In the computer's time zone; the UI writes it in the user's language.
pub struct LocalTime { pub year: i32, pub month: u8, pub day: u8, pub hour: u8, pub minute: u8 }

pub enum HistoryOutcome {
    Completed,
    Failed { statement: u32, message: String },    // 1-based
    Cancelled { statement: u32 },
}
pub enum HistoryRows { Returned(u64), Affected(u64) }

/// `Debug` prints only the length of the SQL and of the message.
pub struct HistoryEntry {
    pub id: HistoryId,
    pub sql: Arc<str>,
    pub ran_at: LocalTime,
    pub run_count: u32,
    pub connection: SavedConnection,               // 18.7
    pub database: Option<String>,
    pub statements: u32,
    pub elapsed: Duration,
    pub rows: Option<HistoryRows>,
    pub outcome: HistoryOutcome,
}

pub struct HistoryCursor { pub ran_at_ms: i64, pub id: HistoryId }
pub struct HistoryQuery {                          // `Debug` hides `text`
    pub text: String,
    pub connection: Option<SavedConnection>,
    pub after: Option<HistoryCursor>,              // None: the first page
}
pub struct HistoryPage {
    pub entries: Vec<HistoryEntry>,
    pub next: Option<HistoryCursor>,               // None: the last page
    pub connections: Vec<SavedConnection>,         // first page only: all, latest used first
    pub now: LocalTime,
    pub notice: Option<HistoryNotice>,
}
pub enum HistoryNotice { NotSaved(HistoryProblem), Replaced { broken: PathBuf } }
pub enum HistoryProblem { Storage(StorageProblem), Busy, NewerVersion, Damaged }

// Command; the last three end with RequestCompleted or RequestFailed:
SearchHistory { request: RequestId, query: HistoryQuery },
DeleteHistoryEntry { request: RequestId, id: HistoryId },   // an unknown id completes
ClearHistory { request: RequestId },
SetHistoryKeeping { request: RequestId, enabled: bool },    // off also clears
// Event: the terminal event of SearchHistory when it did not fail
HistoryLoaded { request: RequestId, page: HistoryPage },
// ErrorKind gains HistoryStorage(HistoryProblem)
```

- No event announces a new entry: the dialog reads when it opens.
- `Execute` is unchanged. In the Core `PendingExecute` gains what the entry needs
  (connection name, database, the recorded range), filled by the dispatcher, which knows
  the target; the tab adds time, rows and outcome.
- `SetHistoryKeeping` writes the setting before deleting. If only the deletion fails, the
  history is off and the request fails with the reason; the UI then says that the old
  entries are still there and offers Clear.
- The UI reads `[history] keep` itself before the first frame, like other settings (5.2).
- `CoreDependencies` gains `history_directory: Option<PathBuf>`; `None` records nothing and
  fails every search, so no test touches the user's file.
- **FakeCore** keeps entries in memory by the same rules (repeats, order, words, password
  check, rename, pages of 100). Its clock starts at 2026-12-26 09:00 and moves one minute
  per run; a run takes 5 ms. `with_history()` has eight entries for screenshots: two days, a
  failure, a cancelled run, a script, a repeat, a deleted connection, a production one.
  `with_generated_history(count)`, `with_failing_history()`.

### 20.7 Performance and acceptance

**Budgets,** release build: recording adds under 0.1 ms to a run; a search of the full 50 MB
answers within 100 ms; the dialog opens in one frame and shows the first page within 50 ms;
scrolling it stays in the 6 ms of a frame. The two Core figures are ignored timed tests, like
14.8's.

**Acceptance tests** (FakeCore, UI, real keymap, unless marked):

- Run, `Ctrl+Shift+H`: the run is first. `Enter`: a new tab has the exact text on the same
  connection; no `Execute` and no `Connect` was sent.
- From the editor, a grid and the explorer the shortcut opens it; not over another dialog.
- The same text twice is one entry, "run 2 times"; with another space it is two.
- A script of three that fails at the second: one entry, "stopped at statement 2 of 3", and
  its message. Applying row edits, browsing and exporting add nothing.
- `orders late` finds a text with both words in any order; `100%` finds only `100%`.
- Typing five letters quickly sends at most two searches; a late answer never replaces a
  newer one. Scrolling to the end of 250 entries shows each once.
- Filter by a connection, also a deleted one. Its entry opens as "unknown connection". After
  a rename in DBased an old entry opens bound.
- `Ctrl+Shift+C` copies all lines; `Ctrl+C` still copies the search text. `Shift+Delete`
  removes the entry, also after reopening.
- Turning it off asks, clears and stops recording; the dialog says it is off.
- Core, with temporary directories and the real SQLite: every row of the table in 20.4; the
  permissions on Linux; each limit; a restart keeps all; a deleted, a cleared and a
  password text are in no file of the directory, byte by byte; two tasks on one file, 1,000
  runs each, lose none; one turns it off and the other stops; a process killed after a run
  ended still has it; `Debug` of commands and events has no SQL.
- Core: with the file locked by someone else, a run ends as fast as without history; runs
  cancelled by a shutdown are written.
- Both languages (6.6): every state, notice and problem has a text; pt-BR writes `24/12/2026`.
- Manual, Windows: file under `%LOCALAPPDATA%`; two copies open; clear with both open; a
  damaged file; local time.

### 20.8 Implementation plan

One pull request per step. "D" are the steps of 19.10.

| Step | Needs | Parallel with |
|---|---|---|
| H1 contract and fake | D1 merged: same files | D2 to D5, H2 |
| H2 password check | nothing | everything |
| H3 Core: the store | H1 | all D, H5, H6 |
| H4 Core: recording and wiring | H2, H3 | D2 to D7, H5, H6 |
| H5 UI: the dialog | H1 | D2 to D5, H3, H4; D6 with care |
| H6 UI: the settings | H1 | all but H5's locale lines |
| H7 proof | all H | D8 |

1. **H1.** 20.6 in `commands/src/{history,command,event,error,lib}.rs`,
   `fake/{history,mod,contract}.rs`; the arms the compiler asks for in
   `core/service/dispatcher.rs` (`NotImplemented`) and `ui/state/ui_state.rs`. The fake uses
   H2 when merged. *Tests:* one terminal event per request; the fake's rules.
2. **H2.** `sql/src/password.rs`, `lib.rs`. *Tests:* a row per example and dialect, comments,
   `password_hash = 1` and `order by password` do not match.
3. **H3.** New `core/src/history/{mod,schema,queries}.rs`; `service/store/mod.rs` for the
   setting. *Tests:* the Core list of 20.7 that needs no tab.
4. **H4.** `core/service/history_task.rs`, `tab.rs`, `dispatcher.rs`,
   `dispatcher/connections.rs` (rename), `service/mod.rs`, `app/src/main.rs`. *Tests:* the
   rest of the Core list.
5. **H5.** `ui/history_dialog.rs`, `state/history.rs` (pure: pages, one request at a time,
   row text, first match), `registry.rs`, `actions.rs`, `menus.rs`, `workspace.rs`,
   `workspace/palette_actions.rs`, `locales/*.yml`, a screenshot scenario.
6. **H6.** `ui/settings_dialog.rs`, `settings/{mod,store}.rs`, `locales/*.yml`.
7. **H7.** The contract test (11.4) on FakeCore and SQLite, the timed tests, the manual run.

**Conflicts with Part 19:** D1 and H1 share `commands` and `fake/mod.rs`, hence the order.
After them D2 to D5 stay in `drivers/`, where the history has nothing. D6 and D7 share with
H5 only added lines in `registry.rs`, `actions.rs`, `menus.rs`, `palette_actions.rs` and
the locales; `browse_panel` is not touched here. H5 and H6 may ship only with H4: until then
the dialog would say "not implemented".

---

## Part 21 — Faster Result Grid *(new 2026-12)*

For version 0.2: **scrolling the grid stays under 6 ms per frame at p95, whatever its
height.** The body of the grid becomes one element of ours that paints its cells; the
header, the scrollbars and the cell editor stay ordinary elements. A cheaper step comes
first; after G4, work stops as soon as the goal is met. Serves Performance First. Nothing the
user can do in the grid changes; Part 22 adds selection on top of it.

### 21.1 Where the time goes

Measured 2026-12-26 on the machine of "Measured", with the release benchmark and a sampler
loaded into it that also timed each frame. Other builds were running. The times below are
from the two quietest runs (load 3.5 to 6), which match the published figures; the shares
are from busier ones, over 450 frames at 8 rows and 300 at 18.

**1. The p95 is one kind of frame.** The benchmark lets the platform present once every 8
frames. The frame drawn right after costs about 45% more, and those alone make the p95:

| ms, p50 / p95 | 7 frames of 8 | The frame after a present |
|---|---|---|
| Grid, vertical | 4.1 / 4.8 to 4.9 | 5.8 to 6.1 / 7.2 to 9.3 |
| Grid, horizontal | 4.0 / 4.9 to 5.0 | 5.8 to 6.5 / 6.6 to 7.5 |

Both kinds spend their time in the same places in the same proportions, so it is no extra
work: the likely cause is cold caches (not proven; the software rasterizer may make it
worse than a GPU would). In real use **every** frame follows a present, so 6 ms, not 4, is the
number to bring down.

**2. The benchmark grid is small**: 8 rows by 11 columns on screen. With the divider dragged
up to show 18 rows, frames took about 1.8 times as long (three alternated pairs, on a
loaded machine). A table tab shows about 28.

**3. Share of a frame, vertical scroll:**

| | 8 rows | 18 rows |
|---|---|---|
| Cells | 37% | 53% |
| of which shaping text that just came in, and painting glyphs | 10% | 11% |
| of which our `render_td` | 0.6% | 0.9% |
| Row shells | 4% | 6% |
| Grid header, scrollbars, wrappers | 11% | 5% |
| Rest of the window, redrawn with every scroll | 33% | 18% |
| End of frame: freeing elements, sorting | 10% | 12% |
| Input and notifying | 5% | 6% |

A cell is three nested elements in gpui-component's `Table` (column wrapper, cell, text),
with an id formatted as a string, a hitbox, two listeners, saved state and a layout pass.
None of it is ours to trim: `TableDelegate` only supplies the innermost one, already bare
text. The rest of the window is redrawn because notifying a view marks its ancestors too;
only cached views (the explorer, the editor's content) are replayed, for about 1%.

### 21.2 The decision

| Option | Saves (estimated from the shares) | Verdict |
|---|---|---|
| Title bar and status bar as cached views | up to 15% at 8 rows, half that at 18 | yes, first: small, and the editor and explorer gain too |
| A cache of shaped lines of our own | at most the few % of looking them up | no: GPUI keeps the previous frame's lines; only new text is shaped |
| Less work in `render_td` | under 1% | no |
| A patched copy of the library's `Table` | a guess: half of what painting saves | no: 3,200 lines to merge again at every upgrade (0.1) |
| **Paint the body ourselves** | 35% at 8 rows, 55% at 18 | yes, second |

**Why the big change is needed.** The cheap step may be enough for 8 rows and cannot be for
18: cost grows with every visible cell. *(2026-12.)* Whatever OPEN-34 says, G4 is also needed to
select ranges (Part 22).

**What to expect.** For the frame after a present, at p50: from about 6 ms to 3 or 4 at 8
rows, and from about 10.5 to 4 or 5 at 18. The p95 of a tall grid may still land close to
6 ms, which is what G5 is held for.

**Trade-off.** About 800 lines of ours replace a maintained component, and we own its
details: hit testing, hover, resizing, accessibility. That is the trigger 6.3 named, and
gridlines of text are the simple case: fixed row height, one line per cell.

### 21.3 The painted body

- **`Grid`**, an entity with what the panels use of `TableState` today and the same method
  names (`selected_cell`, `set_selected_cell`, `selected_row`, `clear_selection`,
  `scroll_to_row`, `fit_col`, `delegate`), emitting `DoubleClickedCell` and
  `RightClickedCell`. `GridDelegate` keeps the window cache, fetching, staging and fitting.
- **`GridBody`**, a GPUI `Element` as large as all the rows, inside a plain scrolling `div`
  with one `ScrollHandle` for both axes. GPUI keeps the wheel, the clamping and the axis
  lock; the scrollbar and `SmoothScroll` take that handle as they are.
- **Prepaint:** visible rows by division, visible columns by binary search over running
  widths; then `visible_rows_changed` and the load-more check, as the `Table` does. One
  hitbox for the whole body. If the edited cell is on screen, its `Textarea` is laid out
  at the cell's bounds.
- **Paint**, clipped to the body: stripes, row colors and lines; then per cell its marks and
  its text (`shape_line`, `ShapedLine::paint`), clipped to the cell only when wider than it;
  then the selection; then the editor.
- **Pure arithmetic** (cell under a point, bounds of a cell, visible columns, offset that
  reveals a cell, page size) lives in `state/grid_layout.rs`, tested without a window.

**What must survive, and how:**

| Today | In the painted grid |
|---|---|
| Click selects a cell; again, its row; header click, its column | one listener finds the cell; same rules, press and release in the same cell |
| Arrows, `Home`, `End`, page keys, `Escape` | same key context (`DataTable`) and library actions, so keymap, registry and menus do not change |
| `Ctrl+C`, typing, `F2`, `Alt+Delete` and the other panel keys | untouched: they read the selected cell |
| Double-click edits, right-click menu and its outline | the two events above, same panel code |
| In-place editor; a blur stages the text | the same `Textarea` entity; not drawn when scrolled away, as today |
| Staged, new, deleted and rejected colors | quads with the same theme colors; strike-through and italic in the text run |
| NULL and DEFAULT in muted italic; numbers to the right | text run and alignment |
| Loading cells | the same muted bar, no shift |
| Row hover | redraw only when the hovered row changes |
| Header, key mark and its tooltip | elements, visible columns only, reading the same offset |
| Column resize with edge scrolling, double-click fits, "Autosize all" | handles stay elements in the header; `fit_column` unchanged |
| Horizontal and smooth scrolling | the shared handle; 6.5 unchanged |
| Fetching by window, load more, held while editing | same calls, same thresholds |
| Truncation | cut at the cell's edge without a mark or tooltip, as today |
| Long and multi-line values | unchanged: one line, 512 characters, control characters as spaces (`display_value`), whole value on copy |
| Theme, font size, language | nothing is kept between frames, so the next one is right |
| "No rows" | the same element |

- **Hundreds of columns.** Rows cost only what is visible. The running widths are rebuilt when
  a width changes, not on every frame as the `Table` header and rows do now.
- **Very tall results** keep today's limit: offsets are `f32`, so positions get coarse past
  about 16 million pixels (500,000 rows).

**Accessibility, honestly.** Today a screen reader finds the grid, its rows and cells, but
cells have no text (`cell_label` is not implemented). Painted cells are not elements, so the
body reports them itself through `a11y_synthetic_children`, only while a screen reader is
connected: visible cells, with text, row, column and selection. Text is more than today;
structure is less, because GPUI takes such nodes only as a flat list, so cells hang from the
grid and not from their row. It is only what is on screen, a click sent by a screen reader
needs its own handler, and it must be tried with Orca and NVDA: no automated test proves it
usable.

**The structure lists of Part 19** stay on the library's `Table`: short, and with other needs
(a tooltip per cell). They move only if one misses the goal.

**Rollback.** G3 puts both versions behind the same `Grid`. Until 0.2 ships the old one can be
built with the `table-grid` feature of `dbased-ui`, and the grid tests run on both. Going back
is one line; after 0.2 the old one is deleted.

### 21.4 Steps and gates

One pull request per step. **The gate, after each:** `scripts/perf.sh frames` on a quiet
machine (load under 2), old and new binaries alternated three times. Every grid case of G1
under 6 ms at p95 ends the work, but not before G4, which Part 22 needs *(2026-12)*; a step that gains less than half its estimate is taken
out, not built upon.

| Step | Files | Parallel with D6 |
|---|---|---|
| G1 honest numbers | `workspace/perf.rs`, `scripts/perf.sh`, `dev/README.md` | yes |
| G2 cached bars | `workspace.rs` (H5 of 20.8 adds lines there), `workspace/{title_bar,chrome}.rs` | yes |
| G3 our `Grid` in front | `grid.rs` to `grid/{mod,delegate,library}.rs`, `cell_copy.rs`, `smooth_scroll.rs`, `results_panel.rs`, `workspace.rs`, `workspace/edit_menu.rs`, `browse_panel/{mod,editing,context_menu}.rs`, test helpers | **no**: same lines of `browse_panel` |
| G4 painted body | `grid/{body,header}.rs`, `state/grid_layout.rs`, `Cargo.toml` of `ui` | yes, after G3 |
| G5 only if needed: painted header, after S3 of 22.9 | `grid/header.rs` | yes |
| G6 clean up, after 0.2 | `grid/library.rs` deleted, the feature, 6.3 | yes |

1. **G1.** Report frames that follow a present apart, and make them the figure of the goal
   (OPEN-33). Add cases: 18 rows, a table tab, 400 columns, a staged change on screen.
2. **G2.** Two thin views that observe the workspace and draw its bars, cached like the
   explorer. *Tests:* each thing the bars show (transaction, environment, export, window
   buttons) still updates at once; scrolling the grid draws neither.
   *Built (2026-12).* Rule for every bar: what it shows must notify the workspace when it
   changes, or the cached bar keeps the old text. *Measured* on an idle machine, software rendering, three alternated
   runs, median of frames after a present, p50 / p95 in ms: vertical 6.5 / 7.3 to 5.8 / 6.3; 18 rows
   8.6 / 9.4 to 7.6 / 8.0; table tab 6.8 / 7.9 to 6.0 / 7.0. About a tenth, so still over the goal: G4.
3. **G3.** No behavior change, so its gate is "not slower". Goes in before D6 starts or after it
   merges. *Tests:* the ones below, written against the old grid first.
4. **G4.** *Tests:* the same, on both. Screenshots of the scenarios (dev/README.md), old and
   new, compared by eye in both themes and at three font sizes.
5. **G5.** The header is about a tenth of a small frame. Its tooltip and handles would then need
   hitboxes of their own.

**Acceptance tests** (FakeCore, real keymap):

- The existing grid tests (browse, editing, copy, menus, smooth scrolling, palette) pass with
  only their helpers changed.
- By position, through mouse events: click selects that cell after scrolling both ways, also at
  a cell's edges; a second click selects the row; right-click on it opens the menu there; press
  in one cell and release in another selects nothing. *(S3 of 22.9 replaces the second click
  and the last rule.)*
- Dragging a handle changes the width and moves the columns after it; double-click fits.
- Editing, then scrolling away and back: the text is still there; `Enter` stages it; the field
  sits on its cell after a column before it was resized and after a new row was added.
- `End`, then `Home`, on 1,000 columns: the selected cell is on screen. Only visible cells ask
  the delegate for text.
- The same scroll sends the same `FetchRows` with both versions; an idle grid draws no frame.
- With the accessibility tree on, a visible cell has its text and the selected one says so.
- *Pure:* cell under a point and bounds of a cell are inverses, with zero rows, one column, and
  the last partial row.
- Manual: Orca and NVDA; the goal on a 165 Hz display with a GPU (dev/README.md).

**Not verified.** The savings are estimates from shares of samples; no painted body was built.
GPU time, presenting, Windows and fractional scaling are unmeasured.

---

## Part 22 — Grid Selection and Copy *(new 2026-12)*

Product owner, for version 0.2: select more than one cell of a result or table, and copy it
in the form it is needed in. The selection is only positions, so it costs the same for ten
rows and five million; the text is built by the Core, from its own buffer. Serves UX First
and Hidden Power. Not in this version: pasting into the grid, setting many cells at once,
sums of the selection, custom formats, copying rows that are not loaded.

**What others do** (documentation read 2026-12-26). DBeaver: `Ctrl+C` is tab separated;
`Ctrl+Shift+C` opens a dialog of delimiters and quotes; "Copy as" has CSV, DbUnit, HTML,
JSON, Markdown, SQL, source code, TXT and XML. DataGrip: one current "extractor" out of about
fifteen, "Where clause" among them. TablePlus: CSV, CSV with header, JSON, HTML, Markdown and
INSERT. We take what all of them share, plus the `IN` list, and no options dialog.

### 22.1 What can be selected

**Decision.** One selection per grid, always a full rectangle of values once copied:

```rust
// ui::state::grid_selection, pure; indexes are grid rows and columns
pub enum GridSelection {
    None,
    Cells { anchor: (usize, usize), active: (usize, usize) },  // one cell when equal
    Rows { ranges: Vec<Range<usize>>, active: (usize, usize) },     // sorted, never touching
    Columns { ranges: Vec<Range<usize>>, active: (usize, usize) },
    All { active: (usize, usize) },
}
```

- **Several ranges: whole rows or whole columns only.** Picking rows 3, 7 and 9, or only `id`
  and `email`, is daily work. Loose blocks of cells have no obvious shape when copied (Excel
  refuses most of them), so `Ctrl+click` on a cell is a plain click.
- **A row number gutter**, fixed at the left: the target for selecting rows, and the row's
  number (OPEN-36). It shows the position in the loaded rows from 1, `+` on a new row, and is
  as wide as the last number. Adding a row never renumbers the others.
- **The active cell** is the one `F2`, typing and Set NULL act on, with the outline of today.
  The rest of the selection is one translucent fill.
- `Columns` and `All` mean every loaded row and grow as rows arrive; `Cells` and `Rows` do not.
- **Rows outside the window cache** are selected like any other: nothing is fetched to select.
  Rows not loaded cannot be selected. When a table or a truncated result has more, the
  strip says so (22.3).

**Changes under a selection.** Loading more keeps it. When new rows are added or removed the
grid index of every loaded row shifts: the selection becomes its active cell, moved along, or
nothing if that row is gone. A reload, an apply that reloaded, or a new result clears it.

### 22.2 Gestures and keys

| Gesture | Does |
|---|---|
| Press on a cell | selects it at once; dragging to another cell extends |
| `Shift`+click on a cell | extends from the anchor |
| Press or drag on row numbers, on headers | whole rows, whole columns; `Shift` extends, `Ctrl` adds or removes |
| Click on the corner | everything loaded |
| Double-click a cell | edits it, as today |
| Right-click inside the selection | keeps it and opens the menu; outside, selects that cell, row or column first |

| Key (macOS: Cmd for Ctrl) | Does |
|---|---|
| Arrows, `Home`, `End`, page keys | move the active cell, as today; a larger selection becomes that cell |
| `Shift` with any of them | extends |
| `Ctrl+Up` / `Ctrl+Down`, with or without `Shift` | first / last loaded row, same column |
| `Ctrl+A` | everything loaded |
| `Shift+Space` / `Ctrl+Space` | the rows / the columns of the selection |
| `Ctrl+C` | copy |
| `Ctrl+Shift+C` | the Copy As menu, last format highlighted: `Enter` repeats it |
| `Escape` | clears the selection, as today |

- **None of these is bound in the grid today** (`registry.rs`, `actions.rs`, the library's
  `DataTable`). `Ctrl+Up/Down` and `Ctrl+Space` belong to the editor, in its own context. The new
  ones are bound in `DataTable && !Input`, so the field of a cell being edited keeps its keys.
  `Shift+Space` is taken before the panel can read it as typing.
- `Ctrl+Space` can be taken by an input method, and by the system on macOS: "Select Rows" and
  "Select Columns" are also actions of the Edit menu, after Select All, which now works on
  grids.
- **A second click on a cell no longer selects its row**; the gutter does. It would fight with
  dragging and with double-click.
- **Auto-scroll.** Dragging past an edge scrolls both axes by elapsed time: 12 px/s for each
  pixel past the edge, 6,000 px/s at most, ending on release. It cancels a wheel glide, loads
  more of a table as any scroll does, and follows the pointer outside the window.
- **Resizing wins**: a press on a resize handle never selects. When sorting arrives (2.4) it
  gets a button in the header; the click keeps selecting.

**With row editing (Part 13):**

- Pressing elsewhere stages the open field, as today, then selects. `F2`, `Enter` or typing on a
  larger selection reduces it to the active cell and edits that.
- **Delete Row and Revert Row act on every selected row** and their menu entries say how many
  ("Delete 5 Rows", OPEN-37). More than 1,000 rows at once is refused with a notice.
- Set NULL and Set to Default need one cell; with more they are disabled in the menus, and the
  key shows "Select a single cell". Quietly changing only one of them would be worse.

### 22.3 What the strip says

After the row count, only when more than one cell is selected: "3 rows × 2 columns (6 cells)".
With `Columns` or `All` over rows that are not all loaded: "200 loaded rows × 5 columns, more
exist". After a copy, until the selection changes: "Copied 1,200 rows × 4 columns as JSON
(310 KB)" and what was left out (22.5). "Copying…" appears if it takes over 200 ms. No sum,
minimum, maximum or average (OPEN-35).

### 22.4 Copy, and Copy As

**`Ctrl+C`.** One cell: exactly today's behavior and code path (6.4), whole value and no
quotes. More: tab separated without headers, which spreadsheets paste into cells.

**Copy As** is one list: with Headers, CSV, JSON, Markdown Table, SQL INSERT, SQL IN List. It is
a submenu of the right-click menu and of Edit, both right after Copy; `Ctrl+Shift+C` opens it at
the active cell; and each entry is an action of its own, so the palette finds "Copy as JSON".
From the palette it acts on the grid on screen, whose selection survives losing the focus.

- `menus.rs` gains `Entry::Submenu(&MenuSpec)`; the test that every action is in one menu
  counts its entries. IN List is disabled unless one column is selected.
- The menu has no public way to start on an entry: after opening it, `SelectDown` is dispatched
  to it as many times as needed.
- **Remembered:** the last format, for all grids, until the app closes (`UiState`). At first it
  is with Headers. Nothing is saved to disk and there is no setting.

**Left out:** XML, DbUnit, HTML and source code (rare), `UPDATE` (needs a key, and the staged
preview of 13.5 exists), pipes and fixed width (Markdown covers reading).

### 22.5 The formats

Common rules: columns in grid order; line breaks between rows are `\n` on every system and none
follows the last; a value is what the server rendered, never reformatted, never cut; no
protection against formulas, as in 3.3. **"Number"** below means text matching
`-?(0|[1-9][0-9]*)(\.[0-9]+)?([eE][+-]?[0-9]+)?`; `007` and `$1.00` are not numbers.

| | Text, with Headers | CSV | JSON | Markdown |
|---|---|---|---|---|
| Shape | tabs | the writer of 3.3: comma, header, no BOM | `[`, one object per line, `]` | header, `---` (`---:` for numeric columns), rows |
| NULL | empty | empty | `null` | `NULL` |
| Empty text | empty | `""` | `""` | empty |
| Number, float | as rendered | same | digits verbatim, also past 2^53; other text, `NaN` and infinities as strings | as rendered |
| Boolean | `true`, `false` | same | `true`, `false` | same |
| Date, UUID, other | as rendered | same | string | as rendered |
| JSON value | as text | same | embedded as it is | as text |
| Binary | `\x` and hex | same | the same, as a string | same |
| Quoting | see below | 3.3 | `serde_json` | `\|` for a pipe, `&lt;` for `<` |
| Line break in a value | kept, quoted | same | `\n` | `<br>` |

- **Text** quotes a value (`"`, doubled inside) only if it has a tab or a line break or starts
  with `"`, which is what spreadsheets need. NULL and empty text look the same there: use CSV
  to tell them apart.
- **JSON** keeps repeated column names apart: `id`, `id_2`, skipping names already taken.
- **Markdown** escapes nothing else: `*` and `_` keep their meaning when rendered.

**SQL literals** (INSERT and IN list), through `EditDialect::literal` (13.8):

| | Postgres | MySQL | SQLite |
|---|---|---|---|
| NULL | `NULL` | `NULL` | `NULL` |
| Number | bare | bare | bare |
| Not finite | `'NaN'`, `'Infinity'` | none exist | `9e999` |
| Boolean | `true` | `1` | none exist |
| Binary | `'\x00ff'` | `X'00ff'` | `X'00ff'` |
| All else, dates and JSON included | `'…'`, quotes doubled | also `\\`, `\0`, `\Z` | `'…'`, quotes doubled |

They assume default server settings, like the preview of 13.5. INSERT opens with its MySQL
comment when a literal has a backslash; an IN list has no room for one.

**SQL IN list:** `(1, 2, 3)` with the parentheses, broken after 100 characters a line. Repeated
values are written once. NULL is left out, because `IN (NULL)` matches nothing and `NOT IN`
with a NULL rejects every row. The strip counts both ("2 repeated, 1 NULL left out"). With
nothing left the clipboard is untouched and the strip says why.

**SQL INSERT:** one statement per row, names always quoted and with their schema:
`INSERT INTO "public"."users" ("id", "name") VALUES (1, 'Ana');`. One per row, because staged new
rows can differ in columns and a single huge statement hits server limits.

**The table's name is known or visibly missing, never guessed.**

- *Table tab:* the table of the tab. Generated columns are left out and counted in the strip;
  a Postgres identity `ALWAYS` column adds `OVERRIDING SYSTEM VALUE`.
- *Query result:* what the server says each column comes from. All selected columns must come
  from one table, each from a different column of it. The names used are the table's own, not
  the aliases.
- The server's answer is not enough, so the statement is checked too: it must have no `UNION`,
  `INTERSECT` or `EXCEPT` (SQLite reports the first table of a union), and must name the table
  exactly once, not counting `orders.` before a column (a self-join mixes two rows; a SQLite
  view is reported as the table behind it).
- *Anything else* (an expression, two tables, any doubt): `INSERT INTO <table> (…)` with the
  result's column names, and "No single table: replace <table>" in the strip. `<table>` is a
  syntax error in all three databases, so it cannot run by mistake (OPEN-38).

- *SQLite, stricter (2026-12):* it reports the table behind a view, so any second source in the
  statement (a join, a comma, a subquery, a `WITH`) gives `<table>`.
- *Known gaps (2026-12):* MySQL and SQLite do not tell which columns are generated, so an INSERT of a
  query result includes them and fails when run. A connection closed since gives `<table>` on Postgres.

So `select o.* from orders o join customers c …` gives `orders` (not on SQLite), and adding `c.name` gives
`<table>`.

**Staged changes: what is on screen is what is copied.** Edited cells give their new value; rows
marked for deletion are included, since they still exist; new rows come first, as shown. A cell
at Default is empty in text, CSV and Markdown, absent from the JSON object and the INSERT
(`default_values_insert` when all are), and left out of an IN list. Typed text counts as a number or
a boolean only if the column's type is one and the text fits it, else as text.

### 22.6 Where it runs, and its limits

**The Core formats everything but one plain cell.** It already holds every loaded row; the grid
holds shortened text of 4,800 of them. No query runs and no connection is needed, except to look
up a Postgres table name.

- One `spawn_blocking` task per request. It reads 1,024 rows at a time under the read lock,
  writing straight into the text without cloning rows, so a running query keeps appending.
- **Limit: 10 MB of text by default, configurable** (`copy_mb`, Part 24), checked before each value is written, so memory is at most that plus
  one copy in the clipboard. Past it nothing is copied, and the strip says "Too large to copy
  (over 10 MB)" with "Export to CSV" for a query result and "select fewer rows" for a table.
  Never a part of it. *Why 10:* on X11 the toolkit answers a paste in a single request, and the
  X server measured takes 16 MB; past that a paste fails without a word.
- **No progress bar:** the limit bounds the work. A newer copy cancels the one running, and so
  does closing its result.
- **A reload cancels it.** The dispatcher cancels copies of a result before emptying its buffer,
  and the task looks at its token after taking each lock, so old and new rows never mix.
- The clipboard is written by the UI, when the text arrives. Text is never logged.
- **Clipboards.** Windows replaces a NUL character with a space, and a clipboard held by another
  program makes the write fail without an error we can see. On Linux the text can be lost when
  DBased quits without a clipboard manager. Both are the toolkit's, as with one cell today.

**Where a column comes from.** sqlx 0.9 reports it. The driver sends it once, in Core types only;
`ColumnMeta` does not change:

```rust
RowSinkMessage::Origins(Vec<Option<ColumnSource>>),            // after Columns; optional
pub struct ColumnSource { pub table: SourceTable, pub column: SourceColumn }
pub enum SourceTable { Oid(u32), Named { schema: Option<String>, name: String } }
pub enum SourceColumn { Number(i16), Named(String) }
```

- *Postgres:* `relation_id` and `relation_attribute_no`, turned into names on the pool only when
  an INSERT is copied (`Driver::name_source`). A temporary table is `pg_temp`. No connection, or
  no such table any more: `<table>`.
- *MySQL, SQLite:* `Column::origin()`, which joins schema and table with a dot and no quotes. MySQL
  is split at its only dot; more than one, or any dot on SQLite, counts as unknown.

`StoredResult` keeps the columns, the sources, the statement and the `DatabaseKind`.

### 22.7 Contract additions (`commands`)

```rust
pub enum CopyFormat { Text, TextWithHeaders, Csv, Json, Markdown, SqlInsert, SqlInList }
pub struct CopySelection {
    pub rows: Vec<Range<u64>>,        // loaded rows, ascending, not overlapping
    pub columns: Vec<u32>,
    /// Selected columns only: `Insert` per selected new row in grid order, then `Update`s of
    /// selected rows. Never `Delete`.
    pub staged: Vec<RowChange>,
}
pub enum CopyOutcome {
    Ready(CopiedText),
    Nothing { notes: Vec<CopyNote> },  // nothing left to write
    TooLarge { limit: u64 },
    Cancelled,
}
pub struct CopiedText { pub text: String, pub rows: u64, pub notes: Vec<CopyNote> }
pub enum CopyNote { NoSingleTable, GeneratedLeftOut(u32), NullsLeftOut(u64), RepeatsLeftOut(u64) }

// Commands
CopyRows   { request: RequestId, result: ResultId, selection: CopySelection, format: CopyFormat },
CancelCopy { request: RequestId },                  // no-op when not running
// Event, terminal; or RequestFailed
RowsCopied { request: RequestId, outcome: CopyOutcome },
```

`ErrorKind` and `CoreError` gain `UnknownResult` and `InvalidSelection` (no column, an index out of
range, an IN list of several columns).

**FakeCore** computes rows from their index as `FetchRows` does and answers with a first line
`<format> <rows>x<columns>` and then tab separated values, at most 100 rows, staged values
applied. Over 100,000 rows is `TooLarge`; exactly 77,777 stays in flight until `CancelCopy`.
`SqlInsert` of a query result carries `NoSingleTable`. Real formats are tested in the Core only.

### 22.8 Performance and accessibility

- **Selecting changes only what is painted:** one fill per visible range and one outline. The
  selection's edges are found by arithmetic or binary search; no cell is asked whether it is
  selected. A drag notifies only when the cell under the pointer changes.
- **Budget:** a frame of a drag, and a scroll with everything selected, stay under the 6 ms of
  Part 21 and within 0.3 ms of the same frame without a selection. Both become cases of
  `scripts/perf.sh`. `Ctrl+A` on 5,000,000 rows takes under 1 ms.
- **Copying** 100,000 rows of 5 short columns takes under 300 ms, and the UI never waits for it.
  Handing 10 MB to the clipboard, on the UI thread, stays under 50 ms.
- **Accessibility:** everything has a key and a menu entry. The painted body already reports
  visible cells (21.3); each says whether it is selected, the grid says it allows several, and
  row numbers are reported as row headers. Fill, outline and gutter keep WCAG AA contrast for
  the text on them, over staged colors too, in both themes.
- Every text above exists in both languages (6.6), counts with `one` and `other`. Text put in
  the clipboard is never translated.

### 22.9 Implementation plan

**Selection is built once, on the painted body of G4.** The library's `Table` knows one cell, row
or column and offers no place to draw or drag a range, so building it there would be thrown
away. Copying does not have to wait: G3's `Grid` answers `selection() -> GridSelection` in both
versions, and the library one simply never returns more than one cell, row or column.

**Part 21 changes:** G3 and G4 are now needed whatever G2 measures. A build with `table-grid`
keeps Copy As and loses ranges and the gutter.

| Step | Needs | Parallel with |
|---|---|---|
| C1 contract and fake | nothing | G1 to G5, S1 |
| C2 Core: formats | C1 | all G, S1, S2 |
| C3 Core: where a column comes from | C2 | all G, S1 to S3 |
| S1 UI: selection model | nothing | everything |
| S2 UI: copy and Copy As | C1, S1, G3 | G4, C2, C3; not D6, D7 or H5: same registry, menus and locales |
| S3 UI: ranges and gutter | S2, G4 | C3; not G5: same header |
| S4 proof | all | |

1. **C1.** `commands/src/{copy,command,event,error,lib}.rs`, `fake/{copy,mod,contract}.rs`; the arms
   the compiler asks for in `core/service/dispatcher.rs` and `ui/state/ui_state.rs`. *Tests:* one
   terminal event per request; the fake's rules.
2. **C2.** `core/service/copy/{mod,text,json,markdown,sql}.rs`; `export/encoder.rs` moves to
   `service/csv.rs`, shared; `service/results.rs`, `dispatcher.rs`, `dispatcher/browse.rs`. INSERT of
   a query result is always `<table>` until C3. *Tests:* every cell of the tables of 22.5 as
   literal text; the staged rules; the limit at the byte before and after, also with one huge
   value; a reload and a newer copy during a copy; a copy while rows arrive.
3. **C3.** `core/driver.rs`, `drivers/{postgres,mysql}/session.rs`, `drivers/sqlite/{session,values}.rs`,
   `service/{tab,results}.rs`, `service/copy/sql.rs`, and `sql/src/source_table.rs` for the check of the
   statement. *Tests:* alias, renamed column, join with one and with two tables selected,
   self-join, union, view, subquery, CTE, expression, the same column twice, a dot in a name,
   a temporary and a dropped table, per database. *Integration:* on the type matrix of 2.5,
   running the copied INSERTs into an empty copy of the table gives equal rows, and each IN
   list of keys finds its rows.
4. **S1.** `ui/state/grid_selection.rs`. *Tests:* every gesture and key of 22.2 as a pure step, at
   the edges, with zero rows, one column and shifting new rows; `CopySelection` from it.
5. **S2.** `cell_copy.rs` becomes `grid_copy.rs`; `grid/{mod,library}.rs`, `registry.rs`, `actions.rs`,
   `menus.rs`, `results_panel.rs`, `browse_panel/{mod,context_menu}.rs`,
   `workspace/{edit_menu,palette_actions,menu_bar}.rs`, `state/ui_state.rs`, `locales/*.yml`.
6. **S3.** `grid/{mod,body,header}.rs`, new `grid/{gutter,dragging}.rs`, `state/grid_layout.rs`,
   `smooth_scroll.rs`, `browse_panel/{editing,context_menu}.rs`, `registry.rs`, `actions.rs`, `menus.rs`,
   `workspace/{edit_menu,perf}.rs`, `locales/*.yml`, screenshot scenarios.
7. **S4.** The contract test (11.4) with SQLite, and Postgres with `integration`; the manual list.

**Acceptance tests** (FakeCore, real keymap, by mouse position where a mouse is named):

- One cell, `Ctrl+C`: the same `FetchRows` and the same clipboard text as before this part.
- Drag over 3 rows and 2 columns, `Ctrl+C`: one `CopyRows` with those ranges and `Text`. Dragging
  back to the first cell leaves one cell.
- `select 5000000`, `Ctrl+A`: no `FetchRows` is sent; `Ctrl+C` says too large and leaves the
  clipboard as it was.
- `Ctrl+Shift+C`, `Enter` twice in a row sends the same format; after "Copy as JSON" from the
  palette it is JSON, also in another tab.
- Row numbers 3, 7 and 9 with `Ctrl`: three ranges; `Ctrl` on 7 again: two.
- Dragging below the last visible row scrolls and extends; releasing stops it, and an idle grid
  draws no frame.
- While a cell is edited, `Shift+Space`, `Ctrl+A` and `Shift+arrows` act on its text.
- A new row, an edited cell and a deleted row in one range: `staged` holds the first two.
- `Alt+Delete` on five rows stages five; `Ctrl+Alt+N` on two cells changes none and says why.
- Pressing a resize handle selects nothing. Adding a row leaves one cell selected.
- A late `RowsCopied`, after a newer copy or a closed tab, does not touch the clipboard.
- Manual: paste into Excel, LibreOffice and Google Sheets on Windows and Linux (tabs, line
  breaks, quotes, accents); X11 and Wayland with 9 MB; Orca and NVDA.

**Checked for this design:** column sources by query on Postgres 17 and MySQL 8.4 (alias, union,
view, subquery, CTE) and with the system's SQLite; the X11 request size on one server; keys, menu,
clipboard and table code in the pinned versions. **Not verified:** the times of 22.8, none of
which was measured; pasting into spreadsheets; the large paste on X11 and Wayland; the
Windows clipboard, read but not run.

---

## Part 23 — Value Viewer *(new 2026-12)*

Product owner, for version 0.2: see what is inside a cell without leaving the grid: JSON and XML
laid out, images as images, bytes as the file they are, also when they come as Base64. One
panel beside the grid follows the active cell. It only reads: it never changes a value, runs no
query, and always says what it did to show what it shows. Serves UX First, Hidden Power and No
Magic. Not in this version: editing in the panel, drawing SVG, HTML or PDF, maps, zoom, a tree of
keys, comparing two values.

**What others do** (documentation read 2026-12-26). DBeaver: a panel at the right of the grid,
`F7`, that also edits, with a menu for Binary, XML, Text and JSON, save and open outside.
TablePlus: a popover per cell (`Cmd+Return`) with Raw and Tree, images and PDF. DataGrip: a value
editor (`Shift+Enter`) that also edits, and "Save LOB". We take DBeaver's place and key, and
TablePlus's one step back to the raw value.

### 23.1 Where it lives

**Decision.** One panel at the right of the grid, inside the grid's own tab, for query results
and for Data of a table tab. Closed by default.

```
 orders.sql · Result 1        3 rows · 12 ms                        [autosize] [export] [value]
┌────┬──────┬────────────────────────┬──────────┃ payload  jsonb · 4.2 KB                    [x]
│    │ id   │ payload                │ created  ┃ JSON, formatted
│  1 │ 41   │ {"user":{"id":90071992…│ 2026-12-…┃ [View as: Auto v] [Stored]   [copy] [save] [open]
│  2 │ 42   │▐{"user":{"id":12,"tags"│ 2026-12-…┃  1 v {
│  3 │ 43   │ NULL                   │ 2026-12-…┃  2 v   "user": {
│    │      │                        │          ┃  3       "id": 12,
```

| Key | Does |
|---|---|
| `F7` | opens or closes it; the keyboard stays where it was |
| `Shift+F7` | puts the keyboard in it, opening it if needed |
| `Escape` in it | closes its find box if open, else back to the grid |

- **`F7` is free** in our registry, gpui-component and gpui-base; `F4` edits a connection, and
  `Space` types into a cell. Both are registry actions, "Show Value" and "Go to Value", bound in
  the whole workspace: View menu, palette, the button in the strip; "Show Value" also in the
  right-click menu of both grids. `Escape` must win over "cancel the query" while one runs.
- **It follows the active cell** (22.1), by mouse or key, and never takes the focus. With several
  cells selected it shows the active one; with none, "Select a cell".
- **Open or closed, and the width, are one state for every grid**, kept in the saved session as
  the explorer's are (18.1). Default 360 px; both sides keep at least 240 px. Upstream's
  `h_resizable` with a `ResizableState`.
- **Narrow:** if the tab is under 560 px wide, it goes below the grid, at 40% of the height. If the
  tab is also under 260 px high, it takes the grid's place until closed; arrows still move the
  active cell and the header names the row. No setting.
- **Closed costs nothing:** no entity, no command, no work per move. A hidden tab, or another view
  of a table tab, drops its content and asks again when shown.

**Why.** Reading a JSON column means going down it: a panel shows each value by pressing one
arrow, and a popover has to be opened and closed for each. At the right because the results pane is wide
and short and formatted text is tall and narrow (OPEN-45).

**Trade-off.** It takes width from the grid while open, and one very long line reads better below.

### 23.2 What it says

- **Line 1:** column, type, size of the stored value, and "edited, not applied" for a staged one.
- **Line 2, always there:** what is on screen and every step taken: "JSON, formatted"; "Text, as
  stored"; "PNG image, 640 × 480, decoded from Base64"; "XML, formatted, unpacked from gzip";
  "Hex, 12 MB, first 8 MB loaded"; "PDF document, shown as hex".
- **`Stored`** is one switch: the stored text exactly, or hex for bytes. Off again returns.
- **View as:** Auto, Text, JSON, XML, Image, Hex, and "Decode Base64". A choice holds for that
  column of that result until the tab closes, so going down a column keeps it, and the menu's
  label shows it. What cannot be done says why in line 2 ("Not JSON: line 3, column 8") above the text.
- **Copy names its text.** The button copies what is on screen, whole even if the view is cut:
  tooltip "Copy Formatted JSON" or "Copy Stored Value"; its menu has both; after it, line 2 says
  "Copied formatted JSON (4.2 KB)". Hex and Image copy the stored value. `Ctrl+C` in the grid
  is always the stored value (22.4); in the panel, the selected text. The limit is the 10 MB of 22.6.

### 23.3 What is shown

**Type first, content second.** The whole decision runs in the background, over loaded bytes only.

| Value | Auto shows |
|---|---|
| NULL, empty text, Default | that, in words |
| number, boolean, date, time, UUID | its text, nothing guessed (no "this may be a Unix time") |
| `Value::Json` | JSON |
| column type `xml` | XML |
| Postgres arrays (`…[]` or `_…`), ranges, composites | Text |
| text that is a whole JSON object or array | JSON |
| text starting with `<`, well formed | XML |
| text starting with `<!doctype html` or `<html` | HTML source: colored, never laid out or rendered |
| `data:` URL, or Base64 by the rule below | what is inside, by this table |
| other text | Text, wrapped |
| bytes of a known file type | by the next table |
| bytes that are all valid UTF-8 without control characters | as text above, "text in a binary column" |
| 16 bytes | Hex, and a line with the same bytes written as a UUID |
| other bytes | Hex |

| First bytes say | Shown | Open outside |
|---|---|---|
| PNG, JPEG, GIF, WebP, BMP | Image | yes |
| gzip, zlib (only if it unpacks to the end) | what is inside | by what is inside |
| PDF, TIFF | Hex with its name | yes |
| ZIP and Office, audio, video, SQLite, programs, others | Hex with its name | no, only Save |

- **Base64 is decoded alone only when it is surely that:** 64 characters or more, only its alphabet
  (either one, line breaks allowed), a right length, **and** the result is a known file type,
  JSON, XML or printable text. A hash or a token stays text. The menu decodes anything that can be.
- **At most two steps** (Base64, then gzip). What comes after is shown as it is.
- **SVG** is shown as its XML source (OPEN-47).

**JSON.** One pass over the text, no tree and no recursion: strings and numbers are copied byte by
byte, and only the spaces between them change. So big integers, `1.0`, escapes, key order and repeated keys
stay. Two spaces; `{}` and `[]` on one line. Colors and folding are the editor's.

**XML.** Same idea. A line break is added only inside an element that has no text of its own;
mixed text, CDATA, comments, `xml:space="preserve"` and attributes are copied. Entities are never
expanded and nothing is fetched, so a "billion laughs" file is only its source.

**Text, JSON, XML, HTML** use a read-only `EditorState`, as the DDL view does: selection, find,
folding, line numbers, wrap always on. **Hex** is a `uniform_list` (offset, 16 bytes, ASCII; 8 bytes
when narrow). **Invalid UTF-8** seen as Text shows `�` with a count, and is never what gets copied.

**Images** fit the panel, never enlarged. We decode them with the `image` crate instead of handing the
bytes to GPUI, whose loader allows 512 MB and decodes every frame of an animation. The
size is read first; then one frame ("animation, first frame"), turned as its EXIF says, reduced to
2,048 px a side at most ("6000 × 4000, shown reduced"). Drawn with `RenderImage` and freed
with `drop_image` when it leaves the screen.

### 23.4 Large values, and moving fast

**What happens today.** The Core keeps whole values and `FetchRows` returns them whole; the grid
then keeps 512 characters. So scrolling a table with 1 MB images copies about 200 MB per window.
The viewer would make such tables common, so it is fixed first: `FetchRows` says whether it wants
whole values. The grid does not, and gets each text cut at 2,052 bytes, which is always more than
512 characters, so the "…" still appears; bytes are cut there too. Editing and copying one row do.

| Limit | Value | Past it |
|---|---|---|
| loaded by itself | 8 MB | the first 8 MB, and **Load All (12 MB)** |
| Load All | 64 MB | only Save |
| formatted, unpacked or decoded | 8 MB of output | the stored value, and why |
| on screen as text | 5,000 rows, wraps counted | cut there: "First 5,000 lines"; Copy and Save are whole |
| nesting, for layout and colors | 256 levels | stored text without colors: the library folds by recursion |
| image | 50 megapixels, 16,384 px a side, 256 MB to decode | its size, Save and Open |

A cut value is never formatted or drawn as an image: it is Text or Hex, and says so.

- **The 5,000 is a starting figure.** Wrapping runs on the UI thread and measures every line, so
  V4 measures it and sets the largest value that keeps filling the editor and its first frame under
  50 ms, for short lines and for one single line. The estimate of rows is made in the background.
- **Moving.** 60 ms after the last change of cell, one `FetchValue` goes out. At the first change
  the header moves on and the old content is dimmed, once, so it is never taken for the new one; it
  stays until the new one is ready, so nothing flashes. "Loading…" appears after 200 ms.
- **One request and one background job at a time.** A newer cell replaces the one waiting. Answers
  are matched by `RequestId`; formatting looks at a stop flag every 64 KB; an image being
  decoded finishes and is thrown away.
- **Decoders run inside `catch_unwind`:** a panic in one shows "Cannot be shown" and never takes the
  application, and the text in its tabs, with it.
- **Memory:** one value for the whole application, with its text or image: nothing is kept for
  cells already left.
- **A staged value** (13.4) comes from the staging, without a request, and updates when staged. A
  reload or an apply asks again for the cell.

### 23.5 Save, and Open with the System's App

**Save Value As…** (panel, right-click menu, palette) writes the data, never the layout: the
decoded file when line 2 says decoded, else the stored bytes, or the text as UTF-8. The name offered
is `<table or result>_<column>_<row>.<ext>`, the extension by content, characters and names Windows
refuses replaced. The Core writes it (`files::replace_atomically`).

**Open** hands a copy to the system's app (`App::open_with_system`), OPEN-48:

- **Only the types of 23.3, chosen by content.** The extension comes from our list, never from
  the data or a column. JSON, XML, HTML, SVG and any text open as `.txt`, so no browser runs them.
  Nothing executable or with macros can be opened, and no file has the execute permission.
- The Core writes the copy, read-only for the user alone, in `<cache dir>/dbased/opened/<random>/`
  (0700; on Windows under `%LOCALAPPDATA%`). It is deleted when DBased quits, and leftovers older
  than a day at the next start. One still held open on Windows waits for that.
- A notice says "Opened a copy. Editing it changes nothing here." The system does not
  report a failure to open; the notice has "Show in Folder".

### 23.6 Safety of what comes from a database

| Risk | Answer |
|---|---|
| Image or gzip bomb | size read first; output counted while unpacking; the limits of 23.4 |
| Entities, external references | never expanded, never followed: XML is only text here |
| SVG | not drawn. GPUI's SVG loader opens files named in an image reference, which on Windows can reach a network share, and we cannot turn that off from outside; time is not bounded either |
| `data:` or `http:` links | nothing is ever fetched from the network |
| Deep nesting | no recursion in ours; 256 levels before the library's |
| Damaged files | `catch_unwind`, and the error in words |
| Privacy | values are never logged; `Debug` of the new types prints only sizes; nothing is saved to disk except by Save and Open |

### 23.7 Dependencies

| Choice | Decision |
|---|---|
| JSON, XML layout, Base64, file types | ours, about 600 lines. `serde_json` drops repeated keys and can change numbers; XML crates stop at what is not well formed |
| Where | plain modules in `ui/src/value_view/` that never import `gpui`. Not a new crate: only `ui` uses them, unlike the scanner (1.3). They become one if the Core ever needs them |
| `image` 0.25 | `ui` declares it on every system with png, jpeg, gif, webp and bmp. GPUI already builds all of them in |
| `flate2` 1.1 | already in both release builds, through `image` |
| JSON colors | already built in with gpui-component's `tree-sitter` |
| XML and HTML colors | feature `tree-sitter-html` of gpui-component: the only new crate (`tree-sitter-html` 0.23, MIT). There is no XML grammar in the library; the HTML one colors and folds XML well enough. Left out if the binary grows by more than 500 KB |

All licences are in `about.toml` already.

### 23.8 Contract additions (`commands`)

```rust
/// A cell, or its first `limit` bytes. Text is cut between characters.
pub struct ValuePart { pub value: Value, pub total_bytes: u64 }
pub enum SaveSource {
    Cell { result: ResultId, row: u64, column: u32 },   // the stored value, whole
    Bytes(Arc<[u8]>),                                    // decoded, or staged
}
pub enum OpenAs { Png, Jpeg, Gif, Webp, Bmp, Tiff, Pdf, Text }
pub enum SaveTarget { File(PathBuf), Opened { name: String, kind: OpenAs } }  // name without extension

// Commands
FetchRows  { result: ResultId, start: u64, count: u32, whole: bool },         // `whole` is new
FetchValue { request: RequestId, result: ResultId, row: u64, column: u32, limit: u64 },
SaveValue  { request: RequestId, source: SaveSource, target: SaveTarget },
// Events, terminal; or RequestFailed
ValueLoaded { request: RequestId, part: ValuePart },
ValueSaved  { request: RequestId, path: PathBuf, bytes: u64 },

SessionLayout { …, viewer: SavedPanel }     // absent in the file: closed
```

- `UnknownResult` and `InvalidSelection` are those of 22.7; NULL cannot be saved (`InvalidSelection`).
  A write that fails is `Storage`.
- The Core copies the cell under the read lock and works on the copy in `spawn_blocking`, so a
  running query keeps appending. A limit over 64 MB is cut to it. No connection is needed.
- **FakeCore** answers from its computed rows. A new table `public.samples` has one row per line of
  the tables of 23.3 (with a tiny file of each type) and one value of 12 MB. `saved_values()` returns
  what was saved, and nothing is written. A value in row 77 waits until `release_values()`.

### 23.9 Performance, accessibility, languages

- **Budget.** While the active cell moves, or the grid scrolls, with the panel open: at most 0.3 ms
  more per frame than closed, within the 6 ms of Part 21. The panel is a cached view, like the
  explorer: a scroll does not redraw it. A 64 KB value is on screen within 100 ms of the key, wait
  included, and takes at most 8 ms of the UI thread. Two new cases of `scripts/perf.sh`: holding
  `Down` over 2 KB JSON, and scrolling with the panel open.
- **Accessibility.** The panel is a named group ("Value of payload, row 2") and line 2 its
  description; the editor and each hex row have their text, an image its line 2. Moving
  announces nothing: the grid already does. `Tab` goes through the buttons, all with tooltips.
- Every text exists in both languages (6.6), sizes and counts with the language's separators.
- **Later, editing here** (OPEN-46): it would edit the *stored* text and stage it with
  `EditValue::Text` (13.4), so preview, conflicts and apply do not change; the laid out text is never
  what is staged. Bytes wait for "load from file" (OPEN-16). Until then `F2` edits in the grid.

**Where the panel is drawn** *(2026-12, built)*. A cached view inside another cached view is
drawn again whenever the outer one is, and the dock caches each tab, so a panel inside the tab was
built on every step of a scroll. The tab now keeps only the room, with its divider, and notes its
bounds; the workspace draws the panel over that room, after the dock, from the bounds of the same
frame. Dialogs and popups are deferred and stay above it. Following from this:

- A tab reused from the cache keeps the bounds it last noted, so what stops the drawing is the
  panel being dropped (tab hidden, another view) or the results dock being closed.
- In the focus, key dispatch and accessibility trees the panel is a child of the workspace, not of
  its tab, and `Tab` reaches its buttons after the dock's own stops.
- While the cell moves the panel is drawn once, to dim the old value, and then once per value
  shown. The first frame after its text first appears draws it once more.
- The scroll case of `scripts/perf.sh` uses a table taller than the window.

**Other differences from the design** *(2026-12, built)*.

- `Event::RowsWindow` also says `whole`.
- The 60 ms and 200 ms waits are constants, not settings (Part 24).
- Load All is a setting of 8 to 256 MB, 64 MB by default, and the Core cuts at that value.
- The side of an image (16,384 px), the memory to decode it (256 MB) and the nesting depth are
  fixed ceilings.
- Save Value As with the panel closed opens the panel first.
- XML is colored with the HTML grammar (`tree-sitter-html` 0.23.2, MIT).
- The result bar keeps room for three buttons.
- Putting 5,000 lines or one 40 KB line on screen takes about 30 to 45 ms of the UI thread, over
  the 8 ms of 23.9 and under the 50 ms of 23.4 (software rendering, loaded machine).
- Not yet run: Windows, the manual list of 23.10, a screen reader.

### 23.10 Implementation plan

| Step | Needs | Parallel with |
|---|---|---|
| V1 contract, fake, `whole` | C1 of 22.9 merged: same files | all G, S1, V2 |
| V2 pure: detect, lay out, decode | nothing | everything |
| V3 Core: fetch and save | V1 | all G, S1 to S3, V2, V4; not C2, C3: `results.rs`, `dispatcher.rs` |
| V4 UI: the panel, text and hex | V1, V2, G3 | G4, G5, C2, C3; not S2, S3, D6, D7, H5: registry, menus, locales, both grid panels |
| V5 UI: images | V4 | everything but V6 |
| V6 UI: save and open | V3, V4 | everything but V5, S2, S3 |
| V7 proof | all | |

The panel only needs "the active cell changed" from the grid. Before S3 that is `SelectCell` and
`selected_cell()`, which G3 keeps; after it, `GridSelection::active`.

1. **V1.** `commands/src/{value,command,event,session}.rs`, `fake/{mod,rows,browse_tables,contract}.rs`,
   `core/session/format.rs`; `whole` in `core/service/results.rs`, `ui/{grid,cell_copy}.rs` and
   `browse_panel/editing.rs`. *Tests:* a shortened window shows the same cells as a whole one, also
   with 4-byte characters at the cut; edit and copy still get everything.
2. **V2.** `ui/src/value_view/{mod,detect,json,xml,base64,unpack,hex,rows}.rs`. *Tests:* each row of
   23.3; removing the spaces between tokens gives the same JSON before and after; numbers past
   2^53, repeated keys, lone surrogates, 100,000 levels, every truncation of a sample; XML with mixed
   text, CDATA, a DOCTYPE with entities; hashes, UUIDs, JWTs and words that are not Base64; a gzip of
   1 GB of zeros stops at the limit; random bytes never panic.
3. **V3.** `core/service/value.rs`, `opened_files.rs`, `results.rs`, `dispatcher.rs`. *Tests:* cut inside
   a character; a released result; saving over a file and into a full or read-only directory; the
   copy's permissions; deletion on quit and at start; a name such as `../x` or `CON`.
4. **V4.** `ui/src/value_panel/{mod,header,text,hex}.rs`, `state/value_follow.rs` (pure: waiting, one in
   flight, stale), `results_panel.rs`, `browse_panel/{mod,context_menu}.rs`, `workspace.rs`,
   `workspace/session.rs`, `registry.rs`, `actions.rs`, `menus.rs`, `locales/*.yml`, `Cargo.toml` (`flate2`
   and `tree-sitter-html`), scenarios. Sets the 5,000 of 23.4.
5. **V5.** `value_panel/image.rs`, `value_view/picture.rs`, `Cargo.toml`. *Tests:* one file per format, turned
   JPEG, animated GIF and WebP, a header that claims 60,000 × 60,000, a cut file.
6. **V6.** `value_panel/save.rs`, the menus.
7. **V7.** The contract test (11.4) with SQLite, and Postgres and MySQL with `integration` (`bytea`, `BLOB`,
   `jsonb`, `json`, `xml`); the two perf cases; the manual list.

**Acceptance tests** (FakeCore, real keymap):

- Closed: moving over ten cells sends no `FetchValue`. `F7`: one; the grid still has the keyboard
  and the next arrow moves the cell.
- Holding `Down` over 50 rows and stopping: one or two requests in all, and the last row is shown.
- The answer for row 77, released after moving on, or after the tab closed, changes nothing.
- `{"a":9007199254740993,"a":1.0}`: both keys and both numbers as typed; `Stored` shows the original;
  each Copy gives its own text; `Ctrl+C` in the grid gives the stored one.
- A Base64 PNG says "decoded from Base64" and shows an image; Save gives the PNG, and with
  `Stored` on, the Base64 text.
- "View as: Hex", then `Down`: still hex; another column: Auto.
- Edit a cell with `F2`: the panel shows the new text as "edited, not applied"; Discard brings the
  old one back.
- `Shift+F7`, `Escape`: back on the same cell, also while a query runs.
- The 12 MB value says how much is loaded; Load All loads it; Copy stays off past 10 MB.
- Leaving an image frees it (`has_image_atlas_entry`). An idle grid with the panel open draws no frame.
- Open on a program, a ZIP or an Office file is not offered; on JSON the copy ends in `.txt`.
- A window narrowed to 500 px moves the panel below, and back.
- Restart: open, with the same width.
- Manual: Open and Save on Windows and Linux, with a sandboxed viewer (Snap, Flatpak), which may not
  read the cache directory; Orca and NVDA.

**Checked for this design,** in the pinned sources: free keys; image decoding and its limits;
SVG references; folding; freeing images; opening files; the languages and crates built in. **Not
verified:** every time and limit of 23.4 and 23.9, none of which was measured; the size of the HTML
grammar and how well it colors XML; that Windows really contacts a share named in an SVG (read, not
run); memory given back by the graphics driver.

---

## Part 24 — Configurable Numbers *(new 2026-12)*

**Rule.** Product owner: "whenever there is one of these arbitrary numbers, it must be
configurable." A number that decides what the user can do or see (a limit, a size, a
count, a wait) has a setting, a good default and a safe range. A design that adds one
names all three. This replaces "fixed" limits in 20.5, 22 and 23.

**Not included**, because no user can choose them better: channel capacities, retry
pauses, parser depths, chunk sizes, error codes, animation curves. A real ceiling (the
X11 clipboard, image bombs) stays, and the setting says so in one line.

```toml
[limits]                    # default    range
rows_per_load = 200         # 50 to 5,000      rows a table tab loads at a time
cell_characters = 512       # 64 to 4,096      drawn per cell
copy_mb = 10                # 1 to 100         one copy; over 15, X11 may not paste it
delete_rows = 1000          # 1 to 100,000     rows one Delete Row marks
history_days = 90           # 1 to 3,650
history_entries = 10000     # 100 to 1,000,000
history_mb = 50             # 1 to 2,000
history_entry_kb = 256      # 1 to 4,096       a longer text is not kept
closed_tabs = 10            # 0 to 100         that can be reopened
saved_tab_mb = 5            # 1 to 50          a longer text is not in the saved session
search_results = 50         # 10 to 500
suggestions = 100           # 10 to 1,000
suggestion_rows = 8         # 4 to 20          visible at once
indexed_objects = 100000    # 1,000 to 1,000,000   names searched and suggested
connect_seconds = 15        # 1 to 300
```

Parts 23 and 26 add their own to the same table.

- **Reading.** One pure type, `Limits`, in `commands`, with `Default` and one table of
  (key, default, range) from which the file, the settings page and the tests are made. A
  missing key is its default. A value out of range or of another type is replaced by the
  nearest valid one, or the default, for this run; the file is not rewritten and the
  settings page says which value is in force.
- **Passing.** Code receives values, never reads the file or a global. The Core gets
  `Limits` in `CoreDependencies` and again when they change (`SetLimits`, which also writes
  them, as the single writer of 5.2); the UI reads them before the first frame. A change
  applies to the next action, without a restart, except where the page says otherwise.
- **Showing.** A page "Limits" in the settings: groups (Results, History, Editor and search,
  Connections, Value viewer), one row each with name, field, unit and default, a reset per
  row shown only when changed, and "Reset all". A filter field on top. It is one click away
  and never in the way of the usual settings.
- **Messages** that refuse something name the limit in force and where to change it.
- Lowering a history limit deletes older entries, so the page says how many and asks.

**Trade-off.** More settings than Simplicity would like. They sit on one page nobody has to
open, and each has a default meant to be right.

**Steps.** N1 `Limits`, reading, writing and passing (`commands`, `core`, `app`); N2 the
values in use, replacing constants; N3 the settings page. N1 needs C1 of Part 22; N3 needs
the settings changes of H6. *Tests:* the table drives a test per key (missing, low, high,
wrong type); each limit changed at run time takes effect; both languages.

---

## Part 25 — Export Formats and the Result Bar *(new 2026-12)*

Asked for by the product owner. Serves UX (one more row of data, the file people need) and
Performance (every format streams, 3.3).

### 25.1 The result bar joins the tab row

**Decision.** The strip above a query result goes away. Its row count and its buttons (fit
columns, export) sit at the right end of the tab row, through `Panel::title_suffix`, which
`gpui-component` draws outside the scrolling part of the tab bar.

- **Tabs give way, the bar does not.** With many tabs, the tabs scroll (wheel; the active one is
  brought into view) and the count and buttons stay where they are, at full size.
- The bar shows the active result only. A collapsed dock shows neither count nor buttons.
- The short status stays there ("100 rows", "Cancelled"), colored as today. A long text (an
  error, a truncated result, a rolled back transaction) is a band above the grid, present only
  while there is something to say.
- The tab row is drawn by the dock, not by the panel: a change of the count must redraw it.
- The bar has a minimum width, also over the empty tab: the dock scrolls to a new tab by the width of
  the frame before, so a bar that grows with it would cover the tab. A running result says "1,500
  rows..."; the run toolbar already says that it is running.
- A table tab keeps its own toolbar: its buttons need the room, and it has no row of result tabs.

**Rejected.** The bottom: it would be a second bar right above the status bar.

### 25.2 Formats

| | CSV | Excel | JSON | JSON Lines | SQL INSERT |
|---|---|---|---|---|---|
| Extension | `.csv` | `.xlsx` | `.json` | `.jsonl` | `.sql` |
| Options | as today | header row | none | none | table name |
| Values | 3.3 | below | 22.5 | 22.5 | 22.5 |

JSON, JSON Lines and INSERT use the writers of Part 22, so a copy and an export of the same
rows agree. All formats keep the rules of 3.3: a fresh run, a temporary file renamed at the end,
cancel, no whole result in memory.

**Excel**, with `rust_xlsxwriter` (MIT or Apache-2.0, exact pin, no default features) and its
`streaming` mode, which writes rows to the output as they come, without a second file.

- *Exact or text.* A number is a number only if Excel keeps it: at most 15 significant digits.
  Longer ones (large ids, long decimals), `NaN` and infinities are text.
- *Dates* and timestamps without a zone, from 1900-03-01 to 9999, are Excel dates with an ISO
  format; earlier ones, and any with a zone, are text. Fractions past milliseconds are text.
- *Text is never a formula*, also when it starts with `=`. NULL is an empty cell.
- *Rows:* a sheet holds 1,048,576 with its header; the rest goes on in "Result 2", and so on.
- *Long values:* a cell holds 32,767 characters. A longer one is cut, and the end message counts
  them: "3 values were cut: Excel holds 32,767 characters per cell". Never silently.
- Over 16,384 columns the export is refused before the query runs again, when they are known.
- Header bold and frozen; column widths from the header and the first 100 rows, or fewer once they take
  4 MB, because they are held until the widths are known.
- NULL and empty text are the same empty cell. Cut header names count too.

**SQL INSERT.** The table name is a field, filled in when 22.5 knows it. Otherwise it is empty and
Export waits for it: a file full of `<table>` helps nobody. The user's text is split at dots
and quoted by the dialect, never pasted raw. A name that itself has a dot cannot be typed.

- When the typed name is the table the columns come from, the file uses that table's column names and
  leaves out generated columns, as a copy does; otherwise the names of the result.
- MySQL's comment on backslashes stands before the first statement that has one: a stream cannot go
  back to the top.
- **JSON Lines:** a line break inside a JSON value becomes a space, so one row stays one line.

*Contract:* `Command::Export { format: ExportFormat }` replaces `ExportCsv`; `ExportFinished` carries
`notes` (values cut, generated columns left out); `LoadSourceTable` gives the name for the field. The
dialog passes the result's column count, for the refusal before the query runs.

### 25.3 The dialog

- Format first, as one row of choices; only its own options show below. The last format is
  remembered.
- Changing the format changes the extension of the file if it was one of ours, and asks about
  an existing file again (3.3).
- **The statement** is there to be recognized, not read: its first 4 lines, small, with a fade
  when there is more, and "3,214 lines · Show all" below. "Show all" opens it in place, in a
  scrolling box of fixed height that draws only the visible lines; the dialog's buttons never
  leave the screen. A short statement has no such line. Only the question of 16.5 starts open,
  because there the user approves what will run.
- "Export CSV" becomes "Export…" in menus, palette, tooltip and shortcut help; Ctrl+Shift+X stays.

### 25.4 Steps

| Step | Needs | Not parallel with |
|---|---|---|
| X1 UI: result bar in the tab row | G2 | G3, S2: same `results_panel.rs` |
| X2 contract and Core: formats | C2 (C3 to fill in the table) | C3, V1 |
| X3 UI: dialog | X2 | S2, N3: same registry and locales |

*Tests.* X1: 30 tabs in a 700 px dock, the bar keeps its position and size and its clicks work;
the count updates while rows load; both languages. X2: each cell of the tables above as literal
bytes; the workbook read back by an independent reader in the integration job; the sheet break
with a lowered limit; cancel and a full disk for each format; memory flat at a million rows. X3:
format, extension and the existing-file question; a statement of 50,000 lines opens within a frame.

---

## Part 26 — Loading a Result in Portions, and Totals *(new 2026-12)*

Asked for by the product owner: a query must not bring a huge table by accident, more rows must
come N at a time, never only "all", and the total should be known if it is cheap. Revises 2.3 for
statements typed by the user. Serves Performance and No Magic.

### 26.1 Portions

**Decision.** A clearly read-only statement stops after `rows_per_query` rows (default 1,000) and is
**paused, not cancelled**: it stays open on the tab's own session (2.2), and the driver stops reading.

- The bar (25.1) says "1,000+ rows" and offers **"Load 1,000 more"**. Reaching the end of the grid
  does the same, as a table tab does. Its menu has 200, 1,000, 10,000 for this tab.
- Continuing reads on from where it stopped: nothing runs again, and the rows belong to one run.
- The caps of 2.3 (200,000 rows, 512 MB) stay above it, for the whole result, both configurable.
- No `LIMIT` is ever added to the user's SQL.

**A pause ends** when the tab runs something else, disconnects or closes, or after `pause_seconds`
(default 30; 120 before Part 31). Outside a transaction the statement is then cancelled. Inside one it is drained, as in
3.2.4, because a cancel would abort the user's transaction; that wait can be cancelled by hand.

**After a pause ended**, "Load 1,000 more" runs the statement again and reads what was loaded plus one
portion, replacing all rows at once, so none is repeated or missing. The tooltip says it runs again.
Scrolling never does that by itself.

**Never paused:**

- *A statement that may write* runs to its end, up to the caps.
- *A script:* the next statement needs the session, so a result that is not the last is closed at its
  portion, and continues only by running again.
- *SQLite:* an open read blocks writers of the file outside WAL. It is local, so running again is cheap.

**What an open statement costs the server.** Postgres keeps a snapshot and a shared lock on the tables,
so an `ALTER TABLE` waits: hence the time limit. MySQL drops a client that does not read for
`net_write_timeout` (60 s by default), so the driver raises it on its own sessions above
`pause_seconds`, and a dropped session during a pause counts as a pause that ended.

**Server time limits** *(2026-12, P1)*. A pause never makes a statement fail or a transaction abort.
Proven on Postgres 17 and MySQL 8.4: `statement_timeout`, `transaction_timeout` (which also ends the
session) and `max_execution_time` count the paused time; `idle_in_transaction_session_timeout` does
not. So a statement is not kept open (`MoreRows`; in a transaction the rest is drained) when the
session has one of the three. The driver asks just before a statement that could stay open and,
outside a transaction, remembers the answer for the session: asking cost a round trip on every
read, felt on a remote server *(2026-12, T1)*. It asks again after any statement that is not
clearly read-only (which covers `SET`), after a server error that was not its own cancel, on a new
session, and always inside a transaction, where a failure loses work. A function can still set a
limit unseen: then loading more that fails on a limit (57014, 25P04, MySQL 3024) outside a
transaction runs the statement again and never shows the error. Postgres asks with `SHOW`, which takes
no snapshot. Also not kept open: a text with `set_config`; on MySQL, `SHOW`, a `MAX_EXECUTION_TIME`
hint, and `ROW_COUNT`, `FOUND_ROWS` or a warning or error count, which the question would overwrite.
Not covered in a transaction: a function that sets `transaction_timeout` while its own statement
runs.

**Decided in P1** *(2026-12, P1)*:

- Disconnect and close cancel even inside a transaction, which ends with the session anyway.
- Releasing the paused result, or exporting from its tab, also ends the pause.
- History records a paused run when it pauses, without a row count. Loading more records nothing.
- Loading more needs an open connection; it does not reconnect.
- The contract has the portion per request (`LoadMore.rows`); a tab's own choice for new runs is P3.
- The fake loads in portions only as `FakeCore::portioned()`.

### 26.2 Totals

| Where | At once, for free | On request |
|---|---|---|
| Table tab, Postgres and MySQL | the server's estimate: "about 1.2 million" | exact |
| Table tab, SQLite, or no estimate | nothing | exact |
| Table tab with a filter | nothing: the estimate is of the whole table | exact, with the filter |
| Query result read to its end | exact | |
| Query result with more rows | "1,000+" | exact, if clearly read-only |

- **An exact count is never automatic.** On a large table it can read all of it. A click on the
  number runs it as a Job, with a spinner in its place, and a second click cancels it.
- An estimate always looks like one ("about"), is rounded, and is read from the statistics with the
  table's details (19), never by another round trip per scroll.
- The count of a query is `SELECT count(*) FROM (<statement>) AS t`, on a connection prepared like
  the export's (3.3), with the same refusals. MySQL refuses two columns of one name in a subquery;
  the error then says so.
- A count is of its own moment: rows may have changed since. The tooltip gives the time.

**Decided in P2** *(2026-12, P2)*:

- `CountRows` takes a table tab or a statement (`CountTarget`) and ends in `RowsCounted`, cancelled by
  `CancelCount`. `is_countable` in `sql` says when to offer it. The estimate comes with `BrowseInfo`.
- MySQL reports 0 rows also for stale statistics, so 0 is no estimate. A partitioned Postgres table sums
  its parts, and has no estimate when one was never analyzed.
- Table tabs have no filter yet (Part 13), so their count is of the whole table.
- Counting from a tab with a paused result ends the pause, as exporting does.

**Decided in P3** *(2026-12, P3)*:

- **The bar.** "Load 1,000 more" has its own slot of fixed width, also when empty, so the bar never
  grows over a tab that was just opened. The count is the text of the rows, with a sigma. The "there are
  more rows" band is gone: the text and the button say it.
- **Sizes.** Choosing 200, 1,000 or 10,000 (and the setting's own) loads that many and keeps the size
  for the tab, its new runs included: `SetPortionRows`. It is not saved.
- **After a pause ended** the button has a reload icon and its tooltip says that it runs again.
- **A load** keeps the tab busy, so Escape and Cancel stop it. A cancelled or failed one does not start
  again by scrolling.
- **Replaced rows** drop the cached ones, and late answers for them are skipped. The selection and the
  scroll stay, unless they name rows that are gone.
- **Totals.** A table shows "Total: about 1.2 million" in its strip, two digits, hidden below the rows
  loaded; a click counts. A counted result reads "1,000 of 4,312 rows", with the time in the tooltip.
  Applying changes or reloading drops a table's count. A new run or a closed tab cancels its counts.
- **A count or an export that waits for a drain** cancels it with its own cancel.

### 26.3 Settings and steps

`[limits]` (Part 24): `rows_per_query = 1000` (50 to 100,000), `pause_seconds = 30` (0 to 3,600),
`max_rows = 200000` (1,000 to 5,000,000), `max_result_mb = 512` (16 to 8,192).

| Step | Needs | Not parallel with |
|---|---|---|
| P1 contract, fake, Core and drivers: pause, continue, end | C2, N1 | C3, V1 |
| P2 Core: estimate and count | D2, D4 | P1 |
| P3 UI: the bar, the end of the grid, totals | X1, P1, P2, G3 | S2, S3 |

*Tests.* P1, per driver: the next portion holds the next rows, once each; a run, a disconnect, a close
and a timeout during a pause; a transaction survives each of them; `ALTER TABLE` from another session
goes on after the time limit; a MySQL pause longer than 60 s; memory flat while paused. P2: count with a
filter, with staged changes, cancelled, duplicate names. P3: fast scrolling asks for one portion at a
time; selection and scroll position stay when rows arrive.

---

## Part 27 — Transaction Modes *(new 2026-12)*

Asked for by the product owner, as in DBeaver, and off by default. Extends 9.1. Serves UX (a way
back from a wrong `UPDATE`) and No Magic (what is not saved yet is always in sight).

| Mode | What happens |
|---|---|
| **Off** (default) | as today: DBased never opens a transaction; each statement is saved at once; the user may type `BEGIN` |
| **Smart** | reading opens nothing; the first statement that is not clearly read-only opens a transaction, and the user saves or undoes it |
| **Manual** | the first statement of any kind opens it |

**Off is the default, confirmed by the product owner:** a transaction left open by plain queries holds
locks and a connection on the server. The mode is called "Off", not "Automatic", because the latter
reads as "opens transactions by itself".

- **Where.** Per connection, on the Environment tab of its dialog, so Production can have it and the
  others not. A tab can differ, from the mode's menu in its toolbar; that is not saved.
- **What the user sees.** In Smart and Manual, an open transaction shows "Not saved: 3 statements, 4
  min" with **Commit** and **Roll back** in the tab's toolbar. Both are also in the Query menu and the
  palette. They show for a typed `BEGIN` too.
- **DBased never commits or rolls back by itself.** After `transaction_reminder_minutes` (Part 24,
  default 10, 0 to 1,440, 0 is off) the text turns to the warning color, because locks may hold others.
- **Closing** a tab, connection or window with one open offers Commit, Roll back and Cancel, in
  place of today's confirmation of 9.1. A failed commit keeps everything open and says why.
- **An aborted transaction** (Postgres) offers only Roll back.

**Statements that do not fit in a transaction:**

- *MySQL* commits by itself before a DDL statement. With changes waiting, DBased asks first: "This
  also saves the 3 statements before it". Without any, it runs without opening one.
- *Postgres and SQLite* refuse some (`VACUUM`, `CREATE DATABASE`, `CREATE INDEX CONCURRENTLY`). A known
  one runs outside when nothing is open; otherwise the server's error is shown as it is.
- A statement with transaction control of its own (`BEGIN`, `COMMIT`, `SET autocommit`) is sent as
  typed and only its effect is followed (3.2.4).

**The opening is ours, not the user's SQL:** `BEGIN` on Postgres, `START TRANSACTION` on MySQL, `BEGIN` on
SQLite, sent just before the statement and never shown as something the user ran in the history.
A paused result (26.1) in a transaction is drained before Commit.

**What each statement does** *(2026-12, T1)* is `transaction_effect` in `sql`; in doubt it says "may write".

- Settings (`SET`, `USE`, `SHOW`, also `SET GLOBAL`) open nothing in Smart: there is no data to save, and
  Roll back would undo the setting (Postgres) or could not (MySQL). `SET LOCAL` does open one.
- SQLite runs `ATTACH` and `DETACH` inside a transaction, so they are not special.
- "Does not fit" also covers forms the text cannot tell apart, such as every Postgres `REINDEX`: with one
  open they are still sent, and the server's answer is shown.
- After `CALL` and `EXECUTE` on MySQL the state is read again: they can commit unseen.
- A typed `COMMIT`, or `SET autocommit = 1`, saves without a question: the user asked for it.

**The contract and the Core** *(2026-12, T1)*

- `ConnectionSettings.transaction_mode` is saved as `transaction_mode`; absent is Off, and a value
  that is not understood is Manual, so nothing is saved unasked. `SetTransactionMode` is the tab's
  override. `TransactionChanged` says since when, how many wait and whether it is aborted.
- `EndTransaction` commits or rolls back. A refused commit that keeps the transaction is `Database`;
  one the server undid (a Postgres deferred constraint) is `CommitRolledBack`. A connection gone
  before the commit is `TransactionLost`; gone during it, `CommitUnknown`: nobody can tell.
- `ChangesLost` is sent whenever a session ends with a transaction open. `CloseTab` and `Disconnect`
  stay unconditional: the dialog sends `EndTransaction`, and closes only after it succeeded. A
  settings change that reconnects and a deleted connection discard too, so the UI asks first.
- The MySQL question is the typed refusal `ImplicitCommit { statements }`, given before anything of
  the script runs; `AllowImplicitCommit` lets the next run through. `BEGIN` with changes waiting
  asks too, as it saves them. Off with a typed `BEGIN` asks nothing.
- DBased's `COMMIT` and `ROLLBACK` on MySQL say `AND NO CHAIN NO RELEASE`, whatever
  `completion_type` is. They are not kept in the history.
- Loading more by running the statement again opens a transaction in Manual, as any run.

**Not affected:** saving a table tab's edits is one transaction of its own (Part 13); exports, counts and
the explorer use other connections, so they do not see what is not saved, as 3.3 already warns.

**The screens** *(2026-12, T2)*

- The mode's menu is in the toolbar only when the mode is not Off, the tab differs or a transaction is
  open. The Query menu and the search box always offer the three modes, so a tab of an Off connection can
  turn one on. Commit and Roll back have no shortcut.
- The minutes come from one timer per drawn tab, at its next whole minute; a hidden tab sets no other.
- Leaving with transactions open is one dialog listing them, with Cancel, Roll back and Commit. It stays
  while they end, where Cancel and `Esc` stop them; `Enter` never saves or undoes. Commit is left out
  when one has failed or a statement is running: a running tab can only be rolled back, or waited for.
- If one cannot be ended, nothing closes, and the others that did end stay ended.
- Saving settings that connect elsewhere asks the same, in place of the earlier refusal.
- Failed commits and lost changes are a dialog that only `Esc` or a click closes. A cancelled commit is a
  line in the status bar.
- On a connection that confirms writes, the question before writes also says what MySQL would save.

**Steps.** T1 contract, fake, `sql` (which statements open one, which do not fit) and Core; T2 toolbar,
menus, close dialog; T3 the choice per connection. T1 is not parallel with P1, C3 or V1; T2 not with S2
or X3. *Tests:* per driver, each mode with a read, a write, a script that fails in the middle, a DDL, an
aborted transaction, a lost connection and a close with each answer.

---

## Part 28 — Verified Servers and SSH Tunnels *(new 2026-12)*

First part of version 0.3. Extends 5.3 and replaces its paragraph on SSH. Serves UX (reach the
databases people really have) and No Magic (it is always said who was checked and who was not).
SQLite has neither. What was checked, and how, is in 28.10.

### 28.1 TLS: four modes

The field is called "Encryption", not "TLS"; the line below it explains the choice, as today.

| File | English | Portuguese | What the line says |
|---|---|---|---|
| `verify-full` (new) | Verified | Verificada | encrypted, and the server proves who it is |
| `require` | Encrypted | Criptografada | encrypted, but an impostor server would be accepted |
| `prefer` | If possible | Se possível | as today |
| `disable` | Off | Desligada | as today |

- **A new connection starts as Verified.** *Why:* without it, whoever controls the network can read
  the password. *Trade-off:* a server with its own certificate needs one more click (below), once.
- **A saved connection keeps its mode.** `require` goes on meaning what it meant. Nothing is raised by
  itself, no saved connection stops working, and no badge appears on it.
- **"Certificate file"**, optional, shows only with Verified: the authority's `.pem` or `.crt` that a
  provider gives (Amazon RDS does). The path is saved, not the content. The Core reads the file at each
  connect, refuses one without a certificate, and gives sqlx the bytes it checked.
- The file adds to the system's authorities and does not replace them: sqlx always loads both.
- **"Right authority, any name" (`verify-ca`) is not offered.** Because sqlx adds the system's
  authorities, a certificate anyone can get for their own site would pass. We proved it.
- **Client certificates: later** (OPEN-51). Both drivers take them, but only with an unencrypted key
  file, and most servers do not ask for one.

**When the check fails**, the connect fails, before the password is sent. The test result and the notice
say what is wrong and what can be done:

| Case | Says | Offers |
|---|---|---|
| Unknown authority | "This computer does not know who signed the server's certificate." | choose the certificate file |
| Wrong name | "The certificate is for `a`, `b`, not for `<host>`", or "names no server" | correct the host |
| Expired, or not valid yet | the date, and that this computer's clock may be wrong | |
| Self-signed as an authority | "The server signs its own certificate in a form that cannot be checked." | |

All of them also offer **"Connect without checking the server (this connection only)"**. It asks first,
as "without encryption" does (5.3), and sets that connection to Encrypted, never lower.

**A server with no TLS** is another case, and a Verified connection is offered "Connect without
encryption" for it too (5.3, *2026-12, product owner*).

**A limit to state openly.** Two common certificates can never be Verified, even with their file chosen:
what `openssl req -x509` makes by default, as many Postgres servers have, and the ones MySQL makes for
itself, which name no server. Pinning such a certificate, as SSH does with keys, needs a change in
sqlx (OPEN-50). The dev Postgres of `compose.yaml` gets a certificate that can be verified.

*(2026-12, K2)* The TLS library gives the names only with a wrong name, and one date with a
certificate outside its dates; the other fields stay empty. MySQL 8.4 refuses to load a certificate
outside its dates, so those two rows are proven on it against a stand-in server of the tests.

### 28.2 SSH: the library

**Decision.** `russh`, pinned with `=`, inside `core` only, with the `ring` backend that sqlx already
brings and without its default features (no compression, no SHA-1, no `aws-lc-rs`).

| | `russh` 0.67.1 | the system's `ssh` | `ssh2` (libssh2) |
|---|---|---|---|
| Setup | none | absent on some Windows | C library to build |
| Errors | typed | English text to interpret | typed |
| Password, passphrase | direct | through a helper program | direct |
| Jump hosts, security keys, odd setups | our work | all of them | our work |
| Socket for sqlx | ours, private | on Windows probably an open port | ours |
| Security history | many advisories in 2026 | the reference | not examined |

*Why:* a typed error is what turns "it does not connect" into a sentence, and no secret goes through
another program. *Trade-off, and the main risk of this part:* russh is before 1.0, breaks its API often
and published about 45 advisories in 2026. Most concern servers or memory use, but some concern
clients. So:

- CI gets a job that fails on a known advisory (`cargo audit`), also once a week without a push.
- One module, `core::ssh`, uses russh. Nothing else names it, so it can be replaced.
- An advisory that affects clients is a reason for a release of DBased.

*Cost:* 70 more packages in `Cargo.lock`, all with accepted licenses, about 80 s of one processor in a
clean build, and about 3 MB in the binary.

*(2026-12, K4)* russh features: `ring`, AES-CTR and GCM (ChaCha20 is built in), DH, ECDH, ML-KEM,
ECDSA, RSA and encrypted keys. The audit is its own workflow, `audit.yml`; its first run needed
`serde_json`, `url` and `libsqlite3-sys` updated, none of them brought by SSH.

### 28.3 How the user proves who they are

Three choices. The first is right for most people and needs no other field:

- **My keys** (default): the agent first, then the key files of `~/.ssh/config`, or
  `~/.ssh/id_ed25519`, `id_ecdsa` and `id_rsa`. At most 5 tries, because a server gives up at 6.
- **Key file:** one file, and only that key is tried. The agent signs if it holds it.
- **Password.** If the server asks through "keyboard-interactive" instead, one hidden question gets
  the same password. More questions (a second factor) are refused with a clear message, for now.

An encrypted key asks for its passphrase in the password dialog, with the same "save" box.

**Agent.** `SSH_AUTH_SOCK`, or `IdentityAgent` of the config, on Linux; the pipe
`\\.\pipe\openssh-ssh-agent` and then Pageant on Windows. No agent is not an error. If the desktop did
not give the variable to DBased, the message says that no agent was found.

**`~/.ssh/config` is used by asking the system: `ssh -G -- <name>`.** So the SSH server field takes a
name like `work-db` and nothing more. We take host, port, user, key files, agent, known-host files and
`HostKeyAlias`. What is typed in the form wins.

- *Why not `russh-config`:* it does not know `Include`, and skips the `Match` line but not what is
  below it, so the settings of one server land on another. *Why not our own:* the same rules, again.
- It runs only on connect and test, never while typing, because `Match exec` runs commands. On Windows
  it opens no console window.
- Without `ssh` installed the name is used as a plain host. If a config file exists, it says so.
- The test result shows what was used: "ana@10.1.2.3:2222, key ~/.ssh/work".
- `ProxyJump` or `ProxyCommand` there is refused with its name, never ignored: going direct would reach
  another machine, or none.

**Jump hosts: next** (OPEN-52). russh can open one connection inside another, but each hop has its own
key, secret and question.

*(2026-12, K4)* Also refused by name, since going on would ignore them: `KnownHostsCommand`,
`RevokedHostKeys`, `BindAddress`, `BindInterface`, `CertificateFile`, `PKCS11Provider` and a
`CanonicalizeHostname` with domains. `IdentitiesOnly`, `IdentityAgent none` and `AddressFamily` are
followed. Among the agent's keys, those the config names are tried first. Algorithm lists
(`Ciphers`, `HostKeyAlgorithms` and the like) are not read: `ssh -G` prints the defaults too, so a
user's choice cannot be told from them.

### 28.4 The server's key: never silent

DBased reads `~/.ssh/known_hosts`, the system's file, and its own `known_hosts` beside `config.toml`, in
the same format. It writes only its own: the other belongs to `ssh`.

| | What happens |
|---|---|
| Known and equal | connects |
| Never seen | the connect ends; a dialog shows server, kind and SHA-256 fingerprint, with **Cancel** (has the focus) and **Trust and connect** |
| Different from the known one | refused; a dialog shows both fingerprints and where the old one is saved |
| Marked `@revoked` | refused, no way around |

- The key is checked before any secret is sent.
- The question is not asked inside the connect, so no time limit runs while the user reads. The answer
  carries the key that was shown, and only that key is accepted afterwards.
- **A changed key has no "connect anyway".** If the old one is in our file, "Forget the old key…" asks a
  second time and then the first-time question comes. If it is in `~/.ssh/known_hosts`, the dialog
  shows the file, the line and the `ssh-keygen -R` command to copy.
- We ask the server first for the kinds of key we already know. Otherwise a server with two kinds would
  look unknown. Another kind from a server we know counts as different.
- `StrictHostKeyChecking no` is not followed. Certificates of servers (`@cert-authority`) are not
  supported yet: such a server is asked about like any other.
- The files are read by the parser of `ssh-key`, line by line, and a damaged line is skipped. Names
  saved as hashes are compared with `ring`. russh's own check is not used: it ignores `@revoked` and
  patterns.

*(2026-12, K4)* `StrictHostKeyChecking yes` is followed: the error for an unknown server says it must
not be added from DBased. With `HostKeyAlias` a key is saved under the alias alone, as `ssh` does,
so `HostKey` then carries port 22.

### 28.5 One tunnel per open connection

```
Tunnel (one SSH connection) --- one channel each --> pool, tab sessions, exports, cancel
```

**Decision.** The connector opens the tunnel, then the driver. The driver holds the tunnel, and closing
the connection closes both. A test has its own. Nothing else in the drivers changes: every socket they
open, the cancel's too (3.2), becomes one channel.

- A paused result (Part 26) stops only its own channel, so the cancel still gets through.
- `MaxSessions` of the server does not count these channels.

**sqlx needs a socket, and nobody else may use it.**

- **Linux:** a Unix socket in a new directory with mode 0700, in `XDG_RUNTIME_DIR` or else the temporary
  directory. No port is opened. The user of each client is checked as well.
- **Windows:** sqlx has no Unix sockets there, so it is a port on 127.0.0.1, chosen by the system. Each
  client is accepted only if Windows says that **our own process** owns it (`netstat2`, a safe
  interface to the system's table, on Windows only). Any other is closed before a channel is opened.
- *Rejected:* a port without that check, as `ssh -L` has: any user of the machine would reach the
  database's login. *Later:* sqlx's pull request 4281 gives it a stream directly. Then all this goes.

**TLS through the tunnel** checks the name in the Host field, not the socket. Postgres and MySQL both
allow it. Through a tunnel, Verified stays the default.

**Host and port of the database are as the SSH server sees them.** The form says so below the field,
since `localhost` then means the SSH server.

- `same_target` includes the SSH host, port and user: `localhost` behind another server is
  another database. A change of anything in SSH reconnects.
- MySQL with Encryption Off can fail for a user whose password the server has not cached: sqlx sends it
  only over TLS. The message says to use Encrypted.

*(2026-12, K4)* The socket is named `.s.PGSQL.<database port>` for both drivers. A lock file in its
directory is held while the tunnel lives; `ssh::remove_stale_sockets` (at start, and at each new
tunnel) removes the directories whose lock is free.

### 28.6 When it drops

- **Noticing.** russh asks the server after `ssh_keepalive_seconds` without hearing from it, and gives up
  after three questions without an answer: about 60 s with the default of 15.
- **What is lost** is what a lost connection loses today: a running statement fails, an open transaction
  is `TransactionLost`, or `CommitUnknown` during a commit, `ChangesLost` is sent, and a paused result
  counts as ended (26.1). One notice says that the SSH connection was lost, not one per tab.
- **Reconnecting** happens once, at the next thing the user does, not in a loop: a server that blocks
  after failed logins must not be provoked. It uses the secret in memory and the same key check. If
  either needs a question, that action fails with it and the dialog comes. Nothing runs again by itself.
- The secret stays in memory while the connection is open, as the database password does (5.1).

*Trade-off:* a paused laptop shows the loss at the first action, which then takes a second longer.

*(2026-12, K4)* A write that a silent network never takes is not covered by the keepalives, so russh
also gets an inactivity limit of five keepalive intervals. With keepalives off there is neither.

*(2026-12)* "The next thing the user does" includes a click in the explorer, a table tab, a count, an
export and "Load more", not only a run (31.3).

### 28.7 The connection dialog

A third tab, **SSH**, between Connection and Environment; it is absent for SQLite. Its label shows the
server when it is on, as the environment's does. Nobody without SSH sees more than one more tab.

```
[x] Connect through an SSH server
SSH server  [ bastion.example.com or a name of ~/.ssh/config ]   Port [ 22 ]
User        [ ana ]
Log in with ( My keys ) ( Key file ) ( Password )
```

- Only the server is required. An empty user or port means the config's, or your system user and 22.
- The key file, or the password with its "save" box, shows only for that choice.
- "Test connection" covers both, and says which half failed: "SSH works, but `db:5432` could not be
  reached from there."
- On the Connection tab only the "Certificate file" row is new, and only with Verified.
- The explorer's tooltip says "through bastion.example.com".

*(2026-12, K6)* The row is labelled "Certificate" ("Certificado"), so it fits the label column, and
keeps its place while hidden, so changing the mode moves no button. A Verified connection to a server
that says it has no TLS was offered nothing, since an impostor can say that; the product owner later
chose the button with a question (5.3). The status bar has no button to
choose the file; its message says to edit the connection. A weaker mode is accepted only from the mode
it was offered for (`state::Retry`). Certificate dates are shown as days in UTC.

*(2026-12, K7)* The result of a test does not say what was used ("ana@10.1.2.3:2222, key ..."):
no event carries it. On `localhost`, `127.0.0.1` and `::1` with no tunnel, a verified connection to a
server without TLS says so plainly and offers to connect without encryption; no other host is
offered that. Security questions open with Cancel focused, and Enter only presses the focused button.

### 28.8 Contract, storage, numbers

```rust
pub enum TlsMode { Disable, Prefer, Require, VerifyFull }
pub struct ServerEndpoint { /* as today */ pub ca_file: Option<PathBuf>, pub ssh: Option<SshTunnel> }
pub struct SshTunnel {
    pub host: String, pub port: Option<u16>, pub user: Option<String>, pub login: SshLogin,
}
pub enum SshLogin { MyKeys, KeyFile(PathBuf), Password }

SaveConnection { .., ssh_secret: PasswordUpdate }
TestConnection { .., ssh_secret: PasswordSource }
Connect { .., ssh_secret: PasswordSource }
TrustHostKey { request, key: HostKey }        // writes our file
ForgetHostKey { request, key: HostKey }       // only from our file
pub struct HostKey { pub host: String, pub port: u16, pub openssh: String, pub fingerprint: String }

ConnectionSummary { .., ssh_secret_saved: bool }
ErrorInfo { .., identity: Option<Box<IdentityProblem>> }
pub enum IdentityProblem {
    Certificate { names: Vec<String>, valid_from: Option<SystemTime>, valid_until: Option<SystemTime> },
    HostKey { presented: HostKey, known: Option<KnownKey> },   // KnownKey: fingerprint, file, line
}
```

New `ErrorKind`: `TlsUnknownAuthority`, `TlsWrongName`, `TlsExpired`, `TlsSelfSigned`; `SshUnreachable`,
`SshHostKeyUnknown`, `SshHostKeyChanged`, `SshHostKeyRevoked`, `SshSecretRequired`, `SshLoginRefused`,
`SshForwardingRefused`, `SshTargetUnreachable`, `SshUnsupported`, `SshLost`.

- `SshSecretRequired` and `SshHostKeyUnknown` are answered as `PasswordRequired` is: the UI asks, then
  connects and carries on with what the user wanted (run, expand, load).
- sqlx gives certificate errors as `Io` errors, which today show as "could not connect". The drivers
  look inside for `rustls::Error`, so `core` names `rustls` too, in the version sqlx uses. A test fails
  if they ever differ. A closed channel reaches the driver as a reset, so the tunnel keeps why.

```toml
[[connections]]
tls = "verify-full"
ca_file = "/home/ana/certs/rds.pem"   # absent: only the system's authorities

[connections.ssh]                     # absent: no tunnel
host = "bastion"
port = 2222                           # absent: from ~/.ssh/config, or 22
user = "ana"
login = "keys"                        # "keys", "key-file" or "password"
key_file = "/home/ana/.ssh/work"
secret_saved = true
```

- **A damaged `ssh` table or `tls` value never loads as "none":** that would connect directly, and send
  the password there. It is an error, as an unknown `tls` is today.
- *Going back to 0.2:* it refuses a file with `verify-full`, but does not know `ssh` and would connect
  directly. The release notes say so.
- The secret is in the keychain as `connection-7-ssh`, one per connection: the password or the
  passphrase. Changing the login or turning SSH off forgets it; so does deleting the connection.
- `[limits] ssh_keepalive_seconds = 15` (0 to 600; 0 is off). `connect_seconds` counts for SSH and for
  the database separately. The 5 tries are the server's limit, not a setting (Part 24).

*(2026-12, K1)* `KnownKey` also says whether the old key can be forgotten.

*(2026-12, K5)*
- `HostKey` problems also carry `may_trust`: false for a strict `ssh` configuration, changed and revoked
  keys, so no "Trust" is offered.
- A drop is noticed by watching the tunnel. Running statements and exports are not cancelled: they fail
  by themselves and are reported as above. Only a run or a `Connect` reconnects.
- On Windows the tunnel is a loopback port, and sqlx-mysql cannot name the server apart from the address
  it dials: Verified MySQL through SSH is refused there unless the host is `127.0.0.1`.

*(2026-12, K8)* What the UI says about an SSH failure comes as data in the `ErrorKind` (server and
cause, login problem, secret asked, what is unsupported), never parsed out of the Core's sentences;
the common network causes are a `NetworkCause`, translated by the UI. A wrong passphrase on a connect
is asked for again, as is a saved or typed SSH or database password the server refuses, once per
attempt. A login the server refuses for another reason (Postgres class 28 other than 28P01, a MySQL
host that is not allowed) is `LoginRefused`, which asks for nothing. A run whose question is cancelled
leaves the reason on its tab. A test that ends in a question shows no error behind it. A running statement that loses its tunnel fails with the tunnel's reason.

### 28.9 Tests, steps

- **Most SSH tests need no container:** russh is also a server, so one runs inside the test, on Linux and
  in the Windows CI. A container with OpenSSH proves the real thing, built by `testcontainers`.
- **Certificates** are made by `openssl` in the test's container, as today, one per row of 28.1.

| Step | Files | Needs |
|---|---|---|
| K1 contract and fake, for both halves, with a fake host per failure | `commands/{dto,error,command,event,limits}.rs`, `fake/` | |
| K2 Core: TLS | `drivers/{certificate.rs,postgres,mysql}`, `store/{decode,edit}.rs`, `compose.yaml` | K1 |
| K3 Core: host keys and `ssh -G` | new `core/src/ssh/{host_keys,config}.rs` | |
| K4 Core: tunnel, login, agent, private socket | new `core/src/ssh/{tunnel,login,agent,socket}.rs`; CI audit job | K3 |
| K5 Core: wiring, secrets, drop and reconnect | `connector.rs`, `dispatcher*`, `secrets.rs`, `keychain.rs`, `store/`, driver configs | K1, K2, K4 |
| K6 UI: TLS | `connection_dialog/connection_fields.rs`, `unencrypted_alert.rs`, `state/connection_*`, locales | K1 |
| K7 UI: SSH tab, host key dialogs, secret prompt | new `connection_dialog/ssh_fields.rs`, `host_key_dialog.rs`, `tabs.rs`, `password_dialog.rs`, locales | K6 |
| K8 OpenSSH container, both languages, screenshots, `dev/README.md` | `core/tests/ssh*.rs`, `ui/src/tests/` | K5, K7 |

In parallel: K1 with K3; then K2, K4 and K6; then K5 and K7. K2 with K6 can ship alone. K4 starts with
the Windows check of 28.5, the one part not yet proven.

**Acceptance.**

- *TLS:* each row of 28.1 on both databases, with its kind and names; a file without a certificate is
  refused; a 0.2 file loads and connects unchanged; the retry sets `require`, never `disable`; the
  password never reaches a server that failed the check.
- *Login:* password, plain, encrypted and RSA key, agent; wrong passphrase; seven keys in the agent;
  one hidden question and two.
- *Host key:* first use, equal, changed in each file, another kind, revoked, hashed name, port not 22;
  a server that changes its key between the question and the answer; no secret sent in any refused case.
- *Tunnel:* metadata, a run, an export and a cancel while another tab is paused, on both databases;
  Verified by name through it; the four failures (SSH server, login, forwarding, database) told apart.
- *Drop:* silent and abrupt, idle, during a run, in a transaction, during a commit, while paused; the
  next action reconnects; nothing runs twice; a changed key at the reconnect is refused.
- *Privacy:* on Linux the mode of the directory, and that it is gone after closing; on Windows a second
  process is closed without a channel; no secret in `Debug` or logs.
- *Dialog:* a connection without SSH has the fields of today; an error on a hidden tab brings it up.

### 28.10 What was checked

*By running it* (throwaway program, 2026-12-27; sqlx 0.9.1 with our patch, russh 0.67.1, Postgres 17,
MySQL 8.4, OpenSSH in Debian 13): every row of 28.1 except "not valid yet", most on Postgres only; the
`verify-ca` hole; certificates that cannot be verified; password, key files, passphrase and agent; Verified
by name through a Unix socket; MySQL through one, and its failure without TLS and cache; a paused
channel beside a working one; 30 channels with `MaxSessions=2`; a frozen server noticed after 8 s with
a 2 s keepalive; refused forwarding and unreachable database told apart. Release build on one machine:
0.31 ms per round trip through the tunnel against 0.14 ms direct, and 200 MB in 0.77 s against 0.73 s.
`ssh -G` with `Include`, `Match exec` and hostile names, on OpenSSH 10.0.

*By reading:* versions, licenses and dates on crates.io; advisories and releases of russh on GitHub;
pull request 4281 (open, with conflicts, no answer from the maintainers); the sources of sqlx, russh,
`russh-config`, `ssh-key` and `netstat2`; RUSTSEC-2023-0071, fixed in the `rsa` 0.10 that russh uses;
the agent's pipe name in Microsoft's OpenSSH sources; `MaxAuthTries` 6 in the OpenBSD manual.

*Not checked:* anything on Windows (the owner check, the pipe, Pageant, `ssh.exe`) or macOS; whether
Microsoft's `ssh` forwards from a Unix socket; security keys through the agent; keyboard-interactive
against a real server; reconnecting; host key order against a real server with two kinds; Amazon RDS and
other providers.

*(2026-12, K4)* By running it, on Linux: password, "keyboard-interactive", RSA and encrypted key
files, `ssh-agent`, the three kinds of host key, hashed names, `ssh -G`, 30 channels with
`MaxSessions 2`, against OpenSSH 10.0. The Windows code was compiled and linted for
`x86_64-pc-windows-gnu`, not run: the CI proves the port's owner check, the pipe and `ssh.exe`.
Pageant has no test.

---

## Part 29 — Query Parameters *(new 2026-12)*

For version 0.3. Write `:customer_id` in a statement, run it, and be asked for the value. Replaces 9.3.
Serves UX (one query, many values, no editing of quotes) and No Magic (the values in use are in sight, and
are never pasted into the SQL). What was checked, and how, is in 29.9.

### 29.1 What counts as a parameter

**Decision.** `:name`, on the three databases. On SQLite also `@name` and `$name`, which are the same thing
there. The scanner of 2.7 finds them, one statement at a time, when it runs and never while typing.

| Never a parameter | Why |
|---|---|
| anything in strings, quoted names, comments, `$$ … $$`, MySQL `/*! … */` | text; `'10:30'` and `'a:b'` are safe |
| `::type`, `:=`, `@name` on MySQL | cast, assignment, the user's own variable |
| `a[1:n]`, `a[:n]` | Postgres slice; `a[:(:n)]` takes a value |
| a colon that touches a word, number, string or closing bracket before it: `'a':x`, `l:loop` | `JSON_OBJECT('a':x)`, MySQL labels |
| `?`, `?\|`, `?&` on Postgres | `jsonb` operators |
| anything in `CREATE` of a function, procedure, trigger or event | the body is stored, not run |
| `?`, `$1`, `?1` elsewhere | for now they go to the server as typed (OPEN-59) |

- **Two changes to today's scanner,** which gets these wrong: the colon that touches is one. The other is
  `ARRAY[:a, :b]`: brackets opened by `ARRAY`, `[` or `,` hold values, only others are slices.
- Names are letters, digits and `_`, and are compared exactly. `:id` and `:Id` are two.
- A statement with both names and `?1` or `$1` is refused before sending: our own markers would take those
  numbers.
- **One name is one value** in the whole run, however many times and in however many statements.

*(2026-12, Q2)* Where the rules differ from the table:

- On SQLite a colon that touches still starts a variable, as SQLite reads it; asked for nothing, it
  would be NULL unasked. `$1`, `:1` and `::int` are not names there and go as typed.
- `?` beside names is refused on MySQL and SQLite too, as `$1` is.
- A marker has its own number before `IS NULL` only when it is the whole left side: not in
  `a = :x is null`.

**A false positive never blocks.** The dialog has **"Run as written"**, which sends the text untouched. "Ask
for parameters", in the Query menu and the palette, turns the feature off for a tab, and is saved with it.
*Trade-off:* on SQLite a parameter without a value is NULL, silently, so "as written" is never a default.

### 29.2 How values are sent

**Decision.** Always as bound values, never as text inside the SQL, escaped or not. The marker is replaced
by the database's own, and the results stay the server's text (2.5), so **the grid shows exactly what it
shows without parameters.** This revises 9.3 and 1.2, which expected the binary formats and new decoders.

| | Marker | How | Rows |
|---|---|---|---|
| Postgres | `$n` | extended protocol, values and rows in text format, types left to the server | same text |
| MySQL | `?` | values bound into `@dbased_n`, then `PREPARE` and `EXECUTE … USING` as plain statements | same text |
| SQLite | `?n` | `sqlx::query` with bound values | same values |

- **Postgres** needs a second small change in our `sqlx-postgres` (OPEN-58): sqlx always asks for the binary
  format, for values and rows alike. With "text" for both and type 0 ("you decide") the server reads the
  value as it reads a quoted literal: dates, enums, `numeric`, `LIMIT`, arrays. *Rejected:* SQL `PREPARE`
  and `EXECUTE`, which needs no change, but takes no `EXPLAIN`, `CREATE TABLE AS` or `CALL`, and needs the
  values written as literals.
- **MySQL** has no text format for prepared statements: over the binary one a zero date arrives as nothing,
  and `FLOAT`, `ZEROFILL` and dates need our own rendering. `SET @dbased_sql = ?, @dbased_1 = ?, …` binds
  everything, the text too, and only the `SET` is binary. *Rejected:* `@dbased_1` straight in the user's
  text, which fails with "Illegal mix of collations" on a column of another collation.
- **Cost,** only for a run with parameters: MySQL three round trips more, Postgres none as built (29.7). Without parameters
  nothing changes.
- **All else is as today,** because it hangs on the stream of rows, not on the protocol: portions and pauses
  (26.1), caps, cancel and drain, notices, a `CALL` (its first result set), transactions. MySQL's `SET` and
  `PREPARE` save nothing by themselves. A cancelled statement with parameters keeps its session, which ends
  the exception of 3.2.
- **The checks read the text as typed,** never the rewritten one: read-only, transactions, time limits,
  search path. So a `select … where id = :id` is a read, and `delete … where id = :id` a write.
- **MySQL:** `ROW_COUNT()`, `FOUND_ROWS()` and a warning count see our `SET` instead of the statement
  before. A statement that has one of them and a parameter is refused, with the reason.

**What the value is.** The user types plain text without quotes. *Automatic* means:

| Postgres | MySQL | SQLite |
|---|---|---|
| the server decides from the place | text, but a number after `LIMIT` and `OFFSET` | a number if written as SQLite writes one (`7`, `1.5`), else text (`007`) |

*Why they differ.* On MySQL a number against a text column does not use the index and matches too much
(`5551234` found `05551234` and `5551234k`), while text against a number column is exact, above 2^53 too. On
SQLite text against an expression is silently never equal (`count(*) > '1'` is false), while a number
against a text column is converted. Where it guesses wrong, such as a MySQL `json` value, the row's menu
says **Text** or **Number**. On Postgres those send `text`, and the type the same number typed in the SQL
would have.

- **NULL** is a choice of the row, never the word typed. `= NULL` finds nothing, as in SQL.
- **`:x is null or id = :x`,** the usual optional filter, fails on Postgres with one `$1`: it cannot tell
  the type. So a marker before `IS NULL` or `IS NOT NULL` gets a number of its own, as text. Every other use
  of a name shares one: with two, `GROUP BY date_trunc(:u, d)` fails.
- **Lists.** A marker alone in `IN (:ids)` takes several values, one per line or separated by commas; one
  with a comma goes in quotes, as in CSV. Each becomes a marker of its own. "One value" in the menu turns
  that off. An empty list is refused before sending. The ceiling is the server's: 65,535 values, 32,766 on
  SQLite. On Postgres `= any(:ids)` with `{1,2}` works too.
- A value with a zero byte is refused: Postgres cannot take it.

**What cannot be a value:** a table or column name, an `ALTER ROLE … PASSWORD`, a `SET` on Postgres, a
view's definition, and `date :d` or `interval :d` on Postgres (`:d::date` works). DBased does not paste text
there instead (OPEN-60).

- `sql` knows the statements that never take one. Their run is refused before anything is sent, with "This
  statement takes no values. Write it in the text, or run it as written."
- `order by :column` runs and sorts by nothing. After `ORDER BY`, `GROUP BY`, `FROM`, `JOIN`, `INTO` and
  `UPDATE` the dialog says "A value cannot be the name of a table or column".
- In doubt the statement is sent, and the server's error shown, at its place in the text as typed.

### 29.3 Asking

**Decision.** A read asks only for what it does not know. A write always shows its values.

```
 Values for this query
 customer_id  [ 42                          ]  number v
 status       [ late, paid                  ]  2 values v
 since        [                             ]  automatic v
 [Run as written]                          [Cancel] [Run]
```

- **One row per name,** in the order they appear, over all statements that will run. The word at the right
  says what will be sent, and is its menu: Automatic, Text, Number, NULL, One value or Several, Secret.
- **Keys.** The first empty field has the focus. `Tab` moves; `Enter` goes to the next empty field, and runs
  when there is none; `Esc` cancels, and nothing changed. A single parameter is: run, type, `Enter`.
- **An empty field is not a value.** Running with one shows two buttons in its row, "NULL" and "Empty text".
- A list field grows to four lines as lines are pasted in, where `Shift+Enter` breaks a line.
- It opens before the old results are dropped, as 16.5 does.

**Running again.** With every value known, a statement that is clearly read-only runs at once with the same
values. Any other opens the dialog, filled in: `Enter` runs it. **"Run with Other Values…"**
(`Ctrl+Alt+Enter`, Query menu, palette) always asks, with the first field selected.

**The strip.** After such a run one line stays under the editor's toolbar: `customer_id 42 · status 2
values`. A click on one opens the dialog there; long values are cut. It appears, changes and goes only when
something runs, so typing moves nothing. *Why:* a value that is used without asking must be visible.

**Run all and selection** ask once. Unknown names of a later statement are asked for before the first one
runs, so a script never stops in the middle to ask.

**On a connection that confirms writes** (Part 16) there is one dialog, not two: the question of 16.4 with
the fields above the statements. There `Enter` never runs; without an empty field Cancel has the focus.

### 29.4 Remembering

- **Per tab, by name,** and saved with the session (18.1), so tomorrow the tab still knows. A new tab knows
  nothing: `id` means another thing there. Values follow a tab that changes connection.
- **Secret.** A name that ends in `password`, `passwd`, `pwd`, `secret` or `token`, or that the user marks.
  It shows dots, and lives only in memory until the tab closes. It is in no file, no `Debug`, no log and not
  in the strip. An error of the server that quotes it goes to the history without its message.
- *Honest limit:* the server may log it. On MySQL it is also in the session's variables, so a secret one is
  set to NULL after the statement; an administrator could see it until then.
- Other values are plain text on disk, as the same query with the value typed in is today (18.6).

### 29.5 What it changes elsewhere

| | |
|---|---|
| History (20) | one entry per text as typed, with the values of its last run, not the secret ones. Opening it fills the tab's values; still nothing runs. The details show them. Values count in `history_entry_kb` |
| Export, exact count | take the values of the run that made the result, not the tab's current ones |
| Load more by running again | the same: the Core keeps them with the result |
| Error position | counted in the rewritten text, so `sql` maps it back. On MySQL "near '?'" stays as the server wrote it; markers never change lines |
| Write confirmation | the statements as typed, with their values below; secrets as dots |
| Copy as INSERT | nothing: it reads the text as typed |
| Autocomplete | after `:` it stays silent, as today. Names already used in the tab: later |
| Formatter | keeps `:name` whole, as today; the two scanner changes get cases |
| Highlight | the grammar knows `?` and `$1`, not `:name`, and takes the colon for an error. The color comes from our own rule in `sql_highlight.rs`, if one can be written; the words after it must keep theirs |

### 29.6 Contract and storage

```rust
pub enum Parameters { AsWritten, Values(Vec<Parameter>) }
pub struct Parameter { pub name: String, pub value: ParameterValue, pub secret: bool } // name with its prefix
pub enum ParameterValue { Null, One(ParameterText), Many(Vec<ParameterText>) }
pub struct ParameterText { pub text: SecretString, pub kind: ParameterKind }
pub enum ParameterKind { Automatic, Text, Number }

Execute { .., parameters: Parameters }
Export { .., parameters: Parameters }
CountTarget::Statement { .., parameters: Parameters }
/// What files hold. `None` is a secret: only its name is kept. `Debug` hides the values.
pub struct SavedParameter { pub name: String, pub value: Option<SavedValue> }
SavedEditor { .., parameters: Vec<SavedParameter>, asks_parameters: bool }
HistoryEntry { .., parameters: Vec<SavedParameter> }
// ErrorKind gains
ParametersMissing { names: Vec<String> }, ParametersNotAllowed { statement: u32 },
ParameterInvalid { name: String }
```

*(2026-12, Q2)* `SavedValue` is `Null`, `One` or `Many` of a text and its kind. `ErrorKind` is no longer
`Copy`. `statement` counts from 0. A write that was not confirmed is refused before missing values are.

*(2026-12, Q5)* An entry's values count in its `size` too, so also in `history_mb`. A server message
counts as quoting a secret when it holds the value or its first 16 characters, since servers cut them.

*(2026-12, Q3, MySQL and SQLite)* After every run with values the `SET` variables are all set to NULL, not
only the secret ones, and the statement is deallocated: two or three round trips more than 29.2 counts.
MySQL keeps the names, empty, until the session ends. So a `ROW_COUNT()`, `FOUND_ROWS()` or
`SHOW WARNINGS` run *after* a statement with values sees this cleanup. MySQL takes 65,534 values, the text
being bound with them. A number with a fraction is bound as `DECIMAL` of its own size, not as a float.
`ParametersNotAllowed` says why.

*(2026-12, Q4)* The difference above is kept. What DBased itself shows is right: the affected row count
is the statement's, the same with values as without (tested), and DBased shows no server warnings. The
`SET` of more than 1,000 values is split, one round trip each, because MySQL 8.4 overruns its thread stack
near 21,000 assignments. The values of a run are kept with its results, for loading
more by running again; export and exact count get them in the command, so the UI keeps them per result.
An error's position is mapped where the statement is executed, for runs, counts and exports.

- Two types, so that a secret cannot reach a file by mistake. `CountTarget` stops being comparable.
- **The Core refuses a marker without a value** (`ParametersMissing`) before it claims the tab, as 16.5 does
  for writes. So a new way to run that forgets to ask fails, instead of finding NULL on SQLite.
- `sql` gets `parameters_in(statement, dialect)`, with the place of each marker (list, limit, name, null
  test), and `bind(statement, dialect, counts)`, which returns the new text, the order of the values and the
  map of positions. Both are pure.
- **In the drivers** `UserSql` carries the bound form beside the text as typed. `as_str()` is still the
  typed one, so every check of 29.2 is right without a change; only the place that sends takes the other. It
  is built in one function next to `counting` (1.2 rule 1): the user's text with nothing but markers
  changed.
- **Session file:** two fields in the tab's record, absent when empty; an older DBased ignores them.
  **History:** version 2 adds a column `parameters`, JSON or null. An older DBased leaves a version 2 file
  alone and keeps no history (20.4); the release notes say so.
- No new number for Part 24: the ceilings are the servers'.

### 29.7 Steps

| Step | Files | Needs |
|---|---|---|
| Q1 `sql`: the rules of 29.1, places, `bind` | `sql/src/{scanner,params}.rs`, new `bind.rs`, tests | |
| Q2 contract and fake | new `commands/src/parameters.rs`, `{command,count,session,history,error}.rs`, `fake/` | |
| Q3 drivers | our `sqlx-postgres`, `Cargo.toml`, `core/src/{user_sql.rs,drivers/*/session.rs}` | Q1, OPEN-58 |
| Q4 Core: run, load more, count, export, positions | `service/{tab.rs,tab/,dispatcher*,count/,export/}` | Q2, Q3 |
| Q5 Core: files | `session/format.rs`, `history/{schema,queries}.rs`, `history_task.rs` | Q2 |
| Q6 UI: dialog, strip, running again | new `ui/src/{parameters_dialog.rs,state/parameters.rs,editor_panel/parameter_strip.rs}`, `workspace.rs`, `registry.rs`, `menus.rs`, locales | Q1, Q2 |
| Q7 UI: one question with 16.4, session, history, highlight | `confirm_write.rs`, `state/ui_state/write_intents.rs`, `history_dialog/`, `workspace/session/`, `sql_highlight.rs` | Q5, Q6 |
| Q8 proof on the three databases, both languages, screenshots | `core/tests/`, `ui/src/tests/` | Q4, Q7 |

In parallel: Q1 with Q2; then Q3, Q5 and Q6; then Q4 and Q7. Q4 not with K5 (dispatcher), and Q6 not with K7
(locales, registry). SQLite and MySQL in Q3 do not wait for OPEN-58.

*(2026-12, Postgres, OPEN-58 approved)* How it differs from 29.2 and 29.9:

- **One batch, no extra round trip.** `PgArguments::use_text_format()` makes sqlx send `Parse`, `Bind`,
  `Describe` (portal), `Execute` and one `Sync` of the unnamed statement. The server is not asked for the
  types first, so the columns arrive as in the simple protocol, custom types included, and DBased names them
  as it does without values. The cost in 29.2 for Postgres is gone. About 60 lines instead of 10.
- **What is declared.** Automatic is OID 0. "Text" is `text`. "Number" is `int4`, `int8` or `numeric`, as
  the server types the same number typed in the SQL; anything else is refused. A marker before `IS NULL` is
  always `text`.
- **Headers** of a slow or empty result come from a `Parse` and `Describe` with the same types (`prepare_with`);
  the statement cache is off, so it is unnamed and nothing stays prepared.
- `ParametersUnsupported` is gone: every database takes values.
- **Pooler in transaction mode** (tried: PgBouncer 1.26, pool of 2, four clients, 1,200 runs with values):
  every run got its own values and columns, no error. The batch has one `Sync`, so the pooler cannot put
  another client between its steps. What a pooler does to session settings is as without values.
- The server's errors for a value are its own, and can quote it: `invalid input syntax for type integer:
  "word"` has no position, unlike the same literal. History treats it as 29.6 says.

**Ending the patched copy.** Read in sqlx `main` (b509740, 2026-12-20; 0.9.1 is the last release): it still
asks only for binary and forces `DateStyle` and `TimeZone`; `message` and the stream are private, so no
public hook can send another `Bind`, `raw_sql` takes no values, and `after_connect` cannot undo a startup
parameter. Open upstream: #1480 (types without binary input) and #2382 (`TimeZone` cannot be overridden).

| Way | What it takes | Verdict |
|---|---|---|
| Offer both options to sqlx | Two small PRs: do not send `DateStyle`/`TimeZone` (like `extra_float_digits(None)`), and a text format for a query's values and rows (answers #1480) | **Recommended.** Nothing to maintain once released; may take long or be refused |
| A public hook that exists | None does either | Not possible |
| Our own protocol layer for the user's statements (`postgres-protocol`) | Startup, SCRAM, TLS, cancel, rows, notices, types, errors, beside sqlx's connection, whose stream cannot be shared | No: a second driver to prove and keep |
| Another driver (`tokio-postgres`) | Does not force the settings and lets a value be text, but asks for binary rows (`Some(1)` in `encode_bind_raw`); text rows only by `simple_query`, without values | No: the same patch, after rewriting the Postgres driver |

Until upstream takes them, each change is a file in `sqlx-postgres-dbased/patches/`, and `import.sh
<version>` imports a release and applies them, or says which no longer applies.

*(2026-12, Q6 and Q7)* How the screens differ from, or settle, 29.3 to 29.5:

- **The UI asks the Core before it asks the user.** A run that needs the dialog first sends an `Execute` with
  no value at all, which the Core refuses before it claims or sends anything. `ParametersMissing` opens the
  dialog; any other refusal, such as a statement that takes no values, is said in the status bar, and the old results
  stay. A run that needs no dialog is sent at once, and a refusal fails it like any other.
- A click on a value of the strip is "Run with Other Values…" from the editor as it is then, run the same way
  (all, or the current statement or selection), with the focus on that name.
- On a connection that confirms writes, the fields hold the values, secrets as dots, so the statements are
  not followed by a second list of them. "Run as written" there is a click, never `Enter`.
- In the strip and in the history's details a secret's name is followed by dots *(2026-12, K8; it was
  left out of the strip, which read as a value missing)*.
- The values of a history entry take one of the eight lines of its SQL preview.

### 29.8 Acceptance and risks

- *Rules:* a row per line of 29.1 and dialect; a script of 5,000 lines without parameters runs as fast as
  today.
- *Same result,* per driver: the type matrix of 2.5 with and without a parameter gives equal cells and
  headers.
- *Values,* per driver: `' ; -- \` and line breaks, also with `standard_conforming_strings = off` and
  `NO_BACKSLASH_ESCAPES`; NULL; 2^53 + 1; dates; `LIMIT`; a list of 1, 3 and 5,000; `:x is null or …`; the
  same name twice and in two statements; a text column of another collation.
- *Session:* cancel during each of MySQL's steps; pause, load more, and load more after a pause ended with
  other values in the tab; an error in a transaction; each mode of Part 27; a table altered between two
  runs.
- *Screen,* real keymap: run, type, `Enter`; run again is one `Execute` without a dialog; a `delete` asks
  each time; `Ctrl+Alt+Enter`; `Esc` keeps the old result; "Run as written" sends the text byte by byte; on
  Production `Enter` sends nothing; the strip does not move while typing.
- *Privacy:* a secret is in no file, byte by byte, nor in `Debug` output; other values survive a restart.
- *Core:* `Execute` with a marker and no value sends nothing.

**Risks.**

- *Our copy of sqlx has two changes,* imported at each upgrade by its `import.sh`. If they are lost, the
  build or the tests "same result" and server settings fail.
- *One name, two types* (`i = :x or s = :x`) fails on Postgres. The server's message is clear; `:x::text`
  solves it.
- *MySQL's `ONLY_FULL_GROUP_BY`* refuses `group by date_format(d, :f)`, because its markers have no numbers.
  The error stays; grouping by the column's alias works.
- *A repeated read uses an old value* the user no longer thinks of. The strip is the answer.

### 29.9 What was checked

*By running it* (throwaway program, 2026-12-27; sqlx 0.9.1 with our patch and the change of 29.2, Postgres
17, MySQL 8.4, bundled SQLite):

- *Postgres:* 23 values of 21 types, equal text by both ways; enum, composite and `xml` headers arrive with
  their real name, not `?`. Types found for comparisons, `LIMIT`, `IN`, `any`, `jsonb`, `INSERT`, `EXPLAIN
  ANALYZE`, `CREATE TABLE AS`, `CALL`, `DECLARE`. Every failure named above. Two statements in one text are
  refused by the server. Cancel, also after a pause of 1 s with 2,000 rows read, and the session goes on. An
  altered table between two runs. No prepared statement left. 1.1 ms against 0.6 ms per run, local.
- *MySQL:* 16 column types equal, a zero date and `ZEROFILL` too, and what the binary format gives instead.
  Text and numbers against each kind of column, with the plans. Collations, `latin1`, `CALL` with two result
  sets, no commit by `PREPARE`, a read-only transaction, `KILL QUERY`, 5,000 values in 88 ms.
  `max_execution_time` counts over `EXECUTE`, so 26.1 applies. 2.9 ms against 0.9 ms per run, local.
- *SQLite:* number and text against columns, expressions, `json_extract`, `LIMIT` and `INSERT`; views and
  triggers refuse parameters; sqlx refuses `:a` by name, hence `?n`; `:a` without a value is NULL.
- *Our scanner and the editor's grammar,* on the cases of 29.1 and 29.5.

*By reading:* `sqlx-postgres` (`run`, `Bind`), `sqlx-mysql` (it skips the types the server gives for
parameters) and `sqlx-sqlite` (`bind`); our drivers, tab and history.

*Checked with the implementation:* Postgres 14, 17 and 18, the type matrix (52 values of 46 types, with
`DateStyle` and `TimeZone` set by database and by role), and PgBouncer in transaction mode (29.7).

*Not checked:* MariaDB; a cancel during MySQL's `SET`; whether a desktop or gpui takes `Ctrl+Alt+Enter`; a highlight rule for
`:name`; the ceilings of list sizes, taken from the protocols and SQLite's default.

---

## Part 30 — Several Cursors *(new 2026-12)*

Asked for by the product owner: `Ctrl+D` selects the next occurrence as in VS Code, and typing edits all
of them. Closes OPEN-6 and replaces the parts of 9.4 that said "needs upstream". Serves UX and
Performance (it must not cost a frame to anyone who does not use it).

### 30.1 The facts

The pinned editor (gpui-base 0.9.1) **already holds several selections**, paints them all and edits them
all. What it lacks is a way to ask for them. Proven through the real keymap on our own workspace:

| Action, with several cursors | 0.9.1 |
|---|---|
| Typing, Backspace, Delete, Enter with indent, Tab, cut, copy | every cursor |
| Arrows, Home, End, words, each with Shift | every cursor |
| Undo, redo | text and cursors come back; typing coalesces as with one cursor |
| Paste | one line per cursor when the counts match; a last line break or CRLF spoils it (fixed in 1.0) |
| Brackets and quotes | the pair is not closed, so `(` gives `(` |
| Escape | keeps the first one |
| Alt+Click, column drag, cursor above and below | there already |
| Composition, **dead keys on Linux** | **all but one are lost**, also upstream today |
| Two selections that touch (`ab` twice in `abab`) | joined into one (fixed after 1.1.0) |
| **Undo of nine letters** | **0.35 s at 10 cursors, 3.6 s at 100** (release, 1,000 lines, 30.6): one parse per letter and cursor (fixed in 1.0) |

*Public API of 0.9.1:* `add_selection`, and getters for the first selection only. No list, no count.
*Later:* `selections()` and `set_selections()` (0.13), one parse per undo (1.0), `begin_undo_group` (1.1.0).
On `main`, for the release after 1.1.0: `SelectNextOccurrence`, `SelectAllOccurrences`, `ToggleComments`,
and moving and copying lines for each cursor.

*Our own code assumes one cursor in more places than 9.4 says:*

| Ours | With several |
|---|---|
| `word_motion.rs` (`Ctrl+Backspace`, `Ctrl+Left` and family) | if the **first** cursor is at punctuation (`a.id`), only it acts and the others are lost; otherwise the library acts on all |
| `line_edges.rs`, `indentation.rs`, `suggestions.rs` | rely on `may_have_cursors`, a guess from keys and clicks: wrong after `add_selection`, and when undo brings cursors back |
| `line_commands.rs`, `statement_selection.rs`, `format_command.rs` | act on the first, drop the others |
| `run_request` | runs the first selection: after `Ctrl+D`, the text `id` |
| Saved session | keeps the first |

Highlighting and the error underline do not depend on cursors.

### 30.2 The options

| Option | Cost | Verdict |
|---|---|---|
| **Stay on 0.9.1**, keep our own list beside `add_selection` | about 250 lines, half of them guessing when the list is stale | no: undo stays slow, and the guess is the bug we have now |
| **Update the library**, then a small finder of ours over `selections()` and `set_selections()` | the update, plus about 200 lines | **yes** |
| Update, and use upstream's two actions as they are | about 20 lines, and the next release | no: see below |
| Contribute what is missing | small; the last such proposal was merged in two days | later, for dead keys (OPEN-63) |
| Carry a patch | a 13,000-line file that changes weekly | no |

**Why not upstream's actions.** They have no "skip" and no "undo the last cursor", and what they remember
(whole words or not) is private: after we remove a cursor, the next `Ctrl+D` on `id` would also take the
`id` in `grid`. Four commands need one memory. If upstream gains the other two, ours is deleted.

**What the update costs, tried in a copy** (0.9.1 to 1.1.0; `gpui-pre` 0.3.12 to the official `gpui` 0.3.0,
which 1.0 moved to, so 0.1 changes too). Three compile errors in `ui`: two `IntoElement` that are now
automatic, and `open_window`, now asynchronous. Then **22 of 946 UI tests fail**, nearly all where a
question is confirmed. One is about safety: Enter on the Run button of the production question now runs.
Each has to be understood, not adjusted. The app crate, Windows and real frames were not tried.

The update was due anyway (monthly, 0.1), and it is the real work and the real risk here.

### 30.3 What the user gets

| Action | Keys (Cmd on macOS) | |
|---|---|---|
| Select Next Occurrence | `Ctrl+D` | at a cursor: the word. Again: the next one, from the top after the end |
| Skip Occurrence | `Shift+Alt+D` | lets go of the last one and takes the next |
| Undo Last Cursor | `Ctrl+U` | back one step of the three others |
| Select All Occurrences | `Ctrl+Shift+L` | |
| Cursor above, below | `Ctrl+Alt+Up`, `Down` | as today |
| Cursor at a click; columns | `Alt+Click`; `Alt+Shift+drag` | as today, and `Ctrl+Alt+drag` on Linux |

- **Run Current** *(2026-12, M2)*: a word that `Ctrl+D` took from a cursor is not text the user picked,
  so with that one selection the statement at it runs. Text the user selected runs as text, as before.
- **Words and case.** Starting from a cursor, only whole words; from text the user selected, anywhere. Always
  the same case, as in VS Code by default. SQL ignores case, but `ID` in a string is not `id`, and what gets
  edited must be what is seen. A word is letters, digits and `_`: `a.id` gives `id`.
- **Selections with different texts:** `Ctrl+D` does nothing. Several cursors: each selects its word first.
- **Strings and comments count** as text, like everything else. No Magic.
- **Escape** closes the suggestions, then leaves the first cursor, then cancels a run, one per press. Today
  a run is cancelled first: a key context `SeveralCursors`, bound after `Running`, changes that.
- **Undo Last Cursor** goes back only while nothing was typed, clicked or moved in between. It never
  changes text.
- **Copy and paste:** the library's. Copy joins with line breaks; paste gives a line to each when the
  counts match, else everything to each.
- **The status bar says "3 cursors"** while there is more than one. A cursor out of sight still edits.
- All four are in the Edit menu and the palette, in both languages.

**Keys.** `Ctrl+D`, `Ctrl+U`, `Ctrl+Shift+L` and `Shift+Alt+D` are free in our registry and in the library,
on Windows and Linux. `Ctrl+Shift+D` stays the theme, `Alt+Up/Down` select statements, `Shift+Alt+Up/Down`
copy lines. VS Code skips with `Ctrl+K Ctrl+D`, but `Ctrl+K` opens the search (14.1). MATE and others take
Alt+Click; the keys above do not need it. They act only when the text has the keyboard, not its search field.

**Limit** (Part 24): `cursors = 500`, 10 to 10,000. Select All above it **selects nothing** and says "3,120
occurrences; the limit is 500. Replace (`Ctrl+H`) changes them all." Taking the first 500 would edit
part of them, unseen. `Ctrl+D` stops there with the same line.

### 30.4 What each command does with several cursors

| Command | First step | Later |
|---|---|---|
| `Ctrl+Backspace`, `Ctrl+Delete`, words | **each cursor**, with our punctuation rule | |
| Run Current | the statement at the first cursor; several selections are never run as text | |
| Suggestions | stay closed; `Ctrl+Space` leaves one cursor (15.1) | accept in all |
| `Shift+Tab` | the library's, each cursor | ours, each |
| Up and Down at the ends | the library's, each cursor | |
| Move and copy lines, toggle comment *(2026-12, M4)* | each, one step to undo; lines next to each other move as one block; nothing moves when one is at that end | |
| Select statement, Format, Insert Name | as today: one cursor afterwards | |
| Saved session | the first | |

**Smart cursors (9.4.1) wait.** They change where "cursor below" lands, need their own rules and setting,
and `Ctrl+D` already covers the common case, repeated names. Nothing here blocks them:
`selections()` was what they lacked. Reconsider after real use (OPEN-64).

### 30.5 State

No change in `commands`, except the limit; nothing reaches the Core.

```rust
// ui/src/state/occurrences.rs: pure, no GPUI
pub type Selected = (Range<usize>, bool);          // as the library: reversed or not, first one first

#[derive(Default)]
pub struct Occurrences {
    whole_words: bool,
    last: Option<Range<usize>>,                    // where the search goes on
    steps: Vec<Step>,                              // for Undo Last Cursor
    shown: Vec<Selected>,                          // what we left; anything else starts over
}
pub enum Outcome { Select(Vec<Selected>), Nothing, TooMany { found: usize, limit: usize } }

impl Occurrences {
    pub fn next(&mut self, text: &str, now: &[Selected], limit: usize) -> Outcome;
    pub fn skip(&mut self, text: &str, now: &[Selected], limit: usize) -> Outcome;
    pub fn all(&mut self, text: &str, now: &[Selected], limit: usize) -> Outcome;
    pub fn undo_last(&mut self, now: &[Selected]) -> Outcome;
    pub fn forget(&mut self);                      // on every edit
}
```

- `now` different from `shown` means the user moved, clicked or edited: the memory starts again. No guess.
- `editor_panel/cursors.rs` reads `selections()`, asks, calls `set_selections()`, scrolls to the new one and
  turns folding off or on (30.6). `may_have_cursors` is deleted: "several" is `selections().len() > 1`.
- `steps` holds one entry per press, at most as many as the limit; entries are changes, not whole lists.
- *(2026-12, M1)* `newest()` gives M2 the range to scroll to. With a cursor, Skip only selects the words,
  as `Ctrl+D` does; Select All from cursors on different words does the same.
- *(2026-12, M2)* 1.1.0 joins selections that touch, so a match next to another is left out: `ab` in
  `abab` is taken once. What gets edited is what is seen.

### 30.6 Performance

One frame is 6 ms. With one cursor nothing new runs, except a length check per edit.
Release build, headless, whole layout but no GPU, on a **loaded** machine, so only for comparing:

| p50, script of 1,000 / 10,000 lines | 0.9.1 | 1.1.0 | 1.1.0, folding off |
|---|---|---|---|
| A letter, 1 cursor | 7.4 / 5.4 ms | 6.4 / 7.8 ms | 5.8 / 5.5 ms |
| A letter, 10 cursors | 7.7 / 5.0 ms | 7.8 / **40 ms** | 6.4 / 5.7 ms |
| A letter, 100 cursors | 9.8 / 8.1 ms | 22 / **395 ms** | 7.6 / 7.4 ms |
| A letter, 1,000 cursors | 33 / 35 ms | 32 / **4,100 ms** | not run / 38 ms |
| Undo of nine letters, 10 cursors | **349** / 48 ms | 7 / 10 ms | 7 / 7 ms |
| Undo of nine letters, 100 cursors | **3,600** / 516 ms | 12 / 23 ms | 13 / 18 ms |

- Finding every `id` in 732 KB (30,000) takes 0.5 ms, so `Ctrl+D` searches the whole text each time.
- **1.1.0 looks for foldable blocks once per cursor**, which is what makes long scripts slow. So folding is
  off while there are several cursors, and back with one. This also opens every fold, so no cursor hides
  in one. *(2026-12, M2)* A block whose lines were edited meanwhile has no fold mark until they are edited
  again: the only way to ask for it is a new highlighter, which costs 0.1 to 0.3 s. Other blocks keep theirs.
  The fold column goes with folding, so an empty strip of gutter marks of the same width keeps the text from
  moving.
- Up to about 100 cursors add 2 ms or less to a letter. Beyond that a letter takes more than a frame,
  which a deliberate mass edit can afford. Moving 1,000 cursors took 7 ms.
- *(2026-12, M2)* Built, same kind of measure, p50 at 1 / 10 / 100 cursors, load about 10 (`tests/several_cursors_timing.rs`,
  release without LTO): a letter 3.2 / 3.3 / 3.5 ms in 1,000 lines and 10 / 9 / 11 ms in 10,000; undo of nine
  letters 3.6 / 3.7 / 7.8 ms and 10 / 10 / 15 ms; back to one cursor under 6 ms.

### 30.7 Steps

| Step | Files | Needs |
|---|---|---|
| U1 the update, on its own branch: compile, the 22 tests, `app`, 0.1 rewritten, Windows CI, `scripts/perf.sh` before and after, every screen looked at | `Cargo.toml`, `ui/src/lib.rs`, `grid/body.rs`, `workspace/value_layer.rs`, dialogs, tests | no other UI branch half done |
| M1 the finder, pure | new `ui/src/state/occurrences.rs` | |
| M2 the four commands, status bar, limit | new `editor_panel/cursors.rs`; `actions.rs`, `registry.rs`, `menus.rs`, `workspace/indent_status.rs`, `commands/limits.rs`, `limits_page/texts.rs`, locales | U1, M1 |
| M3 our commands with several cursors | `word_motion.rs`, `line_edges.rs`, `indentation.rs`, `suggestions.rs`, `editor_panel.rs` | U1; after M2 |
| M4 lines for each cursor, toggle comment | `line_commands.rs` | done with M2 and M3: our own commands, one edit in an undo group |

M1 runs beside U1. M2 with M3 is what ships; M4 can wait. U1 touches what K6 and K7 (28.9) touch: after them.

**Done in U1** *(2026-12, U1)*, gpui-component 1.1.0 on `gpui` 0.3.0:

- Its dialogs focus their first control and confirm an Enter nothing took. The rule of 16.4 holds through
  `modal`, which takes the key before the dialog does; a dialog that must open with no button chosen (Settings, the news of lost changes) puts the focus
  on its own text. A button clicks as the key is released, and one Enter still answers one dialog
  (`tests/dialog_enter/stacked.rs`).
- Its tab bar is a tab stop of its own and gets a menu button when the tabs overflow. Its scrollbar asks for
  frames to fade in. Keyboard now reaches the choices of the settings (`ButtonGroup`).
- It rings a button only after a key press, so one the app focuses goes through `modal::show_focus`. It
  draws dialogs above a fixed popup priority, so ours use `layer_priority`, and it caps a long menu at half
  the window, so `popup` raises the cap.
- It pads the panel of a lone tab under a tab bar, so every panel of ours declines the padding.
- For M2: `InputBaseState::selections`, `set_selections`, `add_selection`, `begin_undo_group`,
  `end_undo_group`, `set_folding`.

**Gate of U1.** The grid's p95 (Part 21) and the start are no worse, every question still refuses a stray
Enter, and Windows opens. If one cannot be met, the update waits and so does this Part.

**Acceptance.**

- *Finder:* word at both of its ends, whole words against `grid`, case, accents, `aaa`, wrapping, skip then
  next, skip the only one, undo after each command, after an edit, over the limit, an empty text.
- *Editor, through the real keys:* `Ctrl+D` three times, type, one `Ctrl+Z` per step as with one cursor;
  the same word with `Ctrl+Backspace` at `a.id` in any order of cursors; Escape three times during a run;
  undo brings cursors back and Up still moves them all; the search field ignores the keys.
- *Run Current* after `Ctrl+D` sends the whole statement, in Production with its question.
- *Speed:* undo of nine letters at 100 cursors under 100 ms; a letter at 10 cursors within 1 ms
  of one cursor, also in 10,000 lines.
- *By hand:* Alt+Click on GNOME and Windows; accents and quotes with a Brazilian and a US-International
  keyboard on both.

### 30.8 Risks

- **The update** (30.2). The new `gpui` has no history with us, and 22 failures were counted, not solved.
- **Dead keys on Linux.** `´` then `e` leaves one cursor, by the library's own rule. On US-International,
  `'` is a dead key, so quoting ten values does not work there. On ABNT2 `'` is a plain key. On Windows the
  dead key seems not to start a composition (read in the source, not tried).
- **Cursors out of sight** change text nobody is looking at. The count in the status bar and one undo are
  the answer.
- *Not checked:* Windows, macOS, Wayland, real frames with a GPU, a real input method.

---

## Part 31 — What DBased Leaves on a Server *(new 2026-12)*

Asked for by the product owner, who uses DBased on their company's databases: sessions and
transactions must be trustworthy and hold nothing without need, and a query after a long idle time
must reconnect instead of failing. Extends 2.2, 26.1 and 28.6. Serves Performance (of others too),
UX and No Magic.

### 31.1 The table

Asked of the server (`pg_stat_activity`, `pg_locks`, `backend_xmin`, `innodb_trx`, `metadata_locks`,
the process list) on PostgreSQL 14, 17 and 18 and MySQL 8.4. "Nothing" means a connection may be there, with no
transaction, snapshot or lock.

| State | What the server holds | What ends it |
|---|---|---|
| Connected, or a tab that never ran | no connection | |
| After a read, an error or a cancel | the tab's connection, idle; after a cancel one of the pool too | `idle_minutes` (5) |
| The same with a `SET`, temporary table, prepared statement or lock in it | the tab's connection, and what the user made | the user: closing the tab or the connection |
| **Result paused**, more rows to load | connection, transaction, snapshot and a lock on the table: `VACUUM` keeps dead rows, and `ALTER TABLE` waits | the next run in the tab, or `pause_seconds` (30) |
| Transaction open | connection, transaction and its locks; on MySQL the snapshot too | **only the user** |
| Browse, metadata, names, count | pool connections, idle: at most 5 | `idle_minutes` |
| Export | one connection, transaction, snapshot and lock, while it runs | its end or cancel |
| Tab closed | nothing of the tab; an open transaction is undone, after the question of Part 27 | |
| Connection closed, or quit | no connection | |
| Killed | no connection: the system closes the sockets. A running statement ends within about 10 s | |
| Network cut without a word | everything the connection held, a running statement and an open transaction included | Postgres: about 5 min (measured, 60 s plus 8 questions 30 s apart). **MySQL: not DBased**: still there after 14 min, until the server's own TCP keepalive (2 h by default on Linux) or `wait_timeout` (8 h) |

**Connections of one window**, for each saved connection: up to 5 of the pool, one per tab that ran, one
per running export, and for a moment one for a cancel that finds the pool full. Eight tabs that ran have
eight.

### 31.2 Rules

- **An open transaction is never ended for being idle.** Part 27 warns about it.
- **An idle session is closed only when it holds nothing the user made**: no transaction, and every
  statement it ran is one known to leave nothing (`dbased_sql::session_trace`). A statement that is not
  known, a function call included, keeps the session. Nothing is said, because nothing was lost: the
  next run opens another.
- **A session unused for 5 s is asked whether it is alive** before a run, by the protocol's own ping, not
  by a statement. It costs one round trip. A script that starts by asking about the statement before
  (`ROW_COUNT()`) is sent without the question, which would change the answer on MySQL.
- **The server is asked to notice a client that vanished.** On Postgres each connection asks for
  `tcp_keepalives_*` from `server_keepalive_seconds` and `client_connection_check_interval` of 10 s, and for
  every digit of a float (`extra_float_digits`). MySQL has no such setting for a session.
- **DBased never changes a setting of a server connection that other clients of a pooler share.** What it asks
  for goes in the startup packet, never as `SET` or `set_config`.
  - A pooler that refuses a startup parameter (SQLSTATE 08P01 naming one, or 0A000) is connected to again
    without any of ours, and nothing is set: floats are exact by default since PostgreSQL 12, and keeping the
    server connection alive is the pooler's business there.
  - A direct server that rejects one (too old, a platform without it, not permitted) names it, and only that
    one is left out.
  - Only the first connection of a saved connection can be refused: what it was accepted with is what every
    later one asks for. Nothing refused costs no extra round trip.
  - A read-only connection still asks for its own setting, and fails where that is refused (32.3).
- **Two settings of ours are still `SET`.** Pool connections set `datestyle = 'ISO'` after connecting: a
  startup parameter would replace the date order of the database or role. PgBouncer keeps `datestyle` apart for
  each client. An export sets on its session what the tab's session holds and its own does not
  (`search_path`, `datestyle`, `timezone`, `role`), so a tab that changed nothing sets nothing. Through a
  pooler that shares connections, what a tab did change stays on the server connection the export used, unless
  the pooler keeps it apart (`search_path` only from PgBouncer 1.26 on PostgreSQL 18, `role` never).
- Closing a pool waits at most 10 s: on a silent network quitting would never end.

### 31.3 A connection found dead

| When | What happens |
|---|---|
| Before anything was sent, no transaction | a new session, the statement runs once, and a notice says that `SET`, `USE` and temporary tables started over |
| The same, but the user had set something, and the script is not clearly read-only | nothing runs: `SessionSettingsLost`. The next run uses a new session |
| Before anything was sent, transaction open | nothing runs: `ChangesLost` and `TransactionLost` |
| After it was sent | never run again, reads included: `LostWhileRunning` says that it may or may not have finished |
| Browse, metadata, count | the pool tests a connection before use (2 s) and opens another |
| The tunnel dropped | the next thing the user does connects once and is then served. What the app asks for by itself, such as the names for the search, does not |

- *Why a write waits when settings are gone:* after `SET search_path = b` or `USE b`, `DELETE FROM
  orders` on a new session would reach another table. *Trade-off:* one more click, only there.
- **"Load more" after a lost pause** runs the read again. That is what the button says it does (26.1), and
  only a plain read pauses.
- A server that ends the statement itself and says so (`57P01`) is reported in its own words.

### 31.4 "Does not accept encryption"

The drivers say it only when what answered said so: `N` to Postgres' `SSLRequest`, or a MySQL greeting
without the TLS flag. A server that accepts TLS is therefore never reported as not accepting it. But
**what answers may not be the database**: PgBouncer has TLS towards clients off by default, whatever the
database behind it has. The text now says "what answers at `<host>:<port>`", names a pooler or proxy as
the usual reason, and says what to ask for. Every mode that demands encryption, Verified included, is
offered "Connect without encryption" behind a question (5.3).

### 31.5 Settings

`[limits]` (Part 24): `idle_minutes = 5` (0 to 1,440; 0 never closes one), `server_keepalive_seconds = 60`
(0 to 3,600; 0 is off), and `pause_seconds` is now 30 (0 to 3,600; 0 never pauses). A change of the
first two reaches the pool at the next connect.

*Trade-off of a shorter pause:* "Load more" after 30 s runs the statement again. The snapshot and lock of a
forgotten result matter more on a shared database.

---

## Open decisions

### Resolved

- **OPEN-1 (Ad-hoc result cap).** Decided in 2.3: two caps, row count and memory
  budget, whichever first, user-configurable.
- **OPEN-2 (Page size).** Decided in 2.4: 200 rows, user-configurable.
- **OPEN-3 (Browse pagination).** Decided in 2.4: keyset by default (implies
  continuous scroll), `LIMIT/OFFSET` fallback for keyless tables.
- **OPEN-4 (DDL invalidation).** Decided in 4.2: automatic on DBased's own DDL,
  detected by tokenizer + AST parsing with conservative over-invalidation, not
  by keyword matching. Manual refresh covers external changes.
- **OPEN-5 (No-PK tables).** Decided in 2.6: read-only by default, explicit
  all-columns opt-in with a rollback-on-multi-row safety net.
- **OPEN-6 (SQL editor multi-cursor).** Decided and **reduced in scope
  (2026-11)**: build on the multi-cursor support that now exists upstream. Plan
  below.
- **OPEN-7 (SQL parsing strategy).** Decided (2026-11): hybrid of an in-house
  tokenizer and `sqlparser` (2.7).
- **OPEN-8 (Dependency sourcing for the UI).** Decided (2026-11): crates.io with
  exact pins, scheduled upgrades, escape hatches in 0.1.
- **OPEN-9 (UI de-risking).** Decided (2026-11): week-one spike gate (Part 10).
- **Keyring store wiring and the Linux fallback.** Decided by the spike
  (2026-11): `keyring-core` + `zbus-secret-service-keyring-store`
  (`rt-tokio-crypto-rust`), blocking calls on `spawn_blocking`, prompt-per-session
  fallback on `PlatformFailure` / `NoStorageAccess` (5.1).

### OPEN-6 detail: multi-cursor plan (revised 2026-11)

*(2026-12)* Replaced by Part 30; kept for its history.

**Original plan** (before verification): build multi-cursor natively because the
editor had a single `Selection { start, end }`.

**Current state.** The editor now has a normalized multi-selection model with
Alt-click, `AddCursorAbove` / `AddCursorBelow` actions, and a public
`InputBaseState::add_selection(range, cx)` API (merged October 2026), which is
the programmatic equivalent of Alt-clicking another cursor.

**Remaining work, in order:**
1. Verify behavior (Part 10). *Spike, 2026-11:* Alt-click and
   `add_selection` work, including select-all-occurrences on a 100K-line file
   (capped at 5,000 selections in the spike). Still to check by hand: undo
   atomicity across cursors and multi-cursor painting.
2. Build **select-next-occurrence** (Ctrl+D) and **select-all-occurrences**
   (Ctrl+Shift+L) in `ui` on top of `add_selection`, as keymap-layer actions
   (9.4), then skip occurrence, undo last cursor and toggle line comment. *(Revised 2026-11, editor UX.)* The full default
   mapping and what each command needs from upstream are in 9.4.
3. Smart multi-cursor (9.4.1), on by default.
4. Multi-cursor-aware completion (primary-cursor only until then).
5. Anything missing or buggy is fixed **upstream first**: open a design
   issue, follow the project's contribution rules, carry a pinned fork/branch
   (0.1) only until the PR merges. Known upstream asks: a public getter for
   the selections (also needed by tests, 7.1), atomic multi-selection edits
   for one undo step, removing the last added selection, and adding a cursor
   at a position without a click.

The editor stays behind the swappable sub-component interface (6.1), so the
fallback paths (a wrapped or custom editor element) remain available.

### Still open

- Emoji/symbol picker (6.1): low priority, command palette only; may be dropped.
- Formatting presets (9.6): names and contents of the 3-4 bundled presets,
  chosen by the product owner when phase 2 is scheduled.
- Documentation strategy is being defined separately and, once agreed, becomes
  its own standard (and likely a Constitution pillar).
- Part 10 remaining checks (gate status there): CJK composition with a real
  input method, Wayland runs, lower-end hardware and GPU contention.
- Detaching a result tab to its own OS window (9.2, Later): whether the
  second-`Root`-window technique is acceptable is a product call, to be made
  when the feature is scheduled.
- **Core service (Part 11), product calls: decided 2026-11** (all six follow
  the recommendation):
  - Running in a disconnected tab connects automatically with the saved
    password, showing "Connecting".
  - Re-running in a tab replaces its unpinned result tabs and releases their
    buffers.
  - Per-result caps stay; total result memory is shown in the status bar; a
    global budget only if real use shows a need.
  - Run-all continues after a truncated statement (a cap is not an error).
  - Deleting a connection with open tabs asks, then closes those tabs.
  - "Save password" is checked by default (OS keychain, 5.1).
- **SQLite driver (Part 12), product calls** *(new 2026-12)*:
  *Decided 2026-12 by the product owner: OPEN-11 to OPEN-13 follow their
  recommendations. OPEN-10 was decided later (2026-12): out of the MVP.*
  - **OPEN-10, in-memory databases.** `:memory:` is private to one
    connection, so every tab and the explorer would each see a different,
    empty database that vanishes on disconnect. *Recommendation:* out of the
    MVP; a scratch database is a temporary file the user creates.
    *Decided (2026-12):* out of the MVP, as recommended; revisit after the MVP.
  - **OPEN-11, creating database files.** Connect never creates a file
    (12.2). Should the dialog offer an explicit "Create new file…" (save
    prompt, then the Core creates an empty database through a new
    `CreateDatabaseFile { request, path }` command answered by
    `RequestCompleted`)? *Recommendation:* yes; it is small, explicit, and
    saves a trip to the sqlite3 shell.
    *Implemented (2026-12)* as recommended, through `CreateDatabaseFile`; an
    existing file is never opened or overwritten.
  - **OPEN-12, foreign keys.** sqlx turns `PRAGMA foreign_keys` on for every
    connection (and the bundled build defaults it on), while the sqlite3
    shell and many tools leave it off, so a `DELETE` the shell allows can
    fail in DBased. *Recommendation:* keep it on (data safety), document
    it, and let users run `PRAGMA foreign_keys = OFF` in a tab; no setting
    in the MVP.
  - **OPEN-13, rowid as row identity.** For browse and editing (2.4, 2.6), a
    rowid table without a primary key still has a stable `rowid` (it can be
    renumbered only by `VACUUM` when no `INTEGER PRIMARY KEY` aliases it).
    *Recommendation:* use `rowid` for keyset paging and as the tier-1 key of
    such tables, so they are editable like in other SQLite tools; `WITHOUT
    ROWID` tables always have a primary key anyway. The alternative keeps
    them read-only by default as in 2.6.
    *(2026-12.)* Part 13 is written with this recommendation (13.2); the
    alternative only removes the `rowid` row of its identity table.
- **Simple row editing (Part 13), product calls** *(new 2026-12)*:
  *Decided 2026-12 by the product owner: OPEN-14 to OPEN-16 follow their
  recommendations.*
  - **OPEN-14, confirming an apply.** Should Apply (`Ctrl+S`) write at
    once, or always show the preview and ask first? *Recommendation:*
    write at once, like DBeaver's Save; the preview is one action away,
    every apply is one transaction that rolls back on any surprise, and
    the risky mode (all-columns key) already asks when it is turned on.
  - **OPEN-15, what counts as a conflict.** Key match only (last writer
    wins, as in DBeaver), or key match plus the loaded value of each
    edited column, so a concurrent change to the same cell is caught?
    *Recommendation:* key plus edited columns (13.5): it prevents silent
    lost updates at the cost of a rare false conflict, which is safe (the
    apply rolls back and says so).
    **Revised 2026-12:** a delete matches the whole loaded row (13.5).
  - **OPEN-16, binary values.** Binary columns and SQLite `BLOB` cells are
    read-only in the MVP (13.3). The alternative is typing hex (`\x…`).
    *Recommendation:* read-only for the MVP; binary editing belongs with
    "load from file / save to file", which is Later.
- **Global search (Part 14), product calls** *(new 2026-12)*:
  - **OPEN-17, `Ctrl+K` as a direct key.** In VS Code `Ctrl+K` starts two-key
    shortcuts, such as the planned `Ctrl+K Ctrl+D` (skip occurrence). It cannot
    do both without a one-second wait (14.1). *Recommendation:* `Ctrl+K` opens
    the search; two-key shortcuts, if ever needed, use another first key.
  - **OPEN-18, searching columns.** About ten times more names, and common ones
    such as `id` match everywhere (14.2). *Recommendation:* not in the first
    version; later as a separate scoped search ("which tables have
    `customer_id`"), one server query on request.
  - **OPEN-19, objects of disconnected connections.** Remembering their names
    would let the box find a table and connect on `Enter`, but it means saving
    schema names on disk and showing possibly outdated ones. *Recommendation:*
    no; they appear as connections, one `Enter` away from being searchable.
- **Autocomplete (Part 15), product calls** *(new 2026-12)*:
  - **OPEN-20, `Enter` accepts.** `Enter` takes the highlighted row, as in VS Code and
    DBeaver, but a row is highlighted by itself only when the typed letters start one of
    its words (15.1). The alternative is `Tab` only, which can never swallow a line break.
    *Recommendation:* `Enter` and `Tab`, with that rule.
  - **OPEN-21, keywords and functions.** Offering `select`, `where`, `coalesce` makes the
    list open on almost every word and mixes them with the names (15.4).
    *Recommendation:* not in the first version; next, functions first, ranked below columns.
  - **OPEN-22, typing in a disconnected tab.** Running there connects with the saved
    password; typing could do the same to have names ready. *Recommendation:* no, typing
    never opens a connection; the popup says "Not connected".
- **Environments and saved session (Parts 16 and 18), product calls** *(new 2026-12)*:
  - **OPEN-23, inside an open transaction.** On a connection that confirms writes, should
    each statement ask, or only the first write until `COMMIT` or `ROLLBACK`? A
    transaction can be undone, but only until `COMMIT`, which would then have to ask.
    *Recommendation:* each one asks and `BEGIN`, `COMMIT` and `ROLLBACK` do not (16.3):
    the question always shows the exact statement, and a script run whole asks once.
  - **OPEN-24, row edits on such a connection.** OPEN-14 decided that Apply writes at
    once. *Recommendation:* keep that everywhere else, but here `Ctrl+S` opens the SQL
    preview and its button applies (16.3); otherwise the grid would be the one way to
    write to production without a question.
  - **OPEN-25, SQL text on disk by default.** Typed SQL is saved unencrypted, readable
    only by the user's account, and can contain a password typed in a statement.
    *Recommendation:* on by default, with the setting to turn it off and delete it
    (18.6), since losing typed SQL is the more common harm.
- **Table details and DDL (Part 19), product calls** *(new 2026-12)*:
  - **OPEN-26, owner and privileges in Postgres DDL.** They are part of the table, but
    fail on a server without the same roles. *Recommendation:* always include them, as
    the last block under a comment line, easy to leave out when copying; hiding them would
    be a silent gap (19.5).
  - **OPEN-27, Postgres versions to prove.** *Partly closed (2026-12, Postgres 18):* 17 and
    18 pass every Postgres suite, and CI runs both (7.1). 14 to 16 are still to be added to
    the test images, as Part 7 plans.
  - **OPEN-28, where a table opens.** Double-click could return to the view used last.
    *Recommendation:* always Data, with `Alt+Enter` for the structure (19.1): the same
    gesture then always does the same thing.
- **Query history (Part 20), product calls** *(new 2026-12)*: the recommendations are
  implemented until the product owner decides.
  - **OPEN-29, repeats.** Running the same text 50 times can be 50 entries or one. One
    keeps the list useful for finding SQL, but only the last run's time and outcome remain.
    *Recommendation:* one entry with a count (20.1); a full log of runs would be another
    feature.
  - **OPEN-30, SQL with a password.** It can be kept, kept with the password masked, or
    left out. Masked SQL looks runnable and is not. *Recommendation:* leave the whole run
    out (20.5), as the `mysql` client does by default for statements with `IDENTIFIED` or
    `PASSWORD`.
  - **OPEN-31, on by default, and for how long.** *Recommendation:* on, with one switch that
    also deletes; 365 days (90 since 2026-12), 10,000 entries and 50 MB, without settings for them (20.5). A
    history that must first be turned on is empty the day it is needed.
  - **OPEN-32, history of a deleted connection.** Deleting it with the connection is
    tidier and more private; keeping it saves SQL that exists nowhere else.
    *Recommendation:* keep it (20.2); Clear History removes everything.
- **Faster result grid (Part 21), product calls** *(new 2026-12)*:
  - **OPEN-33, which frames the 6 ms goal counts.** All of them, as today, where most frames
    follow no present and flatter the figure; or only those after a present, as in real use
    (21.1). *Recommendation:* only those. The published p95 rises at first with nothing
    having become slower.
  - **OPEN-34, which grid must meet it.** The default pane of 8 rows, or also a tall one and a
    table tab. The first may need only G2 (21.4), the second needs the painted body.
    *Recommendation:* all of them: a table tab is where people scroll most.
- **Grid selection and copy (Part 22), product calls** *(new 2026-12)*: the recommendations are
  implemented until the product owner decides.
  - **OPEN-35, sum, minimum, maximum and average of the selection.** DataGrip shows them, and
    DBeaver has a panel. Exact sums of decimals need the Core to read every selected value each
    time the selection changes. *Recommendation:* not in 0.2, only the count (22.3); a query
    gives the exact answer.
  - **OPEN-36, row numbers always visible.** They cost about 50 px of width. Without them rows
    are selected only by key or menu. *Recommendation:* always, without a setting (22.1).
  - **OPEN-37, Delete Row on several rows.** It can stage all the selected rows or only the
    active one. *Recommendation:* all, up to 1,000 (22.2): the entry says how many, and nothing
    is written before Apply.
  - **OPEN-38, INSERT without a known table.** It can be refused, ask for a name, or carry a
    marker. *Recommendation:* the marker `<table>` (22.5): no dialog, and it cannot run by
    mistake.
- **Value viewer (Part 23), product calls** *(new 2026-12)*: the recommendations are
  implemented until the product owner decides.
  - **OPEN-45, right or below.** At the right it takes width from the grid; below, height, which the
    results pane has little of. *Recommendation:* right, and below by itself in a narrow window
    (23.1), without a setting.
  - **OPEN-46, editing in the panel.** DBeaver does. A comfortable place to edit long text, but it adds
    a second editor for the same cell. *Recommendation:* not in 0.2; next, on the stored text
    only and through the same staging (23.9).
  - **OPEN-47, drawing SVG.** GPUI's own loader is not safe for files from a database (23.6). Drawing
    them needs our own setup of `resvg`, already built in, and a limit on time. *Recommendation:*
    show the source in 0.2; draw them later if missed.
  - **OPEN-48, opening with the system's app.** It is the only way to see a PDF, and leaves a copy of
    the value on disk until DBased quits. *Recommendation:* yes, on request and only for the listed
    types (23.5).
  - **OPEN-49, decoding Base64 by itself.** It is a guess, though a strict one. *Recommendation:*
    yes: the panel always says so, and `Stored` is one click away (23.3).

- **Verified servers and SSH (Part 28), product calls** *(new 2026-12)*:
  - **OPEN-50, trusting one certificate.** Certificates that a server made for itself often cannot be
    Verified (28.1). "Trust this certificate", as for SSH keys, would solve it, but needs our own
    change in `sqlx-core`, a second patched crate to keep. *Recommendation:* not in the first step;
    propose it to sqlx, and patch only if users ask. Until then such a connection is Encrypted.
  - **OPEN-51, client certificates.** Two more fields for the few servers that ask for them, and only
    unencrypted key files work. *Recommendation:* later, on the first request.
  - **OPEN-52, jump hosts.** Common in companies with `ProxyJump`. *Recommendation:* right after K8,
    read from `~/.ssh/config` only, with no new fields; until then refused with a clear message.
  - **OPEN-53, Verified for `localhost` too.** A local server with TLS usually has its own certificate,
    so a developer meets the question on the first connect. *Recommendation:* no exception: one rule
    is easier to trust, and it is one click per connection.
  - **OPEN-54, writing to `~/.ssh/known_hosts`.** Then `ssh` and DBased would share what was trusted.
    *Recommendation:* only read it (28.4); a file of another program is not ours to change.
  - **OPEN-55, the system's `ssh` as an alternative.** It covers second factors, security keys and
    `ProxyCommand`. *Recommendation:* not now; reconsider if russh's advisories go on at this pace.
- **Several cursors (Part 30), product calls:**
  - **OPEN-61, updating the library in 0.3.** It moves the whole UI to a new `gpui` for one feature, though
    it was due. *Recommendation:* yes, on its own branch, after K6 and K7, with the gate of 30.7. If it
    fails, several cursors go to 0.4 rather than out on 0.9.1.
  - **OPEN-62, the key to skip.** VS Code's `Ctrl+K Ctrl+D` cannot be used here. *Recommendation:*
    `Shift+Alt+D`, beside `Shift+Alt+F`; `Ctrl+Shift+D` is the theme's.
  - **OPEN-63, writing to the library's authors.** About dead keys that leave one cursor and about the
    folding cost of 30.6. *Recommendation:* yes, both, once the product owner agrees to post them.
  - **OPEN-64, smart cursors (9.4.1).** *Recommendation:* wait for real use of `Ctrl+D`.

- **Finding your way and sharing (Part 33), product calls** *(new 2026-12)*:
  - **OPEN-65, where a reference opens.** Same tab with a way back, or always a new tab. *Recommendation:* same tab;
    `Shift` opens a new one, and staged edits always do.
  - **OPEN-66, passwords in an export.** *Recommendation:* not in 0.4. Later as a separate encrypted file (33.3).
  - **OPEN-67, the export strip.** Its lines move to the background list, so an export is less in sight.
    *Recommendation:* yes; its end is still said in the status bar.
  - **OPEN-68, a minisign key.** The product owner creates two, keeps the spare offline and runs one command at each
    release. *Recommendation:* yes; without it the app only tells about a version and links to the page.
  - **OPEN-69, a Windows signature.** *Recommendation:* buy nothing for 0.4; apply to SignPath when the project has
    users to show. The paid choice for a person in Brazil today is a certificate such as Certum's.
  - **OPEN-70, checking for versions.** On from the start, or asked once. *Recommendation:* ask once, and send nothing
    before the answer.
  - **OPEN-71, an APT repository.** *Recommendation:* later; in 0.4 the app hands over the verified file and the command.
  - **OPEN-72, the default format.** *Recommendation:* today's style stays the default; river and small letters are two
    settings.
  - **OPEN-73, asking the library for a ring width.** *Recommendation:* yes, once the product owner agrees to post it.
  - **OPEN-74, roles in the tree.** They are of use to few and seen by all. *Recommendation:* show them, closed and
    last.

- **Execution plan (Part 34), product calls** *(new 2027-01)*:
  - **OPEN-75, measuring a write on PostgreSQL.** It runs the command and undoes it, holding its locks meanwhile.
    *Recommendation:* offer it, with the question every time, on any connection.
  - **OPEN-76, asking before measuring a read on Production.** It costs as much as running it. *Recommendation:* do not
    ask, as running does not; `plan_seconds` bounds it.
  - **OPEN-77, names of the steps.** Ours in plain words, or the server's (`Seq Scan`). *Recommendation:* ours, with the
    server's in the details; a switch only if someone misses it.
  - **OPEN-78, the keys.** `Ctrl+E` shows, `Ctrl+Shift+M` measures. *Recommendation:* yes; both are free, and the one
    that runs the query is the harder to press by accident.
  - **OPEN-79, plans in the history.** *Recommendation:* no; they hold data, and comparing plans is not in 0.5.

- **Changing tables (Part 35), product calls** *(new 2027-01)*:
  - OPEN-85 to OPEN-89 were answered by the product owner on 2027-01-01: the SQL is always under the list while there
    are changes; dropping or emptying a table where the connection asks before writing also needs the table's name typed (35.6); no SQLite table rebuild in 0.5; PostgreSQL
    indexes block writes unless asked otherwise; creating tables is in 0.5.

- **Query parameters (Part 29), product calls** *(new 2026-12)*:
  - **OPEN-56, asking again.** DBeaver asks at each run. We could too, or run a read at once with the values
    it had, which are in the strip. *Recommendation:* reads at once, writes always ask (29.3); other values
    are one shortcut away.
  - **OPEN-57, values on disk.** In the saved session and the history they are useful tomorrow, and may be
    personal data. *Recommendation:* keep them, except secret ones (29.4): the same query with the
    value typed in is kept today.
  - **OPEN-58, a second change in our `sqlx-postgres`.** About ten lines, in a repository of the product owner,
    who has to approve the push. Without it, Postgres would lose `EXPLAIN`, `CREATE TABLE AS` and `CALL` with
    parameters. *Recommendation:* yes, and offer the option to sqlx with the one for `DateStyle`.
    *Approved by the product owner* and built (29.7); offering it upstream is still to do.
  - **OPEN-59, `?` and `$1`.** SQL copied from a program has them. `$1` on Postgres and `?` on MySQL can mean
    nothing else in a statement that is run; on Postgres `?` is an operator. *Recommendation:* right after
    Q8, asked for as "1", "2"; never `?` on Postgres; not mixed with names in one statement.
  - **OPEN-60, names and other text.** DBeaver can paste any text, such as a table name. It is useful, and is
    how a wrong value becomes a `DROP`. *Recommendation:* no; if missed, a separate form that only takes a
    name and quotes it, never free text.

---

## Part 32 — Daily Use: Look, Density and Small Tools *(new 2026-12)*

From the product owner's notes after using 0.2 at work, and a mock-up they approved. The finish stays that of
the app as it is; the mock-up decides colors, density and content, not details.

### 32.1 Density

- Setting "Density": **Compact** (default) and **Comfortable**. Both are first class and tested.
- Compact: grid and tree rows 24 px, grid header 26 px, tab bars 30 px, toolbars 32 px, interface text 13 px.
  Comfortable: today's sizes (rows 32 and 30 px, text 14 px). Tab bars follow the root font size, which
  compact scales by 13/14, and so does the spacing given in rems. One table of sizes, read by every view; no view
  has a height of its own. The interface size setting still scales the text of both.
- Rows are never shorter than their text plus 6 px, whatever the font size.

### 32.2 Color with a meaning

Restraint over variety: a full screen reads as calm text with a few marks, never two strong colors for one
thing and no new colored backgrounds. Yellow stays the accent: selection, focus, primary buttons.

- Grid values: numbers yellow, dates and times teal, booleans purple, NULL muted italic, text and the rest in
  the text color. A staged row or cell drops the type color, as its tint already marks it.
- Setting "Value colors": **Off**, **Soft** (default: each type color mixed into the text color, half of it in
  a dark theme and three quarters in a light one, where half is hard to tell apart) and
  **Vivid** (the colors as they are). It changes the values only.
- Grid header: the type's icon, muted. Only the icon of a key column, the key, has a color.
- Tree icons: only folder (yellow), table (blue) and view (purple) are colored; schema, column, function and the
  rest are muted. A connection's icon takes its environment's color (32.3).
- Run is a green icon, not a filled button.
- One palette holds these hues for Ayu dark and light; another theme derives them from its base colors.
- Every text and background pair passes WCAG AA in both themes (a test checks it). The muted text of both was
  adjusted for this.
- The grid has vertical lines between columns, also in the data, weaker than those of the header.

### 32.3 Environments

- Built-in names are `development` (blue), `staging` (green) and `production` (red), the same in both languages.
  A saved connection keeps its environment and takes the new color.
- **The mark is the connection's own icon in the color of the environment**, with the name beside it as plain
  small text in that color. No square, no pill, no filled badge. Without an environment the icon is muted.
- Not connected: the same icon at 45% opacity. Connected: full. The tooltip says both in words.
- Production also keeps its line at the top of the tab and its question before a write.
- Tabs: icon, name of the query or file, and the connection's name muted after it. The query's name is the last to be cut.
- **Read only**, per connection, on the Environment tab: PostgreSQL and MySQL sessions are opened read only by the
  server, SQLite is opened read only. A write fails with a text that names the setting. It protects from mistakes,
  not from someone who means it, since SQL can turn it off; the text says so.
- In the tree a read-only connection has a crossed pencil, since a closed lock would read as "encrypted" beside the
  open lock of an unencrypted one.
- **PostgreSQL: `default_transaction_read_only=on` goes in the startup packet, never as a `SET`.** A server
  applies it to that session only. A `SET` through a pooler stays on a shared server connection and makes other
  programs read only, which DBased must never leave behind.
- Every new connection asks `SHOW default_transaction_read_only` before anything is set on it. Where the
  parameter is refused (SQLSTATE 08P01, PgBouncer before 1.26) or dropped unheard
  (`ignore_startup_parameters`), there is no connection: the text names a pooler, and says to connect to the
  server directly or to use a user without write permission. There is no fallback.
- PgBouncer 1.26 with PostgreSQL 14 or newer takes the parameter and keeps it apart for each client, so it
  connects, and other clients of the pooler still write.
- An older version reads the file, opens a server connection writable, and drops the setting when it saves it.

### 32.4 Tree

- The open ancestors of the first visible row stay pinned on top: folder, connection, schema, table. This
  "pinned path" has a background of its own, a slight blue tint of the tree's (dark `#182033`, light `#E3E9F2` in Ayu,
  from one theme color), and one 1 px line under the last row. **No shadow.** At most four rows and a third of the height. A click goes to that row.
- One click selects. The chevron opens and closes. Double click on a connection connects it, and opens it once
  connected. Double click on a table opens it. Nothing connects with one click.
- A closed connection that is not connected has no chevron, since it would connect with one click; the Right key
  still opens it. A double click on a folder, schema or group opens or closes it.
- The path stops before covering a row that arrives at its own level, and leaves the scrollbar's strip free.

### 32.5 Grid

- Scrollbars are visible whenever there is something to scroll. Header and body move as one, with no bounce.
- A click on a header sorts: ascending, descending, none. A browsed table is sorted by the server; a query result
  sorts the loaded rows, and says so while there are more to load. The header menu has sort, hide, show all, fit width, copy name.
  - Only a plain click sorts; Shift, Ctrl and dragging only select columns. The right button on a header opens the
    header menu in place of the cell menu.
  - A table is read again from its start, as many rows as were loaded, with the key as the last term. While sorted it
    pages by offset rather than by key. A type the server cannot order leaves the previous rows. Pending edits stand
    for rows by their place, so sorting waits until they are applied or discarded. A refresh keeps the order; a
    restart does not.
  - A result's rows are reordered in the core, off the dispatcher, so windows, copies and values follow. NULL is last
    both ways; numbers and dates compare as such; text ignores case, then compares code points (no locale). Rows
    loaded later join the order.
  - A hidden column is left out of copies. Export runs the statement again, so it has every column in the server's
    order.
- Double click on a cell that cannot be edited opens the value panel. Where it can be edited, double click edits
  and F7 opens the panel.
- "Load all" beside "Load more", with the count when known, a question over the limit of the settings, and cancel.
  Results only, since a table loads as it is scrolled. Rows are not counted for this: with the count unknown it reads
  up to the limit and then asks. The row and memory limits still apply.
- The value viewer offers "Read as JSON" for text that holds JSON, also JSON written inside a JSON string, level by level.
- *(0.4)* A foreign key shows its value and is selected and copied as any other cell. An arrow at its right end,
  on hover or selection, goes to the row it points to; so do F12 and Ctrl+click. Alt+Left goes back, with the
  selection and scroll as they were (33.1).

### 32.6 Menus, dialogs and texts

- No menu passes the window's edge: it scrolls inside, at any size. Edit keeps undo, redo, clipboard, select all,
  comment, format and find; grid and row commands move to a "Data" menu, tab and focus commands to a "Go" menu. Moving
  and copying lines are in the palette only.
- The dock's lone "Zoom in" menu goes away. While a dialog is open the window can still be moved, minimized, maximized
  and closed: our title bar draws its buttons and drag area again above the dialog.
- Limits: the default is not written beside each field. A changed field has a reset button whose tooltip says it.
- Focus ring: the library's outer band (`Theme::focus_ring`) is off, as it leaves a dark gap and is cut by dialog
  bodies. Buttons draw a 2 px ring of their own inside their edge (33.7); other bordered controls tint their 1 px
  border.
- Texts are read again in both languages: short, natural, naming the thing. "Guardar histórico de execução".
- The error in the status bar leaves on the next run of that tab, on the next success, with Escape or its own X.
- Transaction modes have the description of each in the menu. There is no isolation option to describe.

### 32.7 Keys and saving

| Keys | Action |
|---|---|
| Middle click on a tab | Close it |
| Ctrl+[ | New query on the current connection |
| Ctrl+\ | Run into a new result tab |
| Ctrl+1, Ctrl+2, Ctrl+Shift+E | Editor, results, explorer (exist; shown in the Go menu and tooltips) |
| Ctrl+Shift+O | Connect |
| Ctrl+L | The tab's connection picker, with its search focused; Escape goes back to the editor |

- Ctrl+S saves without a question, in the folder of the settings (default: `DBased` in the user's documents), named after
  the tab and never over another file. "Rename" changes it. Setting "Ask for a name when saving", off.
- The list of Ctrl+K scrolls as smoothly as the grids.
- The current connection of Ctrl+[ is the active tab's, else the one selected in the explorer. Ctrl+[ also outdents in
  the input library; ours wins and Shift+Tab outdents. Both `[` and `\` are unshifted keys of ABNT2 on Linux and Windows.
- Ctrl+\ numbers its results after the ones kept. A plain run replaces only the results of the last plain run.
- A middle click closes through the same path as the close button. On a tab that asks before closing, it works over the
  tab's label.
- Ctrl+S names a new file after the tab, as `name.sql`, then `name (2).sql`; the name is made safe for both systems. A tab
  with a file writes over it; when something else changed or deleted it since the tab wrote it (compared by content, the
  stamp is kept with the session), it asks: Overwrite, Save as a copy or Cancel, on Cancel. A tab saves once at a time: a
  save asked for during a write is made after it.
- "Rename" renames the tab, and its file when it has one. The name and the file are kept with the session. A refused name
  is told in the dialog, which stays open.
- The default folder follows `XDG_DOCUMENTS_DIR` on Linux. On Windows it is `%USERPROFILE%\Documents`; a Documents
  folder moved elsewhere (OneDrive) is not followed. Settings: `[general] query_folder`, `ask_query_name`.
- Deleting by word at several cursors follows the rules of one cursor at each. Linux binds Ctrl+Alt+Up/Down to add a
  cursor, which the library binds on Windows only; some desktops keep these keys for themselves.

### 32.8 Steps

| Step | Content | Needs |
|---|---|---|
| V1 | Sizes and colors in one place, density setting, theme (32.1, 32.2) | library 1.1.0 joined |
| V2 | Environments, tabs, read only (32.3) | V1 |
| V3 | Tree (32.4) | V1 |
| V4 | Grid (32.5) | V1 |
| V5 | Menus, dialogs, texts (32.6) | V1 |
| V6 | Keys and saving (32.7) | |

0.4: foreign keys, functions, triggers and roles in the tree, export and import of connections, background tasks,
update from the app, river style in the formatter. Designed in Part 33.

0.5 *(order set by the product owner, 2026-12-31)*: first the visual execution plan (why a query is slow), then changing
tables from the screen, always showing the SQL before it is applied. More items are open; notes from using 0.3 at work come first.

---

## Part 33 — Finding Your Way and Sharing *(new 2026-12)*

Goal of version 0.4: move through a database by its own references, see everything it holds, and take connections
and new versions along without leaving the app. From the product owner's use of 0.2 at work. External facts were
checked on 2026-12-31; nothing here was built or measured, except where a number points to an earlier part.

### 33.1 Foreign keys

**Facts.**

- The keys of a table and the tables that reference it are already read (19.2, `Details::Keys`): 1-3 ms on Postgres,
  about 30 ms on MySQL. "Referenced by" takes 15 ms on Postgres with 30,000 constraints and 110-280 ms on SQLite
  with 5,000 tables. SQLite keys that name no target column are resolved to the primary key there.
- A browse has no filter: `page_template` (`core/src/browse/page.rs`) reads the whole table in key order.
- The origin of each result column is known for copying as INSERT (`ColumnSource`, Part 22). Read in sqlx's source:
  Postgres sends table oid and column number, MySQL the original schema, table and column; an expression has
  neither. SQLite gives the base table even through a view. A view on Postgres is expected to report itself, and so
  has no keys.
- In the grid `Ctrl` adds rows and columns from the gutter and the header only. On a cell it means nothing (22.2),
  and `F12`, `Alt+Left` and `Alt+Right` are free.

**Where the row opens.**

| Option | For | Against |
|---|---|---|
| New tab at each jump | nothing is lost | five jumps, five tabs |
| Small preview over the grid | quick look | a second grid to maintain; the next jump needs a real one |
| **Same tab, with a way back** | reads as following a link; one tab | the first table leaves the screen |

**Decision.** Same tab, with a new tab one key away (OPEN-65).

**What the user gets.**

| Gesture | Does |
|---|---|
| Click, drag, `Ctrl+C`, double click, right click | exactly what they do on any other cell |
| Click on the arrow, `F12`, `Ctrl+click` on the cell | goes to the row, in this tab |
| The same with `Shift` (`Shift+F12` for the key) | goes to the row, in a new tab |
| `Alt+Left`, `Alt+Right` | back and forward in the tab |
| Cell menu | "Go to `customers`", "Open `customers` in a new tab", "Referenced by" |

- **Copying does not suffer.** The arrow has its own area, 20 px at the right end, painted on hover or on the active
  cell. Only a press inside that area goes; it never selects. The text is cut before the arrow rather than covered.
  `Ctrl+click` acts on release, and only if the pointer did not leave the cell. On a cell without a key it selects.
- **The filter is seen.** Above the grid: `customers · id = 42`, a back button and "Show all rows". It is a normal
  browse: it can be edited, sorted and refreshed. Count, copy and export follow the filter, never the whole table.
- **Going back asks the server nothing.** Each step is a browse of its own, kept with its rows, selection, scroll
  and sort. The oldest leave past `back_steps`. A jump after going back drops the steps ahead. Opening a table from
  the tree finds only a tab without a filter.
- **Staged edits are never dropped.** With edits waiting in the tab, the row opens in a new tab.
- The session keeps the tab's table without its filter: the values may be personal data. Steps end with the app.

**Which cells have an arrow.**

| Case | Rule |
|---|---|
| NULL | none |
| Composite key | on each of its columns, using all of them. Any NULL in the key: none |
| Several keys on one column | a menu lists `schema.table (columns)`; `Enter` takes the first |
| Another schema | the schema is written when it is not the one on screen. Another MySQL database is the same |
| Value not applied yet | follows the value on screen; if there is no row: "No row in `customers` with id = 42" |
| Value cut in the grid | none: a cut key would find another row, or nothing |
| Key not validated or not enforced | arrow; the row may be missing |
| Temporal key, or a SQLite key whose columns do not match | none |
| No row found | the empty browse says "No row found, or you are not allowed to see it" (row security looks the same) |

- **Query results** always open a tab, since a result is never replaced. The keys of a source table are read the
  first time the pointer or selection reaches one of its columns, once per table and connection. No arrow in a
  result of `UNION`, `INTERSECT` or `EXCEPT`, where the reported table is only the first one's. A composite key
  needs all its columns in the result and the table named once (`names_table_once`).
- **Who references this row.** "Referenced by" in the cell and row menus lists `orders (customer_id)`, one line for
  each key, from the metadata. It opens that table filtered, in a new tab. Nothing is counted in the menu. MySQL
  adds "Only tables you have access to are listed" (19.7).

**How.** `OpenBrowse` gains `filter: Option<RowFilter>`, a list of column and value. The Core checks each column
against the table's shape, quotes it, and binds the value. The comparison is the column's own `=`, not the exact
match used to edit rows: a key follows the column's collation, and `=` can use its index. The shape answer carries
the table's keys, sent after the first rows so that they never wait for it.

**Risks.**

- *A slow read.* The target nearly always has a unique index; the referencing side may have none, and the filter then
  reads the whole table. The page's `LIMIT` does not bound a scan that finds nothing. A filtered browse therefore runs
  through `fetch_browse_page_until`, which stops the query on the server: a Cancel button in the filter strip, going
  back and closing the tab all use it. Postgres and MySQL have it; K1 adds it to SQLite, which reads to the end today.
- *Leaks.* Values are bound, never logged, never in the session or the history.
- *Memory.* Each step keeps its rows: `back_steps` is 10 by default, from 1 to 50.

**Files.** `commands/{browse,command,event,limits}.rs`; `core/src/browse/{page,dialect}.rs`, the three drivers,
`service/{count,copy,export}`; `ui/src/grid/{painter,input,selecting}.rs`, `ui/src/browse_panel`,
`ui/src/state/browse.rs`, `ui/src/results_panel`, `registry.rs`, `menus.rs`.

| Text | pt-BR |
|---|---|
| Go to {table} | Ir para {table} |
| Open {table} in a new tab | Abrir {table} em uma nova aba |
| Referenced by | Referenciado por |
| Show all rows | Mostrar todas as linhas |
| No row found, or you are not allowed to see it | Nenhuma linha encontrada, ou você não tem permissão para vê-la |

**Acceptance.** On the three databases: a single and a two-column key open one row; a key to another schema works;
NULL has no arrow. Ctrl+C on a key cell copies its value and dragging from it selects. Back after three jumps
restores selection and scroll with no statement sent (checked in the Core's test driver). A value holding `' OR 1=1`
finds nothing. Export of a filtered table writes only its rows. A jump with staged edits leaves them in place.

### 33.2 The rest of the tree

**Facts.** Functions and procedures of Postgres and MySQL are already in the tree, with a DDL tab and in the search.
Triggers are listed in the details of their table. What is missing is a list of its own for the rest.

| Group | Postgres | MySQL | SQLite |
|---|---|---|---|
| Functions, Procedures | exist | exist | has none |
| Triggers | in the schema | in the database | in the file |
| Sequences | in the schema | has none | has none |
| Events | has none | in the database | has none |
| Roles | under the connection | under the connection, as "Users and roles" | has none |

Types, extensions, foreign servers and publications wait for a request. An aggregate has no source (19.6).

**Decision.** One group for each kind, closed, below Tables and Views. A group the database cannot have is not
drawn. Opening a group runs one query; opening the schema runs none for it. An item opens the DDL tab of today
(`routine_panel.rs`), read only. Nothing here can create, change, run or drop.

| Group | Source | Right it needs, and what is said without it |
|---|---|---|
| Triggers, Postgres | `pg_trigger` without internal ones, joined to the schema's tables; `pg_get_triggerdef` | none |
| Triggers, MySQL | `information_schema.TRIGGERS`; `SHOW CREATE TRIGGER` | `TRIGGER`. The list is silently empty without it: "Triggers are hidden from this user" (check of 19.7) |
| Triggers, SQLite | `sqlite_schema`, which holds the text | none |
| Sequences | `pg_sequence`; the text is assembled | the last value needs `USAGE` or `SELECT`; NULL shows as "not available" |
| Events | `information_schema.EVENTS`; `SHOW CREATE EVENT` | `EVENT`; "Only events you have access to are listed" |
| Roles, Postgres | `pg_roles`, `pg_auth_members`; the text is assembled | none; the view always masks the password |
| Users, MySQL | `information_schema.USER_ATTRIBUTES`; `SHOW GRANTS FOR` | rights on `mysql.user`; else the user sees itself: "Only your own user is visible" |

- A trigger reads `name · table`. Sequences owned by an identity or serial column are listed too, with that column.
- **Passwords.** `SHOW CREATE USER` can return the password hash, so it is **never sent**. MySQL's tab shows the
  grants, and any `IDENTIFIED` part an older server prints there is cut in the driver. Postgres shows attributes and
  memberships. Both say "-- The password is not shown". Settings of a role (`ALTER ROLE ... SET`) may hold secrets:
  the text says that they exist, not what they are.
- **Large databases.** One query for each group, no source text in lists, sorted in the Core, cut at `tree_objects`
  (10,000, from 100 to 100,000) with "Only the first 10,000 are shown". The filter box searches what is loaded. Step
  T1 measures each query with 10,000 objects before the UI is built; over 300 ms the design comes back here.
- A refresh drops loaded groups; only open ones are read again. The global search keeps tables, views and routines.

**Files.** `commands/{dto,details,limits}.rs` (new `MetadataNode`, `MetadataItemKind` and `DetailObject` variants);
`core/src/drivers/*/{metadata,details_ddl,details_triggers}.rs`, `drivers/postgres/ddl/`;
`ui/src/state/explorer.rs`, `ui/src/explorer_panel/`, `ui/src/routine_panel.rs`.

Texts: Triggers / Gatilhos · Sequences / Sequências · Events / Eventos · Roles / Papéis · Users and roles / Usuários
e papéis · "Only your own user is visible" / "Apenas o seu próprio usuário é visível" · "The password is not shown"
/ "A senha não é mostrada".

**Acceptance.** With a user of few rights, each group shows its list or its sentence, never an error dialog and
never a silent empty list. A role with a password: neither the password nor its hash is in any event (integration
test). The DDL of a trigger, sequence and event recreates it in an empty schema. Opening a schema sends no query for
a closed group.

**Measured** *(2026-12, step T1; Postgres 17, MySQL 8.4, debug build on a loaded machine; median of five reads of
10,000 items)*. All far below 300 ms, so the design stands.

| List | Time |
|---|---|
| Postgres triggers (on 1,000 tables), sequences, roles | 77 ms, 83 ms, 72 ms |
| MySQL triggers, events, users and roles | 132 ms, 104 ms, 89 ms |
| SQLite triggers | 96 ms |

**How T1 came out.**

- MySQL lists triggers of the tables a user has a right on. So "hidden" is said whenever `TRIGGER` is not granted on
  the whole database, also when the list is not empty; events and `EVENT` likewise. This reads `SHOW GRANTS` next to
  the list's query.
- Users and roles come from `mysql.user` (name, host and the lock that marks a role, no other column) when the grants
  allow it, else from `USER_ATTRIBUTES`, where every account counts as one that can log in. "Only your own user is
  visible" is said when the latter answers one account. With `CREATE USER` alone it answers all accounts but those
  with `SYSTEM_USER`, which nothing says.
- Left out as the server's own: Postgres roles `pg_*` and MySQL `mysql.sys`, `mysql.session`, `mysql.infoschema`.
- Clones of a trigger on partitions are left out; the trigger of the partitioned table stands for them.
- A sequence's text ends with its last value as a comment. An identity's sequence is noted as such, without
  `OWNED BY`. A MySQL event made in another time zone than the server's says so in a comment.
- A trigger, event or account a MySQL user may not see answers "source hidden", not an error.

**How T2 came out.**

- Under a schema the order is Functions, Procedures, Triggers, Sequences, Events; Roles follow the schemas. SQLite
  draws Triggers only: the Functions and Procedures folders it used to show could never hold anything.
- The limits of a list are quiet rows after its items, and stand in for "(empty)".
- A row of a group, and of a function or procedure, has a menu: Show DDL, Copy name and Refresh. The DDL is copied
  from its tab.
- A refresh drops the lists of the closed Triggers, Sequences, Events and Roles groups and reads the open ones again.
- There is no filter box in the tree, so nothing searches a group; the global search does not list these objects.

### 33.3 Taking connections along

**Decision.** One TOML file, `dbased-connections.toml`, that a person can read and compare. It is not a copy of
`config.toml`, which holds ids, settings and positions of this machine.

```toml
format = 1
app = "0.4.0"
# DBased checks these numbers to notice a file that was cut short. After adding or removing entries by hand,
# correct them or delete them.
folder_count = 1
connection_count = 1

[[folders]]
name = "Local"

[[connections]]
name = "Sample"
folder = "Local"
kind = "postgres"
host = "127.0.0.1"
port = 54320
user = "demo"
database = "shop"
environment = "development"

[end]
```

- **A cut file is noticed.** A file cut at the end of a line is still valid TOML. So the two numbers near the top must
  match what follows, and a file that has them must also have `[end]`, or the cut could fall inside the last
  connection and drop settings in silence. Either way the file is refused as unreadable. A file without the numbers,
  as written by hand, is accepted.
- Folders and order come along, by name. TLS mode, environment, confirmation, read only and transaction mode too.
- **Never in the file:** passwords, SSH passwords, key passphrases, the marks that say one is saved, trusted hosts,
  ids, history. A field that is not in the list of exported ones cannot appear: the file has its own type, not a
  filtered one.
- **Paths** of a CA, a key or a SQLite file are written as text, never the content of the file. On another machine
  they may not exist.
- The export dialog lists folders and connections with check boxes, all marked, and says: "Passwords are not
  included. The file has server names, users and paths: share it with care."

**Import.** The Core reads the file and returns a plan; nothing is written until the user agrees. The dialog shows
each connection with what will happen.

| Found | Default | Also offered |
|---|---|---|
| New | Add | Skip |
| The same in every field | Skip | Add as a copy |
| Same folder and name, other fields | Add as "name (2)" | Skip, Replace |
| Folder with the same name (case ignored) | reused | |

- **Replace never sends a saved password somewhere new.** If kind, host, port, user, database, TLS, CA or SSH
  changes, the saved secrets of that connection are forgotten and asked for again. The row says so.
- **A looser setting is shown**, not hidden: TLS weaker than Verified, writes without confirmation on production.
- **A newer file.** `format` above ours: "This file is from a newer version of DBased (format 2)", and nothing is
  read further. An unknown key in format 1 is ignored and counted in the plan. A required field missing or a value
  out of range makes that connection invalid, with the reason; the others can be imported. A new key that changes
  how a connection is protected must raise `format`.
- **Bounds.** 5 MB and 5,000 connections, not settings: they guard against a wrong file. Names pass the rules of the
  form.
- **Importing connects to nothing**, and does not test paths: only checking `\\server\share` on Windows can send the
  user's login to that server.
- One write of the store, under its lock, with new ids from `[ids]`. A failure leaves the file as it was. A plan
  made before another window changed the store is made again.

**Protected export, not in 0.4.** With passwords, the file must be encrypted by a passphrase: `age` 0.13.0
(2026-12-01, MIT or Apache-2.0) does it. It also needs every secret read from the keychain, which may ask on Linux,
a passphrase typed twice, and a clear word that a weak one can be guessed at leisure. It would be a different file,
`.dbased.age`, so that the plain one never holds a secret (OPEN-66).

**Files.** `commands/{command,event}.rs`: `ExportConnections`, `ReadConnectionsFile`, `ImportConnections`; new
`core/src/service/store/share.rs` beside `decode.rs` and `edit.rs`; new `ui/src/share_dialog.rs`; entries in the
File menu and the explorer's menu.

Texts: "Export connections…" / "Exportar conexões…" · "Import connections…" / "Importar conexões…" · "Passwords are
not included" / "As senhas não são incluídas" · "Add as a copy" / "Adicionar como cópia" · Replace / Substituir ·
"The saved password will be asked for again" / "A senha salva será pedida de novo".

**Acceptance.** Export then import on an empty store gives equal connections, folders and order, except ids and
secrets. Every secret in a store filled with marked values is absent from the file, byte by byte. Importing twice
adds nothing. Replace with another host leaves no secret in the keychain. A cut file, format 2 and 6 MB are refused
with the store untouched.

**How C1 came out.** Each saved connection answers for at most one of the file, so names repeated in a file stay as
they are unless a saved connection holds them. A "name (2)" that an earlier import made, equal in all else, counts as
the same, so importing again piles up no copies. A missing `tls` is read as Verified. At most 5,000 folders too.

**How C2 came out.** The result and "Open folder" stay in the dialog that did the work; an export of connections is
not a background task. The import asks for the file first and opens on it. A row that could forget a password says so
before Replace is chosen, as "If replaced, the saved password will be asked for again". A folder marked in part goes
into the file with its marked connections.

### 33.4 What runs in the background

**Decision.** A text in the status bar, only while there is something to say, that opens a small list. No new panel,
no pop-up when a thing ends.

`● Connected   1 in the background` … as in the mock-up. With nothing running and nothing unseen, the text is not
there.

| Counts | Does not count |
|---|---|
| A run in a tab that is not on screen | The run of the tab on screen: its bar already says it |
| Export, "Load all", row count, large copy | A page loaded by scrolling |
| Connecting, opening a tunnel | A query of the tree or of the details |
| Reading names for the search | Keeping a connection alive |
| Downloading a new version (33.5) | The daily check |

- An entry appears after `background_seconds` (2, from 0 to 60), so that short work never blinks.
- Each line: what, where, for how long, and Cancel. "Query · Sample · Query 3 · 0:42". A click goes to the tab. The
  SQL is not shown.
- **Cancel** is the one of today for that kind, with its waiting and its "give up" (3.2). What cannot be cancelled
  has no button. An open transaction is not a task: it has its own mark (Part 27).
- **Finished ones** stay in the list, muted, up to `finished_tasks` (20, from 0 to 200), until "Clear" or the app
  closes. Opening the list marks them as seen.
- **A failure** changes the text to "1 failed" in the danger color until the list is opened. The line has the first
  line of the error; the whole of it is where it is today. A cancelled task is muted, not a failure.
- The export strip above the status bar goes away: its lines, "Open folder" and messages move to this list. An
  export that ends shows "Export finished" in the status bar's text until it is seen (OPEN-67).
- Quitting is unchanged: it asks what it asks today.

**How.** A view over what the UI already knows (`exports`, results, totals, copies, connections).
`state/background.rs` (new) gathers it; the Core gets no new command. Time comes from the UI's clock and redraws
once a second, only while the list is open or a count changes.

**Files.** `ui/src/state/background.rs` and `ui/src/workspace/background_list.rs` (new),
`workspace/{chrome,export_strip}.rs`, `state/export.rs`, `limits.rs`.

Texts: "{n} in the background" / "{n} em segundo plano" · "{n} failed" / "{n} com falha" · "Export finished" /
"Exportação concluída" · Clear / Limpar.

**Acceptance.** A 10 s query counts only after its tab is left, and stops counting on return. Cancel from the list
and from the tab give the same end state. Two exports, one failing: "1 failed", then nothing after the list is
opened. A 1 s query never shows. With the list closed and a task running, the window does not redraw each second.

**How B1 came out.** Four points add to the text above. A task that ended well and is not an export says
"{n} finished" until it is seen, since something unseen is in the list. An export is listed however quick it was, and a
failure or an export that was not seen is not dropped by `finished_tasks`. "On screen" is every tab a split group
displays, not only the active one. A page loaded by hand with "Load more" is not a task, as one loaded by scrolling is
not.

### 33.5 Updating from the app

**Facts (2026-12-31).**

- GitHub allows 60 unauthenticated requests an hour for each address. `releases/latest` answers 404 for us, because
  every release so far is marked as a pre-release; `GET /repos/.../releases` lists them, with size and SHA-256 of
  each file. A repeated request with an ETag answered 304 and still seemed to count.
- `SHA256SUMS` sits beside the files it describes. It proves that a download is **whole**, not who made it: whoever
  can replace the installer can replace the sums. Nothing we publish is signed.
- Windows warns about files that carry the mark of the web, which browsers write. A file our own code writes has
  none, so SmartScreen is not expected to ask. That convenience is why our own check must be strong. Smart App
  Control, an antivirus or a company's policy can still block an unsigned file.

**Signing, and what it costs.**

| Way | Cost | Gives | Limits |
|---|---|---|---|
| **minisign** | free; one command at each release | the app knows the file is ours | Windows does not know it |
| SignPath Foundation | free | a Windows signature | open source only, an approval at each release, SignPath is the shown publisher, needs some reputation, may refuse |
| Microsoft Artifact Signing | from $9.99 a month | a Windows signature | individuals only in the US and Canada; organizations in a list of countries without Brazil |
| Certificate for open source (Certum) | about €49-69 a year, official price not confirmed | a Windows signature with the person's name | at most 460 days each since March 2026; identity check |
| Commercial certificate (OV) | not verified | the same, with the organization's name | the same, and a hardware or cloud key |

No Windows signature removes the warning on day one: since EV lost its privilege, reputation is earned with
downloads.

**Decision.** The app installs only what minisign says is ours (OPEN-68). Windows signing is a separate step for the
first download, and does not block 0.4 (OPEN-69).

- At the release, on the product owner's machine and before the draft is published: `minisign -S` over `SHA256SUMS`,
  with the version in the trusted comment, which the signature covers. The key has a password and **never goes to
  GitHub**: a stolen account or workflow then cannot reach installed copies.
- The app holds two public keys: the one in use and a spare, kept offline. Losing both means one manual update for
  everyone.
- The app checks, in order: signature of `SHA256SUMS`; the version in the comment is the release's and **greater**
  than the running one, so an old signed version cannot be offered as new; the file name is the expected one for
  that version; its size; its SHA-256. Any failure deletes the file: "This download could not be verified and was
  not installed". No button skips it.
- What this does not cover: a stolen signing key, and someone who blocks the network so that no new version is seen.

**Checking.**

- Nothing is sent before the user answers once, in a quiet strip: "Check for new versions once a day? Yes / No"
  (OPEN-70).
- The request goes to `api.github.com` with the agent `dbased`. No version, no system, no identifier. GitHub sees
  the address and the time, as with any page. The setting says this in one line. No request goes to a server of
  ours: there is none.
- At start and then every `update_check_hours` (24, from 6 to 720). "Check now" is in the Help menu and works with
  the setting off. A failed automatic check is silent; one asked for says why. A 403 or 429 waits for the time the
  answer gives.
- A new version is a small text in the status bar, "0.4.1 available", which opens its notes as plain text, with
  "Download", "Skip this version" and the page. **Nothing is downloaded without a click.** While all releases are
  pre-releases the app takes them; from the first full one it takes only those.
- Company networks: the system's certificates and proxy are used.

**Installing.**

| Installed by | What happens |
|---|---|
| Windows installer (uninstaller beside the exe) | "Restart and update": quits as today, runs the installer showing only progress, opens again |
| Windows portable zip | downloaded and verified; "Show in folder" |
| `.deb` (`/usr/bin/dbased`, owned by the package) | downloaded and verified; shows `sudo apt install ./dbased_0.4.1_amd64.deb` with Copy, and "Open" for the system's installer |
| `tar.gz` in a folder the user can write | replaces the binary by a rename, keeps `dbased.previous`, asks to restart |
| Anything else | link to the page |

- **Tabs are safe because this is a normal quit** (Part 18): open transactions and staged edits are asked about,
  text is saved, and only then the installer starts. Cancel in any question cancels the update. If saving tabs is
  off, it says that unsaved text will be lost. A running export is named in the question.
- **Windows.** The app starts `setup.exe /SILENT /SUPPRESSMSGBOXES /NORESTART /UPDATE=1` and exits. New code in
  `dbased.iss` waits up to 30 s for the exe to be free, copies it to `previous\`, installs and opens the app.
  Today's `[Run]` line is skipped in silent mode, so an update has a line of its own. Another DBased window that
  will not close stops the update with nothing changed.
- **.deb.** DBased never asks for the administrator's password and never runs `sudo`. An APT repository of ours
  would make it part of the system's updates; it needs hosting and another key, and is left for later (OPEN-71).
- **Failure and going back.** A download is made again from the start. An install that fails opens the version that
  is there and says so, with the path of the log. `config.toml` is copied once before the first start of a new
  version. "Going back" in the documentation: run `previous\dbased.exe`, `dbased.previous`, or an earlier installer.
  History migrations must keep the file readable by the version before, or the release notes say that it is not.
- Downloads go to the user's cache folder, private to the user, checked again right before they run, and deleted
  after the next start. Above `update_mb` (200, from 50 to 1,000) a download stops.

**Libraries.**

| Crate | State | Verdict |
|---|---|---|
| `self_update` 1.4.0 (2026-12-12, MIT) | active | replaces a binary, does not run an installer; its own kind of signature |
| `velopack` 1.2.161 (2026-09-29, MIT) | active | replaces Inno Setup and the packages with its own |
| `axoupdater` 0.10.3 (2026-10-21, MIT or Apache) | active | for installers made by cargo-dist |
| `cargo-packager-updater` 0.2.3 (2025-07-21, MIT or Apache) | no release for 17 months | no |
| `tauri-plugin-updater` 2.14.1 (2026-10-28) | active | Tauri only |
| **`minisign-verify` 0.3.2** (2026-12-10, MIT, no dependencies) | active | yes |
| **`ureq` 3.6.1** (2026-12-26, MIT or Apache) | active | yes, with the `rustls` and `ring` already in our lock file |

The part that is ours is small and is the part that must be understood: about five checks and one process start.
`ureq` blocks, so it runs in `spawn_blocking`, inside `core`. Version comparison (`semver`) and SHA-256 are already
in the lock file.

**Files.** New `core/src/update/{check,verify,download,install}.rs`; `commands`: `CheckForUpdate`, `DownloadUpdate`,
`InstallUpdate` and their events; new `ui/src/update_strip.rs`, `workspace/chrome.rs`, `workspace/session/quit.rs`,
`settings_dialog.rs`; `packaging/windows/dbased.iss`; new `scripts/release/sign.sh`; 7.3 gains the signing step
before publishing.

Texts: "{version} available" / "{version} disponível" · "Restart and update" / "Reiniciar e atualizar" · "Skip this
version" / "Pular esta versão" · "Check for new versions once a day?" / "Verificar novas versões uma vez por dia?" ·
"This download could not be verified and was not installed" / "Este download não pôde ser verificado e não foi
instalado".

**Acceptance.** With the setting unanswered or off, no connection is opened (test server). Against a local server: a
changed byte, a signature by another key, an older signed version, a comment of another version and a renamed file
are each refused and deleted. CI upgrades a Windows install with text in a tab and finds it after the restart; a
locked exe leaves the old version working. On a clean Ubuntu the copied command installs the `.deb`.

**Sources, read on 2026-12-31.** GitHub's REST API, asked directly, and its documentation on rate limits and
immutable releases; crates.io for versions, dates and licenses; minisign's page; Inno Setup's help on command line
parameters; Microsoft Learn on SmartScreen (updated 2026-08-17) and Artifact Signing (2026-11-20); SignPath
Foundation's terms, marked as a draft; CA/Browser Forum ballot CSC-31; a comparison site and Certum's shop for the
price. The mark of the web comes from articles, not from a test of ours.

**How the interface came out.**

- The question is a strip above the status bar. It shows only once the settings were read, so a missing or broken
  config directory neither asks nor checks. The answer is `[general] check_updates`; "Skip this version" writes
  `[general] skipped_update`. The interval is on the Limits page.
- The notice is a panel over the status bar, not a dialog. A check asked by hand opens it with whatever the answer
  is; an automatic one only adds the text to the status bar.
- A build without a public key reports no file to download, so only the release page is offered.
- "Restart and update" asks what quitting asks and also names a running export or query. The last session save comes
  first, then `InstallUpdate`. After a `tar.gz` install the binary itself starts again, once the Core has closed.
- The installer cannot report back to a DBased that has quit. The Core leaves a marker beside the downloads, and a
  start that is still on the earlier version says so, with the path of the installer's log (`/LOG`).
- `config.toml.previous` is written once for each new version, told apart by the `version` file beside it.
- CI updates an older install of the same files, locked and then free. It does not type text into a tab: it checks
  that the session folder survives.

### 33.6 River style

**Facts.** The formatter (9.6, `sql/src/formatter`) has one style: capital keywords, one clause a line, 4 spaces,
100 columns. After formatting, `verify.rs` compares tokens and statements with the input and refuses any other
difference than white space and keyword case. A statement it does not know stays whole. Keywords are always made
capital, and the product owner writes them small.

**Decision.** Two settings (OPEN-72): `format_style = "standard" | "river"` and `format_keywords = "upper" | "lower"
| "keep"`, with today's look as the default. A shared style file (9.6) stays for later.

```sql
select o.id, o.total, case when o.total > 100 then 'large' else 'small' end as size
  from orders as o
  left join customers as c on c.id = o.customer_id
 inner join regions as r
    on r.id = c.region_id
   and r.active
 where o.created_at > now() - interval '7 days'
   and (o.status = 'paid' or o.status = 'sent')
   and o.id in (select order_id
                  from payments
                 where amount > 0)
 group by o.id
having count(*) > 1
 order by o.total desc
 limit 10;
```

One rule: **the first word of a clause ends at column 6, and what follows starts at column 8.** A longer first word
starts at the edge (`returning`, `intersect`, `natural`), and its content follows after one space.

| Piece | Rule |
|---|---|
| `group by`, `order by`, `left join`, `insert into` | only the first word is aligned |
| Join | in the river. `on` stays on its line with one condition that fits, else has its own line |
| `and`, `or` at the level of the clause | one a line, in the river. The `and` of `between` is not one |
| `and`, `or` in parentheses | stay on the line; over 100 columns, one a line aligned after the parenthesis |
| List | on one line if it fits; else one item a line at column 8 |
| List in parentheses | on one line if it fits; else one item a line aligned after the parenthesis. Past column 50 it starts on the next line, 4 spaces further in |
| Subquery | a river of its own that starts after its parenthesis. Past column 50 it starts on the next line, 4 spaces in from the clause |
| `case` | on one line if it fits; else `when` and `else` one a line, aligned under the first `when`, and `end` under `case` |
| `with` | at the edge; each body is 4 spaces in, with its own river, and `)` at the edge, as is each further name |
| `union`, `except`, `intersect` | a line of its own in the river; each side starts again |
| `update`, `delete`, `insert`, `values`, `set`, `returning` | clauses like the others |
| `create`, `merge` and what has no river | the standard layout, with the chosen case |
| Comments | stay beside what they are beside; one alone on its line goes to column 8 |

- Alignment is always spaces, also when the editor indents with tabs: a river of tabs breaks at another width.
- **Meaning.** The same `verify::check` runs after both styles and both settings; if it fails, the text stays and
  the user is told. Only words read as keywords change case: never quoted names, strings, comments or names that
  look like a keyword. A line break between two strings side by side is kept, because it is part of the SQL.
- Formatting twice gives the same text.

- Neither style breaks the condition of a `when` outside parentheses, so such a line may pass 100 columns.
- Lower case also leaves alone a word of a `create` that may be the name being made (`create view Temp`).

**How.** The tree and clause finder are shared. The standard layout stays as it is; `river.rs` (new) builds the same
`Doc` with a few elements for alignment in `render.rs`. `format_sql_with` takes a `FormatStyle`, which an
`Indentation` converts into.

**Files.** `sql/src/formatter/{mod,casing,render,river,statement}.rs`; `ui/src/editor_panel/format_command.rs`,
`settings_dialog.rs`; the settings of `core`.

Texts: "Format style" / "Estilo de formatação" · "Standard" / "Padrão" · "River (aligned)" / "Alinhado" ·
"Keywords" / "Palavras-chave" · "UPPER, lower, as typed" / "MAIÚSCULAS, minúsculas, como digitado".

**How the settings came out.** Both keys are in `[appearance]`, beside `tab_size`, so the Core needed no change. The
dialog shows the two choices under Editor with a fixed statement formatted as chosen. The settings are now taller
than a 900 px window and scroll there.

**Acceptance.** The whole corpus of today's formatter tests, in both styles and three cases: same tokens, stable the
second time, no line over 100 that could be broken. A table test for each row above. Speed within 20% of the
standard style on the largest test file.

### 33.7 Left over from 0.3

**Splits come back.** `session.json` keeps one flat list of tabs. It gains an optional `layout`: a tree of splits
(direction, share of each side) and groups (indexes into the list, active one). The library has what is needed:
`DockArea::layout` to read it, `DockLayout` and `set_center` to build it, and `tab_cycle.rs` already walks the tree.
Sizes are shares, not pixels, so another window size works. An older version ignores the field and shows one group.
An index twice, missing or out of range, a share out of 5-95% or a depth over 8: one group, all tabs, nothing lost.
*Files:* `ui/src/workspace/session/{restore,quit}.rs`, `state/session.rs`, the session types. *Acceptance:* three
groups, a restart, the same three with the same active tabs; a damaged `layout` keeps every tab and its text; 0.3
opens the file of 0.4.

**How it came out.** In the file, `layout` is `{"kind": "split", "direction": "row"|"column", "sides": [{"share",
"pane"}]}` or `{"kind": "group", "tabs", "active"}`; it is left out for one group, and the version stays 1, which 0.3
reads. The contract's name is `SessionLayout::panes`. The Core adds a recovered or taken-over tab to the first group,
so the splits stay. When saving, a side under 5% pulls all sides towards equal just enough. Reading sizes uses
`DockArea::dump`, the only place that has the measured ones. At start the sizes are estimated from the window for
the first frame, and the dock keeps their proportions when it has measured itself.

**A 2 px focus ring.** Library 1.1.0 and 1.2.0 (2026-12-28) offer an outer band of 3 px or a line of 1 px, with no
width to choose.

| Option | Verdict |
|---|---|
| Turn the library's band on | no: the dark gap and the cut ring of 32.6 |
| Patch our copy of the library | no: a copy to maintain for one line |
| **A width option upstream** | yes, proposed by us once approved (OPEN-73) |
| **Meanwhile, `show_focus` at our own buttons** | yes: `modal.rs` already draws 2 px there; it moves to `look.rs` and covers the toolbar, tab bar and dialogs, on keyboard focus |

Inputs keep the tinted 1 px border until the option exists: they also have a caret. *Acceptance:* Tab through the
main window and each dialog, in both themes: focus is always visible, no control changes size, no ring is cut.

**How it came out.** `ui/src/focus.rs` makes every button of the app (a test checks it) and turns the library's mark
off on them. The ring is the button's border plus shadows inside its edge, not `show_focus`: 2 px of `ring` and 1 px
of the background, so it shows on a filled button, takes no room and is not cut. Keyboard focus only; the button a
dialog focuses keeps it after a click too. A switch has a wrapper with an outer ring, its own mark being invisible
when on. Checkboxes and radios keep the library's 1 px line around them, and tabs its inset ring. A button that goes
away once pressed gives the keyboard back to the list or panel that held it. The library's own buttons (close of a
dialog, the caret of a split button, menus) are as the library draws them.

### 33.8 Steps

F0 comes first and alone, so that the others do not meet in the same enums. R1 needs nothing and can start with it.

| Step | Content | Needs | Shares files with |
|---|---|---|---|
| F0 | All new commands, events, limits and empty fake answers in `commands` | | everyone, so it is short |
| K1 | Row filter and keys in the browse, count, copy, export (Core) | F0 | T1 (drivers) |
| K2 | Arrow, keys, steps back, filter strip (UI) | K1 | |
| K3 | Results and "Referenced by" | K2 | |
| T1 | Queries and DDL of the new groups, measured | F0 | K1 (different files of each driver) |
| T2 | Groups in the tree and their tabs | T1 | C2 (explorer menu) |
| C1 | Export, plan and import in the store | F0 | |
| C2 | Dialogs | C1 | T2 |
| B1 | Background list; the strip goes away | F0 | U2, S1 (`chrome.rs`, `workspace`) |
| U1 | Check, verify, download, signing script | F0, the public keys | |
| U2 | Strip, install, `dbased.iss`, CI upgrade | U1, B1 | S1 (`quit.rs`) |
| R1 | River and case in `sql` | | nobody |
| R2 | Settings of the format | R1 | U2 (`settings_dialog.rs`) |
| S1 | Splits restored | | B1, U2 |
| O1 | Focus ring at our buttons | | last: touches many panels |

Order for one person: R1, F0, K1-K3, T1-T2, B1, C1-C2, S1, U1-U2, R2, O1. With several: R1, K1, T1, C1, B1 and U1 at
once after F0; then K2, T2 and S1; then C2, U2, R2; O1 last. `registry.rs`, `menus.rs` and the two locale files are
touched by all: each step adds its own block.

**How F0 came out.** Three points differ from the text above. The keys of a table do not travel with the browse: the UI
asks `LoadDetails` with `DetailSection::Keys` once per table, after the first rows, which also answers "Referenced by".
A browse could not be exported before, so `ExportBrowse` is new. The groups of 33.2 that were open are not saved with
the session: an older version would refuse the whole file over a node it does not know. Stopping is `CancelBrowse`
with the request to stop, and lists tell what they cannot show with `ListLimit`.

**How U1 came out** *(2026-12)*.

- The trusted comment is exactly `dbased <version>`.
- Addresses of files and of the release page are built by the app from the tag,
  which must parse as a version; nothing of the answer is used as an address or
  a path. Redirects are followed one by one, to HTTPS on GitHub's hosts only.
- The proxy is that of the environment (`HTTPS_PROXY`, `NO_PROXY`) and, on
  Windows, the fixed proxy of the system; a proxy script (PAC) is not read.
- A `tar.gz` installation is a writable folder that holds `dbased` and
  `THIRD-PARTY-LICENSES.txt`, so that a build of one's own is never replaced.
- `DownloadUpdate` without a check that found a version answers `NoFile`.
- `rustls` rose to 0.23.48, the least `ureq` 3.6.1 takes.

K1 and U1 get a security review before joining: one builds SQL from data, the other runs a downloaded program.

---

## Part 34 — Execution Plan *(new 2027-01)*

First feature of version 0.5: why a query is slow, for a person who is not a DBA. Settles what 9.7 left open. Serves
UX and Hidden Power.

Facts marked **(server)** were seen on real servers on 2027-01-01: PostgreSQL 14, 15, 16, 17 and 18, MySQL 8.0.46,
8.4.10 and 9.7.4, MariaDB 11.8.10, and the SQLite 3.54.1 we bundle. **(docs)** means the official documentation. The
MySQL manual could not be opened from here, so nothing about MySQL comes from it. Nothing of this part is built. The
plans collected are in `crates/core/tests/fixtures/plans/`, with the scripts that made them.

### 34.1 What the user gets

| Command | Key | Runs the statement? | Databases |
|---|---|---|---|
| **Show plan** | `Ctrl+E` | no: what the server intends to do, estimates only | all |
| **Measure plan** | `Ctrl+Shift+M` | **yes**, to the end, and throws the rows away | PostgreSQL, MySQL |

Both work on the statement at the cursor, or on a selection that holds one. The answer opens as a **Plan** tab beside
the results: first what is slow and why, in sentences, then the steps as a tree, and the server's own text one click away.

### 34.2 Where the plan comes from

**Decision.** One plain and one measured source for each database.

| Database | Plain | Measured |
|---|---|---|
| PostgreSQL 14-18 | `EXPLAIN (FORMAT JSON, VERBOSE, SETTINGS)` | `EXPLAIN (ANALYZE, BUFFERS, VERBOSE, SETTINGS, FORMAT JSON)` |
| MySQL 8.0, 8.4, 9.x | `EXPLAIN FORMAT=TREE`, else `EXPLAIN FORMAT=TRADITIONAL` | `EXPLAIN ANALYZE FORMAT=TREE` |
| MariaDB | `EXPLAIN FORMAT=TRADITIONAL` | none in 0.5 |
| SQLite | `EXPLAIN QUERY PLAN` | none |

What 9.7 asked, answered:

- **MySQL's JSON for a measured plan** works on 8.4 only after `explain_json_format_version = 2`, by default on 9.7, and
  never on 8.0 **(server)**. The tree works on all three, so there is one parser.
- **The fallback table.** An `UPDATE` or `DELETE` of one table has no tree: the server answers `<not executable by
  iterator executor>`, with `-> ` before it from 8.4 on **(server)**. MariaDB refuses `FORMAT=TREE` with error 1791
  **(server)**. In both cases the same statement goes again as `TRADITIONAL`. The answer decides, not the version.
- **MariaDB's** `ANALYZE FORMAT=JSON` exists, really changes the data, and is a third format **(server)**. Left out.
- **SQLite** has no measures: they need a compile option our build does not set, and C calls we do not make. Its
  documentation says the format of `EXPLAIN QUERY PLAN` may change **(docs)**: an unknown line is shown as it came.
- `SETTINGS` lists planner settings that are not the default. `VERBOSE` gives the schema of each table and the numbers
  of each worker. The keys are the same from 14 to 18, except four that 18 adds **(server)**.

Always sent as a **prepared** statement, even without parameters. Then the server itself refuses a second command:
`EXPLAIN SELECT 1; DROP TABLE t` is an error when prepared, on PostgreSQL and MySQL; in the simple protocol PostgreSQL
drops the table **(server)**.

### 34.3 What can be planned

A new pure function in `sql`, `plan_target(statement, dialect)`, answers before anything is sent:

| Answer | When | What happens |
|---|---|---|
| `Read` | `is_clearly_read_only` and a `SELECT`, `WITH`, `VALUES` or `TABLE` | 34.4 |
| `Write` | `INSERT`, `UPDATE`, `DELETE`, `MERGE`, `REPLACE`, a `WITH` that writes, `SELECT ... FOR UPDATE`; on PostgreSQL also `CREATE TABLE AS`, `CREATE MATERIALIZED VIEW AS`, `SELECT INTO`, `EXECUTE`, `DECLARE` | 34.4 |
| `Unknown` | anything it does not recognise | treated as a write |
| `NotPlannable` | `CREATE`, `ALTER`, `DROP`, `CALL`, `SET`, `SHOW`, `BEGIN`, `COPY`, `VACUUM`, ... | "This command has no plan" |
| `AlreadyExplain` | starts with `EXPLAIN`, `ANALYZE SELECT`, `DESCRIBE` | "Remove EXPLAIN and ask again" |

Several statements selected: "Select one statement". Never the first one silently, never all.

### 34.4 Safety

Measuring **executes**. And planning alone is not harmless either **(server)**:

| Seen | Consequence |
|---|---|
| PostgreSQL: a function declared `IMMUTABLE` that calls one that writes ran during a plain `EXPLAIN` and the row stayed | plain plans are fenced too |
| MySQL: a plain `EXPLAIN` ran a function that writes, from a subquery compared with a primary key. Undone by a rollback, **except in a MyISAM table** | a rollback is not enough; `READ ONLY` is, it refuses the function |
| MySQL refuses even the plain plan of any write inside `READ ONLY` (1792) | those plans need another fence |
| MySQL: measuring a write of several tables or an `INSERT ... SELECT` changes nothing and says 0 rows; of one table it is not supported | measured writes on MySQL would mislead: not offered |
| PostgreSQL: a measured `UPDATE` rolled back is undone, but the sequence it used moved on | the dialog says so |

**Decision.** The server holds the fence, not our reading of the text. Our reading only picks which fence.

| | PostgreSQL | MySQL | MariaDB | SQLite |
|---|---|---|---|---|
| Plain, read | A | A | A | as is |
| Plain, write or unknown | A | B, asks first if it calls a function we do not know | as MySQL | as is |
| Measured, read | A | A | not offered | not offered |
| Measured, write or unknown | **asks always**, then B | refused | not offered | not offered |
| Plain, in the user's transaction | C | D; refused if it calls a function we do not know | as MySQL | as is |
| Measured read, in the user's transaction | C | D; refused if it calls a function we do not know | not offered | not offered |
| Measured write, in the user's transaction | refused | refused | not offered | not offered |
| Transaction already failed | refused: "Roll back first" | does not happen | | |

"A function we do not know" is `calls_unknown_function` of Part 31, made public. "As is": SQLite compiles the statement
and runs nothing; writes left no trace **(server)**.

The sequences. Each line is one message; the lines around the plan go through `Session::control`.

```
A  PostgreSQL   BEGIN READ ONLY                     B  BEGIN
   MySQL        START TRANSACTION READ ONLY            START TRANSACTION
                <plan>                                 <plan>
                ROLLBACK                               ROLLBACK

C  PostgreSQL   SAVEPOINT dbased_plan               D  MySQL
                SET LOCAL transaction_read_only = on   SAVEPOINT dbased_plan
                <plan>                                 <plan>
                ROLLBACK TO SAVEPOINT dbased_plan      ROLLBACK TO SAVEPOINT dbased_plan
                RELEASE SAVEPOINT dbased_plan          RELEASE SAVEPOINT dbased_plan
```

C was run on 14 to 18: writes are refused with 25006, then the transaction can write again and the user's waiting work is
still there, also after an error and, on 17, after a cancel. D kept the waiting work and undid the function's row on 8.4.

**What can go wrong in the middle.**

| Event | Then |
|---|---|
| The plan fails | the last lines are sent the same, then the error is shown |
| Cancel | server-side cancel and drain (3.2), then the last lines, then the health check of Part 31 |
| The last lines fail, or the app is not sure they arrived | the session is closed, never reused. In C and D this loses the user's transaction, and is said as `TransactionLost` |
| The connection drops | nothing is sent again. The server rolls back by itself. `LostWhileRunning`, and `TransactionLost` in C and D |
| A read turns out to write (25006, 1792) | PostgreSQL: the dialog of a measured write, and A becomes B on yes. MySQL: "This statement changes data, so it cannot be measured here" |

**Other cases.**

- **Transaction modes** (Part 27). Our transaction never counts as the user's: it opens none in Smart or Manual, and
  "Not saved" does not appear. In Smart and Manual with none open, A and B apply as in Off.
- **MySQL with `autocommit = 0` or `LOCK TABLES`.** `START TRANSACTION` commits what waits in the first **(server)**. So
  the server's own "in transaction" flag decides between A/B and C/D, never our memory of what was typed. With table
  locks it let a table that was not locked be read, so the locks were gone **(server)**: after a `LOCK TABLES` in the
  tab, measuring and planning are refused until `UNLOCK TABLES`.
- **Read-only connections** (12.2, 32.3). A works. Plain plans of writes work on PostgreSQL. On MySQL the server refuses
  them: "On a read-only connection MySQL does not show the plan of a command that writes". A measured write is refused
  before the dialog, as the app knows the connection is read only; if it did not, the server refuses it.
- **Production.** A measured read asks nothing (OPEN-76), as running it asks nothing. A measured write asks on every
  connection, with the environment's name and color, like the dialog of Part 16.
- **Confirmation is checked by the Core.** Without `confirmed` it answers `WriteNotConfirmed` and sends nothing. The flag
  is for that one request; it is not remembered.
- **What we cannot see on MySQL.** Where the fence is B or D, a view or a trigger may call a function we do not see. A
  rollback undoes its writes, except in a table without transactions.
- **What the fence does not stop.** A function may take an advisory lock, send a signal or reach another server also in
  read only; `pg_advisory_lock` stayed after the rollback **(server)**. Running the statement does the same, so this is
  no new risk. It goes in the trade-offs, not in a dialog.
- **Parameters** (Part 29). The same question, the same values, bound the same way; PostgreSQL then plans for those
  values **(server)**. Asked once for Show and Measure of the same text.
- **A paused result** of the tab is ended first, as a run does (26.1). The rows on screen stay.
- **Time.** New limit, below. When it ends the Core sends the same cancel as the user.

**Stopped early.** PostgreSQL gives an error and no plan (57014). MySQL gives **a normal plan with the numbers up to
there, and no error**; only `SHOW WARNINGS` says 1317 **(server)**. So the driver reads the warnings right after every
measured plan on MySQL, before any other command, and the plan is marked as stopped.

**The dialog of a measured write** (PostgreSQL). Focus on Cancel, `Enter` never runs it, as in Part 16.

```
+-- Measure on Shop (Production)? ---------------------------------+
| To be measured, this command has to run. DBased undoes it at     |
| the end.                                                         |
|                                                                  |
|   update orders set total = total * 1.1 where placed_at > ...    |
|                                                                  |
| While it runs, the rows it changes stay locked. Undoing does not |
| bring back numbers taken from sequences, nor what a trigger or   |
| function did outside this database.                              |
|                                                                  |
|                                   [ Cancel ]   Run and undo      |
+------------------------------------------------------------------+
```

### 34.5 The plan model

In `commands`, new file `plan.rs`. The UI sees only this. Sketch:

```rust
pub enum PlanKind { Estimated, Measured }

pub struct Plan {
    pub kind: PlanKind,
    pub source: PlanSource,               // Postgres, MysqlTree, MysqlTable, Sqlite
    pub nodes: Vec<PlanNode>,             // depth first; a parent always comes before its children
    pub findings: Vec<Finding>,           // worst first
    pub total_ms: Option<f64>,            // of the execution
    pub planning_ms: Option<f64>,
    pub compiling_ms: Option<f64>,        // JIT
    pub triggers: Vec<TriggerTime>,       // name, calls, ms
    pub settings: Vec<(String, String)>,
    pub stopped_early: bool,
    pub raw: Arc<str>,                    // the server's text, whole
}

pub struct PlanNode {
    pub parent: Option<PlanNodeId>,       // index; several nodes may have none
    pub depth: u16,
    pub role: NodeRole,                   // Child, Cte(name), OnceSubquery, RepeatedSubquery
    pub operation: Operation,             // what it is, for the sentence and the icon
    pub server_name: String,              // "Seq Scan", as the server says it
    pub relation: Option<PlanRelation>,   // schema, name, alias
    pub index: Option<String>,
    pub condition: Option<String>,
    pub estimate: Option<Estimate>,       // rows for one loop, cost
    pub actual: Actual,
    pub details: Vec<(String, String)>,   // every field not modeled, as it came
}

pub enum Actual {
    NotMeasured,
    NeverRan,
    Ran(Measures),
}

pub struct Measures {
    pub loops: u64,
    pub rows_per_loop: f64,
    pub total_ms: f64,                    // wall time, all loops, with the children
    pub own_ms: f64,                      // without them
    pub rows_removed: Option<f64>,        // per loop
    pub workers: Option<Workers>,         // planned, launched
    pub blocks: Option<Blocks>,           // of this node alone: from memory, read, temporary
    pub on_disk_kb: Option<u64>,
}
```

`Operation` is a closed list: `FullScan`, `IndexScan`, `IndexOnlyScan`, `BitmapScan`, `NestedLoop`, `HashJoin`,
`MergeJoin`, `Hash`, `Sort`, `Aggregate`, `Materialize`, `Limit`, `Filter`, `Union`, `Gather`, `Write`, `Other`. A new
node of a new server is `Other` with its `server_name`: **an unknown node is never an error.** `Debug` of `Plan` and
`PlanNode` prints counts only, since conditions hold values.

**What each one fills.**

| Field | PostgreSQL | MySQL tree | Table (MySQL, MariaDB) | SQLite |
|---|---|---|---|---|
| Estimated rows, cost | yes | most nodes | rows, no cost | no |
| Measured | yes | yes | no | no |
| Rows removed | yes | from the child of a filter | no | no |
| Blocks, disk, workers, triggers, JIT, settings | yes | **no** | "Using filesort", "Using temporary" as details | no |
| Shape | tree | tree, several roots | flat list, by `select_type` | tree; brothers are join steps in order |

**Time.** Both servers give the average of one loop, children included. What people want is the time of the step itself.

- *MySQL.* Total = time x loops. Own = total minus the children. A node without numbers that is not "never executed"
  (`Hash`, `Select #2`) is a wrapper: its total is the sum of its children, its own is 0. The plan's total is the sum of
  the roots: a subquery in the column list is a root of its own, outside the time of the first **(server)**.
- *PostgreSQL.* Total = time x loops ÷ processes. Processes is 1 above a `Gather`; below it, loops of its child ÷ loops
  of the `Gather`. A CTE is charged to the `CTE Scan` that took longest, as that one filled it. An `InitPlan` is charged
  to the first node that names it: `$2` up to 16, `(InitPlan 3).col1` from 17 **(server)**. A `SubPlan` is a normal child.
- Loops and never-executed nodes: 0 loops is `NeverRan`, no time, no findings.
- Below 0 from rounding is 0. PostgreSQL rounds to 0.001 ms a loop, so a node with many loops may be off by 0.0005 ms x
  loops. Over 10% of its own time, the UI writes "about".

So that the sum holds on the screen too, `parent` is the node that **pays**: the CTE and the `InitPlan` are moved under
it. Tried with a script over every measured fixture, no own time was below -0.04 ms. The sum is always right by
construction, so the sign is the check: taking a MySQL wrapper as 0 ms gave -132 ms.

**Rows.** "Rows" on screen is rows x loops, estimate and actual alike, so both compare. Up to PostgreSQL 17 the rows of
one loop are rounded to a whole number, from 18 they have two decimals **(server)**.

**Reading the MySQL tree.** One line is one node; four spaces are one level. Numbers are read **from the end of the
line**: a text in the query may hold `(cost=1 rows=1)`, and a new line inside it comes as `\n` (fixture `text_in_filter`).
Numbers may be `461e-6` or `3.8e+9`, rows may be `0.286`.

**Size.** A table of 1,000 partitions gives 1,001 nodes, 0.9 MB measured and 0.35 MB plain **(server)**. Up to 20 MB
of text and 20,000 nodes are read; above that the plan is the text alone, and says so. Nesting is read without
recursion, up to 1,000 levels. Both are safety bounds, not settings.

### 34.6 What is slow, and why

Pure code in `core/src/plan/findings.rs`: `Plan` and thresholds in, `Finding`s out. A finding is a kind, a node and its
numbers, never a text: the UI has the words. At most one finding of a kind per node, five in all, by time.

**When everything is silent.** Under `plan_fast_ms` in total: "Fast: 14 ms. Nothing stands out." A full scan of a small
table is the right plan, and saying otherwise teaches the wrong thing. *Own* below is own time as a share of the total.

| Finding | Said when | Silent when |
|---|---|---|
| **Slowest step** | always one, the largest own time | no measures |
| **Reads much, keeps little** | full scan, at least `plan_scan_rows` read in all loops, 5% or less kept, own ≥ 10% | fewer rows, more kept, or under a `Limit` that stopped it early |
| **Repeated** | full scan with loops ÷ processes of 2 or more, own ≥ 30% | index lookups with many loops: that is how they work. A parallel scan: its 3 loops are 3 processes, not 3 readings |
| **Went to disk** | sort in `Disk`, hash in more than 1 batch, aggregate with disk; own ≥ 10% | MySQL: it does not say; the sort may still be the slowest step |
| **Wrong estimate** | actual ≥ `plan_estimate_factor` x estimate and 1,000 rows or more; only the deepest node of a chain | fewer rows than estimated (a `Limit` or a join may stop early), bitmap `And`/`Or`, never run |
| **Fewer workers** | launched < planned | equal |
| **Compiling** | JIT ≥ 30% of the total | MySQL |
| **Triggers** | triggers ≥ 20% of the total | |
| **Index built each time** | SQLite says `AUTOMATIC` | |

**Estimated plans** have no time, so they never say "slow". They say at most two things: **"Reads the whole table"**, for
a full scan with a filter (MySQL and MariaDB only from `plan_scan_rows` estimated rows; SQLite gives no number, and the
sentence gives none), and **"Repeated"**, for a full scan as the second step of a nested loop. Then always: "These are
estimates. Measure to see where the time goes."

Tried over the fixtures, the thresholds speak on `cte_subplans` (scan, repeated), `sort_to_disk`, `wrong_estimate` and
`computed_condition`, and stay silent on `index_lookup`, `never_executed`, `partitions` and the hash that went to disk for
4% of the time. `scan_filter` keeps 10 rows of 200,000, and is silent for taking 14-22 ms.

**Words.** The name of the step, then why, then what to look at. Never "create an index": we do not know the other
queries, and an index costs every write.

| Finding | en | pt-BR |
|---|---|---|
| Slowest step | "Most of the time is here: %{step}, %{own} of %{total}." | "A maior parte do tempo está aqui: %{step}, %{own} de %{total}." |
| Reads much | "Reads %{read} rows of %{table} to keep %{kept}. An index on the columns of the condition may help." | "Lê %{read} linhas de %{table} para ficar com %{kept}. Um índice nas colunas da condição pode ajudar." |
| Repeated | "%{table} is read whole %{loops} times, once for each row of the step before." | "%{table} é lida inteira %{loops} vezes, uma para cada linha da etapa anterior." |
| To disk | "Did not fit in memory and used %{size} of disk. Fewer rows or columns, or a larger work_mem, may help." | "Não coube na memória e usou %{size} de disco. Menos linhas ou colunas, ou um work_mem maior, podem ajudar." |
| Wrong estimate | "The server expected %{estimated} rows and found %{actual}, so it may have chosen a bad path. ANALYZE updates what it knows about the table." | "O servidor esperava %{estimated} linhas e encontrou %{actual}, e pode ter escolhido um caminho ruim. O ANALYZE atualiza o que ele sabe da tabela." |
| Fewer workers | "Used %{launched} of %{planned} planned workers; the server was busy or at its limit." | "Usou %{launched} de %{planned} processos previstos; o servidor estava ocupado ou no limite." |
| Compiling | "%{time} went to preparing the query (JIT), not to reading data." | "%{time} foram para preparar a consulta (JIT), não para ler dados." |
| Triggers | "The trigger %{name} took %{time} in %{calls} calls." | "O trigger %{name} levou %{time} em %{calls} chamadas." |
| Index each time | "SQLite builds an index on %{table} each time this runs. A permanent one may help." | "O SQLite cria um índice em %{table} a cada execução. Um permanente pode ajudar." |
| Whole table | "Reads the whole table %{table}." | "Lê a tabela %{table} inteira." |
| Nothing | "Fast: %{total}. Nothing stands out." | "Rápida: %{total}. Nada chama a atenção." |

**Settings.** Added to the Limits page (Part 24), groups Results and Connections:

| Key | Default | Range | For |
|---|---|---|---|
| `plan_seconds` (Connections, Seconds) | 300 | 0-3,600, 0 is no limit | longest measured plan |
| `plan_fast_ms` (Results, Milliseconds, a new unit) | 100 | 0-60,000 | below it, nothing is pointed out |
| `plan_scan_rows` (Results, Rows) | 10,000 | 100-100,000,000 | a large read |
| `plan_estimate_factor` (Results, Times, a new unit) | 10 | 2-1,000 | a wrong estimate |

The shares (5, 10, 20, 30%) are constants in one table of `findings.rs`: nobody could say what changing them does.

### 34.7 The screen

**Where it opens.**

| Option | For | Against |
|---|---|---|
| A tab of its own in the center | room | leaves the query; one more tab each time |
| A window over the editor | room | hides the query it explains |
| **A tab in the results panel** | query above, plan below, as with rows; the results stay one click away | less height; the divider moves, as for rows |

**Decision.** One Plan tab for each query tab, last in the row of results. A new plan replaces the old one. Running the
query keeps it. It is not saved with the session.

**Found in:** the Query menu after "Run all" ("Show plan", "Measure plan"), the palette, the editor's context menu, and
one button in the editor's toolbar, after Stop, whose tooltip says "Show plan (Ctrl+E)". Measure is also a button inside
the Plan tab, where its meaning is clear. On SQLite "Measure plan" is disabled, and the tooltip says why; on
MariaDB the answer says it.
pt-BR: "Mostrar plano", "Medir plano". On macOS both keys use `Cmd`. Neither key is used by us or by the library.

**Measured.** With the numbers of fixture `postgres-17/cte_subplans`:

```
| Result 1 | Result 2 | Plan |                                                             |
| Measured · 374 ms · planning 1 ms                [Measure again] [Copy] (Steps | Text)  |
|-----------------------------------------------------------------------------------------|
| Most of the time is here: Read orders, 302 ms of 374 ms.                                |
| orders is read whole 18 times, once for each row of the step before.                    |
| Reads 3,600,000 rows of orders to keep 0. An index on the columns of the condition...   |
|-----------------------------------------------------------------------------------------|
| Step                                   Rows      Expected   Own time                    |
| v Join by hash                         18        8          0.7 ms                      |
|   v Read the step "recent"             4,959     2,750      3.6 ms                      |
|       Read orders                      8,265     8,251      18 ms    |                  |
|     v Calculate one value              1         1          31 ms    ||                 |
|         Read orders                    200,000   200,000    19 ms    |                  |
|   v Keep in memory                     59        59         0.0 ms                      |
|       Find in customers, by index      59        59         0.0 ms                      |
|   v Calculate, once for each row       18        18         0.2 ms                      |
|>      Read orders                      0         18         302 ms   |||||||||||||||    |
|-----------------------------------------------------------------------------------------|
| Read orders  ·  Seq Scan on public.orders o                                             |
| Condition    customer_id = c.id and status = 'late'                                     |
| 18 times, 17 ms each  ·  read 3,600,000, dropped 3,600,000  ·  26,478 blocks from memory |
```

- **A sentence is a link**: a click, or `Enter`, selects its step and scrolls to it. The slowest step is selected at the
  start, so the details are never empty.
- **The bar** is own time over the total: one color, the accent, in every step. Only the number of the slowest step is
  bold. Nothing is red: slow is not an error. "Expected" is bold in a wrong estimate.
- **Names** are ours, in plain words; the server's name is in the details and in the tooltip, for who knows it. "Read
  orders" is a full scan, "Find in customers, by index" an index one. In pt-BR "Ler orders", "Buscar em customers, pelo
  índice". A switch to the server's names is OPEN-77.
- **Steps that never ran** are in the muted color with "did not run" in place of numbers.
- **Details** below the tree, at the right when the panel is wider than 1,100 px, with the same rule as the value viewer
  (Part 23). Every field that came and is not modeled is there, under "More".
- **Text** is the server's answer as it came, read-only, with search. **Copy** copies it, for a colleague or another
  tool; with a step selected, `Ctrl+C` copies the line of that step. Before the first copy nothing warns that the text
  holds values of the query, as it is the same as copying the query.

**Estimated.** No bar and no time: a bar of cost would be read as time. Fixture `mysql-8.4/scan_filter`:

```
| Estimated · the query did not run                    [Measure] [Copy] (Steps | Text)    |
| Reads the whole table orders.                                                           |
| These are estimates. Measure to see where the time goes.                                |
| Step                                   Expected    Cost                                 |
| v Filter                               19,968      20,104                               |
|     Read orders                        199,680     20,104                               |
```

On SQLite only "Step" is there. The columns that a source cannot fill do not appear, rather than show empty.

**Other states.**

| State | What is shown |
|---|---|
| Running | "Measuring... 12 s" and Stop; under 200 ms nothing, so a fast one does not blink. The previous plan stays, muted |
| Refused | the sentence of 34.3 or 34.4, and the button that solves it when there is one ("Roll back first" has Roll back) |
| Error of the server | as an error of a run (Part 3), with its position in the query; the `EXPLAIN` we add is taken off the position |
| Stopped early | MySQL: the plan, and above it "Stopped after 300 s. The numbers go only up to there." No findings but the slowest step. PostgreSQL: "Stopped after 300 s. PostgreSQL gives no plan for a query that did not finish." and the button Show plan |
| Nothing to show | `EXPLAIN` of a command without steps: the text |
| The query changed | a muted line "The query changed since this plan" and nothing else |

**Keyboard.** `Up`, `Down`, `Home`, `End`, `Page` keys; `Left` and `Right` close, open and move to the parent, as the
explorer; `Tab` goes sentences, steps, details, buttons; `Enter` on a sentence goes to its step; `Esc` goes back to the
editor.

**Look.** Sizes from `look.rs`: rows `tree_row` (24 compact, 30 comfortable), the line above `strip`. No tags, no
shadows, no icons in the rows but the arrow. Both themes use tokens that exist: accent, muted, border.

**Speed.** 6 ms a frame, also with 1,000 steps.

- Names, numbers, widths and the order of rows are made once, when the plan arrives or a branch opens, not in a frame.
- The tree is a fixed-height list that builds only the rows in sight, and the text and bar of a row are painted as the
  grid does (Part 21), one element for the body.
- A branch of more than 50 brothers of the same kind (partitions) starts closed, as "1,000 parts of wide".
- Measured by a new case in `workspace/perf`, over a fake plan of 1,000 steps, before P4 is done.

### 34.8 Contract

```rust
Command::Explain {
    request: RequestId, tab: TabId, script: Arc<str>, target: ExecuteTarget,
    kind: PlanKind, confirmed: bool, parameters: Parameters,
}
Event::PlanStarted  { request: RequestId, tab: TabId, kind: PlanKind, statement: Arc<str> }
Event::PlanFinished { request: RequestId, tab: TabId, outcome: PlanOutcome }

pub enum PlanOutcome { Ready(Arc<Plan>), Cancelled, TimedOut }
```

Ends with `PlanFinished` or `RequestFailed`. `Cancel { tab, request }` stops it. It takes the running slot of the tab: one
thing at a time. New `ErrorKind`s: `NotPlannable(reason)`, `MeasureNotOffered(reason)` and `TransactionOpen` (a measured
write inside the user's transaction). `WriteNotConfirmed`, `ParametersMissing`, `TabBusy`, `TransactionAborted`,
`TransactionLost` and `LostWhileRunning` are reused.

The UI knows SQLite from the connection, and disables Measure there. It does not know MariaDB: the press is answered with
`MeasureNotOffered`. The Core learns it the cheap way: `EXPLAIN ANALYZE` fails as a syntax error, and only then it asks
`SELECT VERSION()`.

`FakeCore` answers by the text: `plan` a small one, `slow plan` every finding, `big plan` 1,000 steps, `plan stopped`,
`plan fail`, `plan write` (asks), and `sleep` runs until the cancel. Estimated or measured as asked.

In `core`: `plan/` is pure (`postgres.rs`, `mysql_tree.rs`, `mysql_table.rs`, `sqlite.rs`, `time.rs`, `findings.rs`),
with no sqlx. `UserSql::explaining(prefix)` is the only place that puts text before the user's, beside `counting`. The
service has its own file, `service/tab/plan.rs`. History does not record plans (OPEN-79).

### 34.9 Security

- The prefixes are constants. The user's text is never cut, joined or quoted; prepared, so always one command.
- The Core checks `confirmed`, the fence and the connection's read-only flag again; the UI is not trusted for them.
- Plan texts hold values of the query and of planner settings: never logged, never in `Debug`, not on disk.
- What the server sends is data: size, nodes and depth have bounds (34.5), and no number of it is used to reserve memory.
- The server's names and conditions are drawn as plain text, never as markup.

### 34.10 Left out of 0.5

Comparing two plans; the plan of each step in the debug mode (9.5); measured plans on MariaDB and SQLite; measured writes
on MySQL; a drawing with boxes and arrows; saved plans; opening a plan from a file; `auto_explain` and the plans of other
sessions; `SERIALIZE`, `WAL` and `MEMORY` of newer servers; advice that names an index; the plan of a browse.

### 34.11 Tests

| Where | What |
|---|---|
| `sql` | `plan_target` over a table of statements in the three dialects, with comments, quotes and CTEs that write |
| `core`, pure | every fixture parses; each parent before its children; no own time below -0.05 ms; the findings of each fixture, by name and node; `text_in_filter`; an unknown node, a cut text, 1,000 levels, 20 MB: never a panic |
| `core`, integration | on PostgreSQL 14 and 18, MySQL 8.0 and 8.4: each cell of the table of 34.4; for each, rows in the tables before and after, the transaction still open or not, and the waiting work still there. A function that writes, in a plain plan, leaves nothing (also in a MyISAM table). Cancel and time limit in A, B, C and D. A killed connection in each |
| Contract test | `Explain` in the fake and in the Core gives the same order of events |
| `ui` | each state of 34.7; the dialog does not run on `Enter`; a sentence goes to its step; keyboard only; both languages, themes and densities; no column without data |
| Performance | 1,000 steps: scroll and opening of the tab |

The fixtures are made again with `postgres.sh` and `mysql.sh` beside them. Times differ at each run, so tests never
compare a time with a constant.

### 34.12 Trade-offs

- **Two parsers of texts that servers may change**, the MySQL one without a documented format. Unknown lines become
  plain nodes, and the text is always there.
- **A fence made by the server costs three to five more messages** for each plan. Over a slow network that is seen; it is
  the price of not trusting our reading of SQL.
- **Read only is not a sandbox**: locks by function and calls to other servers pass, as in a normal run.
- **Plain words instead of the server's** help most people and slow an expert down. The server's name is one look away.
- **Fixed rules miss things and may point at the wrong step.** They say "may help", give their numbers, and stay silent
  when in doubt.

### 34.13 Steps

P0 alone and first; then Core and UI at once, the UI over the fake.

| Step | Content | Needs | Shares files with |
|---|---|---|---|
| P0 | `plan.rs`, command, events, errors, limits with their two units, fake plans | | everyone, so it is short |
| P1 | `plan_target`, `calls_unknown_function` made public (`sql`) | | nobody |
| P2 | Parsers, times, findings (`core/src/plan`), over the fixtures | P0 | nobody |
| P3 | `UserSql::explaining`, the sequences in the drivers and in `service/tab/plan.rs`, time limit | P0, P1 | altering tables (`driver.rs`, `dispatcher.rs`) |
| P4 | The Plan tab: sentences, tree, details, text, keyboard, speed | P0 | `results_panel.rs` |
| P5 | Commands, menus, button, dialog, parameters, states of refusal | P4 | altering tables (`registry.rs`, `menus.rs`, locales) |
| P6 | Real servers through the screen, both languages, performance table, security review of P3 | all | |

P1, P2, P3 and P4 can go at once, with four people. **P3 gets a security review before joining**: it runs statements that
were asked only to be explained.

**Not verified.** The MySQL manual; MySQL older than 8.0.46 and MariaDB other than 11.8; the cancel in C on versions
other than 17; all of it through PgBouncer; the time of a frame with 1,000 steps; whether a desktop or an input method
takes `Ctrl+E` or `Ctrl+Shift+M`.

---

## Part 35 — Changing Tables *(new 2027-01)*

For version 0.5: change how a table is built from the tab that already shows it (Part 19). **The product owner's
condition: the SQL is always shown before it is applied.** Serves UX First and No Magic. It follows Part 13: changes
wait in the UI, the Core writes the SQL, nothing runs before Apply. Nothing here is built. What the servers do was
run on 2027-01-01 (35.10); the rest is marked.

### 35.1 What 0.5 offers

| Change | PostgreSQL 14-18 | MySQL 8.0, 8.4, 9 | SQLite (ours, 3.54.1) |
|---|---|---|---|
| Add a column | yes | yes | yes, with the server's limits: a constant default, no stored generated column |
| Rename a column | yes | yes | yes |
| Drop a column | yes | yes | yes; refused for a key or unique column, or one that an index, check, view or trigger uses |
| Type | yes | yes | **no** (35.5) |
| Accepts NULL | yes | yes | yes |
| Default | yes | yes | **no** (35.5) |
| Comment, column and table | yes | yes | SQLite has none |
| Index: add, rename, drop | yes; "without blocking writes" on add | yes | add, drop |
| Primary key, unique: add, drop | yes | yes | unique as an index; no primary key |
| Foreign key: add, drop | yes | yes | only when the table is created, or with a new column |
| Check: add, drop | yes | yes | add; drop needs its name, which SQLite does not report (19.2), so **no** |
| Rename table | yes | yes | yes |
| Create table | yes | yes | yes, with all keys |
| Empty table, drop table | `TRUNCATE`, `DROP` | `TRUNCATE`, `DROP` | `DELETE FROM`, `DROP` |

**Waits:** column order; changing the columns of an index or key in place (drop one and add another: both are in one
Apply); generated columns, identity of an existing column, collation, storage, partitions; index methods other than
the default, expressions, `WHERE` and `INCLUDE`; `NOT VALID` followed by `VALIDATE`; `CASCADE`; a `USING` of one's
own; views, triggers, sequences, types, privileges; comparing two tables. Each of these is still one "Open in New
Query" away.

**Refused, with a sentence:**

| Case | Text |
|---|---|
| View, virtual or foreign table, system schema | no editing; the reason is where the action would be |
| Read-only connection (32.3) | "This connection is read only" |
| PostgreSQL partition: its inherited columns | "This column belongs to `parent`. Change it there". Indexes of its own are allowed |
| MySQL older than 8.0, MariaDB, or a table that is not InnoDB | "Changing tables was checked on MySQL 8.0 and newer, with InnoDB" |
| A MySQL column whose definition has something DBased does not know | "This column has options DBased cannot keep. Change it in a query" |

`CASCADE` is never written. PostgreSQL then refuses to drop what a view or foreign key uses and lists who uses it;
that list is shown whole.

### 35.2 Where the SQL comes from

**Decision.** The UI sends *what* should change. The Core answers with a **plan**: the exact statements, numbered,
with its warnings. Apply names the plan, not the changes, so **what runs is the text that was shown, byte for byte**;
there is no second generation. Part 13 needs two renderings because it binds values. DDL binds none.

```rust
pub struct StructureId(pub u64);                // allocated by the UI, like BrowseId
pub struct StructurePlanId(pub u64);            // allocated by the Core, never reused

pub enum StructureTarget { Existing(TableName), New { schema: String } }

/// Text the user typed as SQL. `Debug` prints only its length.
pub struct SqlText(String);

pub enum StructureDraft {
    Alter(TableChanges),
    Create { name: String, table: TableChanges },     // only Add entries
    Empty,
    Drop,
}
pub struct TableChanges {                       // the whole set, in the order of the lists
    pub rename: Option<String>,
    pub comment: Option<String>,                // Some(""): remove it
    pub columns: Vec<ColumnChange>,
    pub indexes: Vec<IndexChange>,
    pub keys: Vec<KeyChange>,
}
pub enum ColumnChange {
    Add { line: LineId, column: NewColumn },
    Change { line: LineId, name: String, to: ColumnEdits },   // name as read
    Drop { line: LineId, name: String },
}
pub struct ColumnEdits {                        // None: leave as it is
    pub name: Option<String>, pub type_sql: Option<SqlText>, pub nullable: Option<bool>,
    pub default: Option<DefaultEdit>, pub comment: Option<String>,
}
pub enum DefaultEdit { Remove, Set(SqlText) }
pub struct NewColumn {
    pub name: String, pub type_sql: SqlText, pub nullable: bool, pub default: Option<SqlText>,
    pub comment: String, pub counts_up: bool,   // identity, AUTO_INCREMENT, INTEGER PRIMARY KEY
}
pub enum IndexChange {
    Add { line: LineId, name: String, columns: Vec<IndexColumnName>, unique: bool, keep_writes: bool },
    Rename { line: LineId, name: String, to: String },
    Drop { line: LineId, name: String },
}
pub enum KeyChange {
    AddPrimary { line: LineId, name: Option<String>, columns: Vec<String> },
    AddUnique  { line: LineId, name: Option<String>, columns: Vec<String> },
    AddForeign { line: LineId, name: Option<String>, columns: Vec<String>, target: TableName,
                 target_columns: Vec<String>, on_update: ReferentialAction, on_delete: ReferentialAction },
    AddCheck   { line: LineId, name: Option<String>, condition: SqlText },
    Drop { line: LineId, kind: DroppedKey, name: String },
}
pub struct LineId(pub u32);                     // the UI's; comes back in problems and errors

pub struct StructureInfo {                      // answer of OpenStructure
    pub refused: Option<StructureRefusal>,      // the whole table
    pub columns: Vec<ColumnAbility>,            // per column: which parts cannot change, and why
    pub offers: StructureOffers,                // what this database has: comments, types, keys...
    pub types: Vec<String>,                     // suggested while typing a type
}
pub enum StructureAnswer { Plan(StructurePlan), Problems(Vec<DraftProblem>) }
pub struct StructurePlan {
    pub id: StructurePlanId,
    pub statements: Vec<PlannedStatement>,
    pub text: String,                           // what the pane shows and Copy copies
    pub warnings: Vec<StructureWarning>,        // { line: Option<LineId>, kind: WarningKind }
    pub undone_together: bool,                  // false: a failure can leave part of it done
}
pub struct PlannedStatement { pub text: Range<usize>, pub lines: Vec<(Range<usize>, LineId)> }
pub struct DraftProblem { pub line: LineId, pub part: ColumnPart, pub reason: ProblemReason }

pub enum StructureOutcome {
    Applied { table: Option<TableName> },       // the new name; None after a drop
    Nothing { failure: StructureFailure },      // the table is as it was
    Partly { done: u32, failure: StructureFailure },
    Unknown { error: ErrorInfo },               // 35.3
}
pub struct StructureFailure { pub statement: u32, pub line: Option<LineId>, pub reason: FailureReason }
pub enum FailureReason { Database(DatabaseError), ChangedMeanwhile, Cancelled, Lost }
```

| Command | Terminal event |
|---|---|
| `OpenStructure { request, structure, connection, target }` | `StructureOpened { info }` |
| `PlanStructure { request, structure, draft }` | `StructurePlanned { answer }` |
| `ApplyStructure { request, structure, plan, confirmed }` | `StructureApplied { outcome }` |
| `CancelStructure { request }` | none; the apply answers |
| `CloseStructure { structure }` | none |

- `OpenStructure` reads the table once and the Core keeps what it read. **`PlanStructure` then asks the server
  nothing**, so the SQL follows each edit at once. A newer plan replaces the older one, which can no longer be applied
  (`ErrorKind::StalePlan`). One apply at a time per table: `StructureBusy`.
- In the Core: `structure/{draft,fragment,plan}.rs` are pure; a `StructureDialect` for each database writes the
  statements, as `EditDialect` does in Part 13. `Driver` gains `read_structure` and `apply_structure`.

**Names** go through each driver's `quote_identifier`. A name is refused when it is empty, has a NUL, or is too long:
over 63 bytes PostgreSQL cuts it with only a notice. Comments are text literals written by the Core.

**What the user types as SQL** is a type, a default or a check condition. It is the user's SQL, but it stands inside
ours, so it can be neither `UserSql` (1.2: a whole statement, sent as typed) nor plain text. It is a type of its own in
the Core, `SqlFragment`, with one constructor that checks it with the scanner of `dbased-sql`:

1. no `;` outside a string or quoted name, no comment of any kind, no NUL, nothing unterminated, no parameter;
2. parentheses and brackets balanced, never closing one it did not open;
3. a **type** has only words, quoted names, `.`, and parentheses or brackets with numbers or strings; no comma outside
   them; none of the words that start another clause (`NOT`, `NULL`, `DEFAULT`, `CHECK`, `UNIQUE`, `PRIMARY`,
   `REFERENCES`, `CONSTRAINT`, `GENERATED`, `USING`, `COMMENT`, `FIRST`, `AFTER`, `ON`, `AUTO_INCREMENT`);
4. a **default** that is one literal, signed or not, `NULL`, `CURRENT_TIMESTAMP` or `CURRENT_TIMESTAMP(n)` is written
   as typed; anything else, and every check, is written by us **inside parentheses**;
5. where the server reads `\` in another way than the scanner (MySQL's `NO_BACKSLASH_ESCAPES`, PostgreSQL's
   `standard_conforming_strings = off`), a fragment with a `\` is refused.

Why all five, when the preview shows the text anyway: a second statement is not the only risk. Typed as a default,
`0, DROP COLUMN b` is one valid `ALTER TABLE` that drops a column; the server ran it. With `NO_BACKSLASH_ESCAPES`,
`'\', DROP COLUMN y, ADD COLUMN w varchar(9) DEFAULT 'a'` is one string for the scanner and a dropped column for
MySQL; that ran too. And the warnings of 35.4 are only true if a fragment stays in its place.

**A second guard, in the server.** Statements are sent as prepared ones, through `QueryBuilder` (13.8), whose `push`
may now also take a `SqlFragment`, never `raw_sql`: PostgreSQL and MySQL refuse a second command there. SQLite does not, so the splitter's check (12.8) runs on
each finished statement, for all three.

**How each database is written:**

- **PostgreSQL:** `BEGIN`, `SET LOCAL lock_timeout`, one statement for each change, `COMMIT`, all of it in the preview.
  Type changes share one `ALTER TABLE`, so that the table is rewritten once. When the two types have no cast for
  assignment, the Core writes `USING "c"::type` and the preview shows it. When type and default both change, the
  default is dropped first and set after.
- **MySQL: everything in one `ALTER TABLE`**, because MySQL commits after each statement and one statement is all or
  nothing (run: five changes, the last one failing, left nothing). `CHANGE` and `MODIFY` must repeat the whole column,
  and what is left out is lost. So the Core takes the column's own line from `SHOW CREATE TABLE`, replaces only what
  was changed, and keeps every other token, `/*!80023 INVISIBLE */` too. A change of name or default alone uses
  `RENAME COLUMN` and `ALTER COLUMN`, which repeat nothing.
- **SQLite:** `BEGIN IMMEDIATE`, one statement for each change, `COMMIT`. A foreign key of a new column is written in
  that column.
- **Order:** drop keys and indexes; drop columns; rename columns; types; defaults and NULL; new columns; primary,
  unique and check; indexes; foreign keys; comments; the table's own name. Checks are written with the new names.
  Two columns that trade names are a problem shown on the line, except on MySQL, which can do it.

### 35.3 Applying

**Decision.** On a connection of its own from the pool, as a table's row edits are, never in a tab's session.

1. Refuse what was not confirmed, a read-only connection and an old plan.
2. Read the table again and compare with what `OpenStructure` read. Any difference: `ChangedMeanwhile`, nothing ran.
   "This table was changed by someone else. Reload to see it": the waiting changes stay, and each that no longer fits
   shows why. Between this look and the first statement there are a few milliseconds without a lock. In them
   PostgreSQL and SQLite can only fail; a MySQL `MODIFY` could undo another person's change to the same column.
3. Run the plan. Afterwards send `MetadataInvalidated` (4.2), whatever came of it.

| | PostgreSQL | MySQL | SQLite |
|---|---|---|---|
| A statement fails | all undone | its one statement is undone | all undone |
| Waiting for a lock | `lock_timeout` = `change_lock_seconds` | `lock_wait_timeout`, the same. The server's own default is **a year** | busy timeout (12.6) |
| Other settings | none | `STRICT_ALL_TABLES` added; the connection is closed after (13.6) | foreign keys on, as always |
| Cancel | all undone | `KILL QUERY`: undone | interrupt, all undone |
| Connection lost | **undone**: the server finishes the statement and then rolls back | **Unknown**: the server goes on and may finish it | does not happen; an I/O error at `COMMIT` is Unknown |
| Lost during `COMMIT` | Unknown | | |

- **When statement 3 of 5 fails**, nothing is left behind in all three. Only one case can be partial: an index made
  "without blocking writes" runs after the `COMMIT`. It may wait for older transactions but stops nobody, so it has no
  lock limit, only Cancel, and no setting to leave on a pooler. If it fails: "The table was changed, but the index `x` was not created",
  the finished lines leave the list, and the index stays waiting. PostgreSQL leaves such an index behind as invalid,
  also after a cancel. DBased says so and offers to add its `DROP INDEX` to the changes, and drops nothing by itself.
- **Unknown** keeps the changes, asks for Reload before another Apply, and says: "The connection was lost. MySQL may
  still be working on this table".
- **An open transaction in a tab** is not touched: this is a transaction of its own, in every mode of Part 27, as row
  edits are. But a tab that read the table holds a lock on PostgreSQL and MySQL. The timeout message names DBased's own
  tabs of that connection with a transaction open, the one thing the user can solve here.
- **Production** (16.3): the SQL pane is the question, so no dialog comes after it. Apply takes a click or `Space`,
  never `Enter`, and sends `confirmed: true`. DDL always counts as a write.
- **Cancel**, unlike in Part 13, exists: a rewrite can take minutes. The apply is a line of the background list
  (33.4): "Change · `orders` · 0:42".
- **Row edits waiting in Data** block Apply: "Apply or discard the 3 changes in Data first", since columns would move
  under them. After an Apply, Data is opened again when next shown.
- Not kept in the query history, like row edits. Copy and Open in New Query keep the text for a migration file.

### 35.4 Locks and losses: what is said

**Measured.** PostgreSQL 14 and 18 gave the same answers; so did MySQL 8.0, 8.4 and 9.7.

| Change | PostgreSQL | MySQL |
|---|---|---|
| Add a column | instant; **rewrites** for a default that differs per row (`gen_random_uuid()`, `clock_timestamp()`), identity, stored generated | instant; not for stored generated |
| Rename, drop column, default, comment | instant | instant (table comment: no blocking) |
| NULL allowed | instant | no blocking |
| NOT NULL | reads all rows, blocks all | no blocking |
| Longer `varchar` | instant | no blocking, until the size in bytes passes 255: then a **copy** |
| `varchar` to `text` | instant | **copy** |
| `numeric`, more digits, same decimals | instant | not measured: treated as a copy |
| Any other type | **rewrites**, blocks reading and writing | **copy**, blocks writing |
| Index, unique | blocks writing | no blocking |
| Check | reads all rows, blocks all | **copy** |
| Foreign key | reads all rows, blocks writing in **both** tables | **copy** |

For scale: on this machine PostgreSQL rewrote 2 million small rows in 5 s and MySQL copied 1.5 million in 4 s.

- **A waiting change also stops others.** On both, a reader that came after the waiting `ALTER` waited behind it.
  That is why the lock wait is short, and why the timeout says "Nothing was changed. Try again when it is free".
- **MySQL checks us.** On a table over `change_warn_mb`, a plan we believe does not block ends in `ALGORITHM=INSTANT`
  or `ALGORITHM=INPLACE, LOCK=NONE`. If we are wrong, the server refuses instead of copying in silence. That includes
  the limit of 64 instant changes of a table (error 4092): "MySQL has to rebuild the table this time", and the next
  plan is without the clause and with the warning. PostgreSQL has no such clause; a test holds our table for it (35.8).

**Said**, as plain lines above the SQL, each once and marked on its line:

| When | English | Português |
|---|---|---|
| Rewrite or copy, table over `change_warn_mb` | Rewrites the table (1.2 GB). Nobody can read or write it until it ends. | Reescreve a tabela (1,2 GB). Ninguém lê nem grava nela até terminar. |
| The same on MySQL | Copies the table (1.2 GB). Nobody can write to it until it ends. | Copia a tabela (1,2 GB). Ninguém grava nela até terminar. |
| Reads all rows, over the limit | Checks every row (1.2 GB). Nobody can use the table until it ends. | Confere todas as linhas (1,2 GB). Ninguém usa a tabela até terminar. |
| PostgreSQL foreign key, over the limit | Nobody can write to `orders` or `customers` until it ends. | Ninguém grava em `orders` nem em `customers` até terminar. |
| PostgreSQL index, over the limit | Nobody can write to the table until the index is ready. **Create it without blocking** | Ninguém grava na tabela até o índice ficar pronto. **Criar sem bloquear** |
| Column dropped | Deletes the data in `total`. | Apaga os dados de `total`. |
| It takes others along | Also removes the index `ix_total`. | Também remove o índice `ix_total`. |
| MySQL, column in a larger index | The index `ix_a_b` will have only `b`. | O índice `ix_a_b` ficará só com `b`. |
| Type that can lose digits or time | Values are rounded or cut without an error. | Os valores são arredondados ou cortados sem erro. |
| MySQL, column or table dropped or renamed | These views use the table and may stop working: `v_orders` | Estas views usam a tabela e podem parar de funcionar: `v_orders` |
| MySQL, new `NOT NULL` column without default | Existing rows get 0 or an empty text. | As linhas existentes ficam com 0 ou texto vazio. |
| Empty, drop | Deletes all rows (about 1.2 M). · Deletes the table and its rows (about 1.2 M). | Apaga todas as linhas (cerca de 1,2 mi). · Apaga a tabela e suas linhas (cerca de 1,2 mi). |
| SQLite empty | Triggers run, and rows that point here may be deleted too. | Os gatilhos disparam, e linhas que apontam para cá podem ser apagadas também. |
| MySQL empty or drop | This cannot be undone. | Não pode ser desfeito. |

**Silent:** anything instant; anything that only reads or rewrites under `change_warn_mb`; a shorter `varchar`, since
a value that does not fit is an error and nothing changes. Loss is said at any size. Rounding is said because it is
quiet on both: `1.25` became `1.3`, a timestamp became its date and `1.6` became `2` with no error, even in strict mode.
Unsure whether a type change is safe: it is said.

On PostgreSQL the size is that of the table with its indexes; on MySQL "about" (19.2); on SQLite the size of the file,
where the sentence is "Nobody can write to the file until it ends".

### 35.5 SQLite: no table rebuild in 0.5

`ALTER TABLE` of our bundled SQLite does more than most documentation says: besides add, rename and drop it sets and
drops `NOT NULL` and adds checks. What is left for a rebuild is the type, the default, and adding or dropping foreign
keys, unique and primary keys.

**Decision.** Not offered in 0.5. The line says: "SQLite cannot change this in place".

- The rebuild switches foreign keys off outside a transaction, writes a new table, copies all rows, drops the old one
  and creates indexes, triggers and views again. A mistake there loses data. It deserves a step and a test corpus of
  its own.
- It needs the user's `CREATE TABLE` rewritten with everything in it, which 19.2 decided not to parse.
- It is missed little: a type in SQLite is mostly a label, since each value has its own.

If it comes, it uses SQLite's own 12 steps, shows all of them in the same pane, and compares the row count and
`PRAGMA foreign_key_check` before the `COMMIT`. (OPEN-87)

### 35.6 The screen

**Decision.** Editing happens in the lists of Part 19, Columns, Indexes and Keys, the way it does in Data. No new tab,
no form, no "edit mode". With the first change a **SQL pane** opens under the list and stays until there is none.

Three ways were considered: a dialog before Apply (the SQL is seen late, and covers what it talks about), a separate
"Design table" tab (a second place for the same list), and the pane. With the pane the SQL is learned while editing,
and **the only Apply button is in it**, so the condition of the product owner cannot be skipped.

```
 Data  Columns (3)  Indexes (1)  Keys  Triggers  DDL                       [+] [-] [undo] [reload]
────────────────────────────────────────────────────────────────────────────────────────────────
  #  Name            Type            NULL   Default     Key   Extra        Comment
  1  id              bigint          no                 PK    identity
  2  customer_id     bigint          no                 FK
  3  total           ▒numeric(14,2)▒ no     0
  4  ~notes~         ~text~          ~yes~
  5  created_at      timestamptz     no     now()
  +  ▒paid_at▒       ▒timestamptz▒   ▒yes▒
═══════════════════════════════ drag ═══════════════════════════════════════════════════════════
  Deletes the data in notes.                                    [Discard all]  [Copy]  [ Apply ]
────────────────────────────────────────────────────────────────────────────────────────────────
  BEGIN;
  SET LOCAL lock_timeout = '5s';
  ALTER TABLE "public"."orders" DROP COLUMN "notes";
  ALTER TABLE "public"."orders" ALTER COLUMN "total" TYPE numeric(14,2);
  ALTER TABLE "public"."orders" ADD COLUMN "paid_at" timestamptz;
  CREATE INDEX "orders_paid_at_idx" ON "public"."orders" ("paid_at");
  COMMIT;
```
`▒` is the tint of a staged cell in Data, `~` a line struck through. Nothing else is colored.

A problem in what was typed, with no SQL to apply until it is solved:

```
  3  total           [numeric(14,2]  no     0
────────────────────────────────────────────────────────────────────────────────────────────────
  total: a parenthesis is not closed.                           [Discard all]  [Copy]  [ Apply ] off
```

After an Apply that failed: the line has the border of a rejected row (13.11) and the selection goes to it. The
statement is marked as the editor marks an error.

```
 !3  total           ▒numeric(4,2)▒  no     0
────────────────────────────────────────────────────────────────────────────────────────────────
  Nothing was changed. numeric field overflow                   [Discard all]  [Copy]  [ Apply ]
```

Adding an index or key needs choices, so it opens a small dialog. OK only adds the line; the SQL is in the pane.

```
  New index                                     New foreign key
  Columns  [customer_id, created_at     v]      Columns     [customer_id  v]
  Unique   [ ]                                  Points to   [customers    v]  ( id )
  Create without blocking writes [ ]            On delete   [No action v]   On update [No action v]
  Name     [orders_customer_id_created…]        Name        [orders_customer_id_fkey]
                         [Cancel]  [OK]                                [Cancel]  [OK]
```

**Starting.** On a cell of these lists: `Enter`, `F2`, double click or typing, as in Data. In Keys `Enter` still goes
to the other table, so there it is `F2`. In the tree, a table's menu gains "New column", "Rename", "Empty table…" and
"Drop table…", and a schema's "New table". Empty and Drop show the same pane, alone, in a dialog with the connection's
icon and name; `Cancel` has the focus.

Where the connection asks before writing (16.3), a field under the SQL says "Type `orders` to confirm" / "Digite `orders` para
confirmar", and Apply stays off until the text is the table's name, letter case included, without schema or quotes.
Pasting is allowed: the name is there to be read, not to be a test.

A tab of Part 19 with no change looks as it does today.

| Key | Does |
|---|---|
| `Enter`, `Tab` in a cell | keeps it; `Tab` goes to the next cell that can change |
| `Escape` | leaves the cell as it was |
| `Space` on NULL | yes or no |
| `Alt+Insert`, `Alt+Delete` | new line, drop line (the keys of Data) |
| `Ctrl+Z`, `Ctrl+Shift+Z` in the list | undoes and redoes the last change, in any of the three lists |
| `Ctrl+Alt+Z`, `Ctrl+Alt+Backspace` | this line as it was; discard all |
| `Ctrl+S` | goes to the **Apply** button; does not press it |
| `Escape` in the pane | back to the list |

- `Ctrl+S` then `Enter` applies. When something is lost, or the connection asks before writing, `Enter` does nothing
  there, and a click or `Space` is needed (16.4). Apply is red only in those cases.
- **Lines.** A dropped line is struck through and muted; a new one is at the end, where the column will be, with `+` in
  place of its number. Putting the old value back unstages it (13.4). Dropping a new line removes it. A cell that cannot
  change says why when tried, in the status line.
- **Type** suggests the common types of the database and the enums and domains of the schema. Any text is accepted.
- **Which line failed.** In this order: the only line of the statement; the position the server gives; the column,
  constraint or index it names. Otherwise no line is marked and the pane says "The database does not say which line".
  Needed on MySQL, where one statement holds all: `Invalid use of NULL value` names nothing.
- **Closing** the tab, the app or the connection with changes waiting asks as Data does, once for both: "Discard 3
  changes in the structure of `orders`?". They are not in the saved session (18.4).
- **While applying**, the lists do not take edits; the button becomes Cancel, with the time.
- **New table** opens this same tab titled "New table", with one empty line and a Name field where the summary is. Data,
  Triggers and DDL say "Available once the table is created". After Apply it is the table's tab.
- **Look.** Colors, tints and row heights come from `look.rs` and the two themes, in Compact and Comfortable: no new
  color, no tag, no shadow. The pane has the editor's font and highlighting, one 1 px line above it, and takes a third of
  the height at first; the dragged share lasts as long as the tab.

**Frame budget.** Under 6 ms with 500 columns. The list only builds what is on screen, as today; a staged cell is one
map lookup; text is made when a line changes, not when it is drawn. The plan is made in the Core. The pane is a
read-only editor as the DDL view, given new text once per plan, without highlighting over the limit of 6.1. At most one
`PlanStructure` is in flight: the last edit wins, and the old text stays, with Apply off, until the new one is there.

Texts: Apply / Aplicar · Discard all / Descartar tudo · "Nothing was changed." / "Nada foi alterado." · "Empty table…" /
"Esvaziar tabela…" · "Drop table…" / "Excluir tabela…" · "New table" / "Nova tabela" · "New column" / "Nova coluna" ·
"Create without blocking writes" / "Criar sem bloquear gravações" · "This table was changed by someone else. Reload to
see it." / "Esta tabela foi alterada por outra pessoa. Recarregue para ver." · "SQLite cannot change this in place." /
"O SQLite não consegue alterar isso diretamente."

### 35.7 Settings

| Key, in `[limits]` | Default | Range | Group |
|---|---|---|---|
| `change_lock_seconds` | 5 | 1 to 300 | Connections: how long a change waits for a table in use |
| `change_warn_mb` | 50 | 0 to 100,000; 0 always warns | Connections: from this size a slow change is announced |

50 MB is about 2 s on the machine above. Not settings: the 63 bytes of a name and the 64 instant changes, which are the
servers'. The fixed 5 s of 13.6 stays as it is.

### 35.8 Tests

- **Pure** (`core/src/structure`): literal SQL for each row of 35.1 in each dialect; order; names with quotes, capitals,
  reserved words, 63 and 64 bytes; each rule of a fragment with text that breaks it and text that does not, the two
  attacks of 35.2 among them; a MySQL column line with each known option keeps every other token; an unknown one is
  refused. Property: any fragment that is accepted leaves the statement one statement with the same number of actions.
- **Servers** (`integration`; SQLite in the default suite), PostgreSQL 14 and 18, MySQL 8.0, 8.4 and 9:
  - each row of 35.1 applied, then read back with Part 19: the lists equal the draft;
  - the text of the plan, run by hand on a copy, gives the same DDL (19.9);
  - **the table of 35.4 is a test**: `relfilenode` before and after with the locks held, and `ALGORITHM` on MySQL.
    A new server version that differs fails here;
  - a MySQL `MODIFY` with nothing changed passes as `ALGORITHM=INSTANT` for every kind of column: nothing was lost;
  - the last change fails: nothing left. Cancel in the middle of a rewrite. Connection cut before and during `COMMIT`.
    Table changed between open and apply. Lock held by another session: fails in time. Index without blocking over
    duplicate rows: `Partly`, and it is invalid;
  - a pooler that shares connections (Part 31): no setting is left behind, and "without blocking" works.
- **FakeCore:** plans from its catalog with a fixed text, and applies to its overlay, so lists and DDL change. Scripted:
  a name `fail` fails on its line, `nowhere` without a line, `lost` is Unknown, `slow` waits for Cancel, `changed` is
  `ChangedMeanwhile`, `partly` is `Partly`.
- **UI** (`#[gpui::test]`, real keymap): typing a type opens the pane with its SQL; putting it back closes it; no key
  applies with the pane closed or while a plan is on its way; `Ctrl+S` sends nothing by itself; on Production
  `Ctrl+S`, `Enter` sends nothing and `Ctrl+S`, `Space` sends one; undo across two lists; a failure selects its line;
  closing asks once; on Production Drop and Empty send nothing until the name is typed; a read-only connection has no editing. Both themes, densities and languages.
- **Speed:** `scripts/perf.sh` gains a list of 500 columns with 100 of them changed: scrolling, and typing in a cell
  with the pane open. p95 under 6 ms.

### 35.9 Security, trade-offs, steps

**Security.** SQL is built from names and fragments here, so A2 and A3 get a review before joining. Names, fragments and
plan text are never logged; `SqlText` and the plan have a `Debug` without text. The Core holds the plan: a UI that is
wrong can only apply what the Core wrote. The confirmation prevents accidents and is not a permission (16.3).

**Trade-offs.**

- MySQL in one statement undoes everything, but the server often names no line, and an instant change beside a slow one
  becomes slow. Two Applies avoid that.
- The preview has our `BEGIN` and `SET LOCAL`. They are noise in a migration file, and they are what runs.
- The five rules refuse some valid SQL, such as a comment in a default. An editor tab is next door.
- A table that changes while it is open costs a reload. Comparing only the touched lines would be smarter and wrong in
  cases nobody would notice.
- About thirty types in the contract. All are plain data.

Part 19 said that the structure has no editing. Its lists, loading and DDL stay as they are; only that sentence ends.

| Step | Content | Needs | Shares files with |
|---|---|---|---|
| A1 | Contract, two limits, FakeCore with its scripts | | everyone: short and alone |
| A2 | `structure/` pure: fragments, draft, plans of the three dialects | A1 | nobody |
| A3 | `read_structure`, `apply_structure`, dispatcher, cancel; PostgreSQL | A2 | A4 (dispatcher) |
| A4 | The same for MySQL and SQLite | A3 | nobody |
| A5 | UI: staging, undo, editing Columns (pure state first), SQL pane | A1 | A6 |
| A6 | UI: indexes and keys with their dialogs; failures; closing | A5 | |
| A7 | UI: empty, drop, new table, tree menu | A6 | explorer menu |
| A8 | Contract test, pooler, speed, run by hand on the dev databases, both themes | all | |

After A1, Core (A2 to A4) and UI (A5 to A7) go in parallel. If 0.5 must be shorter, new table in A7 is what can go.

### 35.10 What was checked, and how

**On servers**, in containers of our own, 2027-01-01: PostgreSQL 14.25, 17.12 and 18.7; MySQL 8.0.46, 8.4.10 and
9.7.4; the SQLite 3.54.1 that `libsqlite3-sys` 0.39.1 bundles, compiled alone.

- Rewrites by `relfilenode`, locks by `pg_locks`, MySQL by asking for each `ALGORITHM` in turn on a filled table. 17
  was used for partitions, indexes of a dropped column, name length and casts, not for the table of 35.4.
- One failing change among five in MySQL; waiting readers; both lock timeouts; cancel in a rewrite; a client killed in
  the middle (PostgreSQL undid it, MySQL finished it 20 s later at the latest).
- `CREATE INDEX CONCURRENTLY` in a transaction (refused), prepared (works), on a partitioned table (refused), with
  duplicates and with a lock timeout (an invalid index stays both times).
- Views: PostgreSQL follows a rename and refuses a drop or type change. MySQL accepts a drop and a rename, and the view breaks.
  SQLite follows a rename and refuses a drop.
- Each row of SQLite in 35.1, and that a rollback brings all of it back.

**In documentation:** PostgreSQL 18 `ALTER TABLE` (dropped indexes, rewrites, locks) and SQLite's `ALTER TABLE` page
(the forms above, the 12 steps). MySQL's manual refused automated reading, so what is said of MySQL is from the
servers.

**Not checked:** a MySQL view after its table is renamed; the same through sqlx (MySQL was asked with `PREPARE`, not the binary protocol); MariaDB; poolers;
partitioned MySQL tables; MySQL replicas, which a long copy delays; SQLite with a large file; the speed of the pane.

---

## Part 8 — Constitution and philosophy alignment

This section exists so every philosophy in the Constitution is traceable to the
decisions, and so the places where a decision knowingly trades against a
philosophy are named out loud rather than hidden.

### Each philosophy, and where it is served

- **Performance First / Performance.** 1.1 (UI never blocks on I/O), 1.2
  (streaming decode), 2.2 (stateless work on the pool, sessions free after
  fetch), 2.3 (pages served from RAM, windowed grid), 2.4 (keyset + continuous
  scroll), 2.5 (compact columns-once payload), 3.2 (true server-side
  cancellation), 3.3 (streaming export), 4.1 (lazy metadata), 6.1 and 6.3
  (GPU-native editor and virtualized grid), Part 10 (measured, not assumed).
- **Simplicity First / Simplicity.** 1.2 (one DB crate, not two native drivers),
  2.3 (one bounded buffer), 2.6 (editing scoped to browse mode), MVP scope held.
  Tension named below.
- **UX First / User Experience.** 2.2 and 9.1 (session state behaves as users
  expect), 2.4 (continuous scroll), 2.6 (SQL preview and a visible read-only
  indicator), 3.1 (command returns a job id immediately), 4.2 (no stale schema
  after the user's own DDL). Editor-shortcut gap named below.
- **Hidden Power.** The all-columns edit (2.6) is power kept behind an explicit
  opt-in rather than on the surface. The command palette (a Constitution item)
  is the main vehicle here and remains a UI-design task, not yet a locked
  decision. Later: the step-by-step debug mode (9.5), smart multi-cursor
  (9.4.1) and explain visualization (9.7).
- **No Magic / explicit over implicit.** 2.5 (faithful values, `Unknown`
  fallback, never silent corruption), 2.6 (previewable SQL, explicit opt-in, no
  silent multi-row writes), 0.2 (explicit command/event boundary even in-process),
  3.2 ("cancelled" is recorded by the Core, never inferred; a session reset is
  shown, an aborted transaction is reported rather than silently rolled back),
  9.5 and 9.7 (generated SQL shown before it runs, writes only by explicit
  confirmation), 9.6 (formatting only on command, never on save or run).
  Tensions named below.
- **Maintainability.** 1.3 (workspace physically enforces independence), 2.1
  (driver trait, no giant match), 2.7 (each SQL need on the layer that fits it),
  3.4 (typed error categories), Part 7 (Core testable without UI), 0.1 and 0.2
  (containment and clean seam).
- **Engineering quality and longevity over development speed.** The whole document
  favors the durable choice over the fast one, including the Part 10 gate and the
  2026-11 re-verification. Central tension named below.
- **Low resource use.** GPU-native UI with no webview baseline, bounded buffers
  (2.3), lazy metadata (4.1), sessions released on idle (2.2). Improved versus
  the earlier webview plan.
- **Technological independence (Core is the asset, UI is replaceable).** 0.1, 0.2,
  0.5, 1.3. This is the spine that makes the GPUI bet affordable.
- **Avoid global mutable state; prefer composition and DI.** 6.2 (GPUI entities
  are owned, not ambient globals), 2.1 (traits over singletons), 1.3 (crate
  boundaries that inject rather than reach).

### Conscious tensions (named on purpose)

- **GPUI maturity vs longevity.** The biggest one. A pre-1.0 UI stack whose
  gpui-component layer depends on a snapshot (`gpui-pre`) maintained by one or two
  people at one company is in tension with "longevity". Resolved, not ignored, by
  0.1 (blast radius limited to `ui`, exact pins, scheduled upgrades, ordered
  escape hatches), 0.5 (Core untouched) and Part 10 (validated early). The
  accepted worst case is a UI rewrite, not a project rewrite.
- **Automatic DDL invalidation vs No Magic.** 4.2 trades a strict reading of "No
  Magic" for correctness. Acceptable because it reacts only to the user's own
  action and evicts a cache rather than silently mutating visible state.
- **Dedicated sessions vs Low resource use.** 2.2 holds one physical connection
  per open tab to keep session state correct. Bounded by idle release and made
  visible in the UI.
- **sqlx convenience vs sqlx cancel-safety.** 1.2 and 3.2 accept sqlx's gaps
  (no cancel token, dropped futures that stall instead of cancel, a pool that
  does not enforce hygiene) and neutralize them by policy: explicit cancel,
  drain, health check, sessions outside the pool, cancelled pool connections
  closed. The cost is a policy we must test ourselves; `tokio-postgres` stays
  the prepared escape hatch.
- **Formatting styles vs Simplicity.** 9.6 adds configuration, which Simplicity
  First warns against. Bounded by a small rule set, presets, and one portable
  file instead of a settings sprawl; the payoff is less configuration across a
  team, not more.
- **Smart multi-cursor on by default vs No Magic.** 9.4.1 places a new cursor
  by structure, not straight down. Bounded by one simple, documented rule, a
  plain fallback, and a setting that turns it off.
- **Session preservation vs simplicity of recovery.** 3.2 keeps a session
  after a clean cancel instead of always reconnecting, to preserve the user's
  temp tables and settings. Closing is reserved for unknown protocol state.
- **This document's depth vs Simplicity First.** The planning is detailed; the
  product is not. This is write-once reference material, not runtime complexity,
  so it does not violate the pillar. Worth rereading rarely, not constantly.
- **Grid render cost vs Performance.** 6.3 keeps gpui-component's Table even
  though it uses 8-11 ms of CPU per frame and drops to 30 fps under CPU
  contention. Bounded by an explicit budget and a named trigger for a custom
  grid element, instead of building one up front.
- **Editor below Monaco vs UX First.** 0.4 and 6.1 accept a weaker editor (rich
  find-and-replace, minimap, folding, snippets, VS Code keymap absent) as the
  price of the GPUI bet. Contained to `ui`. The VS Code-like keymap is rebuilt
  in-house (9.4), partly waiting on upstream API.
- **Dependency count vs "fewer dependencies".** GPUI, gpui-component, sqlx,
  sqlparser, the keyring stores, etcetera and the later russh each carry weight.
  Each is justified at its decision; the GPUI stack specifically is the cost of
  the UI bet, accepted knowingly.
