# M29: hapus otomatis log lama

> Tanggal: 2026-12-21 · Item backlog #17. Session log (`^a g` / `log = true`) dan hasil snippet yang disimpan (`s`) sebelumnya menumpuk tanpa batas, begitu juga `shelm.log`.

## `log_retention_days` di `settings.toml`
```toml
log_retention_days = 30
```
- Saat shelm dibuka, file yang **terakhir diubah** lebih dari N hari lalu dihapus dari:
  - `~/.local/state/shelm/logs/<host>/*.log` (session log)
  - `~/.local/state/shelm/snippet-runs/*.txt` (hasil snippet multi-host)
- Default **90 hari**. `0` = tidak pernah menghapus.
- Folder host di `logs/` yang menjadi kosong ikut dihapus. Folder `logs/` dan `snippet-runs/` sendiri tetap ada.
- Hanya file biasa berakhiran `.log` / `.txt`. File lain dan symlink dibiarkan.
- Umur memakai mtime, jadi log yang masih ditulis (aktif) tidak pernah terhapus.
- Bila `settings.toml` gagal diparse, pembersihan **dilewati**: bisa jadi user sebenarnya memilih `0`.
- Berjalan di thread terpisah, jadi folder log yang besar tidak memperlambat start. Hasilnya dicatat di `shelm.log` (`file lama dihapus files=… bytes=…`), tanpa flash.

## Rotasi `shelm.log`
- Saat start, `shelm.log` yang lebih besar dari 5 MB dipindah ke `shelm.log.old` (menimpa yang lama). Tidak bisa diatur: log debug ini bukan data user.

## Implementasi
- `shelm-core::cleanup` (modul baru): `prune_old(dir, ext, max_age, now) -> Pruned` dan `rotate_if_big(path, max_bytes)`.
- `shelm-core::settings`: field `log_retention_days` (default `LOG_RETENTION_DAYS = 90`), `SettingsFile::log_retention() -> Option<Duration>`, dan dua baris header.
- `shelm-tui::app`: `spawn_log_cleanup` dipanggil di `App::new` setelah setelan dibaca.
- `src/main.rs`: `rotate_if_big` sebelum `tracing_appender` membuka `shelm.log`.

## Pengujian
- Unit test:
  - `prunes_only_old_files_with_ext`: file lama terhapus, file baru dan `.txt` di folder log tetap ada, dan subfolder kosong terhapus.
  - `missing_dir_is_fine`
  - `symlinks_are_left_alone`
  - `rotate_moves_big_log`
  - `log_retention_default_and_off`
- E2E (pty + pyte), dengan file berumur 100 hari dan file baru:
  - default: 3 file lama terhapus, `logs/gone/` hilang, `keep.md` dan file baru tetap ada, dan `shelm.log` 6 MB menjadi `shelm.log.old`;
  - `log_retention_days = 0`: tidak ada yang dihapus;
  - `settings.toml` rusak: tidak ada yang dihapus.
- Header `settings.toml` direview agent copywriter (keputusan #50).
