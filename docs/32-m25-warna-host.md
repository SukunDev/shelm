# M25: Warna aksen per host

> Tanggal: 2026-12-21 · Fitur dari spec UX (`02-design-spec.md` §3.1: "Host dengan `color` memberi garis aksen di tab/pane"). Bagian kedua dari rencana M24–M28.

## Cara pakai
```toml
[groups.production]
name = "Production"
color = "red"

[hosts.staging]
name = "Staging"
address = "10.0.2.10"
color = "#ffaa00"
```
- Field `color` di host, grup, dan `[defaults]`. Pewarisan sama seperti `log`: host → grup terdekat → parent → … → `[defaults]`.
- Nilai: nama ANSI (`red`, `green`, `yellow`, `blue`, `magenta`, `cyan`, `white`, `gray`, dan `light-red` … `light-cyan`) atau `#rrggbb`. Nama tidak peka huruf besar; `light_red`, `LightRed`, dan `grey` juga diterima, lalu disimpan dalam bentuk baku (`light-red`, `#ff8800`).
- `color = ""` (di form: `-`) menghapus warna warisan grup. Nilai tidak valid yang ditulis tangan diabaikan (host tampil tanpa warna).

## Tampilan
- **Kartu host:** border berwarna aksen, juga saat tidak dipilih. Kartu terpilih tetap tebal dengan latar terisi.
- **Panel detail:** `■ red` di samping nama host. Jumlah sesi aktif kini diawali ` · ` agar tidak terbaca menempel dengan nama warna.
- **Tab bar:** strip `▌` berwarna menggantikan spasi di depan nomor tab, sehingga lebar tab tidak berubah. Warna diambil dari pane yang sedang fokus di tab itu.
- **Split:** garis pemisah di sekeliling pane aktif memakai warna host (sebelumnya selalu cyan). Broadcast tetap merah dan menang.
- Warna dibaca dari daftar host terkini, jadi mengedit warna langsung terlihat di tab yang sudah terbuka. Pane dari host yang sudah dihapus memakai warna saat pane dibuka.

## Host production
- Host berwarna `red` atau `light-red` dianggap production, selain host yang tag atau grupnya mengandung "prod". Akibatnya: badge PROD di pemilih host snippet dan konfirmasi ekstra sebelum menjalankan snippet multi-host.
- `#ff0000` **tidak** dianggap production; hanya nama warna. Ini disengaja agar aturannya jelas.
- Cek production disatukan di `snip_ui::is_prod` (sebelumnya disalin di `ui/snippets.rs`).

## Form dan wizard
- Form host dan grup: field **Color** di akhir, placeholder `red = production · blue, #rrggbb… (- = none)`. Kosong = ikut grup.
- Wizard host baru, langkah 4: pilihan **Color** (`Inherit from group`, `Red (production)`, `Yellow`, `Green`, `Blue`, `Magenta`, `Cyan`). Hex hanya lewat form edit. Ringkasan menampilkan `red (production)` / nama warna / `from group`.

## Implementasi
- `shelm-core::color`: `HostColor { Named(NamedColor), Rgb }`, `parse`, `Display` (bentuk baku), `is_red`.
- `shelm-core::hosts`: field `color: Option<String>` di `Defaults`, `Group`, `Host`; resolusi di `resolve`. `HostTarget.color: Option<HostColor>`.
- `shelm-tui::ui::theme`: `host_accent` (HostColor → warna ratatui) dan `card_border(selected, accent)`.
- `App::pane_color` (`ui/mod.rs`): warna pane dari daftar host terkini.

## Pengujian
- Unit test:
  - `color::parse_names_and_hex`, `color::display_roundtrip_and_red`
  - `hosts::color_inherits_and_can_be_cleared`: warisan grup parent, timpa hex di host, `""` menghapus, `[defaults]`, nilai tidak valid diabaikan, hanya ditulis bila diisi
  - `form::color_field_inherit_none_and_validation`, dan `wizard::build_host` untuk pilihan warna
- **E2E** (pty + `pyte`, container `linuxserver/openssh-server`):
  - kartu: host di grup `red` berborder merah, host `#ffaa00` berborder `#ffaa00`, host tanpa warna abu-abu; detail menampilkan `■ red`
  - connect ke host merah: strip `▌` merah di tab bar; `^a v`: garis pemisah merah
- Teks UI direview agent copywriter (keputusan #50). Semua usulan dipakai, termasuk pemisah ` · ` sebelum jumlah sesi aktif di panel detail.
