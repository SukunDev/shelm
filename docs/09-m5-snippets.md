# M5 selesai: Snippets (MVP selesai)

> Tanggal: 2026-12-15 · Melanjutkan [`08-m4-port-forwarding.md`](08-m4-port-forwarding.md)

## Status roadmap
| Milestone | Status |
|---|---|
| M0 Spike | ✅ |
| M1 Host manager | ✅ |
| M2 Multi-sesi | ✅ |
| M3 SFTP | ✅ |
| M4 Port forwarding | ✅ |
| **M5 Snippets** | ✅ |
| **MVP** | ✅ **selesai.** Uji manual oleh user ada di [`11-checklist-uji-manual.md`](11-checklist-uji-manual.md) |

## `~/.config/shelm/snippets.toml`
```toml
[snippets.update]
name = "Update sistem"
tags = ["maintenance"]
script = """
sudo apt update
sudo apt -y upgrade
"""
hosts = ["web-prod", "db-prod"]   # target default untuk "banyak host"
```

## Palette (`x` di daftar host, `^a e` di dalam sesi)
- `/` untuk mencari berdasarkan nama, tag, atau isi script. Panel pratinjau menampilkan baris-baris script.
- `n` / `e` / `d` untuk membuat, mengedit, atau menghapus. Di form, baris baru ditulis sebagai `\n`; di TOML, script disimpan sebagai blok multi-baris.

| Mode | Tombol | Perilaku |
|---|---|---|
| Jalankan di pane aktif | `Enter` (di dalam sesi) | script diketik ke pane aktif, setiap baris diakhiri Enter |
| Tempel | `p` | ditempel dengan bracketed paste, **tanpa** dieksekusi |
| Semua pane di tab | `a` | dijalankan di setiap pane terminal di tab |
| Banyak host | `m` (atau `Enter` dari daftar host) | membuka pemilih host, lalu exec paralel |

### Banyak host
- **Pemilih host:**
  - Host default snippet sudah tercentang. Bila snippet tidak punya host default, host yang sedang dipilih atau host pane aktif yang dicentang.
  - `Space` mencentang, `a` mencentang semua atau tidak ada.
  - Host **produksi** (tag atau grup mengandung "prod") diberi label **PROD**. Bila ikut dicentang, shelm meminta **konfirmasi ekstra** dengan latar merah.
- **Eksekusi:**
  - Memakai exec channel (non-interaktif), maksimal **8 host bersamaan** (sejak M24 bisa diatur lewat `snippet_parallel`).
  - Memakai koneksi yang sudah terbuka ke host yang sama bila ada. Bila tidak, koneksi baru dibuka, mendukung jump host, prompt login, dan vault.
- **Tab hasil:**
  - Kiri: daftar host dengan status (antre, konek, jalan, `✔ exit 0`, `✖ exit N`, gagal) dan durasi.
  - Kanan: output host terpilih, ditampilkan langsung dengan kode warna ANSI dibuang dan progress bar (`\r`) dirapikan.
  - `j`/`k` memilih host, `PgUp`/`PgDn`/`g`/`G` menggulir, `R` menjalankan ulang host yang gagal.
  - Judul tab menampilkan ringkasan, misalnya `2/3 sukses, 1 gagal`. Ringkasan yang sama muncul sebagai notifikasi saat semua host selesai.
- **Startup command per host** (field "Startup") sudah ada sejak M1.

## Implementasi
- `shelm-core::snippets`: model, `as_typed()` (baris dipisah CR) dan `preview()`.
- `shelm-ssh::exec`: exec channel yang menulis output ke buffer bersama dan mengembalikan exit status.
- `shelm-tui::snip_ui`: palette, pemilih host, deteksi host produksi, pane `Snippet` (jenis pane baru), semaphore paralel, `strip_ansi`.

## Pengujian
- Unit test:
  - parse dan `as_typed` / `preview`
  - round-trip escape `\n` di form, validasi host default
  - `strip_ansi` (CSI, OSC, CR progress, karakter kontrol)
- **E2E M5 17/17:**
  - palette, pemilih host dengan host default tercentang, konfirmasi PROD
  - multi-host **2/2**, termasuk host **via jump host**, dengan output hostname yang benar dari masing-masing container
  - script gagal dilaporkan dengan `exit 3` beserta output-nya, lalu `R` menjalankan ulang
  - `Enter` di pane dengan script multi-baris, `p` menempel tanpa eksekusi, `a` di semua pane split
  - snippet baru lewat form tersimpan multi-baris, komentar TOML tetap utuh, dan langsung bisa dijalankan
  - hapus snippet, keluar bersih
- Regresi: host manager 42/42, M2 18/18, M3 15/15, M4 16/16.

## Belum dikerjakan (ditunda)
- ~~Variabel `{{var}}` yang ditanyakan saat dijalankan~~: selesai di M16, lihat [`23-m16-variabel-snippet.md`](23-m16-variabel-snippet.md).
- ~~Menyimpan hasil eksekusi multi-host ke file~~: selesai di M19, lihat [`26-m19-simpan-hasil-snippet.md`](26-m19-simpan-hasil-snippet.md).
- Paket/folder snippet (untuk sekarang, gunakan tag).
