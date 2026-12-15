# Isolasi dari SSH lokal (ala Termius)

> Tanggal: 2026-12-15 · Permintaan user: shelm tidak boleh bercampur dengan konfigurasi SSH lokal.

## Ringkasan perubahan
| Bagian | Sebelumnya | Sekarang |
|---|---|---|
| `~/.ssh/config` | dibaca otomatis dan tampil sebagai grup read-only | **tidak dibaca otomatis**, hanya lewat **impor eksplisit** (`I`) |
| `~/.ssh/known_hosts` | dibaca (read-only) | **tidak dibaca sama sekali**; hanya `~/.local/share/shelm/known_hosts` |
| Private key | path file di `~/.ssh` | **Keychain shelm**: private key di vault terenkripsi. Path file tetap bisa dipakai sebagai opsi |
| ssh-agent | dicoba setelah key file | **tidak dipakai** |

Urutan login sekarang: **private key (keychain atau file) → password**.

## Impor dari `~/.ssh/config` (`I` di daftar host)
- Remote Git (GitHub, GitLab, dll., atau `User git`) disembunyikan.
- Host yang **sudah ada** (alamat, port, dan user sama) diberi tanda dan tidak dicentang. Host lain otomatis dicentang.
- `Space` mencentang, `a` mencentang semua, `K` menyalakan atau mematikan impor key, `Enter` menjalankan impor.
- **ProxyJump** dipetakan ke field `jump`:
  - alias yang ikut diimpor atau host shelm yang sudah ada dipakai langsung
  - alias ssh config lain dibuat sebagai host baru
  - `user@host:port` dibuat sebagai host baru
  - multi-hop disusun berantai
- **Key file** diimpor ke keychain bila vault terbuka:
  - key yang sama (fingerprint sama) hanya disimpan sekali
  - key ber-passphrase tetap dirujuk sebagai path, dan jumlahnya dilaporkan, supaya bisa diimpor manual lewat Keychain
  - jump host yang ikut dibuat juga dipetakan key-nya
- Setelah impor, shelm **tidak lagi bergantung** pada `~/.ssh/config` maupun file key aslinya.

## Keychain (`m`, lalu `Tab` sampai tab **Keychain**)
| Tombol | Aksi |
|---|---|
| `g` | buat key **ed25519** baru |
| `i` | impor private key dari file (passphrase ditanyakan bila perlu, lalu disimpan **tanpa** passphrase karena vault sudah terenkripsi) |
| `c` / `Enter` | salin **public key** ke clipboard (OSC 52), untuk ditempel ke `~/.ssh/authorized_keys` server |
| `e` | ganti nama |
| `d` | hapus (ditolak bila key masih dipakai host, grup, identitas, atau defaults) |

- Metadata disimpan di `~/.config/shelm/keys.toml`: nama, algoritma, fingerprint, dan public key. **Tidak ada private key di file ini.**
- Private key disimpan di vault, di entri `key/<id>`.
- Tab ini menampilkan public key dari key yang dipilih. Key yang metadatanya ada tetapi isinya hilang dari vault ditandai ⚠.

## Merujuk key di host, grup, atau identitas
Field **Key** di form menerima:
- **nama key di keychain**, misalnya `Deploy VPS`, yang disimpan di TOML sebagai `key = "vault:deploy-vps"`, atau
- **path file**, misalnya `~/.ssh/id_ed25519`, yang tetap didukung.

Saat login dengan key keychain:
- **Vault terbuka:** key diambil langsung, tanpa prompt.
- **Vault terkunci:** muncul dialog "Buka vault" (`Key "…" tersimpan di vault`). `Esc` membatalkan pemakaian key, lalu shelm lanjut ke password.

## Implementasi
- `shelm-core::keys`: `KeysFile`, `KeyMeta`, dan `KeyRef::{File, Vault}`. `HostTarget.identity_file` diganti menjadi `HostTarget.key: Option<KeyRef>`.
- `shelm-ssh::keys`: `generate_ed25519` (seed 32 byte dari `getrandom`), `import` (dengan deteksi `NeedPassphrase` / `WrongPassphrase`), dan `parse_private`.
- `shelm-ssh::auth`: ssh-agent dihapus. Key keychain diminta lewat `Prompt::VaultKey`, yang dijawab UI dari vault dan tidak pernah lewat input pengguna.
- `shelm-ssh::handler`: hanya memeriksa known_hosts milik shelm.
- `shelm-tui`:
  - `import_ui` (dialog impor)
  - `keychain` (tab Keychain)
  - `Form::with_key_names` / `normalize_key` (nama key ↔ `vault:<id>`)
  - `Source::SshConfig` dihapus

## Pengujian
- Unit test:
  - `KeyRef`, pencarian nama/fingerprint keychain
  - generate dan impor ulang key, impor key ber-passphrase (dibuat dengan `ssh-keygen`), input tidak valid
  - konversi field Key di form
- **E2E isolasi 22/22**:
  - `~/.ssh/config` berisi host tetapi tidak tampil
  - `~/.ssh/known_hosts` **berisi host key server**, tetapi fingerprint tetap ditanyakan
  - **ssh-agent sungguhan berisi key yang valid**, tetapi shelm tetap meminta password
  - impor menghasilkan 2 host + 1 key, `key = "vault:test-key"`, dan `jump = "vps-a"`
  - `keys.toml` tanpa private key, dan vault tidak berisi PEM plaintext
  - **file key asli dihapus, login tetap berhasil dari keychain, termasuk lewat jump host**
  - generate key, salin public key via OSC 52, hapus, dan penolakan hapus key yang dipakai
  - vault terkunci meminta master password
  - `~/.ssh/config` dan `~/.ssh/known_hosts` **tidak berubah**
- Regresi: host manager 41/41, M2 18/18, M3 15/15, M4 16/16, M5 17/17.
