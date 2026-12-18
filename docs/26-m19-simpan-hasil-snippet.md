# M19: Simpan hasil snippet multi-host

> Tanggal: 2026-12-18 · Fitur yang ditunda dari M5.

## Perilaku
- Di tab hasil snippet multi-host, `s` menyimpan output **semua host** ke satu file teks di `~/.local/state/shelm/snippet-runs/<YYYY-MM-DD_HH-MM-SS>Z-<nama snippet>.txt`. Folder dibuat 0700 dan file 0600, karena output perintah bisa sensitif. Nama yang bentrok diberi akhiran `-2`, `-3`, ….
- Selama masih ada host yang berjalan, `s` menolak dengan `Wait for all hosts to finish, then press s again`. `R` sekarang juga memberi pesan yang sama, serta `Nothing to retry` bila semua host sukses.
- Setelah tersimpan: `Results saved: <path>`. Path yang panjang dipendekkan di tengah (`/…/snippet-runs/…txt`) agar nama file tetap terlihat. Flash session log (M17) ikut memakai cara ini.
- **Isi file:**
  ```
  # shelm snippet run
  # snippet: Check disk
  # saved: 2026-12-18 03:42:48 UTC
  # result: 0/1 ok, 1 failed
  # script:
  #   df -h /

  ==> e2e (shelm@127.0.0.1:2299) · exit 3 · 2.0s
  <output bersih tanpa kode warna; progress bar hanya keadaan akhirnya>

  ==> old (root@10.0.0.9:22) · failed
  ✖ timed out
  ```
  Kata status (`exit 0`, `exit 3`, `failed`, `no status`) sama dengan yang tampil di daftar host.
- Hint pane hasil: `j/k switch host · s save all · R retry failed · PgUp/PgDn scroll`. Hint ini sekarang dibungkus `fit_hints`, jadi item dibuang utuh dari kanan di layar sempit, tidak lagi terpotong di tengah kata.
- Flash selesai tidak lagi menampilkan `, 0 failed` bila tidak ada yang gagal.

## Implementasi
- `crates/shelm-tui/src/private_fs.rs` (baru, dipakai bersama session log): `stamp`, `file_stamp`, `safe_name`, `create_private_dir` (0700), `create_unique` (0600 + akhiran).
- `snip_ui.rs`:
  - `HostRun::status` / `took` (satu sumber teks status untuk layar dan file)
  - `render_run(run, saved_at)` (fungsi murni)
  - `App::save_snippet_run`
- `Paths::snippet_runs_dir()`.
- `ui::short_path(path, max)`.
- Teks UI direview agent copywriter (keputusan #50).

## Pengujian
- Unit test:
  - `render_run`: header, script, status per host, ANSI dan progress bar dibersihkan, error host gagal
  - `create_unique`: akhiran `-2`, mode 0600 / 0700
  - `safe_name` dan `stamp`
  - `short_path`: tetap utuh bila muat, nama file dipertahankan, nama file kepanjangan tidak dipotong
- **E2E** terhadap `linuxserver/openssh-server` (shelm di pty, layar dibaca `pyte`), snippet yang mencetak teks berwarna lalu `exit 3`:
  - selagi berjalan, `s` dan `R` menampilkan pesan tunggu
  - setelah selesai: `Snippet "Check disk": 0/1 ok, 1 failed`, dan hint baru tampil
  - `s` → `Results saved: /…/shelm/snippet-runs/…Z-check-disk.txt`; file 0600 di folder 0700, isi tanpa kode warna, dengan baris `==> e2e (shelm@127.0.0.1:2299) · exit 3 · 2.0s`

## Batasan
- Tidak ada pembersihan otomatis file lama.
- Hanya pane hasil multi-host. Snippet yang dijalankan di pane terminal sudah bisa direkam lewat session log (M17).
