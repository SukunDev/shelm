# M33: `ProxyCommand`

> Tanggal: 2026-12-23 · Backlog SSH. Setup seperti Cloudflare Access (`cloudflared`), AWS SSM, atau proxy SOCKS/HTTP korporat hanya bisa dipakai lewat ProxyCommand.

## Pemakaian
```toml
[groups.cf]
name = "Cloudflare"
proxy_command = "cloudflared access ssh --hostname %h"

[hosts.web]
name = "Web"
address = "web.example.com"
group = "cf"
```
- Field **Proxy command** di form host dan grup. Kosong = ikut grup, `-` = tanpa proxy walau grup punya.
- Token: `%h` alamat, `%p` port, `%r` user, `%%` tanda persen. Token lain dibiarkan apa adanya.
- **Tidak bisa digabung dengan jump host** di host yang sama:
  - form menolak;
  - kartu host yang mewarisi keduanya dari grup menampilkan error;
  - di rantai jump host, hanya hop pertama yang boleh memakai proxy command.
- Detail host menampilkan baris `Proxy`, dan kartu menampilkan `via proxy command`.

## Cara kerja
- Hop pertama: `sh -c "<perintah>"`, dengan stdin dan stdout di-pipe lalu digabung (`tokio::io::join`) menjadi stream untuk `russh::client::connect_stream`. Jalur ini sama dengan hop jump host, yang sudah memakai `connect_stream` di atas channel `direct-tcpip`.
- Pengecekan host key tetap memakai alamat dan port host (`known_hosts` milik shelm).
- stderr proses ditampung (maksimal 4 KB). Bila handshake gagal, baris terakhirnya ditempel ke error (`proxy command failed: …`), atau status keluar bila stderr kosong.
- Proses berjalan di process group sendiri (`process_group(0)`). Saat koneksi ditutup, seluruh group di-kill (`kill -KILL -<pgid>`), sehingga proxy berbentuk pipeline ikut berhenti. Kill dilakukan di awal `disconnect`, karena waktu disconnect saat keluar dibatasi. Saat connect gagal atau timeout, `kill_on_drop` juga berlaku.
- **Keamanan:** perintah hanya berasal dari `hosts.toml` milik user sendiri (atau impor ssh config yang dipilih user), sama dengan OpenSSH.

## Impor ssh config
- `ProxyCommand` dibawa ke host. `ProxyCommand none` dianggap kosong.
- Bila host punya `ProxyJump` dan `ProxyCommand`, `ProxyJump` dipakai dan ProxyCommand masuk daftar `⚠ ignored`. OpenSSH memakai yang muncul lebih dulu, tetapi urutannya hilang saat blok digabung.
- Dialog impor menampilkan `proxy <perintah>`.

## Belum
- ~~Wizard host baru tidak punya langkah proxy command~~: ditambahkan di M40 ([`49-m40-wizard-proxy-command.md`](49-m40-wizard-proxy-command.md)).

## Implementasi
- `shelm-core`:
  - `Host.proxy_command` dan `Group.proxy_command`;
  - `HostsFile::proxy_ref`;
  - `HostTarget.proxy_command` dan `proxy_command_expanded()`;
  - `ssh_config` membaca `ProxyCommand`.
- `shelm-ssh`:
  - modul `proxy` (`spawn`, `ProxyProc::explain` / `kill`);
  - `Connection.proxy`;
  - `connect` menolak proxy command di hop selain yang pertama.
- `shelm-tui`:
  - field form (indeks 12 host, 9 grup) dan `PROXY_AND_JUMP`;
  - error di `shelm_entry_target`;
  - detail dan kartu host, serta dialog impor.

## Pengujian
- Unit test:
  - `proxy_command_expansion`
  - `proxy_command_inherits_and_empty_stops`
  - `proxy_command_and_unsupported_directives` (ssh config)
  - `proxy_command_field` (form, bentrok dengan jump, `-`)
  - `stream_is_process_stdio`
  - `explain_uses_stderr`
- Skenario E2E (ditunda sampai diminta):
  - host `127.0.0.1` dengan `proxy_command = "nc %h 2222"` ke container `shelm-e2e-ssh`: login dan shell jalan, dan setelah tab ditutup tidak ada proses `nc` yang tertinggal (`pgrep nc`);
  - `proxy_command = "sh -c 'echo nope >&2; exit 1'"` menampilkan `proxy command failed: nope`;
  - host dengan jump dan proxy sekaligus menampilkan error di kartu.
- Teks UI direview agent copywriter. Usulan yang dipakai: contoh di hint (`e.g. nc %h %p`), hint grup sendiri, error `Proxy command can't be used with a jump host`, `via proxy command`, `proxy <perintah>…` di dialog impor, kode keluar proses, dan hint Log yang dipendekkan agar tidak terpotong oleh label yang lebih panjang. Yang tidak dipakai: memindah field ke sebelah Jump host, karena indeks field form dipakai test dan kode.
