# Handoff

Working notes. This file never reaches `master`.

## State (2026-12-30)

- `v0.1.0` and `v0.2.0` are published as previews. `master` is 0.2.0.
- 0.3 is developed on `feat/version-0.3` (CI through the branch `ci/version-0.3`). No PR until the owner asks.
- In it already: SSH tunnels and TLS (Part 28), parameters (Part 29), the text finder, gpui-component 1.1.0,
  session safety and reconnect (Part 31), editor fixes (9.2).

## Next

Part 32 is the plan of what is left, from the owner's notes after using 0.2 at work. Steps are in 32.8.

All steps of 32.8 and several cursors (Part 30) are joined. Still open for 0.3:

| Work | Branch | State |
|---|---|---|
| Offer connecting without encryption when a server refuses it | `feat/connect-without-encryption` | joined |
| Design of 0.4 (Part 33) | `docs/version-0.4` | done, questions OPEN-65 to OPEN-74 for the owner |
| River style of the formatter, for 0.4 | `feat/river-style` | formatter done, not for 0.3 |

The owner likes the mock-up but wants restraint: soft colors by default. They judge real screenshots of Soft and Vivid.

## Before 0.3 is released

- Measure the grid and the editor on an idle machine (`scripts/perf.sh`) with gpui-component 1.1.0; record in Part 21.
- Try the Enter rule and the new notices of Part 31 in a real window; screenshots in the light theme and in English.
- Release notes: 0.1 ignores a saved tunnel; 0.2 keeps no history once 0.3 has opened the file; the scrollbars,
  the shorter pause (30 s) and the closed idle connections (5 min) are new defaults.
- Explorer scroll with 10,000 tables takes 7.2 ms a frame, over the 6 ms budget.
- Exporting a tab that changed `role` or `search_path` through a pooler that shares connections still sets it there (Part 31). Accepted: the tab's own SET already does.

## Open

- The patched `sqlx-postgres` needs a permanent end (29.7). Nothing is posted to sqlx before the owner says so.
- MySQL keeps the transaction of a cut network until its own timeout (Part 31).
- Which other databases come after the MVP three.
