# Development databases

Postgres and MySQL with sample data, for exploring the app by hand (explorer, grid, editing). Never used by automated tests, which use testcontainers. Credentials are throwaway and dev-only.

Image versions and host ports are set in the repo-root `.env`.

## Usage

```
docker compose up -d       # start (first start seeds, ~30 s)
docker compose ps          # wait for "healthy"
docker compose down        # stop, keep data
docker compose down -v     # stop and delete data (reset; reseeds on next up)
```

Seed scripts run only on an empty volume. Edit them, then `down -v` and `up -d`.

## Connections (bound to 127.0.0.1)

| Engine   | Host port | Database    | User     | Password      |
|----------|-----------|-------------|----------|---------------|
| Postgres | 54320     | `dbased_dev`| `dbased` | `dbased`      |
| MySQL    | 33060     | `dbased_dev`| `dbased` | `dbased`      |

MySQL root password: `dbased-root`.

## TLS

Both servers accept TLS, so DBased's default mode `require` works against them.

- Postgres runs with `ssl=on`, a certificate for `localhost` and `127.0.0.1`, and the authority that signed it (both valid 10 years). The first start generates them inside the container into the `postgres_tls` volume. Nothing is committed, and they survive `down`; `down -v` removes them and the next `up` makes new ones.
- MySQL 8.4 generates its own certificates on first start; nothing to configure.

`require` (encrypt, no verification) works with both. For Verified on Postgres, copy the authority out and choose it as the certificate file:

```
docker compose cp postgres:/var/lib/postgresql-tls/ca.crt ~/dbased-dev-authority.crt
```

The certificate MySQL makes names no server, so it cannot be verified. After pulling a change to `compose.yaml`, `docker compose up -d` recreates only the changed service; data volumes are kept.

To test the "server without TLS" path, connect with `require` to a plain server, for example a throwaway `docker run postgres:17` (the integration tests do this with testcontainers).

## SSH tunnels by hand

The tests (`cargo test -p dbased-core --features integration --test openssh_database`, needs Docker) cover the Core. These scenarios check the screens with a real OpenSSH server. Use a throwaway `HOME` and XDG directories, so that nothing of yours is read or written.

```
docker network create ssh-try
docker run -d --name ssh-try-pg --network ssh-try -e POSTGRES_PASSWORD=try postgres:17
docker build -t ssh-try - < crates/core/tests/fixtures/openssh.Dockerfile
docker run -d --name ssh-try-server --network ssh-try -p 127.0.0.1::22 ssh-try
docker port ssh-try-server          # the SSH port
```

Users `ana` (password and keys), `bob` (only "keyboard-interactive") and `carl` (may not forward), all with the password `correct horse`. Keys of `ana` go in `/etc/ssh/test_keys` of the container. In the connection, the database host is `ssh-try-pg` and the SSH server `127.0.0.1`.

**`HOME` alone does not isolate `ssh`.** `ssh -G` reads the config, and names the `known_hosts` files, from the home of the system's user database. Put a script named `ssh` first in `PATH` that runs `/usr/bin/ssh -F <throwaway>/config "$@"`, with `UserKnownHostsFile <throwaway>/known_hosts` and `GlobalKnownHostsFile none` in that config.

| Scenario | How | Expected |
|---|---|---|
| Unknown key | first connect | the dialog, with the fingerprint `ssh-keygen -lf` shows for the server's key |
| Changed key | in the container: `rm /etc/ssh/ssh_host_*; ssh-keygen -A; kill -HUP 1` | refused, "Forget the old key" only when it is DBased's |
| Revoked, strict | `@revoked` before the line in `known_hosts`; `StrictHostKeyChecking yes` | refused, no way to accept |
| Login | key files with and without passphrase, `ssh-agent`, password; wrong ones | a wrong passphrase is asked again |
| Refused setting | `ProxyJump` or `ProxyCommand` in the config | said by name, nothing connects |
| Forwarding, target | user `carl`; a database host that does not exist | told apart from a failed SSH server |
| Drop, abrupt | `kill -9` the `sshd-session` processes in the container | one notice, the next run reconnects, nothing runs again |
| Drop, silent | `docker pause ssh-try-server` | the same, after three unanswered keepalives (`[limits] ssh_keepalive_seconds`) |
| Verified | a server certificate naming `ssh-try-pg`, its authority as the certificate file | connects; another file or the server's address as the host are refused |

Remove the containers and the network afterwards.

## Seed contents

Postgres schemas `public`, `sales`, `inventory`. MySQL equivalents are databases `dbased_dev`, `dbased_sales`, `dbased_inventory`.

