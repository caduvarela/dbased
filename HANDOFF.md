# Handoff

Updated 2026-12-27. Read `docs/PROJECT.md` first (Part A constitution, Part B decisions). This file must never reach `master`.

## Where the code stands

- `master` is at `ed47c31`, released as the preview `v0.1.0` (2026-12-26).
- `feat/version-0.2` (`bbda4d9`) is feature complete, version 0.2.0, green on Linux and Windows. It now has the Enter fix in every dialog (Part 16.4), history kept for 90 days by default, and a new icon that the product owner still wants redrawn. The installers in `dbased-wt/installers-0.2.0/` (from `2dee2c3`) are older than all of that: build new ones.
- `feat/version-0.3` (`0cc6d86`) holds 0.2 plus verified servers and SSH tunnels (Part 28, complete, proven with a real OpenSSH server on Linux), query parameters on the three databases (Part 29, complete), and the design and finder of several cursors (Part 30, M1). 1,471 tests of the interface, contract and scanner and 1,003 of the Core pass, none fail.
- `feat/gpui-component-1.1` (worktree `gpui-update`): the interface library update (U1). Code done, 2,047 tests pass. Missing from its gate: screens compared (`u1/shots-before` in the scratchpad may be gone), `scripts/perf.sh`, binary size, Windows, core integration tests. Do not merge before that (Part 30).
- `sqlx-postgres` comes patched from the repository `sqlx-postgres-dbased` (branch `feat/text-parameters`), pinned by `rev`. `./import.sh <version>` there imports a release and applies the patches by itself.

## Next steps

1. The icon: eight versions are waiting for a choice (sources in `dbased-wt/saved-scratch/icons/`, `f-1.svg` to `f-8.svg`). Then redraw `assets/icon/`, small sizes included, and run `scripts/release/render-icons.py`.
2. Close 0.2: measure the grid on an idle machine (`scripts/perf.sh`; under 6 ms per frame, p95; record in Part 21), build new installers, write release notes, remove `HANDOFF.md`. One pull request for the whole version. Opening it, merging, tagging and publishing are the product owner's decisions.
3. Judge the gate of U1. If it passes: join 0.3, adopt the Enter rule of Part 16.4 (a fresh question cancels), then M2 and M3 (the several cursors commands). If not, they move to 0.4.
4. Release notes of 0.3: 0.1 ignores a saved tunnel, and 0.2 keeps no history once 0.3 has opened the file.
5. Visual explain is proposed for 0.4.

## Product decisions worth remembering

- Transactions are off by default: DBased never opens one by itself (Part 27).
- Every number a user may want to change gets a setting (Part 24).
- One pull request for each tested version, no stacks.
- 165 frames per second in the release build is a priority.

## Open questions (product owner)

- OPEN-50 to OPEN-55 (Part 28), each with a recommendation that is being followed.
- **The icon** (see Next steps).
- Offering the two sqlx changes to its authors, the recommended end of the patched copy (Part 29.7). The product owner dislikes keeping the copy and wants a permanent end later; nothing is posted before they say so.
- The report to the interface library's authors (OPEN-63): not now, maybe much later.
- OPEN-56, 57, 59 and 60 (Part 29) and OPEN-61, 62 and 64 (Part 30): their recommendations are being followed.

## Known issues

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
