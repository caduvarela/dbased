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

- Postgres runs with `ssl=on` and a self-signed certificate (`CN=localhost`, valid 10 years). The first start generates it inside the container into the `postgres_tls` volume and fixes its owner and mode (Postgres rejects a key it does not own with mode 0600). Nothing is committed, and the certificate survives `down`; `down -v` removes it and the next `up` makes a new one.
- MySQL 8.4 generates its own self-signed certificates on first start; nothing to configure.

The certificates are self-signed, so only `require` (encrypt, no verification) works; the verify modes need a trusted CA. After pulling a change to `compose.yaml`, `docker compose up -d` recreates only the changed service; data volumes are kept.

To test the "server without TLS" path, connect with `require` to a plain server, for example a throwaway `docker run postgres:17` (the integration tests do this with testcontainers).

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

Scenarios: `empty`, `connected`, `editor-result`, `browse`, `browse-editing`, `dialog-connection`, `palette`, `error-underline`, `export-dialog`, `connected-idle`, `connection-picker`, `in-transaction`, `close-in-transaction`, `run-tooltip`, `browse-context`, `result-context`, `connection-context`, `table-context`, `menu-file`, `menu-edit`, `menu-view`, `menu-connection`, `menu-query`, `menu-help`, `settings`, `tree-columns`, `icon-tooltip`, `key-tooltip`, `theme-menu`. Run one by hand (needs a display) with `cargo run -p dbased-app --features fake-core -- --scenario browse --theme light --language pt-BR`; it prints `DBASED_SHOT_READY` on stderr when the state is on screen. The scenario code exists only with the `fake-core` feature.
