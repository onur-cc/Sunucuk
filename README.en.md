<p align="center">
  <a href="https://onur-cc.github.io/Sunucuk/en/"><img src="docs/img/kapak-en.webp" width="100%" alt="Sunucuk: drop a folder in www, open it at blog.test. The dashboard shows five projects and eight running services, next to the quick panel that opens from the tray icon."></a>
</p>

<p align="center">
  <a href="https://github.com/onur-cc/Sunucuk/releases/latest"><img src="docs/img/indir-en.svg" height="54" alt="Download for Windows"></a>
</p>

<p align="center">
  <a href="https://github.com/onur-cc/Sunucuk/releases/latest"><img src="https://img.shields.io/github/v/release/onur-cc/Sunucuk?style=flat-square&label=version&labelColor=181618&color=f0943c" alt="Latest version"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-f0943c?style=flat-square&labelColor=181618" alt="Windows 10 and 11">
  <img src="https://img.shields.io/badge/written%20in-Rust-f0943c?style=flat-square&labelColor=181618&logo=rust&logoColor=white" alt="Written in Rust">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-f0943c?style=flat-square&labelColor=181618" alt="MIT licence"></a>
</p>

<p align="center">
  <a href="README.md">Türkçe</a> · <b>English</b> · <a href="https://onur-cc.github.io/Sunucuk/en/">Website</a> · <a href="docs/GUIDE.md">Guide</a> · <a href="CHANGELOG.md">Changelog</a>
</p>

Sunucuk is a free environment for building Laravel and PHP projects on Windows. The web server, PHP versions, databases, e-mail catcher and queue workers sit in one window, and everything lives in one folder.

## Nine services, one click

<img src="docs/img/acilis-en.webp" width="100%" alt="Start all is pressed; Nginx, three PHP versions, MySQL, PostgreSQL, MongoDB, Mailpit and a Laravel queue turn green one after another.">

Recorded at real speed. Nginx, three PHP versions, MySQL, PostgreSQL, MongoDB, Mailpit and a Laravel queue start together. Turn off the ones you do not need.

## Made for Laravel

<img src="docs/img/laravel-en.webp" width="100%" alt="The Laravel page: projects, artisan commands, a free command line and the project's drivers.">

`migrate`, `seed`, `tinker` and the rest are one click away, and there is a line for your own artisan command. Commands that delete data ask first. The queue, scheduler, Vite and Reverb run in the background with the project's own PHP version, so you do not keep a terminal open for each.

### It tells you why the project will not open

<img src="docs/img/saglik-en.webp" width="100%" alt="Project Health: Composer packages are not installed, APP_KEY is empty, DB_PORT differs in .env. Next to them: Install, Review and Fix all.">

A freshly cloned project usually misses the same things: Composer packages, `APP_KEY`, `.env`, the database, migrations, the storage link. Sunucuk checks them all and fixes most of them with one click. If `.env` has to change, you see the difference first and the old file is kept.

## See the query you run 12 times

<img src="docs/img/izleyici-en.webp" width="100%" alt="The watcher: requests with their time and query count on the left; on the right, a query repeated 12 times and the line in routes/web.php that runs it.">

The watcher lists your Laravel site's requests, SQL queries, `dump()` output, jobs, e-mails and errors as they happen. Slow and repeated (N+1) queries are marked, and a click on the line next to them opens the file there in your editor.

**No package or file is added to your project.** Passwords are hidden, the data stays in memory and is gone when you turn it off.

## The old project on PHP 8.4, the new one on 8.6, both open

<img src="docs/img/siteler-en.webp" width="100%" alt="The Sites page: Laravel, WordPress, React and plain PHP sites; PHP version and HTTPS are chosen on each row.">

Every site runs its own PHP version, all at the same time. `php`, `composer` and `snc artisan` in a terminal follow the project you are in. HTTPS is a switch per site, and `APP_URL` changes with it in Laravel.

<sub>This sample install uses ports 8080 and 8443. Normally they are 80 and 443, so there is no port in the address.</sub>

## Keep what the project needs inside the project

<img src="docs/img/proje-en.webp" width="100%" alt="The project file window: snc.toml with PHP 8.4, extensions, MySQL 8.4, Redis and Mailpit; below it, what has to be done on this computer and the Install and start button.">

`snc.toml` holds the PHP version, extensions, services and workers, and never a password. Commit it, and whoever gets the project types one command:

```powershell
snc up
```

Sunucuk shows what is missing, asks, installs it and starts the project.

## .env stays behind when you push to GitHub

<img src="docs/img/git-en.webp" width="100%" alt="The Git and GitHub window: files to send, commit message, a new private repository on GitHub and the Send to GitHub button.">

Three steps create the repository and send the project. It is private unless you change that. `.env`, keys, database dumps and `vendor` are caught before they are sent, and older commits are searched too. Sunucuk does not keep your password or token and never uses `--force`.

## Backups leave the computer encrypted

<img src="docs/img/yedek-en.webp" width="100%" alt="The Backup page: five projects and a database are backed up, and will be again every day at 13:00.">

Projects and databases are backed up by hand, every day or every week, to your Google Drive, OneDrive or Dropbox folder, an external disk, a network folder or S3-compatible storage. Restoring always uses a new name and never writes over what you have.

## Click the line of the error, land in the editor

<img src="docs/img/kayit-en.webp" width="100%" alt="The Logs page: Laravel entries with their level, and the files and line numbers of the last error on the right.">

Web server, PHP, database and Laravel logs run in one list. A line of a stack trace opens in PhpStorm, VS Code or Cursor. For step debugging, Sunucuk installs Xdebug and writes the `php.ini` and `launch.json` settings.

## Without opening the window

