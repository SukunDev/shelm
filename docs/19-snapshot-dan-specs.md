# Snapshot sesi (M11), specs VPS (M12), ganti master password (M13)

> Tanggal: 2026-12-16 · Status: **M11, M12, dan M13 selesai** (dikerjakan berurutan M12 → M13 → M11)

Keputusan user:

| Topik | Pilihan |
|---|---|
| Isi snapshot | seperti *restore session*: apa yang terakhir dikerjakan masih terlihat |
| Seberapa utuh | **tampilan + folder**: layout, isi layar/scrollback, dan folder terakhir. Proses yang sedang berjalan **tidak** dilanjutkan, dan tidak butuh apa pun di server |
| Pemicu | keluar shelm (`^a q`), shelm crash atau terminal ditutup paksa, koneksi putus |
| Saat shelm dibuka | **langsung pulihkan**, tanpa bertanya |
| Specs | statis + pemakaian saat diambil |
| Kapan specs diambil | otomatis setiap connect |
| Ganti master password vault | wajib memasukkan **password lama** dulu |

---

## M11: Snapshot sesi

### Perilaku
- shelm menyimpan snapshot sesi terakhir yang berisi:
  - semua tab
  - susunan split dan rasionya
  - host tiap pane
  - **isi layar + scrollback**, maksimal 2.000 baris per pane
  - **folder kerja** tiap pane terminal
  - path panel SFTP
- **Sesi yang berakhir karena `exit` di VPS tidak masuk snapshot.** Begitu juga pane/tab yang ditutup dengan `^a x` / `^a &`, dan pane hasil snippet.
- Pane yang koneksinya **putus**, sedang menunggu reconnect, atau gagal reconnect **tetap** masuk snapshot.
- **Saat shelm dibuka** dan ada snapshot:
  - Tab dan pane langsung dibuat ulang.
  - Isi layar lama digambar lagi, lalu muncul garis pemisah `── sesi dipulihkan · disimpan 5 mnt lalu ──`. Waktunya ditulis relatif, karena shelm tidak membawa data zona waktu.
  - Selama menyambung, pane menampilkan kotak netral `↻ Memulihkan sesi terakhir · Menyambung ke server…`. Bila percobaan gagal, kotak berubah menjadi tampilan sambung ulang biasa (⚠, hitungan mundur, maksimal 5 percobaan).
  - Tiap pane connect ulang dan membuka shell baru **di folder terakhir**. Pane ke host yang sama tetap berbagi satu koneksi, jadi prompt password/fingerprint muncul paling banyak sekali per host.
  - Host yang sudah dihapus dilewati dengan pesan.
- **Keluar tanpa menyimpan:** dialog keluar `^a q` mendapat pilihan baru:
  - `y`: keluar, dan sesi dipulihkan nanti
  - `b`: keluar dan buang snapshot
  - `n`: batal

### Kapan snapshot ditulis
- **Berkala:** setiap 5 detik bila ada perubahan. Ini menutup kasus crash dan terminal yang ditutup paksa.
- **Segera:** saat `^a q` (sebelum koneksi diputus, selagi isi layar masih ada) dan saat sebuah sesi berakhir atau putus. Perubahan layout tertangkap oleh tick 5 detik.
- Ditulis hanya bila isinya berubah (dibandingkan lewat hash). Snapshot kosong menghapus file.
- **Atomik:** ditulis ke file sementara lalu `rename`, sehingga file tidak pernah setengah jadi.

### Melacak folder kerja
Koneksi yang sudah putus tidak bisa ditanya, jadi folder kerja harus dilacak **selama sesi hidup**. Urutan sumbernya:
1. **OSC 7** (`file://host/path`), bila shell di server mengirimnya. fish dan beberapa konfigurasi zsh melakukannya.
2. **Penanda environment:**
   - Shell dibuka dengan `LC_SHELM_PANE=<id>`. Prefiks `LC_` lolos `AcceptEnv LANG LC_*`, konfigurasi bawaan sshd di Debian/Ubuntu/RHEL.
   - Setiap ±10 detik, satu perintah ringan lewat channel exec terpisah membaca `readlink /proc/<pid>/cwd` dari shell yang punya penanda itu.
   - Satu exec dipakai untuk semua pane di koneksi yang sama. Terminal tidak terganggu.
