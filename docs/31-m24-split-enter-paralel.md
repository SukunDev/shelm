# M24: Shift+Enter ke split dan batas paralel snippet

> Tanggal: 2026-12-21 · Fitur dari spec UX (`02-design-spec.md` §3.3 dan §3.7) yang belum ada. Bagian pertama dari rencana M24–M28.

## Shift+Enter / Alt+Enter di daftar host
- `Shift+Enter` meng-connect host terpilih sebagai **split** di tab terakhir, sama seperti `v`. `Enter` tetap membuka tab baru.
- `Alt+Enter` melakukan hal yang sama. Terminal tanpa protokol keyboard kitty (VTE/GNOME Terminal, xterm, di dalam tmux) mengirim `Shift+Enter` sebagai `Enter` biasa, sedangkan `Alt+Enter` terbaca di semua terminal.
- Berlaku juga saat mencari (`/`): `Shift+Enter` dari hasil pencarian membuka split.
- Bila belum ada tab, split jatuh ke tab baru (perilaku `connect_in_split` yang sudah ada).

## `snippet_parallel` di `settings.toml`
```toml
snippet_parallel = 4
```
- Jumlah host yang menjalankan snippet multi-host bersamaan. Default **8** (nilai tetap sebelumnya).
- `0` dianggap 1, nilai di atas 64 dibatasi 64.
- File `settings.toml` lama tanpa field ini tetap terbaca dengan default 8. Header file baru menjelaskan field ini.

## Implementasi
- `shelm-core::settings`: field `snippet_parallel`, konstanta `SNIPPET_PARALLEL`, dan `SettingsFile::snippet_parallel()` yang sudah di-clamp.
- `shelm-tui::snip_ui`: `const PARALLEL` dihapus; semaphore memakai `self.settings.snippet_parallel()`.
- `shelm-tui::app`: helper `split_enter(&KeyEvent)` dipakai di `hosts_key`, baik mode normal maupun mode cari.
- Bantuan `?`: baris `Enter` dan `v / Shift+Enter` dipisah.

## Pengujian
- Unit test:
  - `snippet_parallel_default_and_clamp`: file lama → 8, `0` → 1, `500` → 64, `3` → 3.
  - `shift_or_alt_enter_splits`: `Enter` biasa tidak split, `Shift+Enter` dan `Alt+Enter` split, `Shift+v` bukan Enter.
- `cargo clippy --workspace --all-targets -D warnings` dan `cargo test --workspace` lulus.
- Teks UI (bantuan `?` dan header `settings.toml`) direview agent copywriter (keputusan #50).

## Belum diuji
- `Shift+Enter` di kitty, WezTerm, foot, dan Ghostty secara langsung (masuk checklist manual).
