<div align="center">

<img src="assets/icon.png" width="96" alt="DBForge icon">

# DBForge

**A free, open-source database GUI for MySQL, MariaDB, PostgreSQL and SQLite, written in Rust.**

One portable `.exe`. No installer. No runtime DLLs. No `mysqldump` or `pg_dump` needed.

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
![Rust](https://img.shields.io/badge/Rust-egui-orange)
![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20Linux-lightgrey)
![Status](https://img.shields.io/badge/status-beta-yellow)
[![Release](https://img.shields.io/github/v/release/pathetic1337/DBForge?include_prereleases)](https://github.com/pathetic1337/DBForge/releases)
[![Downloads](https://img.shields.io/github/downloads/pathetic1337/DBForge/total)](https://github.com/pathetic1337/DBForge/releases)
[![Stars](https://img.shields.io/github/stars/pathetic1337/DBForge?style=social)](https://github.com/pathetic1337/DBForge/stargazers)

<img src="docs/screenshot.png" alt="DBForge screenshot" width="900">

</div>

---

## Why?

Navicat is great, but it costs money. HeidiSQL is free, but saving edits to a table is clunky and the layout feels dated. DBForge tries to sit in between: a free, clean and fast desktop client that works the way you expect. Edits are written only when you say so, and you can always see the SQL before it runs.

## Table of contents

- [Download](#download)
- [Quick start](#quick-start)
- [Features](#features)
- [Keyboard shortcuts](#keyboard-shortcuts)
- [Settings and data](#settings-and-data)
- [Known issues and limitations](#known-issues-and-limitations)
- [Building from source](#building-from-source)
- [Project structure](#project-structure)
- [Roadmap](#roadmap)
- [Contributing](#contributing)
- [Credits](#credits)
- [License](#license)

---

## Download

Grab `DBForge.exe` from the [**Releases**](https://github.com/pathetic1337/DBForge/releases) page and run it.

> **Windows SmartScreen:** the exe is not code-signed, so Windows may show "Windows protected your PC". Click **More info → Run anyway**. If you'd rather not trust a downloaded binary, [build it yourself](#building-from-source); it only takes a few minutes.

---

## Quick start

1. Click **Connection ▾** in the toolbar and pick **MySQL / MariaDB / PostgreSQL / SQLite**. You can also paste a URI, for example `mysql://root:pass@localhost:3306/mydb`.
2. Click **Test Connection**, then **OK**.
3. Double-click the connection in the left tree, then click a database. Its tables appear in the **Objects** pane.
4. Double-click a table to view and edit its data. Use **Design Table** to change its structure.
5. Press **Ctrl+Q** to open a SQL editor.

---

## Features

### Connections
- MySQL, MariaDB, PostgreSQL and SQLite
- SSL/TLS, including a "don't verify certificate" option for self-signed setups
- Connect by URI (`mysql://`, `mariadb://`, `postgres://`, `sqlite:///`)
- Colour tags for connections (shown in the tree and on tabs)
- Show only selected databases; hide system databases
- Import and export connection settings as JSON
- Favorites, plus a search box in the tree

### Data editor
- Virtualized grid that stays fast with thousands of rows. Resizable columns, a sticky header, and row numbers.
- **Safe editing:** changed cells turn yellow, new rows green, deleted rows red. **Nothing is written until you press Apply / Ctrl+S.**
- **Preview the exact SQL** before it runs. Everything runs in **one transaction**, and if anything fails it all rolls back and your edits stay on screen.
- Edit a cell by double-clicking, pressing F2 or Enter, or just typing. Enter and Tab move to the next cell, like a spreadsheet.
- Form view: one record at a time.
- Cell editor with **Text / JSON (pretty-printed) / Hex** views. Load a file into a BLOB, or save a BLOB to a file.
- **Foreign key picker:** choose a value from the referenced table.
- WHERE filter, click-to-sort columns, paging, and "filter by this value".
- Copy rows as **INSERT, UPDATE, CSV, JSON or Markdown**.
- Set NULL or empty string, duplicate rows, delete several rows at once.
- Per-tab log of the SQL you've applied.

### SQL editor
- Syntax highlighting and line numbers
- **Code completion** for keywords, functions, tables, columns and table aliases
- **Run all** (F9), **run current statement or selection** (Ctrl+Enter), **Stop** (really cancels the query on the server)
- **Beautify** and **minify**
- Find & replace, and comment/uncomment lines (Ctrl+/)
- Multiple result tabs, plus a message log with timings and affected rows
- **Visual EXPLAIN:** the query plan drawn as a tree with costs (MySQL, MariaDB, PostgreSQL with optional `ANALYZE`, SQLite)
- Code snippets (built-in and your own)
- Saved queries (they show up in the tree) and opening/saving `.sql` files
- Query history you can search
- Handles `DELIMITER $$` blocks and PostgreSQL `$$` function bodies

### Table designer
- Fields (name, type, length, decimals, NOT NULL, primary key, auto-increment, default, comment, on update, collation, unsigned)
- Indexes (normal, unique, FULLTEXT), foreign keys (ON DELETE / ON UPDATE), CHECK constraints
- Table options: engine, collation, auto-increment start, comment
- Add, insert, delete and move fields up or down
- **SQL preview** of the exact `ALTER TABLE` / `CREATE TABLE` before saving
- Views, functions, procedures, triggers and events open as editable SQL, and there are templates for new ones

### Tools
| Tool | What it does |
|---|---|
| **Import Wizard** | CSV / TXT / JSON / Excel into a new or existing table. Field mapping, type guessing, and append / replace / **upsert** modes |
| **Export Wizard** | Tables or query results to CSV, TXT, JSON, XML, HTML, SQL, **Excel (.xlsx)** or Markdown, with optional **data masking** |
| **Backup / Restore** | Full SQL dumps written by DBForge itself (optionally `.sql.gz`), plus restore / execute SQL file and a list of past backups |
| **Data Transfer** | Copy tables between any two connections, **even across database types** (e.g. MySQL → PostgreSQL), with type conversion |
| **Structure Sync** | Compare two schemas, review the deployment script, then execute it |
| **Data Sync** | Make target rows match the source, matched by primary key (insert / update / delete) |
| **Data Generation** | Fill tables with realistic test data: names, emails, cities, dates, UUIDs, and values from linked tables |
| **Data Dictionary** | Generate HTML or Markdown documentation of your tables |
| **Find in Database** | Search for text across every table and column |
| **ER Diagram** | Live diagram of tables and relations. Drag, zoom, auto layout, export as SVG |
| **Server Monitor** | Process list (kill query / connection), variables, status, and a live queries-per-second chart |
| **User Manager** | Create and drop users, change passwords, grant and revoke privileges |
| **Automation** | Scheduled backup / SQL / CSV export jobs (every N minutes or daily) |

### Other
- Light and dark theme, adjustable font size
- Duplicate, rename, empty, truncate and drop tables from right-click menus
- Uses Segoe UI and Consolas on Windows, with a fallback for Chinese/Japanese/Korean text

---

## Keyboard shortcuts

| Keys | Action |
|---|---|
| `Ctrl+Q` | New query |
| `Ctrl+W` | Close tab |
| `Ctrl+Enter` | Run statement at cursor / selection |
| `F9` / `Ctrl+R` | Run all |
| `Ctrl+Shift+F` | Beautify SQL |
| `Ctrl+/` | Toggle comment |
| `Ctrl+Space` | Code completion |
| `Ctrl+F` | Find & replace |
| `Ctrl+S` | Save query / **apply data changes** / save table design |
| `F2` / `Enter` / start typing | Edit cell |
| `Esc` | Cancel cell edit |
| `Insert` | Add record |
| `Ctrl+Delete` | Delete selected records |
| `F5` | Refresh data |
| `Shift` / `Ctrl` + click | Select multiple rows |

---

## Settings and data

| What | Where |
|---|---|
| Connections, saved queries, snippets, history, automation jobs | `%APPDATA%\DBForge\config.json` (Linux: `~/.config/DBForge/config.json`) |
| Default backup folder | `Documents\DBForge\Backups` |

> ⚠️ **Saved passwords are stored in plain text** in `config.json`. Untick **Save password** on a connection if that's a problem for you.

---

## Known issues and limitations

DBForge is **beta** software. It was built quickly and tested against real MariaDB 10.11, PostgreSQL 16 and SQLite 3.46 servers, but please **back up important data** before running structure changes on production.

### Not supported (yet)
- SQL Server, Oracle, MongoDB, Redis, Snowflake
- **SSH tunnels** and HTTP tunnels. Connect directly, or open a tunnel yourself (e.g. `ssh -L 3306:localhost:3306 user@host`) and point DBForge at `localhost`.
- Visual query builder, PL/SQL debugger, BI dashboards, AI assistant, cloud sync

### Known issues
- **The Windows exe was cross-compiled from Linux.** All the features were tested on the Linux build of the same code. Windows-specific glitches (fonts, file dialogs, high-DPI scaling) are possible, so please report them.
- **Passwords are stored in plain text** in the config file (see above).
- **Large tables:** paging uses `LIMIT/OFFSET`, so jumping to the last page of a table with tens of millions of rows is slow.
- Query results are capped at **200,000 rows** per result set (marked "truncated").
- **Data Sync** loads up to 500,000 rows per table into memory to compare them, so it isn't meant for very large tables.
- **PostgreSQL** can't reorder columns; moving a field in the designer is ignored there.
- **SQLite** can't change columns in place, so DBForge rebuilds the table (create new table → copy data → swap). It runs in a transaction, but it is still a heavier operation.
- **Cross-database transfer/sync** maps types sensibly (e.g. `tinyint(1)` → `boolean`, `text` → `longtext`), but exotic types (arrays, spatial, custom enums) become plain text. Review the script before running it.
- Code completion for PostgreSQL only reads the `public` schema.
- PostgreSQL grants in the User Manager apply to `public` schema tables of the current database only.
- Editing a cell inside the grid is single-line; use the **Cell editor** panel for multi-line text.
- Automation jobs only run **while DBForge is open**; it doesn't install a Windows service or scheduled task.
- Applied changes can't be undone from the app (they are real database transactions). Use Discard before applying.
- Tables without a primary key can be edited, but rows are matched by all their column values (with `LIMIT 1` on MySQL), so be careful with duplicate rows.

Found something else? [Open an issue](https://github.com/pathetic1337/DBForge/issues) with steps to reproduce, your database type and version, and a screenshot if possible.

---

## Building from source

### Windows (native)
1. Install Rust from [rustup.rs](https://rustup.rs). Choose the default MSVC toolchain, which also installs the Visual Studio C++ Build Tools.
2. Then run:
   ```bash
   git clone https://github.com/pathetic1337/DBForge.git
   cd DBForge
   cargo build --release
   ```
3. Run `target\release\dbforge.exe`.

### Linux
```bash
sudo apt install build-essential libxkbcommon-dev libgl1-mesa-dev
cargo build --release
./target/release/dbforge
```

### Cross-compile a Windows exe on Linux
```bash
sudo apt install mingw-w64
rustup target add x86_64-pc-windows-gnu
CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc \
  cargo build --release --target x86_64-pc-windows-gnu
```

### Tests
```bash
cargo test                                    # unit tests
DBFORGE_IT=1 cargo test -- --test-threads=1   # + integration tests against live servers
```
The integration tests expect MariaDB and PostgreSQL on `localhost` with user `test` / password `test` and a `shop` database. See `src/db.rs` and `src/tools/backup.rs`.

---

## Project structure

```
src/
├── main.rs            entry point, window setup
├── app.rs             main window: menu, toolbar, connection tree, objects pane, tabs, dialogs
├── db.rs              drivers (mysql, postgres, rusqlite), metadata, execution, cancel
├── sqlgen.rs          CREATE / ALTER generation, cross-database type mapping
├── sqlutil.rs         SQL tokenizer, statement splitter, beautifier
├── highlight.rs       syntax highlighting
├── grid.rs            virtualized data grid
├── tab_data.rs        table data editor
├── tab_query.rs       SQL editor
├── tab_designer.rs    table designer
├── explain.rs         visual EXPLAIN
├── conn_dialog.rs     connection dialog
├── theme.rs           fonts, light/dark theme, hand-drawn vector icons
└── tools/             import, export, backup, transfer, sync, datasync, datagen,
                       dict, search, monitor, users, er, automation, history
```

**Built with:** [egui / eframe](https://github.com/emilk/egui), [mysql](https://crates.io/crates/mysql), [postgres](https://crates.io/crates/postgres), [rusqlite](https://crates.io/crates/rusqlite), [rustls](https://crates.io/crates/rustls), [rust_xlsxwriter](https://crates.io/crates/rust_xlsxwriter), [calamine](https://crates.io/crates/calamine), [csv](https://crates.io/crates/csv), [serde](https://serde.rs).

---

## Roadmap

- [ ] SSH tunnel support
- [ ] Encrypted password storage (Windows Credential Manager)
- [ ] SQL Server support
- [ ] Visual query builder
- [ ] Keyset paging for huge tables
- [ ] Multi-line inline cell editing
- [ ] Signed Windows builds

---

## Contributing

Pull requests are welcome. For bigger changes, open an issue first to talk about it.

1. Fork the repo and create a branch (`git checkout -b feature/my-thing`).
2. Run `cargo test` before pushing.
3. Open a PR describing what changed and why.

---

## Credits

**Author: [pathetic](https://github.com/pathetic1337)**, with a little help from Claude.

If DBForge saves you a Navicat license, consider leaving a ⭐ on the repo.

DBForge is an independent project. It is **not affiliated with, endorsed by, or connected to Navicat / PremiumSoft or HeidiSQL**. All trademarks belong to their owners.

---

## License

[MIT](LICENSE) © 2026 [pathetic](https://github.com/pathetic1337)
