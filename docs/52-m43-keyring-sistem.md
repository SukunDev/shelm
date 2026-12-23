# M43: kunci vault di keyring sistem (Secret Service)

> Tanggal: 2026-12-23 · Roadmap 1.1 ([`48-roadmap.md`](48-roadmap.md)), keputusan #83 (pakai `zbus`) dan #88.

## Pemakaian
- **Mengaktifkan:** palette (`:`), ketik `keyring`, lalu pilih **Remember vault key in system keyring**.
  - Vault harus terbuka. Kalau masih terkunci, muncul `Unlock the vault first, then try again`.
  - Saat menyimpan muncul `Saving vault key to system keyring (unlock it on your desktop if asked)…`, lalu `Vault key saved to system keyring`.
  - `vault_keyring = true` ditulis ke `settings.toml`.
- **Saat aktif,** kunci diambil dari keyring di latar, lalu vault dibuka tanpa dialog (`Vault unlocked from system keyring`). Ini terjadi pada tiga saat:
  - shelm dibuka (sebelum sesi dipulihkan dan forward auto-start);
  - prompt butuh vault yang terkunci (password host, key keychain, setelah auto-lock 15 menit);
  - `L` ditekan untuk membuka vault.
- **Mematikan:** palette, lalu **Forget vault key in system keyring**. Item dihapus dari keyring dan `vault_keyring = false`. Kalau tidak ada item, muncul `No vault key in system keyring · turned off`.
- Kedua aksi tidak punya tombol bawaan, tetapi bisa diberi tombol di `[keys.hosts]` (`keyring-remember`, `keyring-forget`).

## Keamanan
- **Yang disimpan:** kunci vault hasil Argon2id (32 byte), bukan master password. Format `vault.shelm` dan cara enkripsinya tidak berubah. Kunci dari keyring hanya menggantikan langkah "ketik master password", dan tetap diverifikasi oleh AEAD vault.
- **Transport:** sesi Secret Service dienkripsi (Diffie-Hellman, `crypto-rust`), jadi kunci tidak lewat D-Bus dalam bentuk polos.
- **Item keyring:** label `shelm vault key`, atribut `application=shelm`, `type=vault-key`, `vault=<path vault.shelm>`. Atribut path membuat beberapa instalasi (HOME berbeda) tidak saling menimpa atau menghapus.
- **Konsekuensi yang perlu user ketahui** (ditulis di panduan): selama fitur aktif, siapa pun yang bisa membuka keyring desktop, termasuk program lain milik user yang sama saat keyring terbuka, bisa membuka vault. Karena itu fitur ini opt-in.
- **Lock:** `L` dan auto-lock 15 menit tetap menghapus kunci dari memori shelm. Vault terbuka lagi dari keyring saat dibutuhkan, dan pesan `L` menyebutkannya: `Vault locked · unlocks again from system keyring when needed`.
- **Kunci basi** (vault dibuat ulang, atau item diubah dari luar): unlock gagal, lalu muncul `Vault key in system keyring is out of date · enter the master password`. Setelah master password diketik, kunci diganti.
- **Forget** selalu mematikan fitur di memori. Kalau `settings.toml` gagal ditulis, kunci tidak disimpan ulang di sesi itu (temuan copywriter), dan pesannya menyebut bahwa setelan belum mati: `Vault key removed, but not turned off: …`.

## Ketersediaan dan fallback
- Semua panggilan diberi batas waktu: ambil dan hapus 5 detik, simpan 60 detik. Menyimpan bisa memicu dialog unlock keyring di desktop.
- Kunci hanya diambil dari item yang sudah terbuka. shelm tidak memicu dialog unlock keyring saat start, jadi tidak ada dialog tak terduga.
- Kalau tidak ada D-Bus (mis. shelm dijalankan lewat SSH), keyring terkunci, atau tidak merespons, shelm memakai prompt master password biasa. Peringatan `Vault not unlocked: <alasan>` ditampilkan sekali per jalan.
- Setelah master password diketik (unlock, buat vault) atau diganti (`P`), kunci di keyring diperbarui otomatis. Kalau gagal, muncul `Failed to update stored vault key: …`.

## Perubahan
| File | Isi |
|---|---|
| `Cargo.toml`, `crates/shelm-tui/Cargo.toml` | `secret-service = { version = "6", default-features = false, features = ["rt-tokio", "crypto-rust"] }` |
| `crates/shelm-tui/src/os_keyring.rs` (baru) | `store`, `fetch`, `forget`, batas waktu, pesan error |
| `crates/shelm-tui/src/keyring_ui.rs` (baru) | `KeyringEvent`, `keyring_fetch/refresh/remember/forget`, `on_keyring` |
| `crates/shelm-core/src/vault.rs` | `Vault::path`, `Vault::current_key` |
| `crates/shelm-core/src/settings.rs` | `vault_keyring` (bawaan `false`) dan komentar header |
| `crates/shelm-tui/src/vault_ui.rs`, `vault_pw.rs` | Hook: ambil saat prompt / `L`, perbarui setelah unlock / buat / ganti password, pesan lock |
| `crates/shelm-tui/src/app.rs`, `session.rs`, `actions.rs`, `lib.rs` | Event, aksi palette, ambil saat start |

