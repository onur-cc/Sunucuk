# Sunucuk 1.1

31 Aralık 2026 · [English](https://github.com/onur-cc/Sunucuk/blob/main/CHANGELOG.md)

Windows'ta Laravel ve PHP geliştirmek için taşınabilir, ücretsiz bir ortam. Henüz az sayıda bilgisayarda denendi; önemli projelerinizin ayrı bir yedeği olsun.

## 1.1'de yeni

- **phpMyAdmin:** MySQL ve MariaDB için. Tarayıcıda parola sormadan açılır, yalnızca bu bilgisayardan girilir.
- **Veritabanı programları:** DbGate, DBeaver, MongoDB Compass, Another Redis Desktop Manager ve DB Browser for SQLite. Veritabanı sayfası hangisini kullandığınızı hatırlar.
- **SeaweedFS:** bilgisayarınızda S3. Laravel'de dosya yüklemeyi bulut hesabı açmadan denersiniz; ".env eşitle" adresi ve anahtarı yazar, gerçek bir hesabın anahtarına dokunmaz.
- **WP-CLI ve Symfony CLI:** terminalde `wp` ve `symfony`. Bulunduğunuz projenin PHP sürümünü kullanırlar.
- **Bun ve Deno:** Node.js'in yanında.
- **PHP eklentileri:** Imagick, MongoDB, APCu, Memcached, PCOV ve SQL Server.

Hiçbiri başlangıç paketinde yok, istediğinizi Paketler sayfasından kurarsınız.

**Düzeltildi:** Web sunucusu çalışırken kurulan Adminer yeniden başlatana kadar açılmıyordu. Adminer artık yalnızca `localhost` adresinde yanıt verir.

## Neler var

**Siteler.** `www` içine koyduğunuz klasör `klasor-adi.test` adresinde açılır. Apache ya da Nginx, site başına HTTPS, site başına PHP sürümü. Farklı PHP sürümleri aynı anda çalışır.

**Laravel.** Yeni proje (React, Vue ve Livewire kitleri de var), proje sağlığı kontrolü ve tek tıkla düzeltme, artisan komutları, arka planda kuyruk, zamanlayıcı, Vite ve Reverb, okunaklı `laravel.log`. `.env` değişmeden önce fark gösterilir, eskisi saklanır.

**Veritabanı ve servisler.** MySQL, MariaDB, PostgreSQL, MongoDB, Redis, Memcached, Meilisearch, Mailpit. Veritabanı oluşturma, yedekleme, geri yükleme ve içe aktarma.

**Proje dosyası.** `snc.toml` projenin PHP sürümünü, eklentilerini ve servislerini tutar. Projeyi alan kişi `snc up` yazar.

**Hata ayıklama.** Xdebug kurulur, `php.ini` ve VS Code ayarı yazılır. Servis, PHP ve Laravel kayıtları tek listede; hata satırı editörde açılır.

**Canlı izleyici.** Seçtiğiniz Laravel sitesinin istekleri, SQL sorguları, `dump()` çıktıları, işleri, e-postaları ve hataları canlı listelenir; yavaş ve tekrarlanan sorgular işaretlenir. Projeye paket ya da dosya eklenmez. Laravel 10, 11, 12 ve 13 ile denendi.

**Git ve GitHub.** Proje üç adımda GitHub'a gider, depo varsayılan olarak gizlidir. `.env`, anahtarlar ve dökümler gönderilmeden önce yakalanır.

**Şifreli yedek.** Projeler ve veritabanları bilgisayarda şifrelenir; bulut klasörünüze, harici diske, ağa ya da S3 uyumlu depoya gider. Elle, her gün ya da her hafta.

**Laragon'dan taşıma.** Projeler, veritabanları ve PHP sınırları kopyalanır.

**Yedekten proje.** Eski projenin klasöründen ya da arşivinden, `.sql` dökümüyle birlikte.

Bunlara ek olarak: WordPress, Symfony, Drupal, Next.js ve başka hazır şablonlar, tepsi menüsü, her yerden açılan komut paleti, `snc` komut satırı, Türkçe ve İngilizce arayüz, koyu ve açık tema.

## Gerekenler

- 64 bit Windows 10 ya da 11. Sunucuk tek bir Windows 11 bilgisayarda geliştirildi ve denendi; yeni kurulmuş bir Windows'ta ve Windows 10'da henüz denenmedi. ARM için ayrı sürüm yok.
- PHP, Apache ve MySQL için Microsoft Visual C++ çalışma zamanı, x64. Eksik ya da eskiyse Sunucuk söyler ve Microsoft'un sayfasını açar; kendisi kurmaz.
- Yazılabilir, sade bir klasör: `D:\Sunucuk` gibi. `Program Files` olmaz; yolda boşluk ve ş, ı, ğ gibi harfler çalışır, yine de sade bir yol başka araçlarla sorun çıkarmaz. Kurulum programı sade yol ister.
- Paketler için internet ve yer. Başlangıç paketi yaklaşık 350 MB'tır.

## Kurmak

1. `sunucuk-1.1.0-setup.exe`'yi çalıştırın ya da zip'i bir klasöre açıp `sunucuk.exe`'yi başlatın. Program imzalı olmadığı için SmartScreen uyarı gösterebilir.
2. "Başlangıç paketini kur"a basın.
3. "Tümünü başlat"a basın.

İsterseniz önce dosyayı doğrulayın. PowerShell'de `Get-FileHash sunucuk-1.1.0-win-x64.zip` yazıp sonucu yanındaki `.sha256` dosyasıyla karşılaştırın.

## Laragon'dan geçmek

1. Laragon'da MySQL'i durdurun. Çalışırken kopya alınmaz.
2. Sunucuk'ta yeni proje penceresinden ya da komut paletinden "Laragon'dan taşı"yı açın.
3. Projeleri, veritabanlarını ve isterseniz PHP sınırlarını seçin. Pencere ne kadar yer gerektiğini gösterir.
4. "Kopyala"ya basın, bitince projeleri Sunucuk'ta deneyin.

Laragon yalnızca okunur; içindeki hiçbir dosya değişmez. Laravel ve WordPress ayarları yeni veritabanına göre uyarlanır, diğer türlerde ayarı siz kontrol edin. Aynı adda bir proje varsa yenisi başka adla yanına kopyalanır. PostgreSQL ve MongoDB verisi ile elle yazdığınız sanal sunucu dosyaları taşınmaz.

Terminalde `snc laragon` yalnızca listeler, `snc laragon C:\laragon --all` taşır.

## Bilinen sınırlar

- Laravel Horizon ve Pail Windows'ta çalışmaz; ikisi de `pcntl` eklentisini ister.
- `.test` adresleri hosts dosyasına yazılır. Site listesi değişince yönetici izni istenir. İstemezseniz Ayarlar'da adres kalıbını `{name}.localhost` yapın.
- HTTPS için tarayıcının güvenmesi, Ayarlar > Gelişmiş'te sertifikayı bir kez güvenilenlere eklemenize bağlıdır.
- 80, 443 ya da 3306 portu başka bir programdaysa ilgili servis açılmaz. Laragon açıkken bu olur; birini kapatın ya da portu değiştirin.
- S3 uyumlu yedekleme gerçek bir S3 sunucusuyla (SeaweedFS, aynı bilgisayarda) denendi; Amazon S3, Cloudflare R2, Backblaze B2 ve Wasabi hesaplarıyla henüz denenmedi. İlk yedekten sonra bir geri yükleme deneyin.
- **Yedek şifresi kaybolursa yedekler açılamaz.** Sunucuk da açamaz.
- `.7z` ve `.rar` arşivleri Windows'un kendi aracıyla açılır; eski Windows sürümlerinde açılmayabilir. O zaman klasöre kendiniz açıp klasörü seçin.
- Yeni Sunucuk sürümü bildirimlerde çıkar, siz tıklamadan kurulmaz.
- İzleyici `artisan serve` ve Octane ile açılan siteleri görmez.
- Apache, Nginx, MySQL, PostgreSQL, Python, ngrok, DB Browser for SQLite ve Xdebug dışındaki PHP eklentileri için yayıncı kontrol değeri alınmaz; indirme yalnızca HTTPS ile korunur.
- Yerel geliştirme içindir, canlı sunucuda kullanmayın.

## Kaldırmak

Kurulum dosyasıyla kurduysanız Windows'un yüklü uygulamalar listesinden kaldırın. Siz işaretlemedikçe projeler, veritabanları, yedekler ve ayarlar klasörde kalır.

Zip'ten açtıysanız önce Sunucuk'un Windows'a yazdıklarını geri alın: Ayarlar'da "Windows ile başla" ve "Araçları PATH'e ekle"yi kapatın, sertifikayı kaldırın, "hosts dosyasını yönet"i kapatıp site adreslerini temizleyin (`snc hosts`). Sonra Sunucuk'tan çıkıp klasörü silin. **`www` projelerinizi, `data` veritabanlarınızı içerir;** önce onları alın.

## Sorun bildirmek

https://github.com/onur-cc/Sunucuk/issues adresinden "New issue" ile yazın.

Şunları yazın:

- Ne yaptınız, ne bekliyordunuz, ne oldu.
- Sunucuk sürümü (pencerenin sol altında) ve Windows sürümü (`winver`).
- İlgili paketlerin sürümleri: `snc status`.
- Ayarlar > Genel'deki "Sorun bildir" ile kaydettiğiniz dosya. Parolalar, anahtarlar ve adlar çıkarılır, ama serbest metindeki kişi adları tanınmaz; göndermeden önce okuyun.

`.env` dosyanızı, `etc/backup.secret` dosyasını ve `etc/ssl/sunucuk-ca.key` anahtarını kimseye göndermeyin.

## Lisans

Sunucuk MIT lisanslıdır. İçindeki paketlerin lisansları `UCUNCU-TARAF-LISANSLARI.md` dosyasındadır.