3. **Judul jendela** bergaya `user@host: ~/path`, yang dipakai bawaan bash di Debian/Ubuntu.
4. Bila semua gagal, shell dibuka di home seperti biasa.

Saat memulihkan, shell dibuka lewat `exec` dengan PTY:

```sh
sh -c 'd="<folder>"; case $d in "~"*) d=$HOME${d#"~"};; esac; cd -- "$d" 2>/dev/null || cd; exec "${SHELL:-/bin/sh}" -l'
```

- Dengan cara ini tidak ada perintah `cd` yang terlihat di layar atau masuk history.
- Skrip selalu dijalankan `sh`, jadi shell login apa pun (bash/zsh/fish) aman.
- Path yang mengandung karakter khusus (kutip, `$`, dan sejenisnya) tidak ditulis ke perintah. Path itu diteruskan lewat env `LC_SHELM_CWD`, sehingga tidak perlu di-quote.
- Folder yang sudah tidak ada akan jatuh ke home.
- Hal yang sama berlaku untuk **sambung ulang M7**, dan **split baru** (`^a v` / `^a -`) mulai di folder pane asalnya.

### Penyimpanan
- File: `~/.local/state/shelm/session.json`. Ini state, bukan config, sehingga tidak ikut sync atau git.
- Isi layar disimpan **beserta warna** sebagai teks ANSI, dan diputar ulang ke emulator saat dipulihkan.
- Permission file `0600`. **Catatan keamanan:** scrollback bisa berisi data sensitif (output perintah, token yang pernah di-`echo`). File ini tidak dienkripsi supaya pemulihan tidak meminta master password. Pertimbangan ini ditulis di panduan, dan `b` di dialog keluar membuang snapshot.

### Batasan
- Proses yang sedang berjalan (build, `htop`, `tail -f`, vim) **tidak** dilanjutkan, karena shell di server mati bersama koneksi. Yang kembali adalah tampilannya dan folder kerjanya.
- Bila pane sedang di aplikasi layar penuh (vim, htop), yang disimpan adalah layar shell di bawahnya, bukan layar aplikasi.
- Folder kerja tidak bisa dilacak bila server bukan Linux (tanpa `/proc`), sshd menolak `LC_*`, dan shell tidak mengirim OSC 7 maupun judul `user@host: path`. Contohnya container `linuxserver/openssh-server` dengan konfigurasi bawaan.
- Probe folder berjalan setiap 10 detik, jadi `cd` yang dilakukan kurang dari 10 detik sebelum crash bisa terlewat. Bila snapshot ditulis karena `^a q`, nilai terakhir dari OSC 7 dan judul tetap terekam.
- Dua instance shelm yang berjalan bersamaan saling menimpa `session.json`. Yang terakhir menulis yang menang.

### Implementasi M11
- `shelm-term`:
  - `TermEvent::Cwd` dari pemindai OSC 7 di `AlacrittyBackend::process`. vte tidak meneruskan OSC 7, jadi pemindaian dilakukan sebelum parser. Pemindai tahan terhadap sekuens yang terpotong di antara dua chunk.
  - `dump_ansi(max_lines)` menulis SGR untuk warna (named/indexed/RGB) dan atribut. Hasilnya `None` saat alt screen aktif, dan snapshot lalu memakai dump terakhir yang tersimpan di cache.
- `shelm-ssh::ShellOpts { env, cwd }` dan `cwd_command`.
- `shelm-tui`:
  - `PaneState::Ended { msg, restorable }`. `exit` dan "Server menutup koneksi" tidak dipulihkan.
  - `Pane { token, cwd, cwd_src }` dengan prioritas sumber `Osc7 > Probe > Title > Restored`.
  - `snapshot.rs` berisi:
    - DTO serde (`Snapshot`/`TabSnap`/`NodeSnap`/`PaneSnap`)
    - `build_snapshot`, `save_snapshot` (atomik 0600, tulis hanya bila berubah)
    - `restore_session`
    - `cwd_probe_tick` dan `parse_cwd_probe` (pid terkecil per token = shell-nya)
    - `title_cwd`
  - Pemulihan memakai mesin sambung ulang M7 lewat `Lost::restored` (satu grup per host) dan `Leftover::new` (emulator berisi layar lama, tanpa banner "tersambung ulang").
  - Dialog keluar mendapat `b`. Sebelum `shutdown()`, shelm menyimpan snapshot atau membuangnya.

