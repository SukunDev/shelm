# M26: Login keyboard-interactive dan 2FA

> Tanggal: 2026-12-21 · Fitur dari spec (`02-design-spec.md` §3.4 langkah 4: "password / keyboard-interactive"). Bagian ketiga dari rencana M24–M28.

## Masalah
Sebelumnya shelm hanya mencoba private key lalu password. Server dengan `PasswordAuthentication no` + `KbdInteractiveAuthentication yes` (login lewat PAM, umum di distro yang mengeraskan sshd) tidak bisa dimasuki, begitu juga server 2FA (`AuthenticationMethods publickey,keyboard-interactive` dengan Google Authenticator / Duo).

## Alur login baru
1. **Private key** (file atau keychain) seperti sebelumnya. Tanpa key, shelm mengirim `none` untuk mengetahui metode yang diizinkan server.
2. **Password**, bila server menerimanya, maksimal 3 kali. Juga dipakai sebagai langkah kedua setelah key (`AuthenticationMethods publickey,password`). Bila ditolak 3 kali, login berhenti (tidak ditanya ulang lewat keyboard-interactive).
3. **Keyboard-interactive**, bila server menerimanya: setiap pertanyaan server ditampilkan satu per satu. Maksimal 3 sesi; tiap sesi maksimal 10 putaran pertanyaan.
4. Bila semua gagal, error menyebut metode yang ditawarkan server: `all authentication methods failed for tester@host (server allows: publickey)`.

Semua jalur koneksi memakai fungsi ini: tab, split, jump host, forward background, snippet multi-host, dan sambung ulang.

## Dialog
- Judul ` Server login `, baris `user@host`, lalu teks `name` / `instructions` dari server (redup), lalu pertanyaannya (mis. `Password:` atau `Verification code:`).
- Teks dari server dibersihkan dari karakter kontrol agar tidak bisa menyisipkan escape sequence ke layar, dan dibungkus agar tinggi dialog sesuai isi.
- Pertanyaan dengan `echo` dari server (mis. username) diketik terlihat; selain itu disamarkan.
- `Login failed, try again.` hanya muncul setelah server benar-benar menolak, bukan setelah langkah yang diterima sebagian (password benar, lalu kode 2FA).

## Vault
- Hanya pertanyaan yang berupa **password** yang boleh disimpan dan diisi otomatis dari vault: tidak di-echo, menyebut "password"/"passphrase", dan tidak menyebut code, OTP, token, verification, one-time, 2FA, atau PIN. Disimpan di entri yang sama dengan password biasa (`host/<id>/password`), jadi password yang sudah tersimpan tetap terpakai.
- Kode 2FA tidak pernah disimpan atau diisi otomatis. Forward background yang tersambung ulang diam-diam akan berhenti dengan status "perlu login manual" bila server meminta kode.
- Sambung ulang otomatis memakai password dari vault tanpa dialog.

## Perbaikan bug lama: password salah ikut tersimpan
Bila percobaan pertama salah (dengan "save to vault" aktif) lalu percobaan kedua benar dengan "save" dimatikan, password **salah** dari percobaan pertama tetap tertahan dan disimpan ke vault setelah login berhasil. Ini terjadi juga pada login password biasa. Sekarang jawaban terbaru selalu menggantikan jawaban lama untuk entri vault yang sama, termasuk saat "save" dimatikan.

## Implementasi
- `shelm-ssh::prompt`: varian `Prompt::KbdInteractive { user, host, name, instructions, text, echo, retry, vault_key }`; ikut di `vault_key()` dan `is_retry()`.
- `shelm-ssh::auth`: `Allowed` (metode yang tersisa dari `remaining_methods`), `is_password_prompt`, `kbd_round`, `all_failed`, `MAX_KBD_REQUESTS`.
- `shelm-tui::vault_ui`: input tidak disamarkan untuk `echo: true`; perbaikan `pending_saves`.
- `shelm-tui::ui::dialogs`: dialog ` Server login ` dan `clean_server_text`.

## Pengujian
- Unit test: `password_prompt_detection`, `allowed_methods`.
- **E2E** (pty + `pyte`, container Debian `openssh-server` dengan PAM, `PasswordAuthentication no`):
  - login lewat dialog ` Server login `; password salah memunculkan `Login failed, try again.`, lalu password benar masuk
  - password salah + "save" lalu benar tanpa "save": tidak ada tawaran vault (bug lama di atas)
  - password disimpan ke vault, lalu `docker restart`: `── reconnected ──` tanpa dialog
  - `AuthenticationMethods publickey,keyboard-interactive` dengan key file: key diterima, lalu dialog password tanpa `Login failed`, lalu masuk; tanpa key: error `(server allows: publickey)`
  - regresi: login password biasa ke `linuxserver/openssh-server` tetap jalan
- Teks UI direview agent copywriter (keputusan #50). Usulan dipakai: error `login stopped after 10 rounds of server questions`, dan error "server allows" juga untuk jalur password yang ditolak 3 kali. Copywriter juga menemukan bug `retry` setelah langkah 2FA yang diterima sebagian, yang sudah diperbaiki. Usulan opsional `Login for {user}@{host}` tidak dipakai karena judul dialog sudah memberi konteks.

## Belum diuji
- 2FA sungguhan (Google Authenticator / Duo lewat PAM). Masuk checklist manual.
