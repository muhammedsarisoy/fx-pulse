# FX Pulse (Rust Desktop Pop-up App)

ForexFactory alternatifi, tamamen **Rust + Tauri v2 (WebView2)** ile yazılmış hafif Windows sistem tepsisi pop-up uygulaması.

## Özellikler

- **Ekonomik Takvim (ForexFactory Alternatifi)**
  - Veri listesi, etki seviyesi, **Forecast** ve **Previous** `ForexFactory`'den; **Actual** değerleri `TradingView`'den gelir. ForexFactory'de olmayan `TRY` verileri TradingView'dendir. ForexFactory'ye ulaşılamazsa TradingView yedek olur.
  - Yüksek / Orta / Düşük etki seviyesi ve döviz (`USD`, `EUR`, `GBP`, `TRY`, `JPY`, `AUD`, `CAD`, `CHF`, `CNY`, `NZD`) filtreleri.
  - Yaklaşan yüksek etkili veri için üst barda canlı geri sayım + varsayılan 15 dk kala Windows masaüstü bildirimi.
  - Veri açıklanınca **Actual / Forecast / Previous** bildirimi (ayarlardan kapatılabilir).
- **ABD Bilançoları (Earnings)**
  - Şirketlerin EPS ve gelir için açıklanan, beklenti ve sürpriz değerleri (`TradingView`), açılış öncesi / kapanış sonrası ayrımı; yalnız günlük ortalama işlem hacmi 2B $ ve üzeri çip ve teknoloji şirketleri.
- **Uygulama İçi X (Twitter) Akışı (Ücretsiz / API Anahtarsız)**
  - Uygulama içinden X hesabına bir kez giriş yap (`X'e Giriş Yap`).
  - Takip etmek istediğin `@hesap` listesini istediğin an ekle, aç/kapat veya sil.
  - Hızlı **Birleşik Akış** (`from:a OR from:b`) ve otomatik **Profil Tarama** yedeği ile reklamsız, kronolojik tek akış.
- **Pop-up Masaüstü Deneyimi**
  - Windows ile tepside gizli başlar (Settings > Start with Windows). Tek kopya çalışır; ikinci açılış mevcut pencereyi gösterir.
  - Sistem tepsisi ikonu (sol tık: aç/gizle, sağ tık: menü).
  - Global kısayol: **`Ctrl + Shift + F`** (hangi uygulamada olursan ol anında aç/gizle).
  - **Üstte Sabitle (Pin)**: Sabitli değilken dışarı tıklayınca tepsiye gizlenir; sabitliyken ekranın istediğin yerinde üstte kalır.
  - **Ekonomik Takvim**, **X Akışı** ve **İkili (Split)** görünüm modları.

## Çalıştırma

### Hazır Release `.exe` ile
```powershell
.\target\release\fx-pulse.exe
```

### Geliştirme / Kaynaktan Çalıştırma
```powershell
cargo run
```

### Testleri Çalıştırma
```powershell
cargo test
```

## Ayar & Önbellek Dosyaları
Ayarlar ve önbellek otomatik olarak `%APPDATA%\com.fxpulse.desktop\` altında saklanır.

## İmzalama ve Kurulum
```powershell
cargo build --release
powershell -ExecutionPolicy Bypass -File scripts\install.ps1
```
Exe'yi kendinden imzalı sertifika ile imzalar, `%LOCALAPPDATA%\Programs\FX Pulse\` altına kurar, masaüstü ve Başlat menüsü kısayollarını oluşturur.
