# Handoff

Updated 2026-12-27. Read `docs/PROJECT.md` first (Part A constitution, Part B decisions). This file must never reach `master`.

## Where the code stands

- `master` is at `ed47c31`, released as the preview `v0.1.0` (2026-12-26).
- `feat/version-0.2` (`ec7e2bd`) is feature complete, version 0.2.0, green on Linux and Windows. The installers handed to the product owner (`dbased-wt/installers-0.2.0/`, from `2dee2c3`) lack two later fixes: MySQL text with a `_bin` collation shown as bytes, and the history main button.
- `feat/version-0.3` holds 0.2 plus verified servers and SSH tunnels (Part 28, K1 to K7), query parameters on MySQL and SQLite (Part 29, Q1 to Q7), and the design and finder of several cursors (Part 30, M1). `3d37965` is green on Linux and Windows.
- `feat/ssh-proof` (worktree `ssh-proof`, `30b6172`): 0.3 plus the proof with a real SSH server (K8) and its fixes, not merged yet. The last commit is work in progress (status bar sentences start with a capital): it compiles, tests not run. Clippy, all suites and `cargo tree` still have to run on the whole.
  - Not started: the wait after a cancel (setting in Limits > Connections for the wait inside a transaction, default 60 s, 5 s outside; carried in `SessionLimits`; a "give up" command and a delayed strip with its own button), and Q8 (parameters in the real app).
  - To judge: a login error that is not about the password (28000) now asks for it once; cancelling that question leaves no error on the tab; some Core sentences are still English.
  - Scripts used by the proofs are kept in `dbased-wt/saved-scratch/`.
- `feat/gpui-component-1.1` (worktree `gpui-update`): the interface library update (U1). Code done, 2,047 tests pass. Missing from its gate: screens compared (`u1/shots-before` in the scratchpad may be gone), `scripts/perf.sh`, binary size, Windows, core integration tests. Do not merge before that (Part 30).
- `sqlx-postgres` comes patched from the repository `sqlx-postgres-dbased`, pinned by `rev`: update it whenever sqlx is upgraded.

## Next steps

1. Finish `feat/ssh-proof`, review it, merge it into 0.3 and run every suite.
2. Finish U1 and judge its gate. Enter must never run a dangerous button. If it passes: M2 and M3 (the several cursors commands). If not, they move to 0.4.
3. Parameters on Postgres, once OPEN-58 is answered.
4. **Fix in 0.2 before release (also in 0.1):** with the focus on Cancel, Enter still confirms deleting a connection, saves a folder, exports, or submits the password prompt. Found and fixed in U1 (`9d9f413`, `modal.rs` and `tests/dialog_enter`) for the new library; it needs its own fix on 0.9.1.
5. Close 0.2: measure the grid on an idle machine (`scripts/perf.sh`; under 6 ms per frame, p95; record in Part 21), build new installers, write release notes, remove `HANDOFF.md`. One pull request for the whole version. Opening it, merging, tagging and publishing are the product owner's decisions.
6. Release notes of 0.3: 0.1 ignores a saved tunnel, and 0.2 keeps no history once 0.3 has opened the file.
7. Visual explain is proposed for 0.4.

## Product decisions worth remembering

- Transactions are off by default: DBased never opens one by itself (Part 27).
- Every number a user may want to change gets a setting (Part 24).
- One pull request for each tested version, no stacks.
- 165 frames per second in the release build is a priority.

## Open questions (product owner)

- OPEN-50 to OPEN-55 (Part 28), each with a recommendation that is being followed.
- **Waiting for an answer:** history kept for 90 days by default instead of 365, already in 0.2; OPEN-58, about ten lines pushed to the public `sqlx-postgres-dbased`; whether to draft, for review, a report to the interface library's authors (OPEN-63: dead keys leave one cursor, folding makes typing slow).
- OPEN-56, 57, 59 and 60 (Part 29) and OPEN-61, 62 and 64 (Part 30): their recommendations are being followed.
- Asking the sqlx authors for an option to leave DateStyle and TimeZone alone, which would end the patched copy.

## Known issues

- A cancel the server takes over 5 seconds to answer closes the session (being made a setting).
- `two_instances_take_two_directories...` (core) and `cancelling_inside_a_transaction...` (Postgres) each failed once on a loaded machine and never alone. Cause not proven.
- Verified MySQL through SSH on Windows works only when the database host is `127.0.0.1`.
- `cargo audit` ignores RUSTSEC-2026-0724 (`.cargo/audit.toml`): no fix exists for zbus 5.
- A Windows window with a real person in front of it was never checked by us; the CI covers build, tests, installer and a smoke test.
- Exported `.xlsx` files were read back by a library, never opened in Excel.
- macOS, Wayland, KWallet and CJK input methods are untested.
- Building in several worktrees at once makes timing tests unreliable; measure alone.

## Environment

- `target/` can pass 15 GB in each worktree. Delete that of finished ones.
- Dev databases: `docker compose up -d` (`dev/README.md`). Integration tests use testcontainers and never touch them.
- Commits are single-line Conventional Commits, no body, no trailers.
