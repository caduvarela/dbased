# Handoff

Working notes. This file never reaches `master`.

## State (2027-01-01)

- `v0.1.0` and `v0.2.0` are published as previews. `master` is 0.2.0.
- 0.3 is finished on `feat/version-0.3` (`d587a99`). The owner is testing its installers. No PR, merge, tag or release
  before they say so.
- 0.4 (Part 33) is developed on `feat/version-0.4` (CI through the branch `ci/version-0.4`). Same rule.

## 0.4

| Step | State |
|---|---|
| River style, contract (F0), updates (U1, U2), foreign keys (K1 to K3), tree groups (T1, T2), share connections (C1, C2), background list (B1), splits that come back (S1), focus ring (O1) | joined |

Every suite and CI passed on `43ab5ec`.

## 0.5

Design first, on `design/query-plan` and `design/alter-table` (from `feat/version-0.4`). No code before the design is reviewed.

## Waiting for the owner

- Decided 2027-01-01: every version is signed with a key only the owner holds. They still have to create the two
  minisign pairs; then both public keys go into `PUBLIC_KEYS` (`crates/core/src/update/verify.rs`). Until then DBased
  announces a version and opens its page, but installs nothing.
- Their test of 0.3 and 0.4. The test installers of 0.4.0 are the ones of `43ab5ec`.

## Before 0.4 is released

- The update on Windows is proven only by the CI test of the installer. Nothing of 0.4 was tried by hand on Windows.
- The `tar.gz` update starts DBased again: not covered by a test.
- Explorer scroll with 10,000 rows takes 5.9 ms a frame (p95 6.9); the budget is 6 ms.
- The tree groups were drawn over the fake only; their queries ran on PostgreSQL 17 and MySQL 8.4.

## Traps

- Code called from `fill_workspace` (`crates/ui/src/lib.rs`) runs before the window has its `Root`: asking it about
  dialogs closes the app. `tests::session::start_with` imitates that moment; also open the real binary before a release.
- A test that opens a window with `add_window_view` must call `release_app_at_end`, or its memory is never freed.

## Open

- The patched `sqlx-postgres` needs a permanent end (29.7). Nothing is posted to sqlx before the owner says so.
- Exporting a tab that changed `role` or `search_path` through a pooler that shares connections still sets it there
  (Part 31). Accepted.
- MySQL keeps the transaction of a cut network until its own timeout (Part 31).
- 0.5, in the owner's order: the visual execution plan, then altering tables from the screen.
