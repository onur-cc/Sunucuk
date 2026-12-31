# Temiz Windows denemesi

Geliştirme yapılan bilgisayarda her şey zaten kuruludur, eksikler görünmez. Bu liste, hiç kullanılmamış bir Windows'ta bakılacakları sıralar.

## Hazırlık

1. Windows Sandbox yalnızca Windows Pro, Enterprise ve Education'da vardır. "Windows özelliklerini aç veya kapat" penceresinden **Windows Sandbox**'ı işaretleyip bilgisayarı yeniden başlatın. (Home kullanıyorsanız boş bir sanal makine de olur.)
2. `scripts\package.ps1` ile paketleyin.
3. `scripts\sandbox.wsb` içindeki klasör `D:\Yaragon\dist`. Proje başka yerdeyse düzeltin, sonra dosyaya çift tıklayın.
4. Sandbox'ta `C:\paket` açılır (salt okunur). Pencere kapanınca içindeki her şey silinir; gerçek bilgisayarınıza dokunmaz.

## Kurulum

- [ ] `sunucuk-…-setup.exe` açılıyor, "VCRUNTIME140.dll bulunamadı" gibi bir hata yok
- [ ] Yönetici izni sormuyor
- [ ] Önerilen klasör `C:\Sunucuk`
- [ ] Klasöre `C:\Şirket` yazınca uyarıyor ve kurmuyor; `C:\Program Files\Sunucuk` için de öyle
- [ ] TR / EN düğmeleri metinleri değiştiriyor
- [ ] Kurulum bitiyor, "Sunucuk'u aç" ana pencereyi açıyor
- [ ] Masaüstünde ve Başlat menüsünde kısayol var, simgesi doğru
- [ ] Ayarlar > Uygulamalar > Yüklü uygulamalar'da Sunucuk, sürümü ve boyutuyla görünüyor

## Kullanım

- [ ] Pencere, tepsi simgesi ve klasör seçme penceresi çalışıyor
- [ ] PHP, bir web sunucusu ve MySQL indirilebiliyor
- [ ] Servisler başlıyor. Başlamıyorsa neden: **PHP, Apache ve MySQL, Microsoft Visual C++ çalışma zamanını ister** ve temiz Windows'ta bu yoktur. Sunucuk'un kendisi istemez. Kurduktan sonra yeniden deneyin.
- [ ] Yeni bir proje açılıyor, tarayıcıda görünüyor
- [ ] Bir sitede HTTPS açılınca Windows sertifika için onay soruyor, onaydan sonra tarayıcı uyarı vermiyor

## Üzerine kurma

- [ ] Sunucuk açık ve servisler çalışırken setup'ı yeniden çalıştırın: kurulu sürümü tanıyor, Sunucuk'u kapatıp dosyaları yeniliyor
- [ ] Projeler, veritabanları ve ayarlar yerinde
- [ ] Sessiz kurulum: `C:\paket\sunucuk-…-setup.exe /S /D=C:\Deneme Klasoru` pencere açmadan kuruyor (`/D=` en sonda ve tırnaksız)

## Kaldırma

- [ ] Önce `C:\Sunucuk` ve `C:\Sunucuk\www\bir-proje` içine kendiniz birer dosya koyun
- [ ] Windows ile başlatmayı ve PATH'i Sunucuk ayarlarından açın
- [ ] Yüklü uygulamalar > Sunucuk > Kaldır: pencere açılıyor, projeler ve veritabanları **işaretsiz** geliyor
- [ ] Hiçbirini işaretlemeden kaldırın: kendi koyduğunuz dosyalar, projeler ve veritabanları duruyor
- [ ] Kısayollar, uygulama listesindeki satır, otomatik başlatma ve PATH satırı gitmiş
- [ ] Sonuç sayfası neyin kaldığını söylüyor; "Sertifikayı kaldır" çalışıyor (Windows onay sorar)
- [ ] Yeniden kurunca eski projeler ve ayarlar geri geliyor

## Zip

- [ ] `sunucuk-…-win-x64.zip` boş bir klasöre açılınca `sunucuk.exe` kurulum olmadan çalışıyor

## Sandbox'ta görülemeyenler

- **SmartScreen uyarısı:** dosya klasörden geldiği için çıkmaz. Görmek için paketi yayınladığınız adresten tarayıcıyla indirin.
- **Kendini güncelleme:** iki yayınlanmış sürüm ister. `YAYIN-ADIMLARI.md`, 9. adım.
- **Yeniden başlatınca açılma:** kapanınca silindiği için sanal makinede denenir.
