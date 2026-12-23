# M48: konfirmasi snippet berisiko

> Tanggal: 2026-12-23 · Roadmap 3.2 ([`48-roadmap.md`](48-roadmap.md)), keputusan #93. Bagian opsional (detail tunnel) tidak dikerjakan.

## Masalah
Snippet bisa berisi perintah yang merusak, seperti `rm -rf`, `dd`, `mkfs`, `reboot`, atau `DROP TABLE`. Satu `Enter` di panel snippet langsung menjalankannya. Sebelumnya konfirmasi hanya ada untuk host produksi di mode multi-host.

## Perilaku
- **Pola bawaan** (`shelm_core::snippets::DEFAULT_RISKY`):
  - hapus massal: `rm -rf`, `rm -fr`, `rm -r`;
  - disk: `dd`, `mkfs`, `wipefs`, `fdisk`, `parted`, `shred`;
  - mesin: `reboot`, `shutdown`, `poweroff`, `halt`, `init 0`, `init 6`, `kill -9 -1`;
  - permission dan firewall: `chmod -R 777`, `chown -R`, `iptables -F`;
  - database: `drop database`, `drop table`, `truncate table`;
  - fork bomb `:(){`.
- **Pencocokan:**
  - dilakukan pada script setelah variabel `{{…}}` diisi;
  - tanpa beda huruf besar, dan spasi beruntun dianggap satu (`rm   -rf` cocok);
  - pola harus berdiri sebagai kata: `dd` tidak cocok dengan `add`, `reboot` tidak cocok dengan `rebooted`. Batas kata hanya diperiksa di sisi pola yang berupa huruf atau angka, sehingga `:(){` tetap cocok.
- **Setelan:** `risky_commands = [...]` di `settings.toml` **menggantikan** daftar bawaan; `[]` mematikan pemeriksaan. Bila tidak diisi, daftar bawaan dipakai.
- **Jalur yang diperiksa:**

| Aksi | Konfirmasi |
|---|---|
| `Enter` (jalankan di pane) | ` Risky command: rm -rf. Run anyway? ` |
| `a` (semua pane) | ` Risky command: rm -rf. Run in all panes? ` |
| `m` (multi-host), hanya berisiko | ` Risky command: rm -rf. Run on 3 hosts? ` |
| `m`, berisiko + host PROD | ` Risky command: rm -rf · 2 PRODUCTION hosts. Run anyway? ` |
| `m`, hanya host PROD | ` 2 PRODUCTION hosts selected. Run anyway? ` (tidak berubah) |
| `p` (tempel) | tidak ditanya; belum ada yang dijalankan |

  - Lebih dari satu pola: `Risky commands: rm -rf, dd, fork bomb +2 more` (maksimal 3 nama, agar petunjuk `y`/`n` tidak terpotong).
  - Baris konfirmasi putih di atas merah, sama dengan konfirmasi host PROD.
- **Hanya `y` yang menjalankan.** `n` dan `Esc` membatalkan tanpa pesan. `Enter` atau tombol lain membatalkan dengan flash `Snippet not run · press y to confirm`, karena Enter adalah tombol yang memicu jalan, dan konfirmasi yang lolos dengan Enter yang sama tidak melindungi apa-apa.

## Perubahan
| File | Isi |
|---|---|
| `crates/shelm-core/src/snippets.rs` | `DEFAULT_RISKY`, `risky_hits` |
| `crates/shelm-core/src/settings.rs` | `risky_commands`, `risky_patterns()`, komentar header |
| `crates/shelm-tui/src/snip_ui.rs` | `RunConfirm`, `risky_text`, pemeriksaan di `dispatch_run` dan picker, tombol konfirmasi |
| `crates/shelm-tui/src/ui/snippets.rs` | Baris konfirmasi panel dan picker |

## Kompatibilitas
- Setelan baru bersifat opsional.
- Snippet yang tidak berisiko berjalan persis seperti sebelumnya.
- Snippet yang cocok dengan daftar bawaan sekarang meminta `y`. Ini perubahan perilaku yang disengaja, dan bisa dimatikan dengan `risky_commands = []`.

## Copy
Direview agent copywriter. Usulan yang dipakai:
- `command` / `commands` mengikuti jumlah;
- `Run in all panes?` untuk `a`;
- baris gabungan dengan PROD tanpa kata "selected", agar muat di 80 kolom;
- maksimal 3 nama ditambah `+N more`;
- `fork bomb` untuk `:(){`;
- flash `Snippet not run · press y to confirm`;
- komentar `settings.toml` menyebut bahwa daftar sendiri menggantikan daftar bawaan, dan bahwa pencocokan memakai kata utuh tanpa beda huruf besar.

Temuan untuk M52: konfirmasi hapus snippet menerima Enter sebagai "ya", berbeda dengan konfirmasi berisiko/PROD.

## Uji
- **Unit:**
  - `snippets::risky_patterns_match_whole_words`: spasi ganda, huruf besar, `DROP   TABLE`, `add` / `rebooted` / `-lddd` tidak cocok, `rm -r` vs `rm -rf`, daftar sendiri, dan daftar kosong;
  - `snip_ui::m48_tests::risky_text_singular_plural_and_more`.

  Total workspace: 281 test lulus.
- **E2E** (pty + pyte, container `shelm-e2e-ssh`, snippet dari `^a X`): **11/11 lulus**.
  - **A.** `rm -rf /tmp/m48dir`:
    - konfirmasi `Risky command: rm -rf. Run anyway?` muncul;
    - `n` tidak menjalankan (folder masih ada);
    - `Enter` di konfirmasi tidak menjalankan;
    - `y` menjalankan (`CLEANED-OK`, folder hilang).
  - **B.** Snippet aman langsung jalan tanpa konfirmasi.
  - **C.** Tempel (`p`) tanpa konfirmasi dan tidak menjalankan apa-apa.
  - **D.** Multi-host: picker menampilkan `Risky command: rm -rf. Run on 1 host?`, lalu `y` menjalankannya di host.
  - **E.** `risky_commands = []`: langsung jalan.
  - **F.** `risky_commands = ["touch"]`: snippet `touch` meminta konfirmasi, sedangkan snippet lain jalan.
