<p align="center">
  <a href="https://onur-cc.github.io/Sunucuk/"><img src="docs/img/kapak-tr.webp" width="100%" alt="Sunucuk: Klasörü www'ye koyun, blog.test'te açılsın. Genel bakış penceresinde beş proje ve sekiz servis çalışıyor, yanında tepsi simgesinden açılan hızlı panel var."></a>
</p>

<p align="center">
  <a href="https://github.com/onur-cc/Sunucuk/releases/latest"><img src="docs/img/indir-tr.svg" height="54" alt="Windows için indir"></a>
</p>

<p align="center">
  <a href="https://github.com/onur-cc/Sunucuk/releases/latest"><img src="https://img.shields.io/github/v/release/onur-cc/Sunucuk?style=flat-square&label=s%C3%BCr%C3%BCm&labelColor=181618&color=f0943c" alt="Son sürüm"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-f0943c?style=flat-square&labelColor=181618" alt="Windows 10 ve 11">
  <img src="https://img.shields.io/badge/Rust%20ile-yaz%C4%B1ld%C4%B1-f0943c?style=flat-square&labelColor=181618&logo=rust&logoColor=white" alt="Rust ile yazıldı">
  <a href="LICENSE"><img src="https://img.shields.io/badge/lisans-MIT-f0943c?style=flat-square&labelColor=181618" alt="MIT lisanslı"></a>
</p>

<p align="center">
  <b>Türkçe</b> · <a href="README.en.md">English</a> · <a href="https://onur-cc.github.io/Sunucuk/">Tanıtım sayfası</a> · <a href="docs/KULLANIM.md">Kullanım rehberi</a> · <a href="SURUM-NOTLARI.md">Sürüm notları</a>
</p>

Sunucuk, Windows'ta Laravel ve PHP geliştirmek için ücretsiz bir ortam. Web sunucusu, PHP sürümleri, veritabanı, e-posta yakalama ve kuyruk işçileri tek pencerede durur. Hepsi tek klasördedir.

## Tek tıkla dokuz servis

<img src="docs/img/acilis-tr.webp" width="100%" alt="Tümünü başlat'a basılıyor; Nginx, üç PHP sürümü, MySQL, PostgreSQL, MongoDB, Mailpit ve Laravel kuyruğu sırayla yeşile dönüyor.">

Kayıt gerçek hızındadır. Nginx, üç ayrı PHP, MySQL, PostgreSQL, MongoDB, Mailpit ve bir Laravel kuyruğu birlikte açılıyor. Hangisini istemiyorsanız kapatırsınız.

## Laravel için yapıldı

<img src="docs/img/laravel-tr.webp" width="100%" alt="Laravel sayfası: projeler, artisan komutları, serbest komut alanı ve projenin sürücü ayarları.">

`migrate`, `seed`, `tinker` ve diğer komutlar tek tık, kendi artisan komutunuz için de alan var. Veri silen komutlar önce sorar. Kuyruk, zamanlayıcı, Vite ve Reverb arka planda projenin kendi PHP sürümüyle çalışır, ayrı terminal açmazsınız.

### Proje neden açılmıyor, siz aramadan söyler

<img src="docs/img/saglik-tr.webp" width="100%" alt="Proje Sağlığı: Composer paketleri kurulu değil, APP_KEY boş, .env dosyasında DB_PORT farklı. Yanlarında Kur, Farkları gör ve Hepsini düzelt düğmeleri var.">

Depodan yeni çekilen projede genelde aynı şeyler eksiktir: Composer paketleri, `APP_KEY`, `.env`, veritabanı, migration, storage bağlantısı. Sunucuk hepsine bakar, çoğunu tek tıkla düzeltir. `.env` değişecekse önce farkı görürsünüz, eskisi saklanır.

## Aynı sorguyu 12 kez attığınızı görün

<img src="docs/img/izleyici-tr.webp" width="100%" alt="İzleyici: solda istekler süre ve sorgu sayısıyla, sağda bir istekte 12 kez tekrarlanan sorgu ve onu çalıştıran routes/web.php satırı.">

İzleyici, Laravel sitenizin isteklerini, SQL sorgularını, `dump()` çıktılarını, işlerini, e-postalarını ve hatalarını canlı listeler. Yavaş ve tekrarlanan (N+1) sorgular işaretlenir, yanındaki satıra tıklayınca dosya editörünüzde orada açılır.

**Projeye paket ya da dosya eklenmez.** Parolalar gizlenir, veriler yalnızca bellekte durur, kapatınca silinir.

## Eski proje PHP 8.4'te, yenisi 8.6'da, ikisi de açık

<img src="docs/img/siteler-tr.webp" width="100%" alt="Siteler sayfası: Laravel, WordPress, React ve sade PHP siteleri; PHP sürümü ve HTTPS her satırda ayrı seçiliyor.">

Her site kendi PHP sürümüyle çalışır, hepsi aynı anda. Terminaldeki `php`, `composer` ve `snc artisan` da içinde bulunduğunuz projenin sürümünü kullanır. HTTPS site site açılır, Laravel'de `APP_URL` birlikte değişir.

