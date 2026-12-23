# M1 selesai: vault, identitas, kelola grup, penyimpanan yang menjaga komentar

> Tanggal: 2026-12-15 · Melanjutkan [`04-host-manager.md`](04-host-manager.md)

## Status roadmap
| Milestone | Status |
|---|---|
| M0 Spike | ✅ teknis. Uji manual (htop/tmux/less/truecolor/emoji) masih menunggu user |
| **M1 Host manager** | ✅ **selesai** |
| M2 Multi-sesi | 🟡 sebagian (tab, prefix, sambung ulang manual, badge). Berikutnya: split, zoom, jump host, copy mode/OSC 52, broadcast |
| M3–M5 | ⬜ |

## 1. Vault terenkripsi
- File `~/.local/share/shelm/vault.shelm` dengan permission 0600.
  - Kunci diturunkan dengan Argon2id: 64 MiB, 3 iterasi.
  - Isi dienkripsi dengan XChaCha20-Poly1305, memakai nonce baru setiap kali ditulis.
  - Penulisan atomik, dengan cadangan `vault.shelm.bak`.
- Header dan index (nama entri) diautentikasi sebagai AAD. Mengubah header membuat vault gagal dibuka.
- Nama entri:

| Entri | Isi |
|---|---|
| `host/<id>/password` | password host di `hosts.toml` |
| `identity/<id>/password` | password identitas. Dipakai bila user host berasal dari identitas |
| `ssh/<alias>/password` | password host dari `~/.ssh/config` |
| `keyfile:<path>/passphrase` | passphrase private key |

**Alur:**
1. Prompt password atau passphrase punya pilihan `Tab` **[x] simpan ke vault**, aktif secara default.
2. Rahasia baru disimpan **setelah login berhasil**. Password yang salah tidak ikut tersimpan.
3. Vault dibuat saat pertama kali dipakai. Master password tidak boleh kosong (tanpa batas panjang minimum sejak 2026-12-16) dan harus dikonfirmasi.
4. Saat connect berikutnya:
   - **Vault terbuka:** rahasia diisi otomatis tanpa prompt.
   - **Vault terkunci:** muncul dialog "Buka vault". `Esc` berarti mengetik rahasianya secara manual.
5. Bila rahasia tersimpan ditolak server (misalnya password sudah diganti), prompt biasa muncul dan nilai di vault diperbarui setelah login berhasil.
6. `L` di daftar host mengunci, membuka, atau membuat vault. Vault terkunci otomatis setelah 15 menit tidak dipakai.
7. Menghapus host atau identitas juga menghapus password-nya dari vault, bila vault sedang terbuka.
8. Derivasi kunci berjalan di thread terpisah, sehingga UI tidak membeku.

## 2. Identitas (`~/.config/shelm/identities.toml`)
```toml
[identities.deploy]
name = "Deploy"
user = "deploy"
key = "~/.ssh/deploy_ed25519"
```
- `i` di daftar host membuka dialog **Identitas**: `n` baru, `e` edit, `d` hapus. Identitas yang masih dipakai tidak bisa dihapus.
- Host, grup, dan `[defaults]` bisa merujuk identitas (`identity = "deploy"`).
- **Urutan resolusi** user dan key, dari yang paling spesifik: host → identitas host → grup → identitas grup → parent grup → … → `[defaults]` → identitas defaults → bawaan.
- Password identitas tersimpan sekali dan dipakai semua host yang memakainya, **kecuali** host itu menimpa user-nya sendiri. Dalam kasus itu password disimpan per host.

## 3. Kelola grup
- `m` membuka dialog **Grup**. `Tab` berpindah antara Grup dan Identitas.
- Field grup: Nama, Parent, User, Port, Key file, Identitas.
- Validasi:
  - nama unik
  - parent harus ada
  - parent tidak boleh membentuk siklus
  - grup yang masih berisi host atau sub-grup tidak bisa dihapus

## 4. Komentar di TOML tetap utuh
`hosts.toml` dan `identities.toml` disimpan dengan **merge rekursif** (`toml_edit`):
- Field atau entri yang tidak berubah tetap memakai teks aslinya, termasuk komentar.
- Yang berubah diganti, yang dihapus dibuang.

## Pengujian
- **57 unit test**:
  - core 16: vault 6, persist 2, identitas, ssh config, dan lain-lain
  - term 30
  - tui 11: form host/grup/identitas, prefix, daftar host, text input
- **E2E 39/39 lulus**. Driver pty dengan pyte dijalankan terhadap container openssh-server, dengan HOME terisolasi. Skenario yang ditambahkan:
  - vault dibuat setelah login, konfirmasi master
  - file terenkripsi dengan mode 0600 dan tanpa plaintext
  - isi otomatis, kunci dengan `L`, master salah ditolak, unlock lalu login otomatis
  - password terhapus bersama host
  - identitas dibuat, grup memakai identitas, grup yang dipakai tidak bisa dihapus
  - host tanpa user dan key berhasil login lewat **identitas grup**
  - komentar `hosts.toml` tetap ada

## Penyimpangan dari spec (sengaja)
- `identities.toml` belum punya field `auth = [...]` untuk mengatur urutan metode. Urutannya tetap: key → agent → password. *(Diperbarui: sejak M26 urutannya key → password → keyboard-interactive, dan ssh-agent sistem tidak dipakai. Lihat [`33-m26-keyboard-interactive.md`](33-m26-keyboard-interactive.md).)*
- `key = "vault"` (private key disimpan di dalam vault) belum didukung. Key tetap berupa file di disk.
- Mengimpor host dari `~/.ssh/config` tidak memindahkan password yang tersimpan di bawah `ssh/<alias>`.
- Belum ada opsi menyimpan master key di OS keyring (rencana pasca-MVP).
