# M52: satu putaran konsistensi navigasi dan teks

> Tanggal: 2026-12-23 · Roadmap 4.5 ([`48-roadmap.md`](48-roadmap.md)), keputusan #96. Milestone terakhir roadmap M40–M52.

## Cara kerja
Agent copywriter mengaudit seluruh TUI: petunjuk footer dibandingkan dengan tombol yang benar-benar diterima handler, label aksi yang sama di bantuan `?` / palette / footer, konfirmasi, empty state, flash untuk situasi yang sama, dan huruf besar. Masukan awalnya adalah enam temuan yang tercatat selama M40–M50. Hasilnya 24 usulan, yang semuanya diterapkan. Prinsipnya: perbaikan teks didahulukan, dan perilaku hanya diubah bila jelas tidak konsisten dan risikonya rendah.

## Perubahan
| # | Tempat | Sebelum | Sesudah |
|---|---|---|---|
| 1–2 | Wizard, jump host | `Direct (no jump host)`, ringkasan `direct` | `Inherit from group`, ringkasan `from group` (sesuai yang disimpan, yaitu `jump` kosong yang mewarisi grup) |
| 3 | Daftar host, pencarian tanpa hasil | `Esc clear search` selalu tampil, `[ ]` ditulis tetap | `Esc` hanya bila ada kata pencarian; tombol filter diambil dari `[keys]` |
| 4 | Footer keychain | 93 kolom di panel 76 kolom (`Tab`/`Esc` terpotong) | diurut ulang dan lewat `fit_hints`; `Esc close` selalu terlihat |
| 5–8 | Dialog impor | `vault locked: press L`, `a all`, `K import key` | `(unlock the vault first)`, `a all/none`, `K import keys`; status keychain dipindah ke baris sendiri (sebelumnya terpotong, ditemukan E2E) |
| 6 | Flash impor `K` saat vault terkunci | `Unlock the vault first (L in the host list) to import keys` | `Unlock the vault first (L on the host list), then press K again` |
| 9–10 | Impor, keychain | `Keychain` huruf besar, `m → Tab → Tab` | `keychain`; `(m, then Tab twice)` |
| 11–12 | Palette dan bantuan | `Scroll history up/down` | `Scroll output up/down` (tidak bercampur dengan *Connection history*) |
| 13 | Panel snippet | `No matches.` | `No matches` |
| 14–17 | `settings.toml` rusak | empat kalimat berbeda | konstanta `SETTINGS_BROKEN`; `Auto-check not changed: …`, `System keyring not turned on: …`, `System keyring not turned off: …`, `Theme applied, but not saved: …` |
| 18–20 | Flash simpan/hapus | `Saved`, `Deleted`, `Snippet saved`, `Forward deleted`, `Saved · Warning: SOCKS …` | `Group "Prod" saved`, `Identity "…" deleted`, `Snippet "Uptime" deleted`, `Forward "Postgres" saved · SOCKS on … is open with no authentication` |
| 21 | Error "still in use" | `Identity still in use by hosts/groups (3)` | `Identity still in use (hosts/groups: 3)`, sama dengan pesan grup; begitu juga untuk key |
| 22 | Placeholder form | `(optional, - = none)` | `(empty = inherit, - = none)` untuk jump host dan proxy command |
| 23 | Palette keyring | `Forget vault key in system keyring` | `Remove vault key from system keyring`, sama dengan flash hasilnya |
| 24 | Ringkasan wizard, Group | `—` | `Ungrouped` |

**Tidak diubah, dengan alasan:**
- Konfirmasi hapus menerima `y` dan Enter di semua tempat (host, forward, workspace, manager, keychain, riwayat, SFTP, snippet), jadi sudah seragam. Hanya konfirmasi berisiko dan PROD yang `y` saja, dan itu disengaja (M48).
- Opsi wizard "tanpa jump host" yang benar-benar memutus warisan grup tidak ditambahkan. Itu perubahan perilaku dengan risiko sedang (indeks pilihan dan validasi ikut bergeser), dan sudah bisa dilakukan dengan `-` di form edit.
- Catatan kecil lain dari audit dibiarkan untuk putaran berikutnya:
  - `/ search` vs `/ filter`;
  - footer viewer `q close`;
  - petunjuk dialog yang dirangkai tanpa `hints()`;
  - label `Current password` di dialog ganti master password;
  - konfirmasi timpa SFTP yang juga menerima Enter.

**Sekalian (bukan dari audit):** toolchain `rustc 1.99.1` di mesin ini mengaktifkan dua lint clippy baru yang membuat `-D warnings` gagal pada kode yang sudah ada:
- `chunks_exact_to_as_chunks` di `metrics.rs` (M47), sekarang memakai `as_chunks::<SLOT>()`;
- `large_enum_variant` pada `Modal`, karena `SnipPanel` membesar sejak M48. Sekarang `Modal::Snippets(Box<SnipPanel>)`.

## File
`crates/shelm-tui/src/`:
- `ui/wizard.rs`, `ui/hosts.rs`, `ui/manager.rs`, `ui/import.rs`, `ui/snippets.rs`, `ui/mod.rs`;
- `import_ui.rs`, `keychain.rs`, `actions.rs`, `app.rs`, `update_ui.rs`, `keyring_ui.rs`, `palette.rs`, `manage.rs`, `snip_ui.rs`, `fwd_ui.rs`, `form.rs`.

Ditambah `crates/shelm-core/src/metrics.rs`, dan di dokumentasi: `docs/10-panduan-pengguna.md` (label palette keyring).

## Uji
- Unit: 283 test lulus. `fmt` dan `clippy --workspace --all-targets -D warnings` bersih.
- **E2E** (pty + pyte): **17/17 lulus**.
  - Wizard: `Inherit from group`, placeholder proxy, ringkasan `from group` dan `Ungrouped`.
  - Daftar host: pencarian tanpa hasil menampilkan `Esc clear search` dan `[ ] change filter`.
  - Placeholder jump host di form edit.
  - Dialog impor: petunjuk `a all/none` dan `K import keys`; status keychain utuh; flash `K` saat vault terkunci.
  - Footer keychain utuh di terminal 100 kolom; `Group "Spare" deleted`.
  - Snippet: `No matches` tanpa titik; `Snippet "Uptime" deleted`.
  - `Forward "Postgres" deleted`.
  - Palette: `Remove vault key from system keyring`; mencari `history` tidak lagi menampilkan aksi scroll.
  - `settings.toml` rusak: `Theme applied, but not saved: settings.toml has errors (see shelm.log)`.
- Putaran E2E pertama menemukan status keychain yang terpotong di dialog impor (lihat baris 5–8), dan sudah diperbaiki.
