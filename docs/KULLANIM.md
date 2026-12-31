# Sunucuk kullanım rehberi

Windows için taşınabilir, ücretsiz yerel geliştirme ortamı. Laravel ve PHP odaklı, Rust ile yazıldı.
Tanıtım, ekran görüntüleri ve son sürüm: https://github.com/onur-cc/Sunucuk

*English guide: https://github.com/onur-cc/Sunucuk/blob/main/docs/GUIDE.md*

## Başlarken

1. Kurulum dosyasını çalıştırın ya da zip'i `D:\Sunucuk` gibi yazılabilir bir klasöre açın (`Program Files` olmasın; boşluk ve Türkçe harf çalışır ama sade bir yol daha güvenlidir) ve `sunucuk.exe`'yi çalıştırın.
2. **Başlangıç paketini kur**'a basın ya da var olan bir `bin` klasörünü bağlayın (ör. `C:\laragon\bin`; oraya hiçbir şey yazılmaz).
3. **Tümünü başlat**'a basın. `www` içine koyduğunuz her klasör `klasor-adi.test` adresinde açılır.

`.test` adresleri hosts dosyasına yazıldığı için site listesi değiştiğinde Windows yönetici izni ister. İzin vermek istemiyorsanız Ayarlar'da adres kalıbını `{name}.localhost` yapın.

## Laravel

- **Yeni proje:** Laravel, React, Vue veya Livewire başlangıç kiti. `.env`, veritabanı, migration ve storage bağlantısı hazır gelir.
- **Proje sağlığı:** PHP sürümü, eklentiler, Composer, `APP_KEY`, `.env`, veritabanı, migration, storage, önbellek ve ön yüz kontrol edilir; sorunlar tek tıkla düzelir. `.env` değişmeden önce farklar gösterilir ve eskisi `backup/env` içine alınır. Uzak sunucu gösteren veritabanı, Redis ve e-posta ayarlarına dokunulmaz.
- **Arka plan işçileri:** kuyruk, zamanlayıcı, Vite ve Reverb. İstenirse servislerle birlikte açılır. HTTPS açıkken Vite da aynı sertifikayı kullanır.
- **Artisan:** sık komutlar, serbest komut alanı, Tinker, Pint ve testler. Veri silen komutlar önce sorar.
- **Diğer:** okunaklı `laravel.log`, Xdebug ve phpredis kurulumu, Meilisearch, Mailpit, PhpStorm / VS Code / Cursor ile açma.

Horizon ve Pail Windows'ta bulunmayan `pcntl` eklentisini istediği için desteklenmez.

Terminalde `php`, `composer` ve `snc artisan` bulunduğunuz projenin PHP sürümüyle çalışır. `snc check` ve `snc fix` aynı kontrolü komut satırından yapar.

## Özellikler

