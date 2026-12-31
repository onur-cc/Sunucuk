# Sunucuk'u Google'a kaydetmek

Sunucuk'taki "Google Drive" seçeneği, uygulama Google'a kaydedilene kadar hiçbir yerde görünmez. Kaydı bir kez siz yaparsınız; Sunucuk'u kullananların bir şey yapması gerekmez, onlar yalnızca "Google ile bağlan"a basar.

> Bu yazı Google'ın sayfalarına bakılmadan, bilinenlerle hazırlandı. Menü adları değişmiş olabilir.
> **[BAK]** yazan yerleri Google'ın sayfasında kendiniz kontrol edin.

## Neler gerekecek

- Bir Google hesabı. Projenin sahibi bu hesap olur. Hesap kaybolursa kayıt da kaybolur; iki adımlı doğrulamayı açın.
- Herkese açık bir tanıtım sayfası ve bir gizlilik politikası sayfası (yayına alırken istenir).
- Ücret yok. **[BAK]** Drive API'nin kullanımı bugüne kadar ücretsizdi.

## 1. Proje açın

1. https://console.cloud.google.com adresine girin.
2. Üstteki proje seçiciden **New project / Yeni proje** deyin, adını `Sunucuk` koyun.
3. Projenin seçili olduğundan emin olun.

**Bu projeyi sonradan değiştirmeyin ya da silmeyin.** Google, Sunucuk'un yüklediği yedekleri bu projeye bağlı görür. Başka bir projeyle derlenen Sunucuk eski yedekleri listede göremez. Dosyalar Drive'da durur ama elle indirmek gerekir. Aynı proje içinde yeni bir kimlik açmak sorun çıkarmamalıdır **[BAK]**.

## 2. Drive API'yi açın

**APIs & Services → Library** bölümünde `Google Drive API`'yi bulun, **Enable / Etkinleştir** deyin.
Bu adım atlanırsa Sunucuk "Google kaydında Drive API açık değil" der.

## 3. İzin ekranını doldurun

**APIs & Services → OAuth consent screen** (yeni görünümde **Google Auth Platform**) **[BAK]**:

| Alan | Ne yazılacak |
|---|---|
| Kullanıcı türü | **External / Harici** |
| Uygulama adı | Sunucuk |
| Destek adresi | İzin ekranında herkes görür; bunun için ayrı bir adres kullanmak isteyebilirsiniz |
| Ana sayfa, gizlilik politikası | Kendi sitenizdeki sayfalar |
| Yetkili alan adları | Bu sayfaların alan adı |
| Geliştirici adresi | Google'ın size yazacağı adres |

Logo eklemek isteğe bağlıdır. Logo eklenince marka doğrulaması istenebilir **[BAK]**; ilk kayıtta boş bırakmak işi kolaylaştırır.

### Kapsam (scope)

**Data access / Scopes** bölümünde yalnızca şunu ekleyin:

```
https://www.googleapis.com/auth/drive.file
```

Anlamı: Sunucuk yalnız kendi yüklediği dosyaları görür. Kullanıcının Drive'ındaki başka hiçbir şeye erişemez.
`drive` ya da `drive.readonly` eklemeyin. Onlar "kısıtlı" kapsamlardır; uzun ve ücretli bir güvenlik denetimi isterler.

## 4. Kimliği oluşturun

1. **Credentials / Clients → Create credentials → OAuth client ID**.
2. Uygulama türü: **Desktop app / Masaüstü uygulaması**. "Web application" seçmeyin; giriş çalışmaz.
3. Ad: `Sunucuk Windows`.
4. Verilen **Client ID** (`….apps.googleusercontent.com` ile biter) ve **Client secret** değerlerini saklayın. Gizli değer yalnızca bu anda gösterilebilir **[BAK]**.

Yönlendirme adresi sorulmaz. Sunucuk, giriş sırasında `http://127.0.0.1` üzerinde rastgele bir kapı açar; masaüstü türünde buna izin vardır.

"Client secret" adına rağmen masaüstü uygulamalarında gerçek bir sır değildir, çünkü dağıtılan programın içindedir. Güvenliği PKCE sağlar. Yine de kaynak koda ya da GitHub'a yazmayın.

