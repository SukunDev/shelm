# M42: sertifikat SSH (`CertificateFile`) dan `HostKeyAlias`

> Tanggal: 2026-12-23 · Roadmap 1.3 ([`48-roadmap.md`](48-roadmap.md)). Sebelumnya kedua directive hanya ditandai `⚠ ignored` saat impor (M32).

## Pemakaian
```toml
[groups.ca]
name = "Signed"
certificate = "~/.ssh/id_ed25519-cert.pub"

[hosts.web]
name = "Web"
address = "10.0.0.5"
key = "~/.ssh/id_ed25519"
group = "ca"
host_key_alias = "web-prod"
```

**Sertifikat:**
- `certificate` berlaku di host, grup, dan `[defaults]`, dengan pewarisan host → grup terdekat → defaults.
- Nilai kosong (`""`, atau `-` di form) mematikan sertifikat.
- Bila tidak diisi di mana pun:
  - key file memakai `<key>-cert.pub` bila file itu ada, seperti OpenSSH;
  - key keychain memakai sertifikat yang tersimpan bersama key itu di `keys.toml` (field `certificate` di entri key; isinya publik).
- Login dengan key mencoba sertifikat dulu. Bila ditolak, key biasa dicoba di langkah yang sama, karena OpenSSH juga mencoba keduanya.
- Sertifikat yang diatur user (path atau keychain) wajib terbaca, valid, dan cocok dengan key. Bila tidak, connect gagal dengan error yang jelas. Sertifikat yang ditemukan otomatis dan tidak valid hanya dilewati, dengan peringatan di `shelm.log`.

**Host key alias:**
- `host_key_alias` (host saja) adalah nama di `known_hosts` shelm yang menggantikan `alamat:port`.
- Disimpan tanpa port (baris `web-prod ssh-ed25519 …`), seperti OpenSSH.
- Beberapa alamat dengan alias sama cukup dipercaya sekali.
- Dialog **Unknown host** menampilkan baris `Key alias`. Peringatan `HOST KEY CHANGED` menyebut alias itu.

**Form dan detail:**
- Form host mendapat field **Certificate** dan **Host key alias**; form grup mendapat **Certificate**.
- Lebar form 72 → 74, supaya semua placeholder tetap utuh setelah label 14 karakter.
- Detail host menampilkan `· certificate` di baris Key bila sertifikat akan dipakai, dan `· host key alias <alias>` di baris Address.