<sub>Örnek kurulum 8080 ve 8443 portlarını kullanıyor. Normalde portlar 80 ve 443'tür, adreste port yazmaz.</sub>

## Projenin neye ihtiyacı olduğu projenin içinde yazsın

<img src="docs/img/proje-tr.webp" width="100%" alt="Proje dosyası penceresi: snc.toml içinde PHP 8.4, eklentiler, MySQL 8.4, Redis ve Mailpit; altında bu bilgisayarda yapılacaklar ve Hazırla ve başlat düğmesi.">

`snc.toml` PHP sürümünü, eklentileri, servisleri ve işçileri tutar, parola içermez. Depoya ekleyin; projeyi alan kişi tek komut yazar:

```powershell
snc up
```

Sunucuk eksikleri gösterir, sorar, kurar ve projeyi açar.

## GitHub'a gönderirken .env geride kalır

<img src="docs/img/git-tr.webp" width="100%" alt="Git ve GitHub penceresi: gidecek dosyalar, kayıt mesajı, GitHub'da yeni gizli depo ve GitHub'a gönder düğmesi.">

Üç adımda depo açılır, proje gider. Depo siz değiştirmezseniz gizlidir. `.env`, anahtarlar, veritabanı dökümleri ve `vendor` gönderilmeden önce yakalanır, eski kayıtlarda kalmış olanlar da aranır. Sunucuk parolanızı ya da jetonunuzu saklamaz, `--force` kullanmaz.

## Yedekler bilgisayardan şifreli çıkar

<img src="docs/img/yedek-tr.webp" width="100%" alt="Yedekleme sayfası: beş proje ve bir veritabanı yedeklenmiş, her gün 13.00'te yeniden yedeklenecek.">

Projeler ve veritabanları elle, her gün ya da her hafta yedeklenir. Yer olarak Google Drive, OneDrive ya da Dropbox klasörünüzü, harici diski, ağ klasörünü ya da S3 uyumlu bir depoyu seçersiniz. Geri yükleme hep yeni bir adla kurar, var olanın üstüne yazmaz.

## Hata satırına tıklayın, editörde açılsın

<img src="docs/img/kayit-tr.webp" width="100%" alt="Kayıtlar sayfası: Laravel kayıtları seviyesiyle listeleniyor, sağda son hatanın dosya ve satır numaraları var.">

Web sunucusu, PHP, veritabanı ve Laravel kayıtları tek listede akar. Hata yığınındaki satır PhpStorm, VS Code ya da Cursor'da açılır. Adım adım ayıklamak isterseniz Xdebug'ı kurar, `php.ini` ve `launch.json` ayarlarını yazar.

## Pencereyi açmadan

<table>
  <tr>
    <td width="42%" valign="top"><img src="docs/img/panel-tr.webp" width="100%" alt="Tepsi simgesinden açılan hızlı panel: sekiz kısayol ve servislerin anahtarları."></td>
    <td valign="top"><img src="docs/img/palet-tr.webp" width="100%" alt="Komut paleti: siteler ve komutlar tek arama kutusunda."><br><br>
      <b>Tepsi simgesine tıklayın</b>, hızlı panel açılsın.<br><br>
      <b><code>Ctrl+Alt+Space</code></b> her yerden komut paletini açar: proje aç, PHP değiştir, servis başlat ya da <code>port 3306</code> yazıp portu kimin tuttuğunu gör.<br><br>
      <b>Sağ tık menüsü</b> sizindir, içine ne gireceğini Ayarlar'dan seçersiniz.</td>
  </tr>
</table>

## Diğer sayfalar

<table>
  <tr>
    <td width="50%"><a href="docs/img/paketler-tr.webp"><img src="docs/img/paketler-tr.webp" alt="Paketler sayfası"></a><br><b>Paketler.</b> Kurulu sürümler, güncellemeler, sabitleme</td>
    <td width="50%"><a href="docs/img/php-tr.webp"><img src="docs/img/php-tr.webp" alt="PHP sayfası"></a><br><b>PHP.</b> Sürümler, eklentiler, <code>php.ini</code></td>
  </tr>
  <tr>
    <td><a href="docs/img/veritabani-tr.webp"><img src="docs/img/veritabani-tr.webp" alt="Veritabanı sayfası"></a><br><b>Veritabanı.</b> Oluşturma, yedek, geri yükleme, içe aktarma</td>
    <td><a href="docs/img/servisler-tr.webp"><img src="docs/img/servisler-tr.webp" alt="Servisler sayfası"></a><br><b>Servisler.</b> Port, işlemci ve bellek kullanımı</td>
  </tr>
</table>

## Kutudan ne çıkıyor

