<p align="center"><img src="app/assets/solid-snek.svg" width="128" alt=""></p>

<h1 align="center">Solid Snek</h1>

<p align="center">Razer ışığı, pili, DPI'ı ve tuşları için tek Linux uygulaması.<br>Hesap yok, bulut yok.</p>

<p align="center"><a href="README.md">English</a> · <b>Türkçe</b></p>

![Yan yana duran klavye ve farenin üzerinden geçen tek bir gökkuşağı dalgası](app/assets/screenshots/tr/desk-wave.png)

> **Erken sürüm.** BlackWidow V4, Cobra Pro, Nari Essential ve Seiren V3 Mini ile, GNOME kullanan Fedora'da denendi. Henüz hazır paketi yok, kaynak koddan kurulur.

## Neler yapar?

- **Cihazlar arasında akan ışık.** Klavyeyi ve fareyi masandaki yerlerine sürükle, ışık birinden ötekine geçsin.
- **Efekt hızı.** Çok yavaştan çok hızlıya beş kademe.
- **Önce ekranda gör.** Ekranda kendi klavyen, alacağı renklerle görünür.
- **Cihaz resimleri.** Kenar çubuğu ve her cihaz sayfası cihazın resmini gösterir. Resimler Razer'ın sitesinden bir kez indirilir ve saklanır; Ayarlar'dan kapatılabilir.
- **Tuş tuş renk.** Tuşları fırçayla boya.
- **Fare ve klavye ayarları.** DPI kademeleri, tepki hızı, uyku süresi, düşük pil uyarısı ve oyun modu.
- **Daha çok ışık.** Şarj durumları, kanal başına parlaklık ve LED sayılı ARGB denetleyiciler, üç renkli nefes, yanıp sönme, sade açık ve nabız efektleri, şarj rengi ve logo ışığı.
- **Daha çok cihaz denetimi.** Makro ışığı, tekerlek kipi, hızlanma ve akıllı kaydırma, yazma/oyun tuş tepkisi, profil LEDleri, HyperPolling alıcı ışıkları ve fare eşleştirme, kupa tutucu durumu.
- **Servis ayarları.** Ekran koruyucuyla ışıkları kapatma, açılışta geri getirme, kapanışta kapatma ve servisi Ayarlar'dan yeniden başlatma. Cihaz bilgileri seri numarasını, yazılımı, USB kimliğini ve sürücü sürümünü gösterir.
- **Tepside pil.** Her cihazın kendi simgesi ve yüzdesi vardır. Hangilerinin görüneceğini sen seçersin.
- **Nari kulaklıklar.** Pil durumu, mikrofon ve ses ayarı, USB alıcısıyla eşleştirme.
- **Seiren mikrofonlar.** USB mikrofon için sessiz ve düzey ayarı.
- **Tuş değiştirme ve makro.** Şimdilik komut satırından: `solid-snek remap --help`.
- **On bir dil.** Türkçe, İngilizce, Çince, Hintçe, İspanyolca, Arapça, Fransızca, Bengalce, Portekizce, Rusça ve Endonezce. Çevirilerin hepsini ana dili olan biri henüz denetlemedi, düzeltmeler memnuniyetle alınır.

| Tuş tuş renk | Fare ayarları |
|---|---|
| ![Tek tek tuşları boyama](app/assets/screenshots/tr/keyboard-per-key.png) | ![DPI kademeleri, tepki hızı ve uyku süresi](app/assets/screenshots/tr/mouse-performance.png) |
| **Kulaklık** | **Ayarlar** |
| ![Mikrofon ve ses ayarlarıyla kulaklık sayfası](app/assets/screenshots/tr/headset.png) | ![Dil, arka plan, cihaz resmi ve servis ayarları](app/assets/screenshots/tr/settings.png) |

## Kurulum

### Kolay yol: Dağıtımının OpenRazer paketleri

OpenRazer'i dağıtımının paketlerinden [openrazer.github.io](https://openrazer.github.io) sayfasındaki adımlarla kur. Kullanıcını `plugdev` grubuna ekle (`sudo gpasswd -a "$USER" plugdev`), sonra uygulamayı kur. Güncel kararlı [Rust](https://rustup.rs) gerekir.

