# Handoff

Updated 2026-12-25. Read `docs/PROJECT.md` first (Part A constitution, Part B decisions; Parts 13 to 15 are the freshest). This file must never reach `master`.

## Where the code stands

`feat/app-wiring` is the integration branch and holds everything finished. GitHub has a stack of PRs, to be merged from the bottom up; the last one (#26) deletes this file.

Done since 2026-12-06: Ayu redesign with toolbars and theme switch, screenshot harness (`scripts/ui-shots.sh`), open transaction guard, code cleanups, blank lines as statement separators, object names for the global search (Part 14, contract and Core), row editing data-safety fixes and whole-row DELETE match (Part 13), editor word motion and statement selection, tooltips. Verified: fmt, clippy, 789 workspace tests and 459 `dbased-core` tests with integration.

Also in since then: smooth scrolling, line commands, data-loss guards, autocomplete Core, Linux/Windows CI, GPL-3.0, menu bar, settings, English and Brazilian Portuguese.

UX follow-ups from the screenshot review:
- Connection menu: connect, disconnect, edit act on the active tab's connection when nothing is selected in the explorer, instead of being disabled.
- Edit menu: undo, redo, cut, copy, paste and select all are missing.
- Portuguese: "comando" reads better than "instrução"; the TLS modes need a plain explanation; drop "Alternar tema" from the menu (three theme entries are enough) and the repeated "Idioma" heading in the settings.
- Core rewrites `config.toml` and drops the user's comments; it should edit it in place like the UI does, through one writer.

## Work in progress (2026-12-25, late)

No agents are running. The performance work (`scripts/perf.sh`, cached explorer, plain grid cells, fat LTO, caret stops blinking after 10 s) is merged at 8e2ea5d; numbers in PROJECT.md, "Measured". p95 stays slightly over 6 ms when scrolling: a custom-painted grid and a lazy tree are proposed for 0.2 (owner to decide).
The owner is away (2026-12-26) and asked to continue without them on what is already decided. Decisions waiting for them: icon variant, minimum Linux versions, opening the 0.1 pull request. The table details design for 0.2 is merged (Part 19).
The app icon, Windows installer, `.deb`, portable archives and draft-release workflow are merged (7.3); CI run 51887919696 passed every job. Open: the window stays black on Ubuntu 22.04 and Debian 12 with their stock software Vulkan (real GPUs there unknown), and the draft-release step has never run.
The menu follow-ups and our own title bar are merged at 0679216 (914 workspace and 477 integration tests passed). Real MATE and Windows behaviour of the bar still needs a person; with X11 compositing off it may show a dark 20 px margin.
Search (Part 14) and autocomplete (Part 15) are merged at 93cad91 (998 workspace and 477 integration tests passed). Open: rerun the ignored timing tests (`search_stays`, `suggestions_stay`) on a quiet machine.
The fixes from the core review are merged at 06055ef (1,010 workspace and 510 integration tests passed). `sqlx-postgres` comes from the repository `sqlx-postgres-dbased`: update it when sqlx is upgraded (its README). Known limits: SQLite browses are not stopped on close; an export cannot see that a MySQL tab uses a temporary table.
All 0.1 features are merged at 46395de: environments, write confirmation, folders and the saved session (1,152 workspace and 566 integration tests passed on Linux).
The final code review found one serious defect (typing after leaving an open cell went into the cell); it and the smaller findings are fixed at f1a80c2 (1,156 workspace and 566 integration tests passed). Left for later: a tab closed before its connection is renamed reopens unbound; on Windows, starting a cell edit with a dead key or AltGr character needs a check.
The visual review of all 61 screens is done (two theme colors fixed) and the merged release build was measured: no slower than before the merge.
Release candidate: 98d38e5 (1,159 workspace and 566 integration tests passed). CI run 51938139238 passed all 11 jobs; its `dbased-release-files` is the candidate. The pull request is prepared locally in `../pr-0.1` (branch `pr/version-0.1`, not pushed). Now waiting for the owner's tests and approval. Then, in order: README says "no releases yet" until the release; the 0.1 pull request (ask the user first).

## Next steps
#36 is merged (2026-12-25). The next pull request is version 0.1, for Linux and Windows (product owner, 2026-12-25). It holds steps 0 to 3, the menu/settings/languages branch and the installers; step 4 (table details and DDL) goes to 0.2.
0. Performance is a priority (product owner, 2026-12-25): the release build must scroll the grid at 165 fps (under 6 ms per frame, p95) and feel very light. Measure on a quiet machine: frame time, cold start, memory, CPU when idle; then fix what the numbers show and keep a repeatable benchmark. Last noisy figure: 8.5 ms with 40 columns.
1. The UX follow-ups above.
2. Search box (Part 14, U1 to U3) and autocomplete popup (Part 15, A5 to A7).
3. Keep open tabs, editor text and layout across runs.
   Also connection environments (development, staging, production, custom; name and color shown on the connection, its tabs and the status bar) and folders for connections in the explorer (product owner, 2026-12-25; design first). Production asks before running a statement that may write, on by default, with a switch per connection (decided).
4. Read-only table details: columns, indexes, keys, triggers and DDL (design first).
5. Warn when a MySQL `CALL` returns more result sets than shown; final code and visual review.
6. Windows, macOS and Wayland builds and tests; installers.

## Open questions (user)
- Formatting preset names and contents (9.6). Keep sqlx `mysql-rsa` off (recommended).

## Known issues / follow-ups
- Shared `CARGO_TARGET_DIR` across concurrently building worktrees can mix artifacts (spurious unresolved imports); re-verify merges with no other builds running.
- A panicking export drops its dedicated session without `close()`.
- `Execute` for a PasswordRequired connection is only tested at logic level in the UI (FakeCore never returns it).
- macOS, Windows and KWallet keyring paths were never compiled or tested.
- Pending manual checks (Part 10): CJK composition with a real input method, Wayland, lower-end hardware, cold startup, clean 60 fps grid run recorded, editor RSS growth.

## Environment notes
- Rust toolchain pinned in `rust-toolchain.toml`; `source ~/.cargo/env` if cargo is not in PATH. Linux build needs the apt `-dev` packages listed in `AGENTS.md`.
- `target/` can reach 15+ GB. Dev profile now uses `debug = "line-tables-only"` and no debug info for dependencies. `cargo-sweep` is installed locally (`cargo sweep --stamp`, rebuild, `cargo sweep --file`). Parallel worktrees should share one `CARGO_TARGET_DIR`; if cargo reports a stale "unresolved import", touch the crate's `lib.rs`.
- Dev databases: `docker compose up -d` (Postgres 17 on 54320, MySQL 8.4 on 33060, credentials `dbased`/`dbased`). Integration tests use testcontainers behind the `integration` feature and never touch these.
- Agent workflow used so far: Sonnet subagents implement in git worktrees under `../dbased-wt/<name>`; Opus agents design and review. Commits are single-line Conventional Commits, no body, no trailers. Never push or open PRs unprompted.
