# M20: Monitoring VPS live

> Tanggal: 2026-12-18 · Fitur pasca-MVP. Sebelumnya specs hanya potret saat connect (M12).

## Perilaku
- Selama **daftar host tampil** dan host punya **pane terminal/SFTP yang tersambung**, shelm mengambil sampel tiap **5 detik** lewat satu exec ringan per host: CPU, RAM, swap, disk `/`, uptime, dan load.
- **CPU %** dihitung dari selisih dua sampel `/proc/stat` (user+nice+system+irq+softirq+steal terhadap total, dengan idle+iowait sebagai waktu diam). Tidak ada `sleep` di server, sehingga angka pertama muncul pada sampel kedua (±5 detik).
- **Detail host, kolom SERVER:**
  - header menampilkan `live` (hijau) selama sampel terakhir berumur < 15 detik; selain itu kembali ke `fetched …`;
  - baris CPU menjadi `███░░░░░░░  23% ▂▄▅▅ · 12 cores`: bar berwarna sesuai level, persen, dan sparkline riwayat (maks 30 sampel ≈ 2,5 menit);
  - lebar sparkline menyesuaikan kolom, dan `· N cores` dibuang bila tidak muat;
  - model CPU tidak tampil selama live;
  - RAM, disk, uptime, dan load ikut diperbarui.
- **Kartu host:** baris ketiga (nama OS) diganti `CPU 23% · RAM 55%`, masing-masing berwarna sesuai level (hijau < 70%, kuning 70–90%, merah > 90%). Baris ringkasan (layar pendek) menampilkan `CPU 23%` menggantikan nama OS.
- **Setelah pane ditutup / koneksi putus:**
  - monitoring berhenti, kartu kembali menampilkan OS, dan header kembali ke `fetched …`;
  - `fetched_at` di memori ikut diperbarui oleh sampel live, jadi labelnya menunjukkan kapan angka itu terakhir diambil;
  - di `specs.json` nilainya baru tertulis pada probe penuh berikutnya.
- **Tidak di-poll:**
  - host yang hanya punya forward (tanpa pane), karena kartunya menunjukkan "tidak ada sesi";
  - saat berada di tab sesi, karena daftar host tidak tampil;
  - server tanpa `/proc` (BSD, macOS), yang menjawab `unsupported` lalu dilewati selama koneksi itu hidup.
- Sampel gagal (timeout 4 detik, error exec) diabaikan. Tampilan menjadi basi sendiri setelah 15 detik.

## Implementasi
- `shelm-core/src/specs.rs`:
  - `LIVE_SCRIPT` / `live_command()` (tanpa kutip tunggal; baris CPU memakai kunci `stat` agar tidak bentrok dengan `cpu` = model di probe penuh)
  - `parse_live()` → `LiveSample` (memakai ulang `parse_probe` untuk mem/disk/uptime/load)
  - `CpuTimes`, `cpu_pct()` (`None` bila tidak ada selisih atau penghitung mundur setelah reboot)
  - `HostSpecs::apply_live()` (hanya field yang berubah)
- `shelm-tui/src/specs_ui.rs`:
  - `LiveState` (CPU terakhir, `cpu_pct`, riwayat, waktu sampel, `unsupported`)
  - `live_tick()`: koneksi per host dari pane, di-dedup. `Arc` hanya dipegang selama exec. Host tanpa pane dibuang dari peta.
  - `on_live()`, `live_for()`, `sparkline()`
- `app.rs`: tick `LIVE_INTERVAL` 5 detik di `select!` dan `AppEvent::Live`. Redraw hanya saat daftar host tampil.
- `ui/hosts.rs`: `server_lines(specs, live, width)`, baris kartu, dan ringkasan.
- Teks UI direview agent copywriter (keputusan #50). Penanda `live` sengaja tanpa titik agar tidak tertukar dengan titik status sesi.

## Pengujian
- Unit test:
  - `parse_live` (stat, mem, disk, uptime, load, `unsupported`, baris rusak)
  - `cpu_pct` (25%, tanpa selisih, penghitung mundur)
  - `apply_live` tidak menyentuh field statis
  - `LiveState` (sampel pertama tanpa persen, 50%, riwayat dibatasi 30) dan `sparkline`
- **E2E** terhadap `linuxserver/openssh-server`:
  - header `live` muncul ±5 detik setelah connect, dan kartu `CPU 10% · RAM 58%`
  - 6 busy loop di container: CPU naik ke `61%` dan sparkline bergerak (`▂▄▅▅`); setelah beban berhenti turun ke `9%`
  - `exit` di pane (forward auto-start masih memegang koneksi): header kembali `fetched just now` dan kartu kembali `Alpine 3.24`

## Batasan
- Riwayat hanya di memori dan terputus saat berpindah ke tab sesi.
- CPU % adalah rata-rata semua core, tanpa rincian per core atau per proses.
- Disk hanya `/`.