## 5. Önce kendiniz deneyin

İzin ekranı **Testing / Test** durumundayken yalnızca eklediğiniz test kullanıcıları girebilir. Kendi hesabınızı **Test users** listesine ekleyin.

**Test durumunda Google bağlantıyı yedi gün sonra keser** ve Sunucuk "yeniden bağlanın" der. Bu bir hata değildir; yayına alınca ortadan kalkar **[BAK]**.

## 6. Kimliği derlemeye verin

Kimlik, program derlenirken ortam değişkeninden okunur. PowerShell'de, `D:\Yaragon` içinde:

```powershell
$env:SUNUCUK_GOOGLE_CLIENT = "….apps.googleusercontent.com"
$env:SUNUCUK_GOOGLE_SECRET = "…"
cargo build --release
```

GitHub Actions ile derliyorsanız ikisini depo ayarlarında **Secrets** olarak ekleyip derleme adımına `env:` ile verin.

Değişken yoksa Google Drive seçeneği programda hiç görünmez. Kontrol için: `snc help` çıktısında `add drive` yazıyorsa kimlik içeri girmiştir.

## 7. İlk gerçek deneme

Program bugüne kadar yalnızca bu bilgisayardaki bir taklide karşı denendi, gerçek Google'a hiç bağlanmadı. Yayından önce kendi hesabınızla şunları deneyin:

- [ ] Yedekleme → Yer ekle → Google Drive → Google ile bağlan. Tarayıcı açılıyor, izin verince Sunucuk'ta hesabınız görünüyor. Mail adresi görünmüyorsa sorun değil, "Google hesabı bağlı" yazar.
- [ ] İzin ekranında Drive kutusunu işaretlemeden devam edin: Sunucuk bunu söylemeli.
- [ ] "Dene ve kaydet" çalışıyor; Drive'da "Sunucuk" klasörü açılıyor.
- [ ] 100 MB'tan büyük bir projeyi yedekleyin, ortasında interneti kesip geri açın: kaldığı yerden sürmeli.
- [ ] Yedeği başka bir adla geri yükleyin.
- [ ] https://myaccount.google.com/permissions sayfasından Sunucuk'un iznini kaldırın, yeniden yedekleyin: "yeniden bağlanın" demeli.
- [ ] İki bilgisayarda aynı hesabı bağlayın. Birinde yeri "izni de kaldır" ile çıkarın. Diğerinin de bağlantısı kopmalı; pencerede öyle yazıyor **[BAK]**.

## 8. Herkese açın

İzin ekranında **Publish app / Yayına al** deyin; durum **In production** olur.

`drive.file` Google'ın "hassas olmayan" (non-sensitive) kapsamları arasındadır. Bu yüzden güvenlik denetimi ve kapsam doğrulaması beklenmez **[BAK]**. Google yine de ad, logo ve alan adı için kısa bir marka doğrulaması isteyebilir. O bitene kadar izin ekranında uygulama adı yerine alan adı ya da bir uyarı görünebilir **[BAK]**. Alan adının sizin olduğunu Google Search Console'da göstermeniz gerekebilir.

Gizlilik politikasında en az şunlar yazmalı:

- Sunucuk, Google hesabına yalnızca kendi yedek dosyalarını yazmak, listelemek, indirmek ve silmek için erişir.
- Dosyalar bilgisayardan çıkmadan şifrelenir.
- Giriş bilgisi yalnızca kullanıcının bilgisayarında, Windows hesabına kilitli saklanır; hiçbir sunucuya gönderilmez.
- İznin nasıl kaldırılacağı (Sunucuk'ta yeri listeden çıkararak ya da Google hesabının izinler sayfasından).

## Sonradan

- Google'ın istek sınırı bütün kullanıcılar için ortaktır. Kullanıcı sayısı artarsa **Quotas** sayfasına bakın **[BAK]**.
- Client secret'ı yenilerseniz eski Sunucuk sürümleri bağlanamaz hâle gelebilir. Yenilemeden önce yeni sürümü yayımlayın.