<table>
  <tr>
    <td width="42%" valign="top"><img src="docs/img/panel-en.webp" width="100%" alt="The quick panel from the tray icon: eight shortcuts and a switch for each service."></td>
    <td valign="top"><img src="docs/img/palet-en.webp" width="100%" alt="The command palette: sites and commands in one search box."><br><br>
      <b>Click the tray icon</b> for the quick panel.<br><br>
      <b><code>Ctrl+Alt+Space</code></b> opens the command palette from anywhere: open a project, change PHP, start a service, or type <code>port 3306</code> to see who holds the port.<br><br>
      <b>The right-click menu</b> is yours; choose what goes in it in Settings.</td>
  </tr>
</table>

## The other pages

<table>
  <tr>
    <td width="50%"><a href="docs/img/paketler-en.webp"><img src="docs/img/paketler-en.webp" alt="The Packages page"></a><br><b>Packages.</b> Installed versions, updates, pinning</td>
    <td width="50%"><a href="docs/img/php-en.webp"><img src="docs/img/php-en.webp" alt="The PHP page"></a><br><b>PHP.</b> Versions, extensions, <code>php.ini</code></td>
  </tr>
  <tr>
    <td><a href="docs/img/veritabani-en.webp"><img src="docs/img/veritabani-en.webp" alt="The Database page"></a><br><b>Database.</b> Create, back up, restore, import</td>
    <td><a href="docs/img/servisler-en.webp"><img src="docs/img/servisler-en.webp" alt="The Services page"></a><br><b>Services.</b> Ports, CPU and memory use</td>
  </tr>
</table>

## What is in it

| Area | Choices |
|---|---|
| **Web** | Apache or Nginx, automatic virtual hosts, HTTPS, proxying to Node and Python apps |
| **PHP** | Several versions side by side, Xdebug, phpredis, Imagick, MongoDB and more extensions |
| **Databases** | MySQL, MariaDB, PostgreSQL, MongoDB, Redis, Memcached, Meilisearch |
| **File storage** | SeaweedFS: S3 on your own computer, for trying file uploads in Laravel |
| **Database managers** | phpMyAdmin, Adminer, HeidiSQL, DbGate, DBeaver, MongoDB Compass, Another Redis Desktop Manager, DB Browser for SQLite |
| **Tools** | Composer, Node.js, Bun, Deno, Python, Git, WP-CLI, Symfony CLI, Mailpit |
| **New project** | Laravel with the React, Vue and Livewire kits, WordPress, Symfony, CodeIgniter, CakePHP, Drupal, Slim, Vite, Next.js |
| **Project from a backup** | From an old folder or a `.zip`, `.tar.gz`, `.7z` or `.rar`, with its `.sql` dump |
| **Sharing** | A temporary public address through Cloudflared or ngrok |
| **Interface** | Turkish and English, dark and light |

The download contains only Sunucuk; the rest comes from its own sites when you ask for it. The [guide](docs/GUIDE.md) covers each of them.

## Getting started

1. [Download the latest version](https://github.com/onur-cc/Sunucuk/releases/latest). Run the setup, or unpack the zip into a folder such as `D:\Sunucuk` and start `sunucuk.exe`.
2. Press **Install starter bundle**: it downloads Apache, PHP, MySQL, Mailpit, Composer and Adminer.
3. Press **Start all** and put your project in `www`. `www\blog` is now `http://blog.test`.

### Coming from Laragon

"Move from Laragon" copies your projects, MySQL and MariaDB databases and PHP limits. The Laragon folder is only read and nothing in it changes, so you can try Sunucuk without giving it up.

### If you like the terminal

```powershell
snc new Laravel blog          # new project with its database and .env
snc use php 8.4 blog          # this site uses PHP 8.4
snc https blog on             # turn on HTTPS
snc check blog                # what is missing?
snc watch blog                # requests and queries as they happen
snc publish blog              # send it to a private GitHub repository
```

Most of what the window does, `snc` does too. `snc help` lists it.

## Good to know first

- **The program is not signed.** Windows SmartScreen may warn you the first time. You can compare the file with the SHA-256 value next to it.
- **It is new.** It was developed and tested on one Windows 11 computer, and has not been tried on Windows 10 or on a freshly installed Windows. Keep a separate backup of projects that matter.
- **Horizon and Pail do not work.** Both need the `pcntl` extension, which Windows does not have.
- **`.test` addresses need administrator permission,** because they are written to the hosts file. If you would rather not, set the address pattern to `{name}.localhost`.
- **If you lose the backup password,** the backups cannot be opened, not even by Sunucuk.
- **It is not a live server.** Services listen on your own computer only; opening them to the network is a separate setting.

Sunucuk collects no usage data. It goes online to download packages, look for new versions and do what you ask for.

## When something goes wrong

[Open an issue](https://github.com/onur-cc/Sunucuk/issues/new). `snc report report.txt` puts versions, ports and the last log lines in one file, takes out passwords, keys and your name, and sends it nowhere by itself. Have a look at it before you attach it.

## Building from source

You need Rust (MSVC) and the Visual Studio C++ tools.

```powershell
cargo test
powershell -File scripts/package.ps1
```

The setup and the zip are written to `dist/`.

## Licence

[MIT](LICENSE). Laravel is a trademark of Laravel Holdings Inc.; Sunucuk is not affiliated with it or with Laragon. Service logos belong to their owners and are used only to identify the service (sources: Devicon © konpa, MIT; Simple Icons and gilbarbara/logos, CC0; Mailpit © Ralph Slooten, MIT). Downloaded packages have their own licences and are not distributed with Sunucuk. [Third-party licences](UCUNCU-TARAF-LISANSLARI.md).
