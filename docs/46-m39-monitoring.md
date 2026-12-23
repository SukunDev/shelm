# M39: monitoring lebih lengkap

> Tanggal: 2026-12-23 · Batasan M20: CPU hanya rata-rata semua core, disk hanya `/`, tidak ada daftar proses, dan riwayat terputus setiap kali pindah ke tab sesi.

## Yang ditampilkan (kolom SERVER, data live)
- **CPU:** bar, persen, dan sparkline riwayat, seperti sebelumnya.
- **Cores:** satu blok per core (`▁`…`█`), dengan warna mengikuti beban core itu. Core yang tidak muat diringkas `+N`.
- **RAM:** bar seperti sebelumnya, ditambah sparkline riwayat RAM bila lebarnya cukup.
- **Disk `/`:** seperti sebelumnya. Filesystem lain (maks 2 baris) tampil dengan path sebagai label (maks 5 kolom, dipotong dari kiri, mis. `…cker` untuk `/var/lib/docker`); sisanya diringkas menjadi `N more mounts` di baris ringkasan.
- **Top:** proses teratas menurut CPU dalam satu baris (`php-fpm 40% · nginx 3%`), sebanyak yang muat. Angkanya dari `ps` (`pcpu`), yaitu rata-rata sejak proses mulai, bukan beban sesaat.
- **Prioritas baris:** bila tinggi kolom tidak cukup, baris dibuang mulai dari yang paling tidak penting (ringkasan, mount lain, OS, Cores), sedangkan SERVER, CPU, RAM, Disk, dan Top dipertahankan.
- Panel detail menjadi 12 baris (dari 8) bila terminal setidaknya 44 baris.

## Pengambilan data
- **Skrip live** (`LIVE_SCRIPT`, tetap tanpa kutip tunggal) ditambah:
  - `stats=`: semua baris `cpuN` dari `/proc/stat`;
  - `mount=total used path` per filesystem dari `df -kP -x tmpfs -x devtmpfs -x overlay -x squashfs -x efivarfs`;
  - `proc=pid pcpu comm` dari `ps -eo pid=,pcpu=,comm= --sort=-pcpu | head -n 5`.
  - BusyBox `ps`/`df` yang tidak mengenal opsi itu tidak menghasilkan baris, sehingga bagiannya tidak tampil (tanpa error).
- **Interval:** 5 detik saat daftar host tampil, 15 detik saat tab sesi yang tampil. Sampel dianggap segar sampai 30 detik.
- Semua data tambahan hanya di memori (`LiveState`). `specs.json` tetap hanya ditulis oleh probe lengkap saat connect.

## Implementasi
- `shelm-core::specs`:
  - `Mount`, `Proc`;
  - `LiveSample.cores` / `mounts` / `procs`;
  - parser `stats`, `mount`, `proc`;
  - `parse_stat` menerima `cpuN`.
- `shelm-tui::specs_ui`:
  - `LiveState.core_pct`, `mem_history`, `mounts`, `procs`, `polled`;
  - `live_tick` dengan interval latar `LIVE_INTERVAL_BACKGROUND`.
- `shelm-tui::ui::hosts`:
  - `server_lines(…, height)` dengan prioritas (`fit_by_priority`);
  - `core_block`;
  - `DETAIL_H_TALL`.

## Pengujian
- Unit test:
  - `parses_cores_mounts_and_procs`: baris `cpu` total tidak ikut, path mount berspasi, baris rusak dibuang, proses urut CPU;
  - `server_lines_live_extras_and_priority`: Cores, mount lain, Top, sparkline RAM, pemangkasan ke 5 baris, dan tanpa live tetap tampilan lama;
  - test monitoring lama tetap lulus.
- Skenario E2E (ditunda sampai diminta):
  - tersambung ke container dengan beberapa core, lalu `yes > /dev/null &` di pane: satu blok core penuh, dan `yes` muncul di Top;
  - pindah ke tab sesi 1 menit lalu kembali: riwayat CPU tidak kosong;
  - container dengan volume tambahan: mount muncul;
  - terminal 30 baris vs 50 baris: jumlah baris SERVER menyesuaikan.
- Teks UI direview agent copywriter; usulannya dipakai: label mount maksimal 5 kolom dan dipotong dari kiri (`…cker`), karena label 6 karakter menempel ke bar; nama proses pertama yang panjang dipendekkan; lebar pemisah dihitung per karakter; `N more mounts` di akhir ringkasan.
