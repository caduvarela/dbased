# Handoff

Updated 2026-12-05. Read `docs/PROJECT.md` first (Part A constitution, Part B decisions; Parts 10 and 11 are the freshest). This file must never reach `master`.

## Where the code stands

Stacked PRs open on GitHub (HANDOFF-free copies of old history): #1 scaffold + docs, #2 Postgres driver, #3 `dbased-sql`.

`feat/app-wiring` is the integration branch and holds everything up to SQLite 12.13 steps 1-4, the CSV export (Core and UI), MySQL, routines, command palette and the row-editing design (Part 13). Result caps and gone consumers no longer cancel statements that may write (3.2.4). Verified clean at `8b5167d`: fmt, clippy, 465 workspace tests, 310 integration tests twice.

## Next steps
1. SQLite 12.13 steps 5 (wiring, export) and 6 (UI), including the explicit "create database file" action (OPEN-11).
2. Row editing per Part 13, seven steps, starting with contract and FakeCore.
3. MySQL `CALL` returning rows sets `extra_statements_discarded` (false splitter error; export of a `CALL` fails).
4. Unify the UI read-only heuristic with `dbased_sql::is_clearly_read_only` (they differ on `EXECUTE`).
5. Global search, layout and theme persistence.
6. Manual end-to-end run by a human; nothing has been checked on screen.
7. Next round of PRs (only when asked). PR branches must exclude `HANDOFF.md`.

## Open questions (user)
- OPEN-10..13 (SQLite) and OPEN-14..16 (row editing): unanswered; proceeding on the doc's recommendations as provisional.
- Confirm default shortcuts recorded in 9.4.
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
