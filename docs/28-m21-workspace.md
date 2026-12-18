# M21: Workspace template

> Tanggal: 2026-12-18 · Fitur pasca-MVP dari M2 dan M6.

## Perilaku
- **Workspace** adalah susunan tab dan split bernama: host tiap pane, jenisnya (terminal / SFTP), rasio split, dan folder awal shell. Workspace dibuka lagi kapan saja sebagai **tab baru** di samping tab yang sudah ada.
- Panel dibuka dengan `w` di daftar host atau `^a W` di sesi.

  | Tombol | Fungsi |
  |---|---|
  | `Enter` | buka workspace terpilih |
  | `n` | simpan tab yang terbuka sebagai workspace baru (form nama) |
  | `s` | timpa workspace terpilih dengan tab yang terbuka (konfirmasi) |
  | `e` | ganti nama |
  | `d` | hapus (konfirmasi) |
  | `Esc` / `q` | tutup |

- Yang disimpan hanya pane **terminal dan SFTP**. Tab hasil snippet tidak ikut. Bila tidak ada tab seperti itu, `n` / `s` menolak dengan `Nothing to save: open a terminal or SFTP tab first`.
- Setiap baris daftar berisi nama, `2 tabs · 4 panes`, dan host yang dipakai. Baris detail menunjukkan isi tiap tab: `1: db + db + db (SFTP) · 2: e2e`. Host yang sudah dihapus tampil sebagai `<id> (deleted)`.
- **Saat dibuka:**
  - pane ke host yang **sudah tersambung** (pane lain atau forward) memakai koneksi itu, tanpa login;
  - host lain disambung lewat mesin sambung ulang M7 dengan **satu login per host**. Pane menampilkan kotak `↻ Opening workspace` selama menyambung;
  - shell dibuka di folder `cwd` yang tersimpan;
  - pane ke host yang sudah dihapus dilewati, dan split-nya menutup rapi;
  - tab dengan layout tidak valid dilewati;
  - flash: `Workspace "Web stack" opened (2 tabs) · 1 pane skipped: host was deleted · 1 tab skipped: invalid layout`. Bila tidak ada yang bisa dibuka: `… not opened · <alasan>` atau `… is empty`.
- **File** `~/.config/shelm/workspaces.toml` adalah config yang bisa diedit tangan. Komentar dipertahankan oleh merge `toml_edit`. Layout ditulis ringkas:
  - `0`: pane 0 saja
  - `v(0, 1)`: kiri | kanan
  - `h(0, 1)`: atas / bawah
  - `v(0, h(1, 2))@60`: bagian pertama 60% (5–95; 50 tidak ditulis)

  Angka menunjuk ke daftar `panes` tab itu, mulai dari 0. Pane yang ada di daftar tetapi tidak disebut di layout tetap dibuka sebagai split tambahan.
  ```toml
  [workspaces.web-stack]
  name = "Web stack"

  [[workspaces.web-stack.tabs]]
  layout = "v(0, v(1, 2))"

  [[workspaces.web-stack.tabs.panes]]
  host = "web"
  cwd = "/srv/app"

  [[workspaces.web-stack.tabs.panes]]
  host = "web"

  [[workspaces.web-stack.tabs.panes]]
  host = "web"
  sftp = true

  [[workspaces.web-stack.tabs]]
  panes = [{ host = "db" }, { host = "db", sftp = true, local = "~/Downloads", remote = "/var/log" }]
  ```

## Implementasi
- `shelm-core/src/workspaces.rs`:
  - `WorkspacesFile` / `Workspace` / `WsTab` / `WsPane` (pola `ForwardsFile`; `persist::save_toml`)
  - `Layout`, `parse_layout` (spasi bebas di antara token, cek indeks dan duplikat, pesan error yang bisa dibaca), dan `Display` untuk menulis kembali
  - `Paths::workspaces_file()`
- `shelm-tui/src/ws_ui.rs`:
  - `WsPanel`, `workspaces_key`, `capture_tabs`, `open_workspace`
  - `to_layout` / `to_node` (permil ↔ persen; pane yang tidak dibuka menutup split-nya)
- `ui/workspaces.rs`: panel, dengan pola panel forward dan snippet.
- `reconnect.rs`: `Lost::restored(…, reason)`, sehingga kotak pane bisa bertuliskan "Opening workspace" atau "Restoring last session".
- `fwd_ui::shared_conn` (pane + forward) dipakai untuk koneksi yang sudah hidup. `tabs::start_on_conn` membuka pane di koneksi itu.
- `FormKind::Workspace`, `Modal::Workspaces`, `KeyOutcome::Workspaces`, dan baris bantuan `w` / `^a W`.
- Teks UI direview agent copywriter (keputusan #50).

## Pengujian
- Unit test:
  - `parse_layout` / `Display` (round-trip, spasi, huruf besar, rasio 50 tidak ditulis)
  - pesan error (indeks di luar jangkauan, duplikat, koma/kurung hilang, rasio 99 dan kosong, angka terlalu besar)
  - round-trip `workspaces.toml` (header ≤ 80 kolom, `sftp = false` tidak ditulis, tab tanpa layout memakai `0`)
  - konversi `Node` ↔ `Layout` dan pane hilang yang menutup split
- **E2E** terhadap `linuxserver/openssh-server` (dua host shelm ke server yang sama, forward dimatikan):
  - tab 1 berisi terminal | terminal | SFTP, tab 2 host lain; `^a W` `n` "Web stack" → `saved (2 tabs)`; TOML berisi `layout = "v(0, v(1, 2))"` dan `sftp = true`
  - shelm baru, `w` `Enter`: tab dan split kembali dengan **2 login untuk 4 pane** (dihitung dari `Accepted publickey` di log sshd); dibuka sekali lagi saat host masih tersambung: **0 login**
  - `n` tanpa tab: `Nothing to save…`; rename → `Workspace renamed to "Main"`
  - workspace tulisan tangan dengan layout `v(0, 5)` dan host `gone`: `opened (1 tab) · 1 pane skipped: host was deleted · 1 tab skipped: invalid layout`, dan shell dibuka di `cwd = "/tmp"`
  - `s` → `Replace workspace "Main" with the open tabs?` → `updated (1 tab)`; `d` → `deleted`

## Batasan
- Folder kerja ikut tersimpan hanya bila sudah terlacak (OSC 7, probe `/proc` tiap 10 detik, atau judul jendela; lihat M11). `cd` sesaat sebelum menyimpan bisa terlewat.
- ~~Path panel SFTP tidak disimpan~~: sejak M23 disimpan sebagai `local` / `remote`, lihat [`30-m23-polish.md`](30-m23-polish.md).
- Header komentar baru hanya ditulis untuk file baru. File yang sudah ada mempertahankan teksnya.
