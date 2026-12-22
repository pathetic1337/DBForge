<div align="center">

<img src="assets/icon.png" width="110" alt="DBForge icon">

# DBForge

### The free Navicat alternative, in one portable `.exe`

**A fast, open-source database GUI for MySQL, MariaDB, PostgreSQL and SQLite, written in Rust.**

No installer · No runtime DLLs · No `mysqldump` or `pg_dump` needed · No subscription

[![Release](https://img.shields.io/github/v/release/pathetic1337/DBForge?include_prereleases&label=release)](https://github.com/pathetic1337/DBForge/releases)
[![Downloads](https://img.shields.io/github/downloads/pathetic1337/DBForge/total?color=2f6fed)](https://github.com/pathetic1337/DBForge/releases)
[![Stars](https://img.shields.io/github/stars/pathetic1337/DBForge?style=flat&color=f5c518)](https://github.com/pathetic1337/DBForge/stargazers)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
![Rust](https://img.shields.io/badge/made%20with-Rust-orange?logo=rust)
![Status](https://img.shields.io/badge/status-beta-yellow)

[![Download](https://img.shields.io/badge/⬇_Download-DBForge.exe-2f6fed?style=for-the-badge)](https://github.com/pathetic1337/DBForge/releases/latest)
[![Donate crypto](https://img.shields.io/badge/💖_Donate-Crypto-F7931A?style=for-the-badge)](https://nowpayments.io/donation/pathetticleet)
[![Discord](https://img.shields.io/badge/Discord-pathetic1337-5865F2?style=for-the-badge&logo=discord&logoColor=white)](#-need-help)

<br>

<img src="docs/screenshots/data-editor.png" alt="DBForge data editor" width="920">

<sub>Edits stay pending (yellow) until you press <b>Ctrl+S</b>. You can see the exact SQL first, and it all runs in one transaction.</sub>

</div>

---

> ### ⭐ If DBForge is useful to you, please star the repo!
> Stars help other people find the project and keep it going. Want to help build it? **Fork it, commit, and open a pull request.** Every contribution counts, from fixing a typo to adding a database driver.

---

## 📑 Table of contents

- [Why DBForge?](#-why-dbforge)
- [Screenshots](#-screenshots)
- [Download](#-download)
- [Quick start](#-quick-start)
- [Features](#-features)
- [Keyboard shortcuts](#-keyboard-shortcuts)
- [Settings and data](#-settings-and-data)
- [Known issues and limitations](#-known-issues-and-limitations)
- [Building from source](#-building-from-source)
- [Contributing](#-contributing)
- [Need help?](#-need-help)
- [Support the project](#-support-the-project)
- [Roadmap](#-roadmap)
- [Credits](#-credits)
- [License](#-license)

---

## 🤔 Why DBForge?

**Navicat** is great, but it costs money. **HeidiSQL** is free, but saving edits is clunky and the interface feels dated.

DBForge sits in between: a **free, clean and fast** desktop client that works the way you expect.

- ✅ **Nothing is written until you say so.** Changed cells are highlighted, and Ctrl+S saves everything in one transaction.
- ✅ **You see the SQL first.** For data edits and table designs, you always get a preview before anything runs.
- ✅ **One file.** Download it, double-click it, done. Your connections are saved automatically.
- ✅ **Four databases, one interface.** MySQL, MariaDB, PostgreSQL and SQLite, and it can even copy data between them.

---

## 📸 Screenshots

<table>
<tr>
<td width="50%"><img src="docs/screenshots/objects.png" alt="Objects pane"><br><b>Objects pane</b>: tables, rows, sizes, plus an info panel</td>
<td width="50%"><img src="docs/screenshots/data-editor.png" alt="Data editor"><br><b>Data editor</b>: pending changes with SQL preview</td>
</tr>
<tr>
<td><img src="docs/screenshots/query-editor.png" alt="Query editor"><br><b>SQL editor</b>: highlighting, autocomplete, results grid</td>
<td><img src="docs/screenshots/visual-explain.png" alt="Visual explain"><br><b>Visual EXPLAIN</b>: see how your query runs</td>
</tr>
<tr>
<td><img src="docs/screenshots/table-designer.png" alt="Table designer"><br><b>Table designer</b>: fields, indexes, foreign keys, SQL preview</td>
<td><img src="docs/screenshots/er-diagram.png" alt="ER diagram"><br><b>ER diagram</b>: drag, zoom, export as SVG</td>
</tr>
<tr>
<td><img src="docs/screenshots/backup.png" alt="Backup"><br><b>Backup / Restore</b>: SQL dumps written by DBForge itself</td>
<td><img src="docs/screenshots/connection.png" alt="New connection"><br><b>New connection</b>: or just paste a URI</td>
</tr>
<tr>
<td colspan="2" align="center"><img src="docs/screenshots/dark-mode.png" alt="Dark mode" width="70%"><br><b>Dark mode</b></td>
</tr>
<tr>
<td colspan="2" align="center"><img src="docs/screenshots/about.png" alt="About and support" width="40%"><br><b>About, support and update check</b></td>
</tr>
</table>

---

## ⬇️ Download

Get **`DBForge.exe`** from the [**latest release**](https://github.com/pathetic1337/DBForge/releases/latest) and run it.

> **Windows SmartScreen:** the exe isn't code-signed yet, so Windows may say "Windows protected your PC". Click **More info → Run anyway**. If you'd rather not trust a downloaded binary, [build it yourself](#-building-from-source); it only takes a few minutes.

---

## 🚀 Quick start

1. Click **Connection ▾** in the toolbar and pick **MySQL / MariaDB / PostgreSQL / SQLite**. You can also paste a URI, for example `mysql://root:pass@localhost:3306/mydb`.
2. Click **Test Connection**, then **OK**.
3. Double-click the connection in the left tree, then click a database. Its tables appear in the **Objects** pane.
4. Double-click a table to view and edit its data. Use **Design Table** to change its structure.
5. Press **Ctrl+Q** to open a SQL editor.

---

## ✨ Features

### 🔌 Connections
- MySQL, MariaDB, PostgreSQL and SQLite
- SSL/TLS, including a "don't verify certificate" option for self-signed setups
- Connect by URI (`mysql://`, `mariadb://`, `postgres://`, `sqlite:///`)
- Colour tags for connections (shown in the tree and on tabs)
- Show only selected databases; hide system databases
- Import and export connection settings as JSON
- Favorites, plus a search box in the tree

### 📝 Data editor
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

### 💻 SQL editor
- Syntax highlighting and line numbers
- **Code completion** for keywords, functions, tables, columns and table aliases (Tab to accept)
- **Run all** (F9), **run current statement or selection** (Ctrl+Enter), **Stop** (really cancels the query on the server)
- **Beautify** and **minify**
- Find & replace, and comment/uncomment lines (Ctrl+/)
- Multiple result tabs, plus a message log with timings and affected rows
- **Visual EXPLAIN:** the query plan drawn as a tree with costs (MySQL, MariaDB, PostgreSQL with optional `ANALYZE`, SQLite)
- Code snippets (built-in and your own)
- Saved queries (they show up in the tree) and opening/saving `.sql` files
- Query history you can search
- Handles `DELIMITER $$` blocks and PostgreSQL `$$` function bodies

### 🏗️ Table designer
- Fields (name, type, length, decimals, NOT NULL, primary key, auto-increment, default, comment, on update, collation, unsigned)
- Indexes (normal, unique, FULLTEXT), foreign keys (ON DELETE / ON UPDATE), CHECK constraints
- Table options: engine, collation, auto-increment start, comment
- Add, insert, delete and move fields up or down
- **SQL preview** of the exact `ALTER TABLE` / `CREATE TABLE` before saving
- Views, functions, procedures, triggers and events open as editable SQL, and there are templates for new ones

### 🧰 Tools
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

### 🎨 Other
- Light and dark theme, adjustable font size
- Duplicate, rename, empty, truncate and drop tables from right-click menus
- Uses Segoe UI and Consolas on Windows, with a fallback for Chinese/Japanese/Korean text
- **Built-in update checker**: looks at the latest GitHub release on startup (you can turn it off) and shows "Update available" in the status bar, with a direct download link to the new `.exe`
- **Help → About / Support** (or the ❤ **Support** button on the toolbar): GitHub, releases, bug reports, Discord help and the donation link, all in one place

---

## ⌨️ Keyboard shortcuts

| Keys | Action |
|---|---|
| `Ctrl+Q` | New query |
| `Ctrl+W` | Close tab |
| `Ctrl+Enter` | Run statement at cursor / selection |
| `F9` / `Ctrl+R` | Run all |
| `Ctrl+Shift+F` | Beautify SQL |
| `Ctrl+/` | Toggle comment |
| `Ctrl+Space` | Code completion (`Tab` accepts) |
| `Ctrl+F` | Find & replace |
| `Ctrl+S` | Save query / **apply data changes** / save table design |
| `F2` / `Enter` / start typing | Edit cell |
| `Esc` | Cancel cell edit |
| `Insert` | Add record |
| `Ctrl+Delete` | Delete selected records |
| `F5` | Refresh data |
| `Shift` / `Ctrl` + click | Select multiple rows |

---

## ⚙️ Settings and data

| What | Where |
|---|---|
| Connections, saved queries, snippets, history, automation jobs | `%APPDATA%\DBForge\config.json` (Linux: `~/.config/DBForge/config.json`) |
| Default backup folder | `Documents\DBForge\Backups` |
| Update check on startup | Help → About → *Check for updates when DBForge starts* (on by default; it only calls the public GitHub releases API, nothing else is sent) |

> ⚠️ **Saved passwords are stored in plain text** in `config.json`. Untick **Save password** on a connection if that's a problem for you.

---

## 🐛 Known issues and limitations

DBForge is **beta** software. It was tested against real MariaDB 10.11, PostgreSQL 16 and SQLite 3.46 servers, but please **back up important data** before running structure changes on production.

### Not supported (yet)
- SQL Server, Oracle, MongoDB, Redis, Snowflake
- **SSH tunnels** and HTTP tunnels. Connect directly, or open a tunnel yourself (e.g. `ssh -L 3306:localhost:3306 user@host`) and point DBForge at `localhost`.
- Visual query builder, PL/SQL debugger, BI dashboards, AI assistant, cloud sync

### Known issues
- **The Windows exe is cross-compiled from Linux.** All features were tested on the Linux build of the same code. Windows-specific glitches (fonts, file dialogs, high-DPI scaling) are possible, so please report them.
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
- Tool windows (wizards) have a fixed size and scroll; they can't be resized yet.
- Automation jobs only run **while DBForge is open**; it doesn't install a Windows service or scheduled task.
- Applied changes can't be undone from the app (they are real database transactions). Use Discard before applying.
- Tables without a primary key can be edited, but rows are matched by all their column values (with `LIMIT 1` on MySQL), so be careful with duplicate rows.

Found something else? [**Open an issue**](https://github.com/pathetic1337/DBForge/issues/new/choose) with steps to reproduce, your database type and version, and a screenshot if possible.

---

## 🔨 Building from source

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

### Project structure
```
src/
├── main.rs            entry point, window setup
├── about.rs           About / Support dialog, GitHub release update checker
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

## 🤝 Contributing

**Contributions are very welcome, so jump in!** Whether it's a bug fix, a new feature, better docs or just a typo, every commit helps.

1. ⭐ **Star** the repo (it really helps).
2. 🍴 **Fork** it and create a branch: `git checkout -b feature/my-thing`
3. 💻 **Commit** your changes: `git commit -m "Add my thing"`
4. ✅ Run `cargo test` before pushing.
5. 🚀 **Push** and open a **Pull Request** describing what changed and why.

Good first contributions:
- 🐛 Pick an issue labelled `bug` or `good first issue`
- 🔐 SSH tunnel support
- 🗄️ A new database driver (SQL Server?)
- 🌍 Testing on different Windows versions and reporting back

For bigger changes, open an issue (or message me on Discord) first so we can talk about it.

---

## 💬 Need help?

Stuck, found a bug, or have an idea? Add me on **Discord: `pathetic1337`**, and I'm happy to help.

You can also [open an issue](https://github.com/pathetic1337/DBForge/issues/new/choose) on GitHub.

---

## 💖 Support the project

DBForge is free and always will be. If it saves you a Navicat license (or just some headaches), consider supporting development with crypto:

<div align="center">

[![Donate with crypto](https://img.shields.io/badge/💖_Donate_with_Crypto-NOWPayments-F7931A?style=for-the-badge)](https://nowpayments.io/donation/pathetticleet)

**https://nowpayments.io/donation/pathetticleet**

</div>

BTC, ETH, USDT, SOL, LTC and many more coins are accepted. Pick any amount on the donation page.

> 🔒 This repository is the **only official place** for the donation link. If you see a different link in a fork, a message or a comment, it isn't mine.

Not into crypto? A ⭐ star and telling a friend help a lot too.

---

## 🗺️ Roadmap

- [ ] SSH tunnel support
- [ ] Encrypted password storage (Windows Credential Manager)
- [ ] SQL Server support
- [ ] Resizable tool windows
- [ ] Visual query builder
- [ ] Keyset paging for huge tables
- [ ] Multi-line inline cell editing
- [ ] Signed Windows builds

Have an idea? [Request a feature](https://github.com/pathetic1337/DBForge/issues/new/choose).

---

## 🙌 Credits

**Author: [pathetic](https://github.com/pathetic1337)**, with a little help from Claude.

DBForge is an independent project. It is **not affiliated with, endorsed by, or connected to Navicat / PremiumSoft or HeidiSQL**. All trademarks belong to their owners.

---

## 📄 License

[MIT](LICENSE) © 2026 [pathetic](https://github.com/pathetic1337)

<div align="center">
<br>
<b>If you made it this far, leave a ⭐. It makes my day!</b>
</div>
