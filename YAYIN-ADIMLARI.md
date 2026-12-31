# Yayın adımları

Sürüm numarasını değiştirmekten yayınlanmış sürüme kadar yapılacaklar. Komutlar proje klasöründe, PowerShell'de çalışır. Hiçbir betik internete bir şey yüklemez; yüklemeyi siz yaparsınız.

## Bir kez yapılacaklar

### 1. İmza anahtarını oluşturun

Kurulu Sunucuk'lar yalnızca bu anahtarla imzalanmış güncellemeyi kabul eder. Anahtarı siz oluşturun, kimseyle paylaşmayın.

```
cargo build --release
target\release\snc.exe release key E:\sunucuk-imza.key
```

- Dosya yolu proje klasörünün **dışında** olsun (USB bellek iyi bir yer).
- En az 12 karakterlik bir şifre sorar, yazarken ekranda görünmez. Dosya bu şifreyle şifrelenir.
- Ekrana yazdığı tek satır **açık anahtardır**; gizli değildir, bir sonraki adımda kullanılır.
- Dosyanın bir kopyasını ikinci bir yerde, şifreyi de parola yöneticinizde saklayın. **İkisinden biri kaybolursa kurulu Sunucuk'lar bir daha kendini güncelleyemez**; herkesin yeni sürümü elle kurması gerekir.

### 2. Adresleri yazın

`scripts\release.psd1` dosyasını doldurun:

| Alan | Ne yazılır |
|---|---|
| `Feed` | Güncelleme dosyasının (`sunucuk.json`) hiç değişmeyecek https adresi |
| `Key` | 1. adımda ekrana yazılan açık anahtar |
| `Files` | Zip dosyasının adresi; sürüm numarasının yerine `{version}` |
| `Sign` | Kod imzalama sertifikanız varsa parmak izi, yoksa boş |

GitHub Releases kullanacaksanız örnek (`HESAP` yerine kendi hesabınız):

```
Feed  = 'https://github.com/HESAP/sunucuk/releases/latest/download/sunucuk.json'
Files = 'https://github.com/HESAP/sunucuk/releases/download/v{version}/sunucuk-{version}-win-x64.zip'
```

`Feed` adresi programın içine gömülür. Sonradan değiştirirseniz eski sürümler eski adrese bakmaya devam eder. `Feed` ya da `Key` boşken derlenen Sunucuk'ta kendini güncelleme hiç görünmez.

## Her sürümde

1. **Sürüm numarasını yükseltin:** `Cargo.toml` içindeki ilk `version = "…"` satırı. Güncelleme yalnızca daha büyük numaraya geçer.
2. **Lisans dosyasını yenileyin:** bağımlılıklar değiştiyse `UCUNCU-TARAF-LISANSLARI.md` yeniden üretilmeli (nasıl yapılacağı dosyanın başında yazar). Dosya yoksa paketleme durur.
3. **Yenilikleri yazın:** biri Türkçe, biri İngilizce iki kısa düz metin dosyası, örneğin `notlar\1.1.0.tr.md` ve `notlar\1.1.0.en.md`. Güncelleme penceresinde olduğu gibi görünür.
4. **Testleri çalıştırın:** `cargo test`
5. **Paketleyin:**
   ```
   powershell -ExecutionPolicy Bypass -File scripts\package.ps1
   ```
   `dist` klasöründe şunlar oluşur: `sunucuk-<sürüm>-setup.exe`, `sunucuk-<sürüm>-win-x64.zip` ve ikisinin `.sha256` dosyaları.
6. **Temiz Windows'ta deneyin:** `TEMIZ-WINDOWS.md` listesi.
7. **İmzalayın:**
   ```
   powershell -ExecutionPolicy Bypass -File scripts\release.ps1 -PrivateKey E:\sunucuk-imza.key -NotesTr notlar\1.1.0.tr.md -NotesEn notlar\1.1.0.en.md
   ```
   Anahtarın şifresini sorar ve `dist\sunucuk.json` dosyasını yazar. Bu adımdan sonra zip'i yeniden paketlemeyin; paketlerseniz imzayı da yenileyin.
   Çok eski sürümlerin bu sürüme doğrudan geçmesi sorun çıkaracaksa `-Minimum 1.0.0` ekleyin. Daha eskiler otomatik güncellenmez, kurulum dosyasını indirmeleri söylenir.
8. **Yükleyin:** önce setup, zip ve `.sha256` dosyaları, **en son `sunucuk.json`**. Bu dosya yerine konduğu anda kurulu Sunucuk'lar yeni sürümü görmeye başlar. GitHub'da sürümü taslak olarak hazırlayın, beş dosyayı da ekleyin (etiket `v1.1.0`), sonra yayınlayın.
9. **Deneyin:** önceki sürümün kurulu olduğu bir bilgisayarda `snc self-update` yeni sürümü göstermeli. Ardından uygulamadan "Güncelle ve yeniden başlat".
10. **Tanıtım sayfasını yenileyin:** sürüm yayınlandıktan sonra `site/index.html` ve `site/en/index.html` içindeki indirme bağlantılarında ve düğmede sürüm numarasını değiştirip `main`'e gönderin. `site/` değişince sayfa kendiliğinden yayınlanır: https://onur-cc.github.io/Sunucuk/

## Bir şey ters giderse

- **Yeni sürüm açılmıyorsa** Sunucuk eskisine kendiliğinden döner ve bunu kullanıcıya söyler.
- **Hatalı sürüm yayınladıysanız** önceki `sunucuk.json` dosyasını geri koyun; henüz güncellememiş olanlar almaz. Almış olanlar için düzeltmeyi daha büyük bir numarayla yayınlayın, geriye dönüş yoktur.
- **Anahtar değiştirmek için** `Key` alanına eski ve yeni açık anahtarı virgülle yazıp bir sürüm çıkarın ve onu **eski** anahtarla imzalayın. Kullanıcıların çoğu bu sürüme geçince yeni anahtarla imzalamaya başlayın. Anahtarın çalındığını düşünüyorsanız beklemeyin, değiştirin ve kullanıcılara elle kurmalarını duyurun.

## SmartScreen ne diyecek?

Paketler kod imzası taşımaz. Tarayıcıdan indirilen setup ilk açıldığında Windows büyük olasılıkla **"Windows kişisel bilgisayarınızı korudu"** penceresini, yayımcı olarak da **"Bilinmeyen yayımcı"** gösterir. Kullanıcı **"Ek bilgi" > "Yine de çalıştır"** ile devam eder. Tarayıcı da "bu dosya yaygın olarak indirilmiyor" diyebilir. Windows 11'de Akıllı Uygulama Denetimi açıksa imzasız program tümden engellenebilir ve orada "yine de çalıştır" seçeneği yoktur.

Bunu indirme sayfasında açıkça yazın ve SHA-256 değerini yanına koyun. Kendi içindeki güncelleme imzası (yukarıdaki anahtar) SmartScreen'i etkilemez; ikisi ayrı şeylerdir.

Sertifika alırsanız: Windows SDK'daki `signtool` PATH'te olsun, sertifikanın parmak izini `Sign` alanına yazın. `package.ps1` önce programları, sonra setup dosyasını imzalar. İmzalı ama yeni bir programda da uyarı bir süre daha çıkabilir.
