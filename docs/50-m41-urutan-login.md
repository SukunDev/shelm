# M41: urutan login yang bisa diatur

> Tanggal: 2026-12-23 · Roadmap 1.4 ([`48-roadmap.md`](48-roadmap.md)). Sebelumnya urutan login tetap (key → password → keyboard-interactive) dan ditulis langsung di `shelm-ssh/src/auth.rs`.

## Pemakaian
```toml
[defaults]
auth = ["publickey", "password"]

[groups.mfa]
name = "MFA"
auth = ["keyboard-interactive", "password"]

[hosts.web]
name = "Web"
address = "web.example.com"
group = "mfa"
```
- Field **Login order** di form host dan grup (field terakhir). Isinya nama dipisah koma atau spasi, dengan placeholder `e.g. keyboard-interactive, password (empty = inherit)`.
- Nama metode: `publickey`, `password`, `keyboard-interactive`. Input juga menerima `key` dan `kbd`, tanpa beda huruf besar. Form menyimpan nama baku dan membuang duplikat.
- Pewarisan: host → grup terdekat (termasuk grup induk) → `[defaults]` → urutan bawaan.
- **Hanya metode yang disebut yang dicoba**, seperti `PreferredAuthentications` OpenSSH. Contoh: host ber-key dengan `auth = ["password"]` tidak memuat key sama sekali, jadi tidak ada dialog passphrase.
- Detail host menampilkan baris `Login` bila urutannya bukan bawaan.
- Impor `~/.ssh/config`: `PreferredAuthentications` dibawa ke `auth`. Nama yang bukan milik OpenSSH (`gssapi-with-mic`, `hostbased`, juga singkatan `kbd`) dibuang, dan host ditandai `⚠ ignored: PreferredAuthentications`. Bila tidak ada nama yang tersisa, field `auth` tidak diisi.

## Cara kerja (`shelm-ssh/src/auth.rs`)
- Bila metode pertama adalah `publickey` dan host punya key, key langsung dicoba seperti sebelumnya. Selain itu shelm bertanya ke server dengan `none` dulu untuk mengetahui metode yang diizinkan.
- Loop: pilih metode pertama di urutan yang belum dicoba, masih diizinkan server, dan bisa dipakai (`publickey` butuh key). Setiap metode dicoba sekali:
  - `publickey`: key dimuat saat gilirannya. Kalau dibatalkan atau gagal dibaca, lanjut ke metode berikutnya.
  - `password`: maksimal 3 kali. Bila ditolak 3 kali, login berhenti tanpa mencoba keyboard-interactive (aturan M26). Bila diterima sebagian (`AuthenticationMethods`), lanjut ke metode berikutnya.
  - `keyboard-interactive`: maksimal 3 putaran, dengan langkah 2FA beruntun tetap di dalam metode ini (M26).
- Diterima sebagian (*partial success*) memperbarui daftar metode server, lalu loop berlanjut. Contohnya urutan `keyboard-interactive, publickey` ke server `AuthenticationMethods publickey,keyboard-interactive`: kbd belum diizinkan, jadi key dulu, lalu kbd.
- **Urutan bawaan menghasilkan langkah yang sama persis dengan sebelum M41.** Sudah diuji ulang lewat E2E.

### Error
| Situasi | Pesan |
|---|---|
| Nama salah di `hosts.toml` (kartu dan detail host; connect diblokir) | `Login order: unknown method "pasword" (use publickey, password, keyboard-interactive)` |
| Hal yang sama pada jump host di rantai | `Jump host "Bastion": login order: …` |
| `auth = []` | `Login order: no methods listed` |
| Form | sama, di footer `✖ Login order: …` |
| Semua metode dicoba dan gagal | `all authentication methods failed for u@h (server allows: …; login order: …)` |
| Tidak ada metode di urutan yang bisa dicoba | `no method in the login order can be used for u@h (server allows: …; login order: …)` |
| Sama, dengan urutan bawaan | `no login method can be used for u@h (server allows: …)` |
| `publickey` ada di urutan, diizinkan server, tapi host tanpa key | catatan tambahan `no key set` |

Bagian `login order: …` hanya muncul bila urutannya bukan bawaan.

**Perubahan teks:** server yang hanya menerima key, sementara host tidak punya key, dulu menghasilkan `all authentication methods failed for u@h (server allows: publickey)`. Sekarang pesannya `no login method can be used for u@h (server allows: publickey; no key set)`, karena memang tidak ada metode yang dicoba.

