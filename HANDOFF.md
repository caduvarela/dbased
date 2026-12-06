# Handoff

Updated 2026-12-05. Read `docs/PROJECT.md` first (Part A constitution, Part B decisions; Parts 10 and 11 are the freshest). This file must never reach `master`.

## Where the code stands

Stacked PRs open on GitHub (HANDOFF-free copies of old history): #1 scaffold + docs, #2 Postgres driver, #3 `dbased-sql`.

`feat/app-wiring` is the integration branch and holds everything: SQLite as a target (12.13 steps 1-6, manual run pending), MySQL, Postgres, CSV export (Core and UI), routines, command palette, row-editing design (Part 13) and its step 1 (contract and FakeCore), metadata requests waiting while a connection opens. Verified clean at `d4c5e07`: fmt, clippy, 512 workspace tests, 328 integration tests twice.

## Next steps
1. Manual end-to-end run by a human (nothing has been checked on screen), including SQLite on a real file.
2. Row editing, Part 13 step 2 onward (the real Core still answers browse and edit commands as not implemented). Settle before step 3: an `Update` with no cells or a repeated column is currently accepted.
3. The `Connect` sent by expanding an explorer node is not tracked by `ConnectionFlow`: `PasswordRequired` only shows a notice, no password prompt.
4. Unify the UI read-only heuristic with `dbased_sql::is_clearly_read_only`.
5. Warn when a MySQL `CALL` returns more result sets than shown.
6. Global search, layout and theme persistence.
7. Next round of PRs (only when asked). PR branches must exclude `HANDOFF.md`.

## Open questions (user)
- OPEN-11..16 approved as recommended (2026-12). OPEN-10 (`:memory:`) still under discussion.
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