```sh
git clone https://github.com/HuseyinEmreTech/solid-snek
cd solid-snek
./app/install.sh
```

Bilgisayarı yeniden başlat ve uygulama menüsünden **Solid Snek**'i aç.

GNOME'da tepsi simgesi için AppIndicator eklentisi gerekir. Ayarlar sayfası kurmayı önerir.

### Bu depodaki sürücü ve servis

Bu ikinci yol, bu çatalın sürücüsünü ve servisini kurar. Çatalın düzeltmelerini ekler; örneğin kablosuz alıcı takılıyken kabloyla şarj olan fare, yüzde olarak eşitlenen parlaklık ve Cobra Pro için tuş tuş kareler.

DKMS, çekirdeğinin başlık dosyaları, güncel kararlı [Rust](https://rustup.rs) ve şu Python 3 paketleri gerekir: setuptools, dbus, gobject, pyudev, daemonize, setproctitle, numpy. Fedora'da:

```sh
sudo dnf install dkms kernel-devel python3-setuptools python3-dbus python3-gobject python3-pyudev python3-daemonize python3-setproctitle python3-numpy
```

Sonra:

```sh
git clone https://github.com/HuseyinEmreTech/solid-snek
cd solid-snek

# Sürücü; DKMS her çekirdek güncellemesinde yeniden derler
sudo make setup_dkms udev_install
sudo dkms install openrazer-driver/3.12.1

# Cihazlarla konuşan servis
sudo make daemon_install python_library_install
sudo groupadd -f plugdev
sudo gpasswd -a "$USER" plugdev

# Uygulama, yalnızca senin kullanıcına
./app/install.sh
```

Bilgisayarı yeniden başlat ve uygulama menüsünden **Solid Snek**'i aç.

GNOME'da tepsi simgesi için AppIndicator eklentisi gerekir. Ayarlar sayfası kurmayı önerir.

## Cihazlar

Işık, DPI ve pil OpenRazer sürücüsüyle çalışır. Sürücü [çok sayıda Razer cihazını](OPENRAZER.md#device-support) tanır, ama bu uygulamayla yalnızca yukarıdaki dört cihaz denendi. Cihazlar arasında akan ışık için, ışıkları tek tek yönetilebilen bir klavye ve fare gerekir.

## Ne kadar kaynak kullanır?

| | CPU | RAM | Ekran kartı belleği |
|---|---|---|---|
| Pencere açık, ışık hareketli | bir çekirdeğin yaklaşık %14'ü | 139 MB | 68 MB |
| Pencere kapalı, ışık arka planda hareketli | bir çekirdeğin yaklaşık %1'i | 11 MB | yok |
| OpenRazer servisi, ışık hareketli | bir çekirdeğin yaklaşık %2,5'i | 41 MB | yok |

Aralık 2026'da Ryzen 7 250 ve tümleşik Radeon 780M ile, Fedora 45 ve GNOME üzerinde, BlackWidow V4 ve Cobra Pro takılıyken ölçüldü. Tümleşik ekran kartı bu belleği normal RAM'den alır. Başka bilgisayarlarda değerler değişir.

## OpenRazer üzerine kurulu

Sürücü, servis ve cihaz listesi [OpenRazer](https://github.com/openrazer/openrazer) projesinden gelir, bu depo da onun bir çatalıdır. Solid Snek işine yarıyorsa lütfen onları da destekle. Özgün README dosyaları [OPENRAZER.md](OPENRAZER.md) içinde duruyor.

## Kim yaptı?

Solid Snek'i [HuseyinEmreTech](https://github.com/HuseyinEmreTech) yaptı.

## Lisans

GPL-2.0-or-later. `app/assets/fonts` içindeki yazı tipleri SIL Open Font License ile dağıtılır.

Solid Snek bağımsız bir yazılımdır. Razer Inc. ile bağlantısı yoktur ve onun tarafından desteklenmez.