### Hasil uji M11
- Unit:
  - OSC 7: terpotong di antara chunk, diakhiri ST maupun BEL, dan percent-decode
  - round-trip `dump_ansi`: teks **dan** buffer render identik, termasuk warna
  - alt screen tidak di-dump, dan batas jumlah baris dipatuhi
  - layout: round-trip dan pemangkasan pane yang hilang
  - parser probe (pid terkecil per token), parser judul, dan quoting `cwd_command`
- **E2E fase A** (sshd bawaan container, tanpa `AcceptEnv`), **20/20**:
  - split baru mulai di folder pane asal
  - snapshot berkala ber-permission 0600
  - dialog keluar menawarkan `b`
  - saat dibuka lagi, sesi langsung dipulihkan dengan layar lama
  - tab 2 kembali di `/etc` (dari judul) dan tab 1 di `/tmp` (dari OSC 7), dengan split ikut pulih
  - pane yang di-`exit` tidak dipulihkan
  - setelah `kill -9`, output terakhir dan folder `/var` kembali
  - `b` menghapus `session.json`, dan shelm dibuka di daftar host
- **E2E fase B** (`AcceptEnv LANG LC_*` seperti Debian/Ubuntu), **3/3**: probe `/proc` mencatat `/usr/share`, lalu sesi dipulihkan di sana. `$LC_SHELM_PANE` terpasang di shell.
- **E2E tambahan 7/7:**
  - 4 pane (2 tab, split vertikal + horizontal) pulih dengan **1 prompt password**
  - setelah `docker restart`, pane yang putus tetap di snapshot beserta isi layarnya
- **Regresi 10/10:**
  - split dan broadcast
  - drag-copy OSC 52 dan Ctrl+Backspace
  - sambung ulang M7 kini kembali ke folder `/tmp`
  - SFTP `^a s` dan keluar bersih
  - M12 16/16 (tes kini keluar dengan `b`, karena sesi sekarang dipulihkan) dan M13 12/12

---

## M12: Specs VPS di detail host

### Perilaku
- Setiap kali **koneksi baru** ke sebuah host berhasil, shelm menjalankan satu skrip POSIX `sh` ringan di background lewat channel exec. Terminal tidak terganggu, dan jump host ikut berlaku.
- Pengambilan dibatasi paling sering sekali per 10 menit per host.
- Hasilnya disimpan di `~/.local/state/shelm/specs.json`, sehingga detail host tetap menampilkan **data terakhir** saat offline, beserta waktunya.
- Panel **Detail** di daftar host mendapat bagian **Server**:

```
 Server   diambil 5 mnt lalu
     OS   Ubuntu 24.04.1 LTS · x86_64
 Kernel   6.8.0-49-generic
    CPU   4 core · AMD EPYC 7543
    RAM   ████░░░░░░  1,2 / 3,8 GB  (32%)
   Disk   ██████░░░░  24 / 40 GB  (60%)  /
 Uptime   12 hari
   Load   0,42  0,35  0,30
     IP   10.0.1.10
```

### Data yang diambil
Semua diambil dari sumber standar, dengan nilai kosong bila tidak tersedia:

| Data | Sumber |
|---|---|
| OS | `/etc/os-release` `PRETTY_NAME`, fallback `uname -s` |
| Kernel dan arsitektur | `uname -r`, `uname -m` |
| Hostname | `hostname` |
| CPU | `nproc`, model dari `/proc/cpuinfo` |
| Virtualisasi | `systemd-detect-virt`, bila ada |
| RAM dan swap | `/proc/meminfo` (`MemTotal`, `MemAvailable`, `SwapTotal`, `SwapFree`) |
| Disk | `df -kP /` |
| Uptime | `/proc/uptime` |
| Load | `/proc/loadavg` |
| IP | `hostname -I`, alamat pertama. Tidak memanggil layanan luar |

