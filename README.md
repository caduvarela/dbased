# DBased

A native desktop SQL client for PostgreSQL, MySQL and SQLite, written in Rust with
[GPUI](https://www.gpui.rs). The goal is a client that is fast, clean and predictable enough
to use every day.

> Work in progress: there are no releases yet. It is developed and tested on Linux (X11);
> Windows, macOS and Wayland are untested.

## What it does today

- Connections to PostgreSQL, MySQL and SQLite files, with passwords in the OS keychain and
  TLS required by default (encrypts; does not yet verify the server).
- A lazy schema explorer: tables, views, columns, functions and procedures.
- A SQL editor with tabs, run current statement, run all, and real server-side cancel.
- Results of any size in a virtualized grid, and CSV export.
- Table browsing and row editing, with a SQL preview and conflict checks before anything is
  written.
- A command palette, keyboard shortcuts, and light and dark themes.

## Run it

You need Rust (the version is pinned in `rust-toolchain.toml`), Docker, and on Debian or
Ubuntu the packages listed under "Commands" in [AGENTS.md](AGENTS.md).

```
./dev.sh          # starts sample PostgreSQL and MySQL databases, then the app
./dev.sh --fake   # the app alone, with made-up data and no database
```

The sample databases are described in [dev/README.md](dev/README.md).

## Documentation

- [docs/PROJECT.md](docs/PROJECT.md): principles, architecture and the reasons behind them.
- [AGENTS.md](AGENTS.md): workspace layout, commands and code rules.

## License

DBased is free software under the [GNU General Public License v3.0](LICENSE).
