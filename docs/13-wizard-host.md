# Wizard "Host baru"

> Tanggal: 2026-12-15 · Permintaan user: pembuatan host lebih sederhana, bertahap, dengan penjelasan jelas di tiap langkah.

`n` di daftar host sekarang membuka **wizard 5 langkah**. Form lengkap yang lama tetap dipakai untuk **edit** (`e`), sehingga semua field bisa diubah dengan cepat.

## Langkah
| # | Langkah | Isi | Catatan |
|---|---|---|---|
| 1 | **Server** | Nama, Alamat, Port | Alamat wajib (IP/domain, tanpa spasi). Port default 22. Nama kosong berarti memakai alamat |
| 2 | **Login** | User + cara login | User selalu tampil dan boleh kosong (ikut grup/identitas, atau user lokal) |
| 3 | **Organisasi** | Grup, Tag | opsional. Grup dipilih dari daftar, atau **+ Grup baru…** |
| 4 | **Lanjutan** | Jump host, Startup command | opsional. Jump host dipilih dari daftar host |
| 5 | **Ringkasan** | Cek ulang semua isian | `Enter` simpan · `c` simpan & connect · `1–4` ubah langkah |

Setiap langkah menampilkan:
- **progres** (`✔ 1. Server ─ ● 2. Login ─ ○ 3. …`)
- **paragraf penjelasan**: apa fungsi langkah ini, contoh isian, dan kapan sebaiknya dikosongkan

### Cara login (langkah 2)
Penjelasan di bawah daftar (ℹ) berubah sesuai pilihan yang sedang aktif.

| Pilihan | Hasil di `hosts.toml` | Kapan dipakai |
|---|---|---|
| **Password / ikut grup** | tanpa `key` | Password ditanyakan saat connect dan bisa disimpan ke vault. Bila grup atau default punya key/identitas, itu yang dipakai |
| **Key dari keychain** | `key = "vault:<id>"` | Key yang sudah ada di keychain, dipilih dari daftar |
| **Buat key baru** | `key = "vault:<id>"` | shelm langsung membuat key **ed25519** saat kamu menekan Enter. Bila vault terkunci atau belum ada, dialog vault muncul **di atas** wizard, dan wizard tidak tertutup |
| **Key file di komputer ini** | `key = "~/.ssh/…"` | Key dari file (file harus tetap ada) |
| **Pakai identitas** | `identity = "<id>"` | Identitas yang sudah dibuat (menu `i`) |

Untuk **key baru**:
- Langkah Login dan ringkasan menampilkan public key-nya, beserta pengingat untuk memasangnya di server.
- `p` di ringkasan menyalin public key ke clipboard (OSC 52), untuk ditempel ke `~/.ssh/authorized_keys` di server.
- Setelah itu, `c` menyimpan host dan langsung connect.

## Tombol
| Tombol | Aksi |
|---|---|
| `Enter` | lanjut ke langkah berikutnya (memvalidasi langkah ini) |
| `Esc` | kembali satu langkah; di langkah 1 membatalkan wizard |
| `Tab` / `Shift+Tab` | pindah field |
| `↑` `↓` | memilih di daftar (cara login, key, identitas, grup, jump host). **Di ujung daftar, pindah ke field sebelum/sesudahnya**. Di field teks, pindah field |
| `Ctrl+S` | simpan dari langkah mana pun (semua langkah divalidasi, lalu kembali ke langkah yang bermasalah bila ada) |
| `1`–`4` (di ringkasan) | lompat ke langkah itu |

## Perubahan kecil terkait
- `hosts.toml` dan file TOML lain kini ditulis ringkas: array satu baris (`tags = ["web", "api"]`), dan `[defaults]` kosong tidak ditulis.
- Wizard berada di "slot" sendiri, di bawah modal. Karena itu dialog vault dan prompt bisa tampil di atas wizard tanpa menutupnya.

## Perbaikan bug langkah 2 (laporan user)
| Bug | Penyebab | Perbaikan |
|---|---|---|
| Fokus "melompat" sendiri saat mengganti cara login, misalnya panah malah mengubah identitas | Fokus disimpan sebagai **indeks**, padahal daftar field berubah (User disembunyikan untuk identitas, sub-field muncul/hilang) | Fokus disimpan sebagai **field**. User selalu tampil. Bila field yang difokus hilang, fokus kembali ke "Cara login" |
| Tidak bisa naik ke User / turun ke sub-field dengan panah | Panah di daftar hanya menggeser pilihan, tanpa pernah keluar | Di ujung daftar, panah pindah ke field sebelah |
| Key keychain yang dipilih berganti diam-diam, atau host tersimpan tanpa key | Pilihan key disimpan sebagai indeks; daftar key berubah setelah key baru dibuat | Pilihan disimpan per **id**. Key yang tidak valid memunculkan error, bukan disimpan kosong |
| Paste ke wizard masuk ke field yang salah | Memakai fokus berbasis indeks yang sama | Ikut terperbaiki oleh fokus berbasis field |
| Path key file yang salah baru ketahuan saat connect | Path tidak divalidasi | Divalidasi di langkah 2: "File key tidak ditemukan" |

Navigasi dipindah ke `HostWizard::on_key`, sehingga bisa diuji langsung. Unit test regresi: fokus tetap di daftar metode saat berganti pilihan, panah keluar dari daftar di ujung, pilihan key bertahan saat daftar key berubah, ketikan masuk ke field yang difokus, validasi key file, dan urutan Tab. Skenario E2E untuk langkah 2 **gagal pada build lama** dan lulus setelah perbaikan.

## Pengujian
- Unit test:
  - validasi per langkah
  - field yang muncul mengikuti pilihan (metode login, grup baru)
  - pembentukan `Host` (port 22 tidak ditulis, grup baru dibuat, jump host, tag, key keychain)
  - key baru wajib dibuat dulu sebelum disimpan
- **E2E wizard 23/23** (termasuk 3 regresi langkah 2):
  - penjelasan langkah, validasi alamat, port, dan nama key
  - penjelasan berubah sesuai metode login
  - **vault dibuat di atas wizard**, wizard tetap ada
  - key baru tersimpan di keychain
  - grup, tag, dan startup
  - ringkasan lengkap dengan pengingat public key
  - navigasi `1` dan `Enter` berulang
  - `p` menyalin public key via OSC 52
  - **public key dipasang ke server, lalu `c` (simpan & connect) berhasil login dengan key baru, dan startup command berjalan**
  - isi `hosts.toml` tepat
  - `Esc` di langkah 1 membatalkan wizard
- Regresi: host manager 41/41 (pembuatan host lewat wizard, termasuk host yang mewarisi identitas grup), isolasi 22/22, M2 18/18, M3 15/15, M4 16/16, M5 17/17.