- Skrip hanya **membaca**, dan selesai dalam timeout 10 detik.
- Bila gagal, misalnya karena restricted shell, `ForceCommand`, atau server bukan Linux, detail menampilkan `Specs tidak tersedia` dengan alasan singkat. Koneksi tetap normal.
- Warna batang: hijau di bawah 70%, kuning 70–90%, merah di atas 90%.

### Batasan
- ~~Angka pemakaian adalah **potret saat connect**, bukan live monitoring~~: live monitoring ada sejak M20, lihat [`27-m20-live-monitoring.md`](27-m20-live-monitoring.md).
- Server non-Linux (BSD, macOS) hanya mendapat OS, kernel, dan arsitektur.
- Probe yang gagal tidak menimpa data bagus yang sudah tersimpan. Dibatasi 10 menit per host hanya bila data terakhir berhasil, jadi probe yang gagal akan dicoba lagi pada connect berikutnya.

### Implementasi M12
- `shelm-core::specs`:
  - `PROBE_SCRIPT` (dijalankan sebagai `sh -c '…'`, sehingga shell login apa pun, termasuk fish, tetap bisa)
  - `parse_probe`, `HostSpecs`, dan `SpecsFile` (`load` yang toleran terhadap file rusak, `save` atomik 0600)
- `shelm-core::persist::write_private_atomic`: tulis atomik dengan permission 0600. Vault kini juga memakainya.
- `Paths::specs_file()` / `session_file()`.
- `shelm-tui`:
  - `start_connect` dan koneksi background forward mengirim `AppEvent::ConnUp(host_id, Weak<Connection>)`.
  - `specs_ui::on_conn_up` menjalankan probe dengan timeout 10 detik. `Arc` koneksi hanya dipegang selama exec, supaya koneksi tetap bisa ditutup seperti biasa.
  - Hasilnya masuk lewat `AppEvent::Specs` dan dirender oleh `spec_lines` di `ui/hosts.rs`.
  - Menghapus host ikut menghapus specs-nya.

### Hasil uji M12
- Unit:
  - parser keluaran Linux dan non-Linux / sampah
  - round-trip file dan file rusak
  - script tanpa kutip tunggal
  - format GB/MB, durasi, persen batang, dan warna
- **E2E 16/16** (container Alpine):
  - specs tampil setelah connect, dengan OS sesuai `/etc/os-release` server, CPU, RAM, Disk, Uptime, Load, dan label waktu
  - `specs.json` ber-permission 0600
  - connect kedua dalam 10 menit tidak memicu probe (dicek dari log)
  - setelah shelm dibuka ulang, specs tampil tanpa connect
  - menghapus host ikut menghapus entri specs-nya

---

## M13: Ganti master password vault

### Perilaku
- Tombol **`P`** di daftar host membuka dialog **Ganti master password**. Tombol ini juga tercantum di bantuan `?`.
- Dialog berisi tiga field tersamar (`•••`):
  1. **Password lama**
  2. **Password baru**
  3. **Ulangi password baru**
- **Password lama selalu wajib**, termasuk saat vault sedang terbuka. Tujuannya: orang yang sempat memakai komputer yang vault-nya terbuka tidak bisa mengambil alih vault.
- Validasi, dengan pesan singkat di dialog:

  | Kondisi | Pesan |
  |---|---|
  | password lama salah | `Password lama salah` |
  | password baru kosong | `Isi password baru` (tanpa batas panjang minimum) |
  | ulangan tidak sama | `Password baru tidak sama` |
  | password baru sama dengan yang lama | `Password baru harus beda` |

- Bila password lama salah, isian field itu dikosongkan dan fokus kembali ke sana. Argon2 sudah memberi jeda alami di setiap percobaan.
- Bila vault belum dibuat, `P` menampilkan `Vault belum dibuat` dan menyarankan `L`.
- Setelah berhasil:
  - Vault tetap terbuka dengan kunci baru.
  - Muncul pesan `Master password diganti`.
  - Timer auto-lock direset.

