# M40: proxy command di wizard host baru

> Tanggal: 2026-12-23 · Roadmap 1.2 dan 1.5 ([`48-roadmap.md`](48-roadmap.md)). Sebelumnya proxy command (M33) hanya bisa diisi lewat form edit (`e`).

## Pemakaian
- Wizard host baru (`n`), langkah **Advanced**: field **Proxy command** ada di bawah **Jump host**.
  - Kosong = ikut grup.
  - `-` = tanpa proxy walau grup punya.
  - Isi lain = perintah lokal, dengan token `%h %p %r %%` seperti M33.
- Placeholder sama dengan form edit: `local command, e.g. nc %h %p (optional, - = none)`.
- Bila jump host juga dipilih, Enter di langkah itu ditolak dengan `✖ Proxy command can't be used with a jump host`. Pesan ini sama dengan form edit dan kartu host. Nilai `-` boleh dipakai bersama jump host.
- Ringkasan (langkah 5) menampilkan baris `Proxy`: perintahnya, `from group`, atau `none`.

## Perubahan
| File | Isi |
|---|---|
| `crates/shelm-tui/src/wizard.rs` | `Field::Proxy`, `HostWizard.proxy`, `proxy_command()` (aturan kosong / `-`), validasi langkah 3, `build` mengisi `proxy_command`, test `proxy_command_field` |
| `crates/shelm-tui/src/ui/wizard.rs` | Field teks setelah Jump host, baris ringkasan `Proxy`, teks bantuan langkah Advanced, kolom label 12 → 15 |
| `crates/shelm-tui/src/form.rs` | `PROXY_HINT` menjadi `pub(crate)`, dipakai bersama wizard |
| `docs/10-panduan-pengguna.md`, `docs/40-…`, `docs/11-…` | Catatan "wizard tidak menanyakannya" diganti; item checklist manual baru |

## Migrasi password lama: dihapus dari scope
Rencana awal M40 juga memindahkan password vault `ssh/<alias>/password` ke host hasil impor. Audit menunjukkan:
- format `ssh/<alias>` dihapus di commit `8ae5df0` (2026-12-15, keputusan #30), sehari sebelum v0.1.0, jadi tidak ada versi rilis yang pernah membuatnya;
- vault di mesin pengembang juga tidak berisi entri seperti itu (hanya nama entri yang diperiksa; index vault memang tidak dienkripsi);
- `~/.ssh/config` tidak punya directive password, jadi tidak ada sumber password lain yang didukung.

Atas persetujuan user, butir ini ditutup tanpa kode (keputusan #85).

## Kompatibilitas dan keamanan
- Tidak ada format baru: `proxy_command` sudah ada di `hosts.toml` sejak M33, dan wizard hanya mengisinya.
- Keamanan sama dengan M33: perintah diketik user sendiri dan disimpan di `hosts.toml` miliknya.
- Langkah Advanced bertambah satu baris. Di terminal di bawah ±30 baris, bagian bawah langkah ini terpotong (perilaku yang sudah ada sejak sebelumnya; dialog wizard tidak bisa di-scroll).

## Copy
Direview agent copywriter. Semua usulan dipakai:
- label `Proxy command` dengan kolom label 15, agar ada jarak 2 spasi seperti label lain;
- placeholder dan pesan error memakai ulang teks form edit;
- teks bantuan menyebut proxy command sebagai alternatif jump host ("not both"), dengan "automatically" dan "anytime" dibuang agar tetap ringkas;
- baris ringkasan `Proxy` dengan nilai `from group` / `none`, seperti baris `Log` dan `Color`.

Temuan copywriter yang **tidak** diubah di M40 karena di luar scope, dicatat untuk M52:
- pilihan jump host "Direct (no jump host)" sebenarnya menyimpan `jump` kosong, yang berarti ikut jump host grup;
- validasi wizard hanya memeriksa jump host yang dipilih di wizard. Bentrok dengan jump host atau proxy command warisan grup tetap ditangkap kartu host (`hostlist.rs`) sebelum connect.

## Uji
- Unit: 253 test lulus (baru: `wizard::proxy_command_field`). `cargo fmt --check` dan `clippy --workspace --all-targets -D warnings` bersih.
- E2E (pty + pyte, container `shelm-e2e-ssh`), 9/9 lulus:
  1. label `Proxy command` tampil di langkah Advanced;
  2. placeholder tampil;
  3. teks bantuan menyebut proxy command;
  4. isi field tampil saat diketik (path panjang digulung ke ujung);
  5. jump host + proxy command ditolak;
  6. ringkasan menampilkan baris `Proxy`;
  7. `c` (save & connect) login lewat proxy command (relay Python lokal) dan shell berjalan;
  8. `hosts.toml` berisi `proxy_command`;
  9. `hosts.toml` tanpa `jump`.
- Tinggi terminal: semua field langkah Advanced terlihat mulai 30 baris.
