# DBased

A native desktop SQL client for PostgreSQL, MySQL and SQLite, written in Rust with
[GPUI](https://www.gpui.rs). The goal is a client that is fast, clean and predictable enough
to use every day.

> Early preview: expect rough edges, and try it on a test database first. It is developed on
> Linux (X11) and checked on Windows by automated builds; macOS and Wayland are untested.

## What it does today

- Connections to PostgreSQL, MySQL and SQLite files, with passwords in the OS keychain.
  New connections are encrypted and check the server's certificate, unless you choose less.
- SSH tunnels, with a password, a key file or your SSH agent.
- Read only connections, enforced by the database.
- A lazy schema explorer: tables, views, columns, functions and procedures.
- Folders for connections, and an environment on each one. Production is always marked, and
  asks before a statement that may change data.
- The columns, indexes, keys, triggers and DDL of a table, and the source of a routine.
- A SQL editor with tabs, suggestions as you type, a formatter, zoom, run current statement,
  run all, real server-side cancel, several cursors (Ctrl+D), and queries saved to files.
- Parameters such as `:name`, asked for before running.
- Transactions when you want them: off by default, or opened by the first write, or always
  yours to commit.
- A history of what you ran, kept on your machine, that can be searched or turned off.
- Open tabs and their text come back after closing the app, or after a crash.
- Large results in a virtualized grid, loaded in portions, with the total on request,
  sorting from the header and columns you can hide.
- Selecting cells, rows and columns, and copying them as text, CSV, JSON, Markdown, `INSERT`
  or an `IN` list.
- A panel for long values: JSON, XML, images and binary data.
- Export to CSV, Excel, JSON, JSON Lines and `INSERT` statements.
- Table browsing and row editing, with a SQL preview and conflict checks before anything is
  written.
- One search box for tables, connections and actions (Ctrl+K), keyboard shortcuts, light and
  dark themes, compact and comfortable sizes, and English and Brazilian Portuguese.
- The numbers it works with, such as rows per portion and time limits, are in the settings.

## Install

The files of each release are on the
[releases page](https://github.com/caduvarela/dbased/releases), with their checksums in
`SHA256SUMS`. All builds are for 64-bit x86.

**Windows 10 or 11.** Run `dbased-<version>-windows-x64-setup.exe`. It installs for your user
only, without administrator rights. The installer is not signed, so Windows SmartScreen says
it protected your PC: check the checksum (`Get-FileHash <file>`), then choose "More info" and
"Run anyway". The `.zip` is the portable version. Uninstalling keeps your connections and
settings (`%APPDATA%\dbased`), your saved passwords, and the text of your tabs and the history
of what you ran (`%LOCALAPPDATA%\dbased`, not encrypted; "Settings" can turn each off and
erase it).

**Linux.** You need glibc 2.35 or newer (Ubuntu 22.04, Debian 12 or later), because that is
what the builds are made on, and a Vulkan driver.

```
sudo apt install ./dbased_<version>_amd64.deb
```

Uninstalling keeps your connections and settings (`~/.config/dbased`), your saved passwords,
and the text of your tabs and the history of what you ran (`~/.local/state/dbased`, not
encrypted, readable only by you).

On other distributions, unpack `dbased-<version>-linux-x64.tar.gz` and run `./dbased`. In a
virtual machine without a GPU, the software Vulkan driver of Ubuntu 22.04 or Debian 12 can
leave the window black; newer releases do not.

## Run it from source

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