- 10 tables per engine with primary keys, foreign keys and secondary indexes.
- `audit_log`: no primary key and no unique index (read-only-by-default editing tier).
- Composite primary keys: `sales.order_items` and `inventory.stock` (Postgres); `dbased_sales.order_items` and `dbased_inventory.stock` (MySQL).
- `events`: 1,000,000 rows, for scrolling and keyset pagination.
- Two views (`order_totals`, `low_stock`), a function (`customer_spend`) and a procedure (`restock`) in each engine.
- Postgres types: enum, jsonb, arrays, uuid, numeric, timestamptz.
- MySQL types: decimal, json, enum, set, bit, `datetime(3)`, and zero dates in `legacy_dates`.

## UI screenshots (assistant-visible, isolated)

Renders the app on FakeCore in a private Xvfb display (software Vulkan via lavapipe) and writes PNGs to `target/ui-shots/<scenario>-<theme>-<language>.png`. It never touches the real desktop: `DISPLAY` and `WAYLAND_DISPLAY` are discarded and only the virtual display is captured. Needs `Xvfb`, ImageMagick `import` and `mesa-vulkan-drivers`.

```
scripts/ui-shots.sh                      # every scenario, both themes and languages (~5 min)
scripts/ui-shots.sh connected browse-editing
THEMES=dark LANGUAGES=pt-BR SKIP_BUILD=1 scripts/ui-shots.sh palette
```

Scenarios: `empty`, `connected`, `editor-result`, `look`, `look-comfortable`, `look-vivid`, `browse`, `browse-editing`, `dialog-connection`, `palette`, `error-underline`, `export-dialog`, `export-excel`, `export-json`, `export-json-lines`, `export-insert`, `export-insert-named`, `export-long`, `export-long-open`, `export-production`, `connected-idle`, `connection-picker`, `in-transaction`, `close-in-transaction`, `run-tooltip`, `browse-context`, `result-context`, `connection-context`, `table-context`, `menu-file`, `menu-edit`, `menu-view`, `menu-connection`, `menu-query`, `menu-help`, `settings`, `tree-columns`, `icon-tooltip`, `key-tooltip`, `theme-menu`, `share-export`, `share-export-done`, `share-import`, `share-import-replace`, `share-import-done`, `share-import-error`. Run one by hand (needs a display) with `cargo run -p dbased-app --features fake-core -- --scenario browse --theme light --language pt-BR`; it prints `DBASED_SHOT_READY` on stderr when the state is on screen. The scenario code exists only with the `fake-core` feature.

## Performance benchmark

Builds the release profile with the `perf` feature (the driver in `crates/ui/src/workspace/perf.rs`; release builds for users do not have it), runs it on FakeCore in a private Xvfb with software Vulkan and prints a table. Like the screenshots, it never touches the real desktop, and it gives the app an empty `HOME` and no session bus. Linux only; needs `Xvfb` and `mesa-vulkan-drivers`.

```
scripts/perf.sh                      # frames, start and idle: about three minutes once built
scripts/perf.sh frames               # one of them
scripts/perf.sh grid                 # only the grid cases of frames, to compare two builds
SKIP_BUILD=1 scripts/perf.sh idle    # reuse target/release/dbased-perf
```

A clean release build takes over eight minutes (fat LTO), and so does every rebuild after a change. `STARTS` sets the number of starts, `LP_NUM_THREADS` the rasterizer's threads (4).

**What the numbers are.** A frame is one input (a scroll, a key) plus the draw it causes, timed on the main thread: element building, layout, painting into the scene. CPU time is the figure to compare; wall time is beside it to show preemption. The window is 1920x1080.

**Frames after a present.** A frame drawn right after the platform presented costs about 45% more than one drawn back to back, and in real use every frame follows a present. So each scroll case waits for a present before every other frame and reports two rows: the one under the case's name counts those frames and is the figure to hold against 6 ms; "no present" counts the others. Typing, search and whole-action rows mix both and are not split.

**Grid cases.** A 100,000 x 40 result at the usual height and dragged up to 18 rows, one of 400 columns, a table tab, and a table tab with staged changes on screen. The rows and columns each one draws are printed with the figures. `PERF_BINARY` measures a kept build, to alternate two of them.

**What they are not.** Nothing after the scene: no GPU time and no present. The software rasterizer does that work here, on threads reported apart and at a cost no GPU would pay, so frame rate, tearing and input-to-screen latency cannot be judged. Nor the real Core: FakeCore holds no rows, so memory with a big result leaves out the result buffer. Frames requested against frames needed shows only in the idle counts.

**Comparing.** Results move by 10 to 20% with machine load. Note the load printed beside each table, keep the two binaries and run them back to back, more than once.

**On a real GPU** (the part a person has to check): run a release build of the app against the development databases on a 165 Hz display, with `MANGOHUD=1` (MangoHud, `present_mode` as the desktop gives it) or the desktop's own frame meter, and watch the frame time while flinging the `events` grid, scrolling a long script and typing in it. Under 6 ms at the 95th percentile is the goal. Leave the window alone for 15 seconds: the meter should stop counting frames, and `pidstat -p $(pgrep -x dbased) 1` should read near zero.