| Konu | Seçenekler |
|---|---|
| **Web** | Apache ya da Nginx, otomatik sanal sunucular, HTTPS, Node ve Python uygulamalarına yönlendirme |
| **PHP** | Yan yana birden çok sürüm, Xdebug, phpredis, Imagick, MongoDB ve başka eklentiler |
| **Veritabanı** | MySQL, MariaDB, PostgreSQL, MongoDB, Redis, Memcached, Meilisearch |
| **Dosya deposu** | SeaweedFS: bilgisayarınızda S3, Laravel'de dosya yüklemeyi denemek için |
| **Veritabanı yönetimi** | phpMyAdmin, Adminer, HeidiSQL, DbGate, DBeaver, MongoDB Compass, Another Redis Desktop Manager, DB Browser for SQLite |
| **Araçlar** | Composer, Node.js, Bun, Deno, Python, Git, WP-CLI, Symfony CLI, Mailpit |
| **Yeni proje** | Laravel ile React, Vue ve Livewire kitleri, WordPress, Symfony, CodeIgniter, CakePHP, Drupal, Slim, Vite, Next.js |
| **Yedekten proje** | Eski klasörden ya da `.zip`, `.tar.gz`, `.7z`, `.rar` arşivinden, `.sql` dökümüyle birlikte |
| **Paylaşım** | Cloudflared ya da ngrok ile geçici genel adres |
| **Arayüz** | Türkçe ve İngilizce, koyu ve açık tema |

İndirdiğiniz dosyada yalnızca Sunucuk vardır, bunlar siz isteyince kendi sitelerinden iner. Her birinin ayrıntısı [kullanım rehberinde](docs/KULLANIM.md).

## Başlamak

1. [Son sürümü indirin](https://github.com/onur-cc/Sunucuk/releases/latest). Kurulum dosyasını çalıştırın ya da zip'i `D:\Sunucuk` gibi bir klasöre açıp `sunucuk.exe`'yi başlatın.
2. **Başlangıç paketini kur**'a basın: Apache, PHP, MySQL, Mailpit, Composer ve Adminer iner.
3. **Tümünü başlat**'a basın ve projenizi `www` içine koyun. `www\blog` artık `http://blog.test`.

### Laragon'dan geliyorsanız

"Laragon'dan taşı" projelerinizi, MySQL ve MariaDB veritabanlarınızı ve PHP sınırlarınızı kopyalar. Laragon klasörü yalnızca okunur, içinde hiçbir şey değişmez; denemek için ondan vazgeçmeniz gerekmez.

### Terminali seviyorsanız

```powershell
snc new Laravel blog          # yeni proje, veritabanı ve .env ile
snc use php 8.4 blog          # bu site PHP 8.4 kullansın
snc https blog on             # HTTPS aç
snc check blog                # neyi eksik?
snc watch blog                # istekleri ve sorguları canlı izle
snc publish blog              # GitHub'a gizli depo olarak gönder
```

Pencerede yapılan işlerin çoğu `snc` ile de yapılır, listesi için `snc help`.

## Önceden bilmeniz gerekenler

- **Program imzalı değil.** İlk açılışta Windows SmartScreen uyarı gösterebilir. Dosyayı yanındaki SHA-256 değeriyle karşılaştırabilirsiniz.
- **Yeni bir program.** Tek bir Windows 11 bilgisayarda geliştirildi ve denendi. Windows 10'da ve yeni kurulmuş bir Windows'ta henüz denenmedi. Önemli projelerinizin ayrı bir yedeği olsun.
- **Horizon ve Pail çalışmaz.** İkisi de Windows'ta bulunmayan `pcntl` eklentisini ister.
- **`.test` adresleri yönetici izni ister,** çünkü hosts dosyasına yazılır. İstemezseniz adres kalıbını `{name}.localhost` yapın.
- **Yedek şifresini kaybederseniz** yedekler açılamaz, Sunucuk da açamaz.
- **Canlı sunucu değildir.** Servisler yalnızca kendi bilgisayarınızda dinler, ağa açmak ayrı bir ayardır.

Sunucuk kullanım verisi toplamaz. İnternete paket indirmek, sürümlere bakmak ve sizin istediğiniz işler için bağlanır.

## Bir şey ters giderse

[Sorun bildirin](https://github.com/onur-cc/Sunucuk/issues/new). `snc report rapor.txt` sürümleri, portları ve son kayıtları tek dosyada toplar; parolaları, anahtarları ve adınızı çıkarır, hiçbir yere kendisi göndermez. Dosyayı eklemeden önce bir göz atın.

## Kaynaktan derlemek

Rust (MSVC) ve Visual Studio C++ araçları gerekir.

```powershell
cargo test
powershell -File scripts/package.ps1
```

Kurulum dosyası ve zip `dist/` içine yazılır.

## Lisans

[MIT](LICENSE). Laravel, Laravel Holdings Inc. markasıdır; Sunucuk'un onunla ve Laragon ile bağlantısı yoktur. Servis logoları sahiplerine aittir, yalnızca servisi göstermek için kullanılır (kaynaklar: Devicon © konpa, MIT; Simple Icons ve gilbarbara/logos, CC0; Mailpit © Ralph Slooten, MIT). İndirilen paketler kendi lisanslarına tabidir ve Sunucuk ile dağıtılmaz. [Üçüncü taraf lisansları](UCUNCU-TARAF-LISANSLARI.md).