### Cara kerja
1. Password lama di-derive dengan salt dan parameter KDF milik file saat ini, lalu dipakai mendekripsi vault. Dekripsi yang gagal berarti password lama salah. Bila vault sedang terbuka, hasilnya juga dibandingkan dengan kunci yang aktif.
2. Dibuat **salt acak baru**, dan password baru di-derive dengan parameter KDF default saat ini. Dengan begitu, parameter lama ikut ter-upgrade.
3. Semua entri didekripsi lalu dienkripsi ulang dengan kunci baru, dengan nonce baru. Header dan index tetap menjadi AAD.
4. File ditulis **atomik** (`vault.shelm.tmp`, lalu `rename`, seperti `Vault::write` sekarang). Bila gagal di tengah jalan, file lama tetap utuh dan dipakai.
5. Kedua derivasi Argon2 berjalan di luar thread UI, seperti `start_kdf` sekarang. Dialog menampilkan `Memproses…` selama derivasi berjalan.
6. Password lama dan baru disimpan dalam `Zeroizing` dan dihapus dari memori setelah selesai.

### Implementasi M13
- `shelm-core::vault`:
  - `decrypt_file` (dipisah dari `unlock_with_key`)
  - `rekey(old, new_kdf, new)`:
    - memverifikasi password lama terhadap **file**
    - mengenkripsi ulang semua entri dengan salt baru
    - mengembalikan state lama bila gagal menulis
    - **menghapus `vault.shelm.bak`**, karena backup itu masih bisa dibuka dengan password lama
- `shelm-tui::vault_pw`:
  - `PasswordModal` dengan 3 field dan validasi berikut, dicek sebelum Argon2:
    - password lama wajib diisi
    - password baru tidak boleh kosong (tanpa batas panjang minimum)
    - ulangan harus sama
    - password baru harus berbeda dari yang lama
  - Dua derivasi Argon2 berjalan dalam satu `spawn_blocking`, lalu hasilnya dikirim lewat `AppEvent::VaultRekey`.
- `P` di daftar host. Ada juga branch paste untuk dialog ini dan baris bantuan di `?`.

### Hasil uji M13
- Unit:
  - rekey ditolak bila password lama salah, dan file tidak berubah
  - berhasil dari keadaan terkunci maupun terbuka
  - entri dan index tetap utuh, dan salt berubah
  - `.bak` terhapus
  - setelah rekey, password lama ditolak
  - aturan validasi dialog
- **E2E 12/12:**
  - `P` tanpa vault: muncul pesan
  - password lama salah: ditolak
  - ulangan berbeda: ditolak
  - berhasil, dan `.bak` hilang
  - setelah `L`, password lama ditolak dan password baru membuka vault
  - connect ulang tanpa prompt password (password diambil dari vault yang sudah di-rekey)

---

## Urutan kerja yang diusulkan
1. **M12 specs** lebih dulu: lebih kecil dan berdiri sendiri. Komponen pengambilnya (exec di background per koneksi) nanti dipakai ulang oleh pelacak folder di M11.
2. **M13 ganti master password**: kecil dan terisolasi di vault.
3. **M11 snapshot:** pelacakan folder, lalu serialisasi layout + layar, lalu pemulihan saat startup, lalu dialog keluar.

## Pengujian M11 & M12
- Unit:
  - parser keluaran skrip specs, termasuk data kosong dan server non-Linux
  - format angka dan batang
  - round-trip `session.json`: layout, rasio, dan isi layar ANSI
  - parser OSC 7 dan judul `user@host: path`
- E2E (container Docker):
  - specs tampil setelah connect dan tetap ada setelah shelm dibuka ulang tanpa koneksi
  - `cd /tmp`, lalu `^a q`, lalu buka lagi: tab dan split kembali, isi layar lama terlihat, dan `pwd` = `/tmp`
  - `exit` di VPS: pane tidak dipulihkan
  - `kill -9` pada shelm, lalu buka lagi: sesi dipulihkan
  - `^a q` lalu `b`: tidak ada yang dipulihkan
