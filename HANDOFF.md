# Handoff

Updated 2026-12-05. Read `docs/PROJECT.md` first (Part A constitution, Part B decisions; Parts 10 and 11 are the freshest). This file must never reach `master`.

## Where the code stands

Stacked PRs open on GitHub (HANDOFF-free copies of old history): #1 scaffold + docs, #2 Postgres driver, #3 `dbased-sql`.

`feat/app-wiring` is the integration branch and holds everything: Core service (execution, review fixes), keychain store, FakeCore, UI shell, connection dialogs, command palette and keymap, editor error underline, CSV export (Core only), MySQL driver (wired), Postgres and MySQL routines, SQLite scope and design (Part 12), SQLite scanner dialect (12.13 step 1). Verified clean at `7afafad`: fmt, clippy, 364 workspace tests, 230 integration tests twice.

## Next steps
1. SQLite per 12.13: step 2 (contract, store, connector), then 3 (driver), 4 (cancel, transactions, locking), 5 (wiring, export), 6 (UI).
2. UI action for CSV export.
3. Simple row editing (2.6): design, then Core and UI.
4. Global search, layout persistence, theme persistence.
5. Manual end-to-end run (`docker compose up -d`, `cargo run -p dbased-app`): connect, run, cancel, quit. Not yet done by a human; palette and error underline never seen on screen.
6. Next round of PRs (only when asked). PR branches must exclude `HANDOFF.md`.

## Open questions (user)
- OPEN-10..13 (SQLite, Part 12): unanswered; proceeding on the recommendations as provisional (no `:memory:`; create files only via an explicit button; foreign keys on; `rowid` as row key).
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