| Konu | Ne yapar |
|---|---|
| Web | Apache, Nginx, otomatik sanal sunucular, HTTPS (yerel sertifika otoritesi), uygulamaya yönlendirme (Node, Python…) |
| PHP | Yan yana birden çok sürüm, site başına sürüm, eklenti ve php.ini yönetimi |
| Veritabanı | MySQL, MariaDB, PostgreSQL, MongoDB, Redis, Memcached, Meilisearch; oluşturma, yedekleme, geri yükleme, içe aktarma, parola. Var olan bir veritabanının üzerine yazmadan önce sorar ve yedeğini alır |
| Veritabanı yönetimi | phpMyAdmin, Adminer, HeidiSQL, DbGate, DBeaver, MongoDB Compass. Birden çoğu kuruluysa Veritabanı sayfasındaki düğmenin yanındaki oktan seçersiniz, seçiminiz hatırlanır. Another Redis Desktop Manager ve DB Browser for SQLite Paketler sayfasından açılır |
| Dosya deposu | SeaweedFS bu bilgisayarda S3 gibi çalışır (port 8333, anahtar `sunucuk`, gizli anahtar `sunucuk-secret`). Projede `league/flysystem-aws-s3-v3` varsa ".env eşitle" adresi ve anahtarı yazar; gerçek bir hesabın anahtarına dokunmaz. Bucket ilk yüklemede kendiliğinden oluşur |
| PHP eklentileri | Xdebug, phpredis, Imagick, MongoDB, APCu, Memcached, PCOV, SQL Server. SQL Server için Microsoft'un ODBC sürücüsü de gerekir |
| Araçlar | Node.js, Bun, Deno, Python, Composer, Git, WP-CLI (`wp`), Symfony CLI (`symfony`), Mailpit (e-posta yakalama) |
| Hızlı proje | Laravel ve başlangıç kitleri, WordPress, Symfony, CodeIgniter, CakePHP, Drupal, Slim, Vite, Next.js, Git; `etc/quickapps.toml` ile genişler |
| Sürüm seçimi | Yeni proje en güncel sürümle açılır; Laravel, WordPress, Symfony, Drupal, Vite, Next.js gibi şablonlarda eski sürüm de seçilebilir. Sürüme uygun PHP kendiliğinden ayarlanır, kurulu değilse indirilir. `snc versions Laravel`, `snc new Laravel blog --version=12`. Composer, güvenlik açığı bilinen eski sürümleri (ör. Laravel 11 ve öncesi) kurmaz; pencerede izin verilirse ya da `--insecure` yazılırsa kurulur |
| Yedekten proje | Eski projenin klasörü ya da `.zip`, `.tar.gz`, `.7z`, `.rar` arşivi: tür, sürüm, gereken PHP ve `.sql` / `.sql.gz` dökümü tanınır. Döküm her zaman yeni bir veritabanına girer, `.env` ya da `wp-config.php` yerele uyarlanır; canlı veritabanı ve e-posta sunucusu bağlantısı kesilir. Yedeğe dokunulmaz. `snc restore yedek.zip` yalnızca bakar, `snc restore yedek.zip blog` projeyi oluşturur |
| Proje dosyası | Projenin içindeki `snc.toml` PHP sürümünü, eklentileri, servisleri, HTTPS'i ve Laravel yardımcılarını tutar; parola içermez. `snc init` yazar, `snc up` okur: eksikleri gösterir, sorup kurar, projeyi başlatır. Siteler sayfasında "Proje dosyası" |
| Hata ayıklama | "Adım adım hata ayıkla" Xdebug'ı projenin PHP'sine kurar, php.ini'yi ve VS Code'un `launch.json` dosyasını ayarlar (var olan ayarlar kalır). PhpStorm ayar istemez. Yalnızca siz isteyince devreye girer. `snc xdebug on blog` kurar, `snc xdebug blog` yalnızca durumu gösterir |
| Laravel izleyici | İzleyici sayfası seçtiğiniz Laravel sitesinin isteklerini, artisan komutlarını ve kuyruk işlerini canlı gösterir: SQL sorguları, yavaş ve tekrarlanan (N+1) sorgular, `dump()`, hatalar, kayıtlar, e-postalar. Tıklayınca kodun o satırı açılır. Projeye dosya eklenmez, parolalar gizlenir, veriler yalnız bellekte durur ve kapatınca silinir. Terminalde `snc watch blog` |
| Laragon'dan geçiş | "Laragon'dan taşı": projeleri, MySQL/MariaDB veritabanlarını ve daha yüksek olan PHP sınırlarını kopyalar. Laragon yalnızca okunur, hiçbir dosyası değişmez; veritabanları geçici bir kopya üzerinden alınır. Önce Laragon'da MySQL durdurulur. Laravel ve WordPress ayarları uyarlanır. `snc laragon` listeler, `snc laragon C:\laragon --all` taşır |
| Git ve GitHub | Siteler sayfasında "GitHub'a gönder, Git": üç adımda depo açar ve projeyi gönderir. Depo varsayılan olarak gizlidir. `.env`, anahtarlar, veritabanı dökümleri ve `vendor` gönderilmeden önce yakalanır, geçmiş kayıtlar da aranır. Sonrasında kaydet, gönder, al, dal değiştir. Oturumu Git'in kendi penceresi açar, Sunucuk parola ya da jeton saklamaz; `--force` kullanmaz. `snc git blog`, `snc publish blog` |
| Bulut yedekleme | Projeler ve veritabanları bilgisayardan çıkmadan şifrelenir (XChaCha20-Poly1305, Argon2id) ve seçtiğiniz yere gider: Google Drive, OneDrive ya da Dropbox klasörü, harici disk, ağ klasörü veya S3 uyumlu depo (Amazon S3, Cloudflare R2, Backblaze B2, Wasabi, MinIO). Elle, her gün ya da her hafta; değişmeyen proje yeniden gönderilmez, eskiler sayıya göre silinir. Geri yükleme her zaman yeni bir adla kurar, var olanın üstüne yazmaz. Yedekleme sayfasından ya da `snc backup` ile |
| Paylaşım | Cloudflared veya ngrok ile geçici genel adres |
| Otomasyon | `etc/Procfile` (ek süreçler), `etc/crontab` (Sunucuk açıkken çalışır), `snc` komut satırı |
| Windows | Tepsi menüsü, Windows ile başlama, PATH'e tek klasörle ekleme, terminal |
| HTTPS | Her sitenin kendi anahtarı vardır; Siteler sayfasından ya da `snc https blog on` ile açılır. Laravel projesinde `APP_URL` de güncellenir. Ayarlar'daki seçenek, kendi seçimi olmayan siteler içindir |
| Çoklu PHP | Her site kendi PHP sürümüyle, hepsi aynı anda çalışır; terminal, Composer ve artisan da projenin sürümünü kullanır. Siteler sayfasından ya da `snc use php 8.4 blog` ile seçilir. Her sürümün portu kalıcıdır |
| Laravel ve PHP uyumu | Projedeki Laravel sürümünün desteklemediği kadar yeni bir PHP seçiliyse (ör. Laravel 12 + PHP 8.6) uyarı çıkar, tek tıkla kurulu uygun sürüme geçer. Yeni Laravel projeleri uygun PHP ile açılır |
| Güncellemeler | Açılışta ve 12 saatte bir kurulu paketlerin kendi kaynaklarına sorulur. Aynı serideki güncelleme (8.3.33 → 8.3.38) `php.ini`, eklentiler ve site seçimleriyle birlikte taşınır. Yeni üst sürüm (PHP 8.7 gibi) yalnızca haber verilir ve eskisinin yanına kurulur. `snc updates` ile de bakılır, Ayarlar'dan kapatılır |
| Sorun bildirme | Bir şey çalışmadığında sürümleri, portları, ayarları ve kayıtların son satırlarını tek metin dosyasında toplar. Parolalar, anahtarlar, `.env` değerleri, e-postalar, kullanıcı ve bilgisayar adı çıkarılır; site adları ve SQL değerleri isterseniz kalır. Kaydetmeden önce her satırını gösterir, hiçbir yere göndermez. Ayarlar'dan, hata penceresinden ya da `snc report` ile |
| Sunucuk'un güncellenmesi | Yeni sürüm bildirimlerde çıkar, siz tıklamadan kurulmaz. Paketin imzası ve SHA-256 değeri denetlenir; yeni sürüm açılmazsa eskisi geri gelir. `snc self-update` yalnızca bakar, `--yes` ile kurar |
| Kurma ve kaldırma | Setup yalnızca sizin hesabınıza kurar. Üzerine kurunca projeler, veritabanları ve ayarlar kalır; kaldırırken de siz işaretlemedikçe silinmez. Sessiz kurulum: `/S /D=C:\Sunucuk` |
| Kayıtlar | Web sunucusu, PHP, veritabanı ve Laravel kayıtları tek listede; servise, seviyeye ve zamana göre süzülür, olay sabitlenir. Hata yığınındaki satır editörde açılır |
| Kaynak kullanımı | Her servisin CPU ve bellek kullanımı Servisler ve PHP sayfalarında |
| Hızlı erişim | Tepsi simgesine sol tık: hızlı panel. Sağ tık: menü. Çift tık: pencere. Görev çubuğu düğmesine sağ tık: projeler ve komutlar (Jump List). `Ctrl+Alt+Space`: her yerden komut paleti (proje aç, PHP değiştir, servis başlat, `port 3306` yaz). Üç menü ve kısayol Ayarlar → Görev Çubuğu ve Kısayollar bölümlerinden değiştirilir |
| Canlı simge | Gri: kapalı, sarı: işlem sürüyor, yeşil: çalışıyor, kırmızı: bir servis kendiliğinden durdu ya da son işlem başarısız |
| Dışarıdan komut | `sunucuk.exe --do <komut>`, örneğin `--do start`, `--do site:blog`, `--do svc:redis`. Açık olan kopyaya iletilir |

