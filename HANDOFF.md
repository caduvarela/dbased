# Handoff

Updated 2026-12-06. Read `docs/PROJECT.md` first (Part A constitution, Part B decisions; Parts 10 and 11 are the freshest). This file must never reach `master`.

## Where the code stands

Stacked PRs open on GitHub (HANDOFF-free copies of old history): #1 scaffold + docs, #2 Postgres driver, #3 `dbased-sql`.

`feat/app-wiring` is the integration branch and holds everything: SQLite, MySQL, Postgres, CSV export, routines, palette, automatic explorer refresh after DDL (4.2), grid column autofit, explicit unencrypted retry plus dev TLS (5.3), row editing Part 13 steps 1-6 (Core browse/preview/apply for all three drivers, read-only browse UI, editing UI). Verified clean at `7217589`: fmt, clippy, 683 workspace tests (integration: 409 at `4b7bec4`). Nothing after `484caed` is pushed.

## Next steps
1. Manual end-to-end run by a human (nothing has been checked on screen): connect, run, cancel, palette, error underline, SQLite on a real file, explorer auto refresh, autofit double-click, browse and edit a table, unencrypted retry.
2. Row editing step 7 (SQLite specifics) mostly landed with steps 4 and 6; review what remains in Part 13.
3. Edit UI follow-ups: booleans edit as true/false text (MySQL TINYINT(1) may want 1/0); dock close button hidden while changes are staged; row-level (not cell-level) error marks.
4. Unify the UI read-only heuristic with `dbased_sql::is_clearly_read_only`.
5. Warn when a MySQL `CALL` returns more result sets than shown.
6. Global search, layout and theme persistence.
7. Next round of PRs (only when asked). PR branches must exclude `HANDOFF.md`.

## Open questions (user)
- OPEN-11..16 approved as recommended (2026-12). OPEN-10 (`:memory:`) decided: out of the MVP.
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
