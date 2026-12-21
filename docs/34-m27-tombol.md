# M27: Tabel aksi dan tombol yang bisa diubah (`[keys]`)

> Tanggal: 2026-12-21 · Fitur dari spec (`02-design-spec.md` §3.3: "Semua tombol dapat diubah di config"). Bagian keempat dari rencana M24–M28.

## Cara pakai
```toml
# ~/.config/shelm/settings.toml
[keys]
prefix = "C-b"                 # Ctrl atau Alt + satu tombol

[keys.session]                 # tombol setelah prefix (di sesi dan daftar host)
split-left-right = ["|", "v"]
zoom = []                      # daftar kosong = tanpa tombol

[keys.hosts]                   # tombol langsung di daftar host
new-host = ["n", "N"]
```
- `shelm keys` mencetak semua aksi dengan tombol bawaannya dalam format di atas, siap disalin. Outputnya TOML valid.
- Tombol yang ditulis user **menggantikan** tombol bawaan aksi itu. Bila tombol itu milik aksi lain secara bawaan, aksi lain itu kehilangan tombol tersebut.
- Sintaks tombol: satu karakter (`"q"`, `"|"`), awalan `C-` (Ctrl), `M-`/`A-` (Alt), `S-` (Shift), dan nama `Enter Tab Esc Space Backspace Delete Insert Home End PageUp PageDown Up Down Left Right F1`–`F12`.
- Perubahan berlaku setelah shelm dibuka ulang.

## Tombol tetap (tidak bisa diubah)
- Daftar host: navigasi kartu (`hjkl`, panah, PgUp/PgDn, `g`/`G`, Home/End), `1-9` dan `Tab` (pindah tab), `Esc`.
- Setelah prefix: `1-9`, resize `H J K L` / Shift+panah (bisa diulang tanpa prefix selama 1 detik), dan prefix dua kali (mengirim prefix ke server).
- Mode cari (`/`), copy mode, SFTP, snippet, forward, wizard, dan dialog lain tetap memakai tombolnya sendiri (keputusan user: `[keys]` hanya untuk prefix dan daftar host).

## Peringatan
Entri yang salah diabaikan dan sisanya tetap berlaku. Saat start muncul flash merah, misalnya:
- `settings.toml: keys.hosts: unknown action "teleport"`
- `keys.session: "connect" belongs in [keys.hosts]`
- `keys.hosts.new-host: "j" is reserved` (tombol tetap)
- `keys.session.zoom: "C-a" is the prefix`
- `keys.hosts.sort: "N" is already used by new-host`
- `keys.prefix must be Ctrl or Alt plus a key, e.g. "C-b"` (prefix kembali ke `Ctrl+a`)

Bila ada beberapa: yang pertama ditampilkan, ditambah `(+N more in shelm.log)`; semuanya tercatat di `shelm.log`.

## Settings yang rusak tidak lagi tertimpa
Sebelumnya, `settings.toml` yang gagal diparse diabaikan tanpa pesan. Lebih buruk lagi, menekan `a` di dialog update akan menyimpan setelan bawaan di atas file user. Sekarang:
- flash satu baris `settings.toml: invalid TOML at line 6; using default settings (see shelm.log)`, dengan rincian lengkap di `shelm.log`;
- selama file itu rusak, shelm menolak menyimpannya (`Not saved: settings.toml has errors (see shelm.log)`).

`[keys]` tetap utuh, termasuk komentar, saat setelan lain disimpan (`persist::merge` menghapus kunci yang tidak diserialisasi, jadi `KeysConfig` wajib ikut di `SettingsFile`).

## Bantuan dan hint mengikuti tombol aktif
- Bantuan `?` dibangkitkan dari keymap: judul `In a session (prefix Ctrl+b)`, baris `^b |`, dan seterusnya. Baris yang aksinya tidak punya tombol disembunyikan; tombol ketiga dan seterusnya masuk ke deskripsi sebagai `(or …)`. `(or arrows)` hanya ditulis bila keempat arah masih punya panah.
- Hint status bar (daftar host, tab, bar PREFIX) memakai tombol aktif; hint untuk aksi tanpa tombol dibuang.
- Perubahan kecil copy: `^a 1-9` "go to tab" dan `^a n / ^a p` "next / previous tab" dipisah; `[ / ]` "previous / next filter (group, tag)"; `^a PgUp / PgDn` "scroll history up / down".

## Implementasi
- `shelm-core::settings`: `KeysConfig { prefix, session, hosts }` dan `KeySpec` (satu atau daftar). Error parse ringkas di lapisan teratas (`invalid TOML at line N`).
- `shelm-tui::actions` (baru): `Action`, `Scope`, tabel `ACTIONS` (id, tombol bawaan, label), `Key` (parse, normalisasi, tampilan), `Keymap::build` (bawaan + `[keys]` + peringatan), `default_keys_toml`.
- `Prefix` memegang `Keymap`: deteksi prefix, prefix literal (`prefix_bytes`, mis. `Ctrl+b` = `0x02`), dan lookup tombol setelah prefix. `KeyOutcome` tetap dipakai.
- `App::run_action(Action)`: satu pintu untuk aksi daftar host dan aksi prefix (dipakai juga oleh palette di M28). `hosts_key` kini: tombol tetap, lalu lookup keymap.
- `App.settings_broken` menahan penyimpanan settings yang rusak.

## Pengujian
- Unit test: parse/tampilan tombol, bawaan tanpa bentrok (juga dengan tombol tetap), id unik per scope, override menggantikan dan mengambil tombol, entri salah dilaporkan, aksi di bagian yang salah, `shelm keys` = bawaan, round-trip `[keys]` dengan komentar, error parse ringkas. Test `prefix.rs` lama lulus tanpa diubah.
- **E2E** (pty + `pyte`, `linuxserver/openssh-server`):
  - config bawaan: status bar, bar PREFIX, dan bantuan sama seperti sebelumnya
  - `prefix = "C-b"`, `split-left-right = ["|"]`, `new-host = "N"`, plus `teleport`: flash peringatan; `N` membuka wizard, `n` tidak; `^a` bukan prefix lagi, `^b` ya; `^b |` membelah pane, `^b v` tidak; bantuan dan hint menampilkan `^b`; `[keys]` dan komentarnya utuh setelah `a` di dialog update
  - `settings.toml` rusak: flash satu baris dengan nomor baris; `a` ditolak dan file tidak berubah
- Teks UI direview agent copywriter dalam dua putaran (keputusan #50). Usulan yang dipakai antara lain nama aksi (`host-list`, `split-left-right`, `split-top-bottom`, `next-filter`, `prev-filter`, `lock-vault`), pesan peringatan, dan header `settings.toml`. Copywriter juga menemukan bahwa setelan rusak bisa tertimpa, yang kini dicegah. Daftar aksi berbahasa Inggris dibuat sebagai perintah `shelm keys`, bukan bagian README, karena README berbahasa Indonesia (keputusan #46).
