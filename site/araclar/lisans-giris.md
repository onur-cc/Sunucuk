# Üçüncü taraf lisansları

Sunucuk MIT lisanslıdır. Programın içinde başkalarının yazdığı {{CRATES}} Rust paketi, beş yazı tipi dosyası ve servisleri gösteren logolar vardır. Bu dosya onların lisanslarını ve telif satırlarını taşır; **program dağıtılırken onunla birlikte verilmelidir**.

Bu dosyayı `lisanslar.mjs`, `Cargo.lock` içindeki sürümlerden üretir (Sunucuk {{VERSION}}, Windows x64). Bağımlılıklar değişince yeniden üretin:

```
node lisanslar.mjs <proje klasörü>                                      yalnızca denetler
node lisanslar.mjs <proje klasörü> --write UCUNCU-TARAF-LISANSLARI.md   dosyayı yeniden yazar
```

1–4. bölümler elle yazıldı (`lisans-giris.md`) ve hukuki görüş değildir.

## 1. Sonuç

| Lisans | Paket |
|---|---|
{{COUNTS}}

Bir paket birden çok lisans taşıyorsa her satırda sayılır. Paket seçenek sunuyorsa (örneğin "MIT OR Apache-2.0") Apache-2.0 seçildi. Hepsi serbest (permissive) lisanslardır.

- **GPL, LGPL, AGPL ya da MPL uygulanan paket yok.** `self_cell` "Apache-2.0 OR GPL-2.0-only" der; Apache-2.0 seçildiği için GPL uygulanmaz.
- **Metnin programla verilmesi gerekir.** MIT, ISC, BSD, Apache-2.0, Unicode, CDLA ve yazı tipi lisansları bunu ister (Boost ve zlib yalnızca kaynak kodda). Bugün `scripts/package.ps1` zip'e yalnızca `README.md` ve `LICENSE` koyuyor; bu dosya da eklenmeli.
- **Derlemede kullanılıp programa girmeyenler** (`resvg`, `image`, `winresource`, makro paketleri) listede yoktur.
- **Rust standart kütüphanesi** de programın içindedir (MIT ya da Apache-2.0, © The Rust Project Contributors). Kendi bileşenlerinin tam listesi Rust ile gelen `COPYRIGHT-library.html` dosyasındadır.

## 2. Programa gömülü yazı tipleri

egui bunları kendisiyle getirir. Pencere yazıları önce Windows'un Segoe UI ve Consolas tipleriyle çizilir; onlar `C:\Windows\Fonts` klasöründen okunur, dağıtılmaz. Segoe Fluent Icons için de aynısı geçerlidir.

| Yazı tipi | Lisans | Not |
|---|---|---|
| Hack Regular | MIT ve Bitstream Vera | "Bitstream" ve "Vera" adları değiştirilmiş sürümde kullanılamaz; değiştirilmedi |
| Ubuntu Light | Ubuntu Font Licence 1.0 | Metni programla verilmeli |
| Noto Emoji | SIL Open Font License 1.1 | Metni programla verilmeli, tek başına satılamaz |
| emoji-icon-font, egui-icons | MIT, © 2014 John Slegers | İçinde Android, Apple, Windows ve GitHub işaretleri var; Sunucuk bunları göstermiyor |

## 3. Logolar ve adlar

`src/assets/logos` içindeki 22 logo yalnızca hangi servisin gösterildiğini belirtir. İki ayrı hak vardır: **çizimin telifi** (dosyanın alındığı yerin lisansı) ve **marka hakkı** (logonun sahibinin). Çizimin MIT ya da CC0 olması marka izni vermez.

Çizimlerin kaynağı `src/assets/logos/README.md` dosyasından alındı:

