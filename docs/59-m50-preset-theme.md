# M50: preset theme dan warna aksen global

> Tanggal: 2026-12-23 · Roadmap 4.1–4.2 ([`48-roadmap.md`](48-roadmap.md)), keputusan #95. Dibangun di atas peran warna M49.

## Pemakaian
```toml
# settings.toml
theme = "light"        # default | light | high-contrast
accent = "magenta"     # nama warna, atau #rrggbb (terminal true color)
```
- **Preset:** semuanya memakai warna 16/256, sehingga aman di terminal tanpa true color.

| Preset | Untuk | Ciri |
|---|---|---|
| `default` | latar gelap (bawaan) | tampilan sebelum M50, identik |
| `light` | latar terang | aksen biru dengan teks putih; redup, pilihan, dan status bar abu-abu terang (256); peringatan oranye gelap (130) karena kuning tidak terbaca di atas putih; hijau, merah, dan magenta versi gelap |
| `high-contrast` | latar gelap | warna terang (`Light*`), teks redup lebih terang, pilihan berlatar biru tua (24), teks di atas merah/kuning hitam |

- **Aksen global:** `accent` menggantikan aksen preset (judul, item aktif, chip filter, tombol, seleksi). Peran lain tetap dari preset. Teks di atas aksen dipilih otomatis: hitam untuk warna terang, putih untuk warna gelap (dihitung dari kecerahan untuk `#rrggbb`). Nama warna sama dengan field **Color** host.
- **Palette** (`:` lalu `theme`): *Theme: default*, *Theme: light*, *Theme: high contrast*.
  - Langsung berlaku dan disimpan ke `settings.toml`. Kembali ke default menghapus `theme`.
  - Flash `Theme: light · saved`, atau `Theme applied, but not saved: …` bila `settings.toml` rusak atau gagal ditulis.
  - Pencarian juga cocok dengan id aksi apa adanya, jadi mengetik `high-contrast` (seperti di `settings.toml`) menemukan aksinya.
- **Nilai salah:** shelm tetap jalan, dengan peringatan saat start:
  - `settings.toml: unknown theme "neon" (use default, light or high-contrast); using default`;
  - `settings.toml: invalid accent "ungu" (use red, blue… or #rrggbb); using theme accent`.
- Warna aksen per host (**Color**) tidak terpengaruh theme.

## Cara kerja
- `ui/theme.rs`: `LIGHT`, `HIGH_CONTRAST`, `PRESETS`, `preset()`, `from_settings()` (preset + aksen + peringatan), `text_on()`.
- Theme aktif disimpan di `RwLock<Theme>` (sebelumnya `OnceLock`), supaya pergantian dari palette langsung terlihat di frame berikutnya. `current()` mengembalikan salinan; biaya per panggilan hanya satu read lock tanpa kontensi.
- `App::new` memasang theme dari setelan sebelum layar pertama digambar.

## Perubahan
| File | Isi |
|---|---|
| `crates/shelm-tui/src/ui/theme.rs` | Preset, aksen, `from_settings`, `text_on`, `RwLock` |
| `crates/shelm-core/src/settings.rs` | `theme`, `accent`, komentar header |
| `crates/shelm-tui/src/app.rs` | Pasang theme saat start, peringatan, aksi palette |
| `crates/shelm-tui/src/actions.rs` | `theme-default`, `theme-light`, `theme-high-contrast` |
| `crates/shelm-tui/src/palette.rs` | `switch_theme`, pencarian id asli |

## Kompatibilitas
- Tanpa `theme` dan `accent`, tampilan identik dengan sebelum M50. Perbandingan sel per sel M49 diulang terhadap binary terbaru (lihat Uji).
- Setelan baru opsional dan hanya ditulis bila bukan default.

## Copy
Direview agent copywriter. Usulan yang dipakai:
- flash `Theme: … · saved` dengan nama tampil `high contrast` (spasi untuk teks di layar, tanda hubung hanya untuk nilai `settings.toml`);
- `Theme applied, but not saved: …`, mengikuti pola keyring;
- daftar preset ditulis `default, light or high-contrast`;
- pesan aksen salah menyebut nilainya dan apa yang dipakai;
- komentar header tanpa dua titik dua dalam satu kalimat;
- id aksi ikut dicari di palette (temuan copywriter).

Temuan untuk M52: dua jalur pesan yang berbeda untuk `settings.toml` rusak (theme vs keyring), dan dua kalimat untuk error yang sama di `keyring_ui.rs`.

## Uji
- **Unit:**
  - `theme::presets_and_accent_from_settings`: nama tanpa beda huruf besar, `_` sama dengan `-`, preset tidak dikenal, aksen di atas preset, `#rrggbb` gelap/terang, aksen salah;
  - `theme::default_matches_pre_m49_palette`.

  Total workspace: 283 test lulus.
- **E2E** (pty + pyte; warna dibaca dari sel chip filter aktif `All`): **19/19 lulus**.
  - **A.** Preset:
    - default: cyan dengan teks hitam;
    - `light`: biru dengan teks putih;
    - `high-contrast`: cyan terang dengan teks hitam.
  - **B.** Aksen:
    - `light` + `accent = "magenta"`: magenta dengan teks putih;
    - `accent = "#ffd700"`: `ffd700` dengan teks hitam.
  - **C.** Nilai salah:
    - `theme = "neon"`: peringatan, tetap default;
    - `accent = "ungu"`: peringatan, aksen preset tetap.
  - **D.** Palette:
    - *Theme: light* langsung berlaku, muncul `Theme: light · saved`, dan `theme = "light"` tersimpan;
    - dibuka lagi tetap light;
    - *Theme: default* kembali ke cyan dan `theme` dihapus dari file.
  - **E.** Mengetik `high-contrast` menemukan *Theme: high contrast*; flash `Theme: high contrast · saved` dan aksen cyan terang.
- **Regresi tampilan default:** perbandingan sel per sel M49 (binary sebelum M49 dengan binary M50, theme default) diulang: **15/15 tampilan identik, 92.400 sel, 0 beda gaya**, termasuk sesi live, SFTP, dan konfirmasi berisiko.
