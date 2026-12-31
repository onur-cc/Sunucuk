# Sunucuk guide

A free, portable local development environment for Windows, focused on Laravel and PHP, written in Rust. The interface is in Turkish and English.
Overview, screenshots and the latest version: https://github.com/onur-cc/Sunucuk

*Türkçe rehber: [KULLANIM.md](KULLANIM.md)*

## Getting started

1. Run the setup, or unpack the zip into a folder you can write to, such as `D:\Sunucuk`, and start `sunucuk.exe`. Do not use `Program Files`. Spaces and non-English letters work, but a plain path is safer.
2. Press **Install starter bundle**, or link a `bin` folder you already have (for example `C:\laragon\bin`; nothing is written there).
3. Press **Start all**. Every folder you put in `www` opens at `folder-name.test`.

`.test` addresses are written to the hosts file, so Windows asks for administrator permission when the list of sites changes. If you would rather not allow that, set the address pattern to `{name}.localhost` in Settings.

## Laravel

- **New project:** Laravel, or the React, Vue or Livewire starter kit. `.env`, database, migrations and the storage link are ready.
- **Project health:** checks the PHP version, extensions, Composer, `APP_KEY`, `.env`, database, migrations, storage, cache and front end; most problems are fixed with one click. You see the changes to `.env` first and the old file is kept in `backup/env`. Database, Redis and mail settings that point to a remote server are left alone.
- **Background workers:** queue, scheduler, Vite and Reverb. They can start together with the services. With HTTPS on, Vite uses the same certificate.
- **Artisan:** common commands, a free command line, Tinker, Pint and tests. Commands that delete data ask first.
- **Also:** a readable `laravel.log`, Xdebug and phpredis setup, Meilisearch, Mailpit, opening in PhpStorm / VS Code / Cursor.

Horizon and Pail are not supported: they need the `pcntl` extension, which does not exist on Windows.

In a terminal, `php`, `composer` and `snc artisan` use the PHP version of the project you are in. `snc check` and `snc fix` run the same health check from the command line.

## Features

