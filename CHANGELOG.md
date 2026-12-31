# Changelog

## 1.1.0, 31 December 2026

### New packages

- **phpMyAdmin** for MySQL and MariaDB. It opens in the browser without a password, on this computer only.
- **DbGate, DBeaver, MongoDB Compass, Another Redis Desktop Manager** and **DB Browser for SQLite**. The Database page remembers which manager you like to use.
- **SeaweedFS**: S3 on your own computer, for trying file uploads in Laravel. Syncing `.env` fills in its address and keys; keys of a real account are left alone.
- **WP-CLI** (`wp`) and **Symfony CLI** (`symfony`), which use the PHP version of the project you are in.
- **Bun** and **Deno** next to Node.js.
- **PHP extensions**: Imagick, MongoDB, APCu, Memcached, PCOV and SQL Server, besides Xdebug and phpredis.

None of them is part of the starter bundle; install what you need from the Packages page.

### Fixed

- Adminer installed while the web server was running could not be opened until a restart.
- Adminer now only answers at `localhost`, so a page on the internet cannot reach it under another name.

## 1.0.0, 31 December 2026

First public version. Sunucuk is a free, portable local development environment for Laravel and PHP on Windows. It has been tried on few computers so far, so keep a separate backup of projects that matter.

### What is in it

- **Sites:** every folder in `www` opens at `folder-name.test`. Apache or Nginx, HTTPS per site, PHP version per site, several PHP versions running at once.
- **Laravel:** new projects including the React, Vue and Livewire starter kits, health check with one-click fixes, artisan, and background workers for the queue, scheduler, Vite and Reverb. Changes to `.env` are shown first and the old file is kept.
- **Databases and services:** MySQL, MariaDB, PostgreSQL, MongoDB, Redis, Memcached, Meilisearch, Mailpit. Create, back up, restore and import databases.
- **Project file:** `snc.toml` holds the PHP version, extensions, services and workers; `snc up` gets a cloned project running.
- **Debugging:** sets up Xdebug, `php.ini` and VS Code. Service, PHP and Laravel logs in one list; stack trace lines open in the editor.
- **Live watcher:** requests, SQL queries, `dump()` output, jobs, mails and errors of a Laravel site as they happen, with slow and repeated queries marked. Nothing is added to the project. Tried with Laravel 10 to 13.
- **Git and GitHub:** sends a project in three steps, to a private repository by default. `.env`, keys and dumps are caught first. No password or token is stored.
- **Encrypted backups:** to a cloud folder, external disk, network folder or S3-compatible storage, by hand, daily or weekly.
- **Moving from Laragon:** copies projects, MySQL and MariaDB databases and PHP limits. Laragon is only read.
- **Projects from a backup:** from a folder or archive together with its `.sql` dump.
- WordPress, Symfony, Drupal, Next.js and other templates, tray menu, command palette, `snc` command line, Turkish and English, dark and light.

### Requirements

- 64-bit Windows 10 or 11. Developed and tested on one Windows 11 computer; not yet tried on a freshly installed Windows or on Windows 10. No separate ARM build.
- The Microsoft Visual C++ runtime, x64, for PHP, Apache and MySQL. If it is missing or too old, Sunucuk says so and opens Microsoft's page; it does not install it.
- A writable folder with a plain path such as `D:\Sunucuk`: not `Program Files`. Spaces and letters such as "ş" work too, but a plain path keeps third-party tools out of trouble, and the installer asks for one.
- Internet access and disk space for packages; the starter bundle is about 350 MB.

### Moving from Laragon

1. Stop MySQL in Laragon. No copy is taken while it runs.
2. Open "Move from Laragon" in the new project window or the command palette.
3. Tick projects, databases and, if you like, PHP limits.
4. Press "Copy", then try the projects in Sunucuk.

Nothing in Laragon changes. Laravel and WordPress settings are adapted to the new database; check the settings of other kinds of project yourself. PostgreSQL and MongoDB data and virtual host files you wrote by hand are not moved. In a terminal, `snc laragon` lists and `snc laragon C:\laragon --all` moves.

### Known limits

- Laravel Horizon and Pail do not work on Windows; both need `pcntl`.
- `.test` addresses are written to the hosts file, and Windows asks for administrator approval when the list of sites changes. Use the pattern `{name}.localhost` to avoid that.
- Browsers trust local HTTPS only after you add the certificate once under Settings > Advanced.
- If another program holds port 80, 443 or 3306 (a running Laragon, for example), the service cannot start.
- S3-compatible backup has been tested against a real S3 server on the same computer (SeaweedFS), not yet against Amazon S3, Cloudflare R2, Backblaze B2 or Wasabi. Try a restore after your first backup.
- **A lost backup password cannot be recovered**, not even by Sunucuk.
- `.7z` and `.rar` archives are opened with the tool built into Windows; older versions may not manage it. Unpack them yourself and choose the folder.
- New versions of Sunucuk show up in the notifications and are installed only when you click.
- The watcher does not see sites opened with `artisan serve` or Octane.
- Downloads of Apache, Nginx, MySQL, PostgreSQL, Python, ngrok and phpredis are protected by HTTPS only, without a checksum from the publisher.
- The program is not signed, so SmartScreen may show a warning. Compare the zip with its `.sha256` file.
- For local development only, not for production.

### Reporting a problem

Open an issue at https://github.com/onur-cc/Sunucuk/issues.

Say what you did, what you expected and what happened. Add the Sunucuk version (bottom left of the window), the Windows version (`winver`), the output of `snc status`, and the file from "Report a problem" under Settings > General. Passwords, keys and names are taken out, but names of people in free text are not recognised, so read it before you send it. Never send your `.env`, `etc/backup.secret` or `etc/ssl/sunucuk-ca.key`.