**Impor ssh config:**
- `CertificateFile` didukung, dengan token `%h` (HostName), `%n` (alias), `%r`, `%d`, dan `%%`; `none` berarti tidak ada.
- `HostKeyAlias` dibawa apa adanya.
- Bila "import key files to keychain" aktif dan key masuk keychain, isi sertifikat (`CertificateFile`, atau `<key>-cert.pub`) diperiksa cocok dengan key lalu disimpan di `keys.toml`, dan host tidak menyimpan path. Host hasil impor jadi tidak bergantung pada file di `~/.ssh` (keputusan #30).
- Flash impor: `Imported 1 host, 1 key and 1 certificate to keychain`.

## Perubahan
| File | Isi |
|---|---|
| `crates/shelm-core/src/keys.rs` | `CertRef` (Auto / Off / File / Inline), `KeyMeta.certificate`, `default_cert_path` |
| `crates/shelm-core/src/hosts.rs` | `certificate` di Defaults/Group/Host, `host_key_alias` di Host, `cert_ref`, `resolve` mengisi target |
| `crates/shelm-core/src/lib.rs` | `HostTarget.certificate`, `HostTarget.host_key_alias` |
| `crates/shelm-core/src/ssh_config.rs` | `CertificateFile` (+ token), `HostKeyAlias`; daftar `UNSUPPORTED` kosong |
| `crates/shelm-ssh/src/auth.rs` | `try_key` (sertifikat → key biasa), `load_cert`, path disingkat `~` di error |
| `crates/shelm-ssh/src/handler.rs`, `prompt.rs`, `lib.rs` | Alias untuk cek dan simpan known_hosts, `Prompt::UnknownHostKey.alias` |
| `crates/shelm-ssh/src/keys.rs` | `check_certificate` (cocok dengan public key, bentuk baku) |
| `crates/shelm-tui/src/form.rs` | Field Certificate (host 14, grup 11), Host key alias (host 15), validasi |
| `crates/shelm-tui/src/hostlist.rs`, `app.rs` | `attach_key_cert`: sertifikat keychain ke target host dan jump host |
| `crates/shelm-tui/src/import_ui.rs` | `import_cert`, flash gabungan key + sertifikat |
| `crates/shelm-tui/src/ui/dialogs.rs`, `ui/hosts.rs` | Baris `Key alias`, lebar form, akhiran detail |

## Kompatibilitas dan keamanan
- Field baru opsional dan tidak ditulis bila kosong. `hosts.toml`, `keys.toml`, dan `known_hosts` lama tidak berubah.
- **Perubahan perilaku kecil:** host dengan key file yang di sebelahnya ada `<key>-cert.pub` sekarang mencoba sertifikat itu dulu. Bila sertifikat ditolak, key biasa tetap dicoba, jadi login yang sebelumnya berhasil tetap berhasil. Ini sama dengan OpenSSH.
- Sertifikat dan public key bukan rahasia, jadi disimpan di `keys.toml`, bukan di vault. Private key tetap hanya di vault.
- Alias hanya mengubah nama yang dicari dan disimpan di known_hosts shelm. Verifikasi host key tetap wajib: alias tidak pernah melewati pemeriksaan. Alias yang sama untuk server yang berbeda akan memunculkan `HOST KEY CHANGED`, sama seperti OpenSSH.
- Sertifikat yang tidak cocok dengan key ditolak sebelum dikirim ke server.
- Di luar cakupan: host certificate (`@cert-authority` di known_hosts), dan menambah sertifikat ke key keychain secara manual lewat UI (saat ini lewat impor, atau dengan field `certificate` berisi path).

## Copy
Direview agent copywriter. Usulan yang dipakai:
- placeholder sertifikat diringkas menjadi `path to *-cert.pub (empty = inherit, - = none)` (perilaku `<key>-cert.pub` dijelaskan di panduan);
- placeholder alias `name for known_hosts instead of address (optional)`;
- error form `Host key alias must not contain spaces or commas`;
- path di error disingkat `~`, dengan error terpisah untuk "tidak bisa dibaca" (`can't read certificate file …`) selain "tidak ada";
- baris dialog `Key alias`, bukan `Saved as`, karena key belum tersimpan sebelum `y`;
- akhiran detail `· host key alias …`;
- flash impor digabung (`1 key and 1 certificate to keychain`);
- form dilebarkan 2 kolom.

Temuan copywriter di luar scope, dicatat untuk M52: `(import manually in Keychain)` memakai huruf K besar.

## Uji
- **Unit:**
  - `hosts::certificate_and_host_key_alias`: pewarisan grup/defaults, kosong = Off, alias dipangkas atau diabaikan, Auto, `default_cert_path`;
  - `ssh_config::certificate_and_host_key_alias`: token `%h`, `none`, nilai pertama menang;
  - `ssh_config::proxy_command_and_unsupported_directives` (diperbarui);
  - `keys::certificate_must_match_key`: sertifikat dari CA uji yang dibuat di test.
- **E2E** (container `shelm-e2e-ssh` dengan `TrustedUserCAKeys` berisi CA uji; sertifikat dibuat dengan `ssh-keygen -s`, principal `tester`): **27/27 lulus**.
  - A. `<key>-cert.pub` otomatis: detail `· certificate`, masuk tanpa password, dan log server `Accepted certificate ID "m42"`.
  - B. `certificate = ""`: key (yang tidak ada di authorized_keys) ditolak, muncul dialog password, dan detail tanpa `· certificate`.
  - C. Sertifikat eksplisit untuk key tanpa `-cert.pub` di sebelahnya: masuk.
  - D. Sertifikat untuk key lain: `certificate (…) does not match the key`.
  - E. File tidak ada: `certificate file not found: …`.
  - G. Diwariskan dari grup: masuk.
  - J. HostKeyAlias:
    - `127.0.0.1` dengan alias `shared-box`: dialog menampilkan `Key alias shared-box`, dan known_hosts berisi `shared-box …` tanpa port;
    - `localhost` dengan alias yang sama: tanpa dialog host key;
    - kontrol: `localhost` tanpa alias tetap ditanya.
  - I1. Impor tanpa vault: tanpa `⚠ ignored`; `certificate = "~/.ssh/id_m42-cert.pub"` dan `host_key_alias` tersimpan.
  - I2. Impor dengan vault yang baru dibuat:
    - flash `Imported 1 host, 1 key and 1 certificate to keychain`;
    - `hosts.toml` memakai `vault:` tanpa `certificate`, dan `keys.toml` berisi sertifikat;
    - setelah `~/.ssh` dihapus, login tetap berhasil lewat sertifikat (log server), dialog menampilkan `Key alias imp-alias`, dan known_hosts berisi `imp-alias`.
  - Regresi M41 (16 skenario): lulus.
