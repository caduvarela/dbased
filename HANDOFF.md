# Handoff

Updated 2026-12-27. Read `docs/PROJECT.md` first (Part A constitution, Part B decisions). This file must never reach `master`.

## Where the code stands

- `master` is at `ed47c31`, released as the preview `v0.1.0` (2026-12-26).
- `feat/version-0.2` is the next version. It holds everything 0.2 plans (Parts 19 to 27), except PostgreSQL 18, which is on `feat/postgres-18`. `ci/version-0.2` is the same commit, pushed only to run the CI.
- `feat/version-0.3` starts from it with the design of verified servers and SSH tunnels (Part 28). `feat/tls-verify` (K1, K2) and `feat/ssh-core` (K3, K4) are being built from it.
- `sqlx-postgres` comes patched from the repository `sqlx-postgres-dbased`, pinned by `rev`: update it whenever sqlx is upgraded.

## Next steps

1. Merge PostgreSQL 18 into 0.2 and run every suite on the result.
2. Measure the grid on an idle machine (`scripts/perf.sh`): selection, loading more, value panel open or closed. The goal is under 6 ms per frame, p95. Record the figures in Part 21.
3. Look at every screen in both languages (`scripts/ui-shots.sh`), and at the toolbar in a very narrow window, where it takes three rows.
4. Before the release: version number, release notes, `HANDOFF.md` removed. One pull request for the whole version. Opening it, merging, tagging and publishing are the product owner's decisions.
5. 0.3: the rest of Part 28 (K5 to K8), then query parameters, several cursors (Ctrl+D) and a visual explain.

## Product decisions worth remembering

- Transactions are off by default: DBased never opens one by itself (Part 27).
- Every number a user may want to change gets a setting (Part 24).
- One pull request for each tested version, no stacks.
- 165 frames per second in the release build is a priority.

## Open questions (product owner)

- OPEN-50 to OPEN-55 (Part 28), each with a recommendation that is being followed.
- OPEN-56 to OPEN-60 (Part 29, query parameters: designed, not built). OPEN-58 needs a push to `sqlx-postgres-dbased`.
- Asking the sqlx authors for an option to leave DateStyle and TimeZone alone, which would end the patched copy.

## Known issues

- A Windows window with a real person in front of it was never checked by us; the CI covers build, tests, installer and a smoke test.
- Exported `.xlsx` files were read back by a library, never opened in Excel.
- macOS, Wayland, KWallet and CJK input methods are untested.
- Building in several worktrees at once makes timing tests unreliable; measure alone.

## Environment

- `target/` can pass 15 GB in each worktree. Delete that of finished ones.
- Dev databases: `docker compose up -d` (`dev/README.md`). Integration tests use testcontainers and never touch them.
- Commits are single-line Conventional Commits, no body, no trailers.
