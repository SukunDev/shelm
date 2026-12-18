# M6: Ubah ukuran pane

> Tanggal: 2026-12-15 · Fitur yang ditunda dari M2: rasio split sebelumnya selalu 50:50.

## Cara pakai
| Tombol / aksi | Hasil |
|---|---|
| `^a H` `J` `K` `L` | geser pemisah terdekat dari pane aktif ke kiri / bawah / atas / kanan, 5% per tekan |
| `^a Shift+panah` | sama dengan `H J K L` |
| ulangi `H J K L` dalam 1 detik | tidak perlu `^a` lagi (ala `bind -r` di tmux). Tombol lain mengakhiri jendela ini |
| `^a =` | samakan ukuran semua pane di tab |
| drag garis pemisah dengan mouse | geser pemisah mengikuti kursor |

- Yang digeser adalah **split leluhur terdalam** dari pane aktif dengan orientasi yang cocok: kiri/kanan menggeser pemisah vertikal, atas/bawah menggeser pemisah horizontal.
- Tiap sisi tetap minimal **8 kolom / 3 baris** bila ruangnya cukup. Rasio dibatasi 5%–95%.
- Panah biasa setelah `^a` tetap memindah fokus pane. Hanya Shift+panah yang mengubah ukuran.
- Saat zoom (`^a z`), resize tidak berlaku.
- Ukuran pane tidak disimpan ke file. Sejak M11 rasio ikut snapshot sesi, dan sejak M21 bisa disimpan sebagai workspace ([`28-m21-workspace.md`](28-m21-workspace.md)).

## Implementasi
- `layout.rs`:
  - `Node::Split` punya `ratio` dalam permil (default 500).
  - `split_rect` membagi area menurut rasio, dengan batas minimal per sisi.
  - `Node::resize`, `Node::equalize`, `Node::separator_at` (hit-test garis pemisah, mengembalikan `SepHit` berisi jalur, arah, dan area split), dan `Node::drag_separator`.
- `prefix.rs`:
  - `KeyOutcome::Resize(Dir)` dan `KeyOutcome::Equalize`.
  - Jendela ulang 1 detik (`repeat_until`).
  - Shift+panah dicek sebelum panah biasa.
- `tabs.rs`: `resize_focused`, `equalize_panes`, `separator_at`, `drag_separator`.
- `app.rs`: `separator_mouse` menangani klik dan drag pada garis pemisah, sebelum seleksi teks dan sebelum event mouse diteruskan ke pane.
- `session.rs`: `SessionHandle::resize` tidak mengirim `window_change` bila ukurannya tidak berubah, sehingga drag tidak membanjiri server.

## Pengujian
- Unit test:
  - `layout`: rasio dan rect, resize pada split bersarang, clamp + ukuran minimal, equalize, hit-test dan drag pemisah
  - `prefix`: `=`, Shift+panah vs panah biasa, jendela ulang, dan tombol lain yang mengakhiri jendela
- **E2E 8/8** lewat tmux, dengan config terisolasi (`XDG_*` di direktori sementara):
  - split `^a v` 50:50 (pemisah di kolom 50 dari 101)
  - `^a H`, lalu `H H` tanpa prefix: pemisah ke kolom 35
  - `H` setelah lewat 1 detik tidak menggeser
  - `^a Shift+→` dari pane kiri: kolom 40
  - `^a =`: kembali ke kolom 50
  - drag pemisah vertikal ke kolom 25; drag yang dimulai di dalam pane tidak menggeser
  - drag pemisah horizontal dari baris 13 ke baris 7
  - drag ke kolom 0 berhenti di batas minimal 8 kolom
- Bantuan `^a ?` menampilkan tombol baru.
