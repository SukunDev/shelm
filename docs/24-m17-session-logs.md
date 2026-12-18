# M17: Session logs

> Tanggal: 2026-12-18 · Fitur pasca-MVP dari design spec.

## Perilaku
- Output terminal satu pane bisa direkam ke file sebagai **teks bersih**: kode warna, judul jendela, dan escape sequence lain dibuang, jadi file enak dibaca dengan `less` atau dicari dengan `grep`.
- **Menyalakan:**
  - `^a g` di pane terminal menyalakan atau mematikan rekaman. Flash menampilkan path file.
  - `log = true` di host, grup (diwariskan ke grup anak), atau `[defaults]` membuat setiap pane ke host itu direkam **otomatis sejak connect**. Urutannya sama seperti field lain: host → grup terdekat → … → defaults. Bawaannya mati.
  - Form host dan grup punya field **Log** (`y` / `n` / kosong = warisi). Wizard host baru punya pilihan **Session log** di langkah Advanced (`Inherit from group` / `Record to a log file` / `Don't record`).
- **Lokasi:** `~/.local/state/shelm/logs/<id host>/<YYYY-MM-DD_HH-MM-SS>Z-p<pane>.log`. Waktu di nama file dan di header memakai UTC. Folder dibuat 0700 dan file 0600, karena output terminal bisa berisi data sensitif.
- **Isi file:**
  ```
  # shelm session log
  # host: Web Prod (deploy@10.0.1.10:22)
  # started: 2026-12-18 03:07:55 UTC

  Welcome to OpenSSH Server
  host:~$ echo hi
  hi
  # reconnected: 2026-12-18 03:08:13 UTC
  …
  # ended: 2026-12-18 03:20:01 UTC
  ```
- **Aturan teks:**
  - `\r\n` dan `\n` mengakhiri baris.
  - CR tunggal lalu teks berarti baris ditulis ulang, jadi progress bar hanya tersimpan keadaan akhirnya (`100%`).
  - Backspace menghapus satu karakter; karakter kontrol lain dibuang; spasi di ujung baris dibuang.
  - Selama aplikasi layar penuh terbuka (vim, htop, less: layar alternatif `?1049h`/`?1047h`/`?47h`), isinya **tidak direkam**. Sebagai gantinya ditulis satu baris `── full-screen app ──`.
- **Sambung ulang (M7):** slot log dimiliki pane, jadi rekaman berlanjut di file yang sama dengan baris `# reconnected: … UTC`.
- **Split pane** punya file sendiri, dan menyala otomatis bila host `log = true`.
- Bila user mematikan rekaman di sebuah pane, pane itu tidak dinyalakan otomatis lagi, termasuk setelah sambung ulang.
- **Indikator:** badge merah ` REC ` di status bar untuk pane aktif yang merekam, dan `◉` merah di tab yang punya pane merekam.
- Log ditutup (sisa baris + `# ended`) saat rekaman dimatikan, pane atau tab ditutup, atau shelm keluar. Data di-flush ke disk paling lambat tiap 1 detik.
- Bila file log tidak bisa dibuat, muncul `Failed to start session log: <error>`. Bila menulis gagal di tengah jalan (mis. disk penuh), rekaman pane itu berhenti dan dicatat di `shelm.log`.
- Teks UI fitur ini sudah direview agent copywriter (keputusan #50).

## Implementasi
- `shelm-term/src/logtext.rs`: `TextLog`, state machine byte yang tahan chunk terpotong (CSI, OSC/DCS/APC/PM/SOS sampai BEL/ST, escape pendek dan charset). Layar alternatif dilacak dari parameter CSI `?…h/l`, sehingga batasnya tepat di sequence, bukan per chunk. Baris tanpa newline dipotong di 64 KiB.
- `shelm-core`:
  - `log: Option<bool>` di `Host`, `Group`, `Defaults`, diresolusi ke `HostTarget.log`
  - `Paths::session_logs_dir()`
- `shelm-tui/src/session_log.rs`:
  - `SessionLog` (buat file 0600 dengan nama unik, header, `write`, `note`, `flush`, `Drop` menulis penutup) dan `LogSlot = Arc<Mutex<Option<SessionLog>>>`
  - `App::toggle_log`, `auto_log` (dipanggil di `on_connected`), dan `close_logs` (di `shutdown`)
- `tabs.rs`: `Pane.log` dan `Pane.log_off`. Slot diteruskan `open_pane` → `open_session` → `spawn_session`. Saat sambung ulang dengan emulator lama, `note("reconnected")`.
- `session.rs`: setelah `backend.process`, byte diumpankan ke `record(&log, …)`, ditambah tick flush 1 detik dan flush saat channel berakhir.
- `prefix.rs`: `^a g` → `KeyOutcome::ToggleLog`. Bantuan `^a ?` diperbarui.
- `sftp_ui::utc_parts` dipisah dari `format_time` dan dipakai bersama.

## Pengujian
- Unit test:
  - `TextLog`: warna dan judul, sequence dan UTF-8 terpotong antar-chunk, progress bar, backspace, layar penuh beserta penanda, flush baris terakhir, baris sangat panjang
  - `SessionLog`: header, isi bersih, penutup saat drop, permission 0600/0700, nama tidak bentrok, nama folder aman
  - pewarisan `log` (grup parent, grup anak menimpa, host menimpa, defaults)
  - field form `Log` (`y` / `n` / kosong / salah)
- **E2E** terhadap `linuxserver/openssh-server`, shelm di pty dengan config terisolasi dan layar dibaca lewat `pyte`:
  - `^a g`: flash `Session log started: …`, badge ` REC `, dan `◉` di tab
  - `ls --color=always` dan `printf` berwarna tersimpan tanpa satu pun byte ESC; progress `\r1/3 \r2/3 \r3/3` tersimpan `3/3`
  - `vi` → baris `── full-screen app ──`, lalu perintah setelah keluar dari vi terekam lagi
  - `^a g` lagi: `Session log stopped`, dan perintah berikutnya tidak terekam
  - `log = true`: terekam otomatis sejak banner login; split pane membuat file kedua; `docker restart` → kedua file berlanjut dengan `# reconnected` dan perintah setelahnya
  - dimatikan manual lalu `docker restart`: tidak menyala lagi
  - form edit menampilkan `Log │ y`; wizard menyimpan `log = true` dan ringkasannya `Log  on`

## Batasan
- Isi aplikasi layar penuh tidak direkam (hanya penandanya).
- Teks yang ditimpa dengan memindah kursor (bukan CR) tidak direkonstruksi. Log adalah aliran teks, bukan rekaman layar.
- Rekaman yang dinyalakan manual tidak masuk snapshot sesi (M11). Setelah shelm dibuka lagi, rekaman hanya menyala otomatis untuk host `log = true`.
- Tidak ada pembersihan otomatis file log lama.
