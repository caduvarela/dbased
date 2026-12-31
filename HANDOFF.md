# Handoff

Working notes. This file never reaches `master`.

## State (2026-12-30)

- `v0.1.0` and `v0.2.0` are published as previews. `master` is 0.2.0.
- 0.3 is developed on `feat/version-0.3` (CI through the branch `ci/version-0.3`). No PR until the owner asks.
- In it already: SSH tunnels and TLS (Part 28), parameters (Part 29), the text finder, gpui-component 1.1.0,
  session safety and reconnect (Part 31), editor fixes (9.2).

## Next

Part 32 is the plan of what is left, from the owner's notes after using 0.2 at work. Steps are in 32.8.

| Step | Branch | State |
|---|---|---|
| V1 look and density | `feat/look-and-density` | in progress |
| V6 keys and saving | `feat/keys-and-saving` | in progress |
| V2 environments, V3 tree, V4 grid, V5 menus and texts | | after V1 |
| Several cursors, Ctrl+D (Part 30) | | after V6 |

The owner likes the mock-up but wants restraint: soft colors by default. They judge real screenshots of Soft and Vivid.

## Before 0.3 is released

- Measure the grid and the editor on an idle machine (`scripts/perf.sh`) with gpui-component 1.1.0; record in Part 21.
- Try the Enter rule and the new notices of Part 31 in a real window; screenshots in the light theme and in English.
- Release notes: 0.1 ignores a saved tunnel; 0.2 keeps no history once 0.3 has opened the file; the scrollbars,
  the shorter pause (30 s) and the closed idle connections (5 min) are new defaults.
- Set the version to 0.3.0.

## Open

- The patched `sqlx-postgres` needs a permanent end (29.7). Nothing is posted to sqlx before the owner says so.
- MySQL keeps the transaction of a cut network until its own timeout (Part 31).
- Which other databases come after the MVP three.
