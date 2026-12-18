# M23: Rapikan copy, path SFTP di workspace, cek update berkala

> Tanggal: 2026-12-18 · Penyempurnaan fitur M21 dan M22, plus temuan copywriter.

## Copy
- **Status bar daftar host:**
  - `SFTP` ditulis sesuai glosarium;
  - pintu masuk yang sebelumnya hanya ada di bantuan `?` sekarang terlihat: `x snippets`, `w workspaces`, `U update`;
  - urutan dipilih agar `? help` dan `q quit` tetap tampil di 80 kolom (`fit_hints` membuang dari kanan):
    - 80 kolom: `⏎ connect · s SFTP · f forward · / search · n new · e edit · ? help · q quit`
    - ±120 kolom: ditambah `x snippets · w workspaces · U update`
    - ±140 kolom: semuanya, termasuk `[ ] filter · o sort`
- **Copy mode:** `q quit` → `q exit`. Yang ditutup adalah copy mode, bukan shelm.
- **Bar PREFIX:** dua hint yang **salah** diperbaiki: `x close tab` → `x close pane` (`^a &` yang menutup tab), dan `[ ] scroll` → `[ copy mode · PgUp/PgDn scroll`.
- **Bantuan `?`:** ditambah baris `q quit` (daftar host) dan `^a U update shelm` (sesi).
- **Footer panel forward:** sekarang memakai `fit_hints`, seperti panel snippet dan workspace.

## Path SFTP di workspace
- Pane SFTP di `workspaces.toml` menyimpan folder awal kedua panel: `local = "/tmp"`, `remote = "/var/www"`. Keduanya opsional; yang kosong memakai home. `~` / `~/…` diekspansi ke home lokal (panel lokal) atau home di server (panel remote).
- **Simpan:** diambil dari panel yang terbuka, atau dari pane yang sedang menyambung ulang.
- **Buka:** path disimpan di `Pane.sftp_start` dan dipakai saat SFTP siap, baik untuk host yang baru login (jalur `Lost`) maupun host yang sudah tersambung (`start_on`). Folder yang tidak ada lagi tampil sebagai error di panel, seperti saat pemulihan sesi.
- Header `workspaces.toml` baru menjelaskan `local` / `remote`.

## Cek update berkala
- Selain saat start, `start_auto_check` dipanggil tiap **1 jam** selama shelm terbuka. Batas tetap **maksimal satu request per 24 jam** (`UpdateCache::due`), dan tidak ada request bila `update_check = false`.
- `update_inflight` mencegah dua cek berjalan bersamaan. Bila dialog sedang menunggu (`Checking…`), hasil atau gagalnya cek yang sedang berjalan langsung ditampilkan.
- Flash versi baru menyebut tombol yang berlaku di layar saat itu: `press U to update` di daftar host, `press ^a U to update` di sesi.
- Teks: `Auto-check: on (at most once a day)`, dan header `settings.toml` menyebut "while shelm runs" serta `U or ^a U`.
- Build debug: `SHELM_UPDATE_TICK_SECS` mempercepat tick untuk pengujian.

## Pengujian
- Unit test: round-trip `workspaces.toml` dengan `local` / `remote`; file lama tanpa field itu tetap terbaca; pane terminal tidak menulis `local` / `remote`.
- **E2E** (pty + `pyte`):
  - status bar 80 kolom: `… ? help · q quit` tanpa `x snippets`; 140 kolom: semua item
  - workspace tulisan tangan `local = "/tmp"`, `remote = "~/logs"`: dibuka saat host belum tersambung dan saat sudah tersambung, keduanya menampilkan `Local: /tmp` dan `…: /config/logs`; disimpan ulang menjadi `local = "/tmp"`, `remote = "/config/logs"`
  - bar PREFIX `x close pane · [ copy mode · PgUp/PgDn scroll`; copy mode `q exit` dan `q` keluar
  - cek berkala: server rilis palsu mati saat start (cek gagal), dinyalakan, lalu tick 4 detik memunculkan `shelm 9.9.9 is available · press U to update` dan badge; total tetap **1 request** walau tick terus berjalan
- Teks UI direview agent copywriter (keputusan #50).