## Klasörler

`www` projeler · `bin` paketler · `data` veritabanları · `etc` ayarlar · `logs` kayıtlar · `backup` yedekler

`etc/apache2/sites` ve `etc/nginx/sites` içindeki `auto.*.conf` dosyaları her yenilemede yeniden yazılır. Birini elle düzenlemek için adındaki `auto.` kısmını silin; Sunucuk o dosyaya bir daha dokunmaz.

## Güvenlik

- Servisler yalnızca `127.0.0.1` / `::1` üzerinde dinler. Ağ erişimi Ayarlar'dan ayrıca açılır.
- Paketler projelerin kendi sitelerinden HTTPS ile iner. Yayıncı SHA-256 veriyorsa doğrulanır; Apache, Nginx, MySQL, PostgreSQL, Python, ngrok, DB Browser for SQLite ve Xdebug dışındaki PHP eklentileri için Sunucuk yalnızca HTTPS'e güvenir.
- Bulut yedeklerinin şifresi ve hizmet anahtarları `etc/backup.secret` içinde, Windows hesabınıza kilitli durur. **Yedek şifresi kaybolursa yedekler açılamaz; Sunucuk da açamaz.** Şifreyi bu bilgisayarın dışında bir yerde saklayın.
- Yerel sertifika otoritesinin anahtarı (`etc/ssl/sunucuk-ca.key`) bu bilgisayara özeldir. Paylaşmayın.
- Yerel geliştirme içindir, canlı sunucuda kullanmayın.

## Lisans

Sunucuk MIT lisanslıdır. Laravel, Laravel Holdings Inc. markasıdır; Sunucuk onunla bağlantılı değildir. Uygulamadaki servis logoları sahiplerine aittir ve yalnızca servisi göstermek için kullanılır (kaynaklar: Devicon © konpa, MIT; Simple Icons ve gilbarbara/logos, CC0; Mailpit © Ralph Slooten, MIT). İndirilen paketler (PHP, Apache, MySQL…) kendi lisanslarına tabidir ve Sunucuk ile birlikte dağıtılmaz. Sunucuk bağımsız bir projedir; Laragon ile bağlantısı yoktur.
