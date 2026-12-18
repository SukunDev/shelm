# M16: Variabel snippet

> Tanggal: 2026-12-18 · Fitur yang ditunda dari M5.

## Perilaku
- Script snippet boleh berisi variabel **`{{nama}}`** atau **`{{nama:default}}`**. Nama terdiri dari huruf, angka, `_`, dan `-`. Spasi di sekitar nama boleh (`{{ nama }}`).
- Variabel yang sama boleh muncul berkali-kali, dan semuanya diganti nilai yang sama. Default cukup ditulis sekali, di kemunculan mana pun.
- Pola lain **bukan variabel** dan dibiarkan apa adanya, misalnya template docker/Go `{{.Names}}`, `{{json .}}`, atau `{{ }}`. Jadi `docker ps --format '{{.Names}}'` tetap jalan tanpa form.
- Snippet bervariabel ditandai `{word, n}` (warna cyan) di daftar snippet.
- Saat snippet bervariabel dijalankan (`Enter`, `p`, `a`, atau `m`), form isian muncul lebih dulu:
  - judul menyebut aksinya: `Run`, `Paste`, `Run in all panes`, atau `Run on hosts`;
  - isi awal: **nilai terakhir** untuk snippet itu, lalu default, lalu kosong;
  - pratinjau perintah hasilnya (maksimal 3 baris) diperbarui saat mengetik. Field kosong tetap tampil sebagai `{{nama}}`;
  - `Tab`/`↑↓` pindah field, `Enter` jalankan, `Esc` batal;
  - **field kosong ditolak** (`n is empty`), agar perintah seperti `rm -rf /{{dir}}` tidak pernah jalan dengan bagian yang hilang.
- Untuk multi-host (`m`), form variabel muncul sebelum pemilih host. Tab hasil memakai script yang sudah diisi, sehingga `R` (ulangi yang gagal) memakai nilai yang sama.
- Nilai terakhir disimpan di `~/.local/state/shelm/snippet-vars.json` (0600). File ini state, bukan config, jadi tidak ikut `snippets.toml`. File yang rusak dianggap kosong.

## Implementasi
- `shelm-core/src/snippets.rs`
  - `Var { name, default }`, `Snippet::vars()`, dan `Snippet::render(&values)`. Parser `placeholders()` hanya menerima nama yang valid; pola lain dilewati.
  - `typed()` (dipakai `as_typed`) untuk script hasil render.
  - `SnippetVarsFile` (`load` toleran, `save` atomik 0600). `Paths::snippet_vars_file()`.
- `shelm-tui/src/snip_ui.rs`
  - `RunAction` (`Paste`, `Run`, `RunAll`, `MultiHost`) dan `VarPrompt`. Struct ini terpisah dari `Form`, karena label `Form` bertipe `&'static` sedangkan nama variabel dinamis.
  - `begin_run()` membuka `VarPrompt` atau langsung `dispatch_run()`. `submit_vars()` memvalidasi, menyimpan nilai, lalu merender script.
  - `run_in_panes()` dan `HostPicker` menerima script hasil render.
- `shelm-tui/src/ui/snippets.rs`: overlay `draw_var_prompt` dan penanda variabel di daftar.
- Paste (bracketed paste dari terminal) masuk ke field variabel yang aktif.

## Pengujian
- Unit test (`shelm-core`): urutan dan duplikat variabel, default berisi spasi dan `:`, pola docker/Go tidak dianggap variabel, render semua kemunculan dengan default bersama, placeholder tanpa nilai dibiarkan, round-trip dan file rusak `snippet-vars.json`.
- **E2E** terhadap `linuxserver/openssh-server`, shelm di pty dengan config terisolasi dan layar dibaca lewat `pyte`:
  - daftar menampilkan `{word, n}`; `m` membuka `Run on hosts: A vars` dengan `word │ hello` (default) dan pratinjau `SHELM_hello_{{n}}_hello_END`
  - `Enter` dengan `n` kosong → `n is empty`; mengisi `7` memperbarui pratinjau; pemilih host, lalu tab hasil `SHELM_hello_7_hello_END` dan `1/1 ok`; `snippet-vars.json` berisi nilainya
  - field dikosongkan dengan `Ctrl+U` → pratinjau kembali `{{word}}`, dan submit ditolak; `Esc` menutup form
  - di tab sesi: form terisi nilai tersimpan (`mem`, `42`), `Enter` menjalankan di pane; snippet `echo 'LIT {{.Names}} {{ }}'` jalan tanpa form dan tercetak literal; `p` (`Paste: A vars`) menempel tanpa menjalankan
