# M36: SOCKS4/4a dan forward Unix socket

> Tanggal: 2026-12-23 · Backlog forward. Sebelumnya rule D hanya melayani SOCKS5 (klien lama seperti `curl --socks4a` atau beberapa alat Java gagal), dan forward hanya bisa ke alamat TCP, sehingga `/var/run/docker.sock` atau socket database lokal di server tidak bisa dipakai.

## SOCKS4 dan SOCKS4a (rule D)
- Byte pertama permintaan menentukan versinya: `5` = SOCKS5 (seperti sebelumnya), `4` = SOCKS4.
- **SOCKS4:** `CONNECT` ke IPv4. USERID dibaca lalu diabaikan.
- **SOCKS4a:** IP `0.0.0.x` dengan x ≠ 0, lalu nama host. Nama di-resolve di server, sama seperti domain SOCKS5.
- Balasan mengikuti versi klien. SOCKS4 memakai `0x5a` (diizinkan) / `0x5b` (ditolak).
- Rule dengan login (User SOCKS) menolak SOCKS4, karena SOCKS4 tidak punya password. Errornya tercatat di detail forward.
- Daftar forward menampilkan `SOCKS4/5` untuk rule tanpa login, dan `SOCKS5 + auth` untuk rule dengan login.

## Unix socket (rule L dan R)
Bind atau Target yang diawali `/` adalah path Unix socket (maks 104 byte, batas `sun_path`). Format `forwards.toml` tidak berubah.

| Rule | Bind | Target | Cara kerja |
|---|---|---|---|
| L | port lokal | `/var/run/docker.sock` (di server) | channel `direct-streamlocal@openssh.com` |
| L | `/tmp/docker.sock` (lokal) | port / socket di server | `UnixListener` lokal |
| R | `/run/app.sock` (di server) | port / socket lokal | `streamlocal-forward@openssh.com` |
| R | port di server | `/run/user/1000/app.sock` (lokal) | `UnixStream` ke socket lokal |

- **Socket lokal yang dibuat shelm:**
  - permission 0600;
  - socket lama yang tidak dipakai lagi dihapus;
  - socket yang masih dipakai atau file biasa membuat forward gagal (`socket … is already in use`, `… already exists and is not a socket`);
  - file socket dihapus saat forward berhenti.
- Socket di server (R) butuh `AllowStreamLocalForwarding` (default OpenSSH: yes), dan server juga perlu bisa membuat file di path itu. Server yang menolak menghasilkan `server rejected forward …; check AllowStreamLocalForwarding/StreamLocalBindUnlink` (socket basi di server juga ditolak kecuali `StreamLocalBindUnlink yes`).
- **D dengan socket ditolak** (`Bind: a SOCKS proxy needs a port, not a socket path`), karena klien SOCKS memakai TCP.
- Flash saat jalan menyebut path socket, bukan nomor port.

## Implementasi
- `shelm-core::forwards`:
  - `Endpoint { Tcp, Unix }` + `Display`;
  - `parse_endpoint`;
  - `validate` mendukung path;
  - header file diperbarui.
- `shelm-ssh::forward`:
  - `Spec::Local` / `Remote` memakai `Endpoint`;
  - `open_target`, `relay` generik, `prepare_socket`, `bind_unix`;
  - `RemoteKey { Port, Path }` untuk registry -R;
  - `Running.bound` dan `socket_file`;
  - `socks_handshake` (v4/v5), `socks4_rest`, `socks5_rest`.
- `shelm-ssh::handler`: override `server_channel_open_forwarded_streamlocal`. Bawaan russh menerima channel lalu membuangnya.
- `shelm-tui`: `spec_of` memakai `parse_endpoint` untuk L/R; flash, hint form, dan label daftar forward disesuaikan.

## Pengujian
- Unit test:
  - `unix_socket_endpoints` (core)
  - `socks4_and_4a_requests`
  - `socks4_rejected_when_auth_required`
  - `unix_socket_preparation`: socket hidup ditolak, socket basi dihapus, file biasa ditolak, permission 0600
  - test SOCKS5 lama tetap lulus
- Skenario E2E (ditunda sampai diminta):
  - rule D di `127.0.0.1:1080` ke container, lalu `curl --socks4a 127.0.0.1:1080 http://example.com` dan `curl --socks4 …`;
  - container dengan socket uji (`socat UNIX-LISTEN:/tmp/echo.sock,fork EXEC:cat`), rule L dengan Bind `15000` dan Target `/tmp/echo.sock`: `nc 127.0.0.1 15000` meng-echo;
  - rule L dengan Bind `/tmp/shelm-test.sock`: `socat - UNIX:/tmp/shelm-test.sock`, dan file socket hilang setelah stop;
  - rule R dengan Bind `/tmp/r.sock` di server ke port lokal: `socat - UNIX:/tmp/r.sock` di server.
- Teks UI direview agent copywriter. Usulan yang dipakai: hint Target yang lebih pendek, batas 104 *byte*, `StreamLocalBindUnlink` di error R, dan error SOCKS4 yang lebih jelas. Prefiks ganda `SOCKS: SOCKS …` di error koneksi sudah ada sebelum M36 dan belum diubah.