- [Devicon](https://github.com/devicons/devicon), MIT, Copyright (c) 2015 konpa: apache, cloudflared, composer, git, laravel, mariadb, mongodb, mysql, nodejs, php, postgresql, python, redis
- [Mailpit](https://github.com/axllent/mailpit), MIT, © Ralph Slooten: mailpit
- [Simple Icons](https://github.com/simple-icons/simple-icons), CC0: adminer, nginx, ngrok
- [gilbarbara/logos](https://github.com/gilbarbara/logos), CC0: meilisearch, memcached
- Sunucuk için çizildi: react, wordpress, vscode

Devicon ve Mailpit için gereken MIT metni 6. bölümdeki MIT metinleriyle aynıdır.

**Bu bilgisayarda internet kullanılmadan hazırlandı.** Aşağıdaki "bilinen" sütunu genel bilgidir; sahiplerin güncel kural sayfaları açılıp doğrulanmadı.

| Logo | Sahibi | Bilinen | Karar |
|---|---|---|---|
| php | Colin Viebrock (çizim), The PHP Group | Logo **CC BY-SA 4.0** olarak yayımlanır: ad belirtmek gerekir | **Atıf ekleyin**, sayfayı doğrulayın |
| git | Jason Long (çizim), Software Freedom Conservancy (marka) | Logo **CC BY 3.0** olarak yayımlanır: ad belirtmek gerekir | **Atıf ekleyin**, sayfayı doğrulayın |
| vscode | Microsoft | Ürün simgeleri marka kurallarına bağlıdır; elle benzerini çizmek izin sayılmaz | **Karar gerekli:** izin sayfasına bakın ya da genel bir düzenleyici simgesi kullanın |
| mysql | Oracle | Logo kullanımı için kuralları sıkıdır, adı düz yazı kullanmak daha rahattır | **Karar gerekli** |
| mongodb, redis | MongoDB Inc., Redis Ltd. | Marka kuralları logoyu sınırlar | **Karar gerekli** |
| wordpress | WordPress Foundation | Adın ve logonun ürünü göstermek için kullanımına genelde izin verir | Elle çizimi asıl dosyayla değiştirin |
| react | README'de Meta Platforms, Inc. | Projenin bir vakfa geçtiği duyurulmuştu; sahibi değişmiş olabilir | Sahibini doğrulayın, asıl dosyayla değiştirin |
| laravel | Laravel Holdings Inc. | README'de "bağlantılı değildir" notu var | Notu programda ve sitede tutun |
| apache, nginx, nodejs, python, postgresql, mariadb, composer | Apache Software Foundation, F5, OpenJS Foundation, Python Software Foundation, PostgreSQL Community Association, MariaDB, Composer | Ürünü göstermek için kullanım yaygındır, kural sayfaları vardır | Kısa bir kontrol yeter |
| cloudflared, ngrok, meilisearch, memcached, adminer, mailpit | Cloudflare, ngrok, Meilisearch, Memcached projesi, Jakub Vrána, Ralph Slooten | Belirli bir engel bilinmiyor | Kısa bir kontrol yeter |

Genel yol: logoyu değiştirmeden, küçük ve yalnızca servisin yanında kullanmak; kendi logonuzdan daha öne çıkarmamak; bağlantı ya da destek izlenimi vermemek. Sahibi itiraz ederse o logoyu harfli bir simgeyle değiştirmek tek dosyalık iştir.

Tanıtım sayfası bu logoları ayrıca kullanmaz; yalnızca programın ekran görüntülerinde görünürler.

Sunucuk'un kendi maskotu ve yazı logosu `Sunucuk-Logo-Pack` paketindendir. Paketin notu çizimin nasıl üretildiğini tam söylemiyor; "Sunucuk" adı ve maskot için marka araştırması (TÜRKPATENT) yol haritasında bekliyor.

## 4. Sunucuk'un indirdiği programlar

Bunlar Sunucuk'un içinde **yoktur ve onunla dağıtılmaz**. Kullanıcı isteyince doğrudan kendi yayıncısından iner ve kendi lisansına tabidir. Lisans sütunu programdaki `src/core/facts.rs` dosyasındandır, işaretli (*) satırlar genel bilgidir.

| Program | Nereden | Lisans |
|---|---|---|
| PHP | downloads.php.net | 8.6 ve sonrası BSD-3-Clause, öncesi PHP License 3.01 |
| Apache | apachelounge.com | Apache-2.0 |
| Nginx | nginx.org | BSD-2-Clause |
| MySQL | cdn.mysql.com | GPL-2.0 |
| MariaDB | downloads.mariadb.org | GPL-2.0 |
| PostgreSQL | get.enterprisedb.com | PostgreSQL License |
| MongoDB | mongodb.org | SSPL-1.0 (açık kaynak sayılmaz) |
| Redis | github.com/redis-windows | 8.0 ve sonrası RSALv2 / SSPLv1 / AGPLv3, 7.4 RSALv2 / SSPLv1, öncesi BSD-3-Clause |
| Mailpit, Meilisearch, Node.js, Composer | GitHub, nodejs.org, getcomposer.org | MIT |
| Python | nuget.org | PSF-2.0 |
| Git (MinGit), HeidiSQL | GitHub | GPL-2.0 |
| Adminer | GitHub | Apache-2.0 / GPL-2.0 |
| cloudflared | GitHub | Apache-2.0 |
| ngrok | equinox.io | Kapalı kaynak |
| Xdebug * | xdebug.org | Xdebug License |
| phpredis * | downloads.php.net | PHP License |
| Kök sertifikalar (cacert.pem) * | curl.se | MPL-2.0 (Mozilla verisi) |

Memcached yalnızca kullanıcının verdiği zip'ten kurulur (BSD-3-Clause). Yeni projeler (Laravel, WordPress, Symfony…) Composer, npm ya da wordpress.org üzerinden iner ve kendi lisanslarını taşır.

Bir programı ileride zip'e ya da kurulum dosyasına **koyarsanız** durum değişir: MySQL, MariaDB, Git ve HeidiSQL için GPL'in kaynak kod koşulu, MongoDB ve Redis için kendi koşulları başlar.