## Perubahan
| File | Isi |
|---|---|
| `crates/shelm-core/src/auth.rs` (baru) | `AuthMethod`, `DEFAULT_ORDER`, `parse_order`, `parse_field`, `display` |
| `crates/shelm-core/src/hosts.rs` | Field `auth` di `Defaults`, `Group`, `Host`; `auth_ref`, `auth_order`; `resolve` mengisi `HostTarget.auth` |
| `crates/shelm-core/src/lib.rs` | `HostTarget.auth` + `auth_order()` (kosong = bawaan) |
| `crates/shelm-core/src/ssh_config.rs` | `PreferredAuthentications` |
| `crates/shelm-ssh/src/auth.rs` | `authenticate` menjadi loop per metode (`password_step`, `kbd_step`, `load_key`), `all_failed` dengan catatan |
| `crates/shelm-tui/src/form.rs` | Field Login order (host index 13, grup index 10) |
| `crates/shelm-tui/src/hostlist.rs` | Error kartu untuk urutan tidak valid (host dan jump host) |
| `crates/shelm-tui/src/ui/hosts.rs` | Baris `Login` di detail host |
| `crates/shelm-tui/src/import_ui.rs`, `wizard.rs` | Membawa / mengisi `auth` |

## Kompatibilitas dan keamanan
- `hosts.toml` lama tetap terbaca dan tidak berubah saat disimpan, karena `auth` hanya ditulis bila diisi.
- Nilai disimpan sebagai string, bukan enum serde. Salah ketik hanya memblokir host itu, tidak membuat seluruh file gagal dibaca.
- Pembatasan urutan tidak melemahkan keamanan: shelm hanya mencoba lebih sedikit metode, dan server tetap yang memutuskan. Membuang `publickey` dari urutan juga mencegah key dimuat (dan passphrase ditanyakan) tanpa perlu.
- Tidak ada rahasia baru yang disimpan.

## Copy
Direview agent copywriter. Usulan yang dipakai:
- label `Login order`;
- contoh placeholder `keyboard-interactive, password`, yang menunjukkan nama yang sulit ditebak dan urutan bukan bawaan;
- error inti `unknown method …` dan `no methods listed`, supaya tidak dobel dengan awalan `Login order:`;
- nama jump host dikutip;
- pesan `no login method can be used …` untuk urutan bawaan, dan catatan `no key set`;
- label detail `Login`.

Copywriter juga menemukan dua bug impor, yang langsung diperbaiki:
- `publickey,publickey` (duplikat) memunculkan `⚠ ignored` padahal tidak ada yang dibuang;
- singkatan shelm `kbd` diterima dari ssh config, padahal OpenSSH tidak mengenalnya.

## Uji
- **Unit:**
  - `auth::parse_names_aliases_and_dups`, `auth::form_field`;
  - `hosts::auth_order_inherits_and_validates`: grup induk lewat subgrup, `[defaults]`, nama salah, TOML tanpa `auth` tidak berubah;
  - `ssh_config::preferred_authentications`;
  - `form::login_order_field`.
- **E2E** (pty + pyte; container `shelm-e2e-ssh` yang menerima publickey, password, dan keyboard-interactive, dengan `LogLevel DEBUG1` agar urutan metode di server terlihat; container `shelm-e2e-kbd` yang hanya menerima publickey dan keyboard-interactive): **23/23 lulus**.
  - A. Regresi urutan bawaan ke server kbd: dialog Server login, lalu masuk.
  - B. `auth = ["password"]` ke server kbd: error `no method in the login order …` lengkap.
  - C. Host ber-key dengan `auth = ["password"]`: dialog password, masuk, dan log server tidak berisi `publickey`.
  - D. Regresi key dengan urutan bawaan: masuk tanpa dialog.
  - E. `["keyboard-interactive", "password"]`: baris `Login` di detail, masuk, dan log server menunjukkan keyboard-interactive dicoba sebelum password.
  - F. Diwariskan dari grup: host ber-key, grup `auth = ["password"]`, muncul dialog password.
  - G. `["publickey"]` tanpa key: error dengan `no key set`.
  - H. Salah ketik di `hosts.toml`: kartu menampilkan error, dan Enter tidak connect.
  - I. Impor `PreferredAuthentications keyboard-interactive,gssapi-with-mic`: `⚠ ignored` tampil, dan `auth = ["keyboard-interactive"]` tersimpan.
  - 2FA (sementara `AuthenticationMethods publickey,keyboard-interactive` di container kbd, lalu dikembalikan):
    - urutan bawaan: key diterima, Server login tanpa `Login failed`, masuk;
    - urutan `["keyboard-interactive", "publickey"]`: sama;
    - tanpa key: `no login method can be used … (server allows: publickey; no key set)`.

## Catatan
- Pada server Alpine tanpa PAM, keyboard-interactive langsung gagal tanpa pertanyaan, dan shelm mencobanya 3 putaran sebelum pindah ke password (perilaku M26). Tidak ada dialog yang muncul, jadi user tidak terganggu.
- Belum: shelm tidak mencoba ulang `publickey` setelah langkah lain diterima sebagian, misalnya `AuthenticationMethods password,publickey` dengan key yang sudah ditolak di awal. Perilaku ini sama dengan sebelum M41.