**Dependency baru (17 crate):**
- `secret-service`, `zbus`, `zbus_macros`, `zbus_utils`, `zcheapstr`, `zocket`, `zruntime`, `endi`, `ordered-stream`, `async-trait`, `serde_repr`, `uds_windows`;
- `num`, `num-bigint`, `num-complex`, `num-iter`, `num-rational`.

Semuanya Rust murni, tanpa library C.

## Kompatibilitas
- Bawaan mati, jadi user lama tidak merasakan perubahan apa pun.
- `settings.toml` lama tetap terbaca, dan field baru hanya mengikuti format setelan yang lain.
- Vault tidak berubah.
- **Build statis musl:** sudah diuji di container `rust:1.99-bookworm` dengan `musl-tools`, persis seperti CI: `cargo build --release --locked --target x86_64-unknown-linux-musl` menghasilkan `static-pie linked`, 19,6 MB. Di mesin pengembang build musl lokal memang tidak bisa (`x86_64-linux-musl-gcc` tidak terpasang); ini sudah begitu sebelum M43 dan tidak terkait `zbus`.

## Copy
Direview agent copywriter. Usulan yang dipakai:
- teks simpan menyebut dialog unlock di desktop;
- `saved to`, mengikuti "saved to vault";
- pola `Failed to … : {e}`;
- `Vault key saved, but not turned on`, `Turned off, but vault key not removed`, dan `Vault key removed, but not turned off` (arm terpisah);
- `Unlock the vault first, then try again`, tanpa `(L)`, karena tombolnya bisa diubah;
- `… is out of date · enter the master password`;
- pesan lock tanpa "it";
- error `unlock canceled` dan `no default keyring found`;
- komentar `settings.toml` yang menegaskan "not the master password";
- `No vault key in system keyring · turned off` untuk Forget tanpa item.

Copywriter juga menemukan dua masalah di kode, yang sudah diperbaiki:
- kunci bisa tersimpan ulang setelah Forget bila `settings.toml` gagal ditulis;
- pesan `L` memakai setelan mentah, bukan `keyring_on()`, sehingga salah ketika `settings.toml` rusak.

## Uji
- **Unit:** `os_keyring::only_32_byte_secrets_are_keys`, `os_keyring::errors_are_short_ui_text`.
- **E2E** (pty + pyte; `dbus-run-session` + `gnome-keyring-daemon` terisolasi dengan HOME sementara, jadi keyring user tidak disentuh; container `shelm-e2e-ssh`): **28/28 lulus** dengan binary debug.
  1. Buat vault, login, password tersimpan.
  2. Palette Remember:
     - muncul flash;
     - `vault_keyring = true`;
     - item `shelm vault key` ada (diperiksa dengan `secret-tool`);
     - isinya 32 byte dan tidak berisi master password.
  3. Start ulang: `Vault unlocked from system keyring`, lalu connect tanpa dialog master atau password.
  4. `L`: pesan lock benar; setelah dikunci, connect tetap tanpa dialog.
  5. Ganti master password (`P`): kunci di keyring berganti, dan start ulang terbuka dengan kunci baru.
  6. Kunci basi (32 byte salah, ditulis lewat `secret-tool`): pesan out of date, muncul dialog Unlock vault, dan setelah master diketik kunci diperbaiki.
  7. Tanpa D-Bus (`DBUS_SESSION_BUS_ADDRESS` salah): `Vault not unlocked: system keyring not available` dalam kurang dari 8 detik, lalu dialog Unlock vault, dan master password tetap bekerja.
  8. Forget:
     - flash muncul, item hilang, dan `vault_keyring = false`;
     - start ulang tidak terbuka otomatis;
     - Forget lagi menampilkan `No vault key in system keyring · turned off`.
  9. Remember saat vault terkunci: `Unlock the vault first`.
- **Binary musl statis** dengan E2E yang sama: semua cek fungsional lulus. Tiga cek teks gagal karena binary musl dibuat sebelum teks hasil review dipasang (`saved to`, `out of date`, `No vault key …`).

## Belum
- KWallet belum diuji otomatis (butuh sesi KDE dan wallet yang dibuat lewat GUI). Masuk checklist manual. KWallet modern (Plasma ≥ 5.97 / 6, `ksecretd`) menyediakan API Secret Service yang sama.
- Belum ada tombol atau checkbox di dialog unlock. Fitur diaktifkan lewat palette agar dialog vault tetap sederhana.