| Topic | What it does |
|---|---|
| Web | Apache, Nginx, automatic virtual hosts, HTTPS with a local certificate authority, proxying to an app (Node, Python…) |
| PHP | Several versions side by side, a version per site, extensions and php.ini |
| Databases | MySQL, MariaDB, PostgreSQL, MongoDB, Redis, Memcached, Meilisearch; create, back up, restore, import, password. Asks before writing over an existing database and backs it up first |
| Database managers | phpMyAdmin, Adminer, HeidiSQL, DbGate, DBeaver, MongoDB Compass. With several installed, pick one from the arrow beside the button on the Database page; your choice is remembered. Another Redis Desktop Manager and DB Browser for SQLite open from the Packages page |
| File storage | SeaweedFS works like S3 on this computer (port 8333, access key `sunucuk`, secret key `sunucuk-secret`). For a project with `league/flysystem-aws-s3-v3`, syncing `.env` fills in the address and keys; keys of a real account are left alone. A bucket is created by the first upload |
| PHP extensions | Xdebug, phpredis, Imagick, MongoDB, APCu, Memcached, PCOV, SQL Server. SQL Server also needs Microsoft's ODBC driver |
| Tools | Node.js, Bun, Deno, Python, Composer, Git, WP-CLI (`wp`), Symfony CLI (`symfony`), Mailpit (catches e-mail) |
| New project | Laravel and its starter kits, WordPress, Symfony, CodeIgniter, CakePHP, Drupal, Slim, Vite, Next.js, Git; add your own in `etc/quickapps.toml` |
| Choosing a version | New projects use the latest version; templates such as Laravel, WordPress, Symfony, Drupal, Vite and Next.js also offer older ones. A suitable PHP is selected, and downloaded if missing. `snc versions Laravel`, `snc new Laravel blog --version=12`. Composer refuses old versions with known security holes (such as Laravel 11 and earlier) unless you allow it in the window or add `--insecure` |
| Project from a backup | From an old project's folder or a `.zip`, `.tar.gz`, `.7z` or `.rar`: finds the type, version, required PHP and the `.sql` / `.sql.gz` dump. The dump always goes into a new database, `.env` or `wp-config.php` is adapted, and links to the live database and mail server are cut. The backup is not changed. `snc restore backup.zip` only looks, `snc restore backup.zip blog` creates the project |
| Project file | `snc.toml` in the project holds the PHP version, extensions, services, HTTPS and Laravel workers, never passwords. `snc init` writes it, `snc up` reads it: shows what is missing, asks, installs, starts the project |
| Step debugging | Installs Xdebug for the project's PHP and sets up php.ini and VS Code's `launch.json` (your other entries stay). PhpStorm needs no setup. Runs only when you ask for it. `snc xdebug on blog` installs, `snc xdebug blog` shows the state |
| Laravel watcher | Live requests, artisan commands and queue jobs of the site you choose: SQL, slow and repeated (N+1) queries, `dump()`, errors, logs, e-mails. A click opens that line of code. Nothing is added to the project, passwords are hidden, data stays in memory and goes away when you turn it off. `snc watch blog` in a terminal |
| Moving from Laragon | Copies projects, MySQL/MariaDB databases and higher PHP limits. Laragon is only read, none of its files change; databases are taken through a temporary copy. Stop MySQL in Laragon first. Laravel and WordPress settings are adapted. `snc laragon` lists, `snc laragon C:\laragon --all` copies |
| Git and GitHub | Creates a repository and sends the project in three steps. Private unless you change it. `.env`, keys, database dumps and `vendor` are caught before they are sent, and older commits are searched too. Afterwards: commit, push, pull, switch branch. Git's own window signs you in; Sunucuk stores no password or token and never uses `--force`. `snc git blog`, `snc publish blog` |
| Backups | Projects and databases are encrypted before they leave the computer (XChaCha20-Poly1305, Argon2id) and go where you choose: a Google Drive, OneDrive or Dropbox folder, an external disk, a network folder or S3-compatible storage (Amazon S3, Cloudflare R2, Backblaze B2, Wasabi, MinIO). By hand, daily or weekly; unchanged projects are not sent again and old copies are removed by count. Restoring always uses a new name and never writes over what exists. `snc backup` |
| Sharing | A temporary public address through Cloudflared or ngrok |
| Automation | `etc/Procfile` (extra processes), `etc/crontab` (runs while Sunucuk is open), the `snc` command line |
| HTTPS | A switch per site, or `snc https blog on`. In a Laravel project `APP_URL` changes with it |
| Several PHP versions | Every site runs its own version, all at the same time; terminal, Composer and artisan follow the project. `snc use php 8.4 blog` |
| Laravel and PHP match | Warns when the project's Laravel does not support a PHP that new (such as Laravel 12 with PHP 8.6) and switches to a suitable installed version with one click |
| Updates | Asks the packages' own sources at start and every 12 hours. An update in the same series (8.3.33 → 8.3.38) keeps `php.ini`, extensions and site choices. A new series is only announced and is installed next to the old one. `snc updates`; can be turned off |
| Problem report | Collects versions, ports, settings and the last log lines in one text file. Passwords, keys, `.env` values, e-mail addresses, user and computer names are removed. Shows every line before saving and sends it nowhere. `snc report` |
| Updating Sunucuk | A new version is announced and installed only when you click. Signature and SHA-256 are checked; if the new version does not start, the old one comes back. `snc self-update` only looks, `--yes` installs |
| Install and remove | The setup installs for your account only. Projects, databases and settings stay when you install over it, and are not deleted on removal unless you tick them. Silent: `/S /D=C:\Sunucuk` |
| Logs | Web server, PHP, database and Laravel in one list; filter by service, level and time, pin events. A line of a stack trace opens in the editor |
| Resource use | CPU and memory of each service |
| Quick access | Tray icon: left click for the quick panel, right click for the menu, double click for the window. Right click the taskbar button for projects and commands. `Ctrl+Alt+Space` opens the command palette anywhere. The menus and the shortcut can be changed in Settings |
| Live icon | Grey: off, yellow: working, green: running, red: a service stopped by itself or the last action failed |
| Commands from outside | `sunucuk.exe --do <command>`, such as `--do start`, `--do site:blog`, `--do svc:redis`, goes to the running copy |

## Folders

`www` projects · `bin` packages · `data` databases · `etc` settings · `logs` logs · `backup` backups

The `auto.*.conf` files in `etc/apache2/sites` and `etc/nginx/sites` are written again on every refresh. To edit one by hand, remove `auto.` from its name; Sunucuk will not touch that file again.

## Security

- Services listen on `127.0.0.1` / `::1` only. Network access is a separate setting.
- Packages come over HTTPS from the projects' own sites. The SHA-256 is checked where the publisher gives one; for Apache, Nginx, MySQL, PostgreSQL, Python, ngrok, DB Browser for SQLite and the PHP extensions other than Xdebug, Sunucuk relies on HTTPS alone.
- The backup password and service keys are kept in `etc/backup.secret`, locked to your Windows account. **If the backup password is lost, the backups cannot be opened, not even by Sunucuk.** Keep it somewhere outside this computer too.
- The key of the local certificate authority (`etc/ssl/sunucuk-ca.key`) belongs to this computer. Do not share it.
- For local development only; do not use it as a live server.
