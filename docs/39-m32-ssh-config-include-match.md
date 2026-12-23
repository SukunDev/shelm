# M32: `Include` dan `Match` di impor ssh config

> Tanggal: 2026-12-23 · Backlog SSH. Sebelumnya blok `Match` dibuang diam-diam dan `Include` tidak diikuti, sehingga host di `~/.ssh/config.d/*` tidak pernah muncul di dialog impor.

Parser tetap hanya dipakai saat impor (`I`); shelm tidak membaca `~/.ssh/config` otomatis (prinsip isolasi, #12).

## Include
- Baris `Include` diganti isi file yang dirujuknya, **di tempatnya**. Include di dalam blok `Host`/`Match` berlaku di bawah kondisi blok itu, seperti OpenSSH.
- Beberapa argumen dalam satu baris boleh. `~` diekspansi, dan path relatif dihitung dari folder config (`~/.ssh`).
- Wildcard (`*`, `?`) didukung di nama file, misalnya `conf.d/*.conf`. Hasilnya diurut nama, dan folder dilewati.
- File yang tidak ada diabaikan, sama seperti OpenSSH.
- Maksimal 16 tingkat. Lebih dari itu (termasuk include yang memanggil dirinya sendiri) dilewati dengan peringatan.

## Match
- Kriteria yang didukung: `all`, `host`, `originalhost`, `user`. Argumennya berupa daftar pola dengan koma dan `!`. Kriteria juga boleh dinegasikan (`!host`). Semua kriteria dalam satu baris harus cocok.
  - `host` dicocokkan dengan HostName yang sudah diketahui sampai titik itu (atau alias bila belum ada).
  - `originalhost` dicocokkan dengan alias.
  - `user` dicocokkan dengan user yang sudah diketahui, atau user lokal.
- Kriteria lain (`exec`, `localuser`, `canonical`, `final`, `tagged`, `localnetwork`, `version`) membuat **seluruh blok dilewati**, dengan satu peringatan di dialog. `Match exec` sengaja tidak dijalankan: impor tidak boleh menjalankan perintah dari file config.

## Perbaikan sekalian
- Directive sebelum `Host` pertama berlaku untuk semua host (dulu dibuang).
- Pola negasi di `Host * !db` benar-benar mengecualikan `db` (dulu diabaikan, sehingga `db` ikut).

## Peringatan di dialog impor
- **Per host:** directive yang memengaruhi koneksi tetapi belum didukung (saat M32: `ProxyCommand`, `CertificateFile`, `HostKeyAlias`; ketiganya didukung sejak M33 dan M42) ditandai `⚠ ignored: …` di baris host, sebelum path key agar tidak terpotong, dan juga dicatat di `shelm.log`. Directive lain (mis. `ServerAliveInterval`) diabaikan tanpa peringatan karena tidak mengubah ke mana shelm connect.
- **Global** (Match / Include): satu baris ⚠ di bawah judul. Sisanya ditulis di `shelm.log`.

## Implementasi
- `shelm-core::ssh_config`:
  - `load(path) -> SshConfig { hosts, warnings }`;
  - `read_into` / `include_targets` untuk Include;
  - `Cond { Host, Match, Never }` dan `parse_match`;
  - `pattern_list` (pola + negasi);
  - `resolve` menggabungkan blok yang berlaku, dengan nilai pertama menang;
  - `SshConfigHost.warnings`.
- `parse(src)` tidak mengikuti Include (dipakai untuk test).
- `shelm-tui`: `ImportDialog.warnings`, ditampilkan di `ui/import.rs`.

## Pengujian
- Unit test:
  - `global_directives_and_negated_patterns`
  - `match_criteria`: host, originalhost + user, `!host`, `exec` dilewati, `all`
  - `unsupported_directives_warn_per_host`
  - `include_relative_glob_nested_and_recursive`
  - `missing_file_is_empty`
  - test lama tetap lulus
- Skenario E2E (ditunda sampai diminta): `HOME` sementara berisi `~/.ssh/config` dengan `Include conf.d/*.conf`, `Match host`, `Match exec`, dan `ProxyCommand`, lalu `I` di daftar host. Yang dicek: host dari file include muncul, peringatan global dan per host tampil, dan hasil impor ke `hosts.toml` benar.
- Teks UI direview agent copywriter dan semua usulannya dipakai: `Match exec not supported; settings ignored`, `Include too deep or looping, skipped: …`, dan per host `⚠ ignored: A, B`.
