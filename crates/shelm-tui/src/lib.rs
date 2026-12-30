//! Lapisan UI shelm: host manager, tab sesi, prompt koneksi, prefix key.

pub mod actions;
mod app;
mod copy;
mod edit;
mod form;
mod fwd_ui;
mod history_ui;
mod hits;
mod host_grid;
mod hostlist;
mod import_ui;
mod keychain;
mod keyring_ui;
mod layout;
mod manage;
mod menu;
mod os_keyring;
mod palette;
mod prefix;
mod private_fs;
mod reconnect;
mod select;
mod session;
mod session_log;
mod sftp_ui;
mod snapshot;
mod snip_ui;
mod spaces;
mod specs_ui;
mod tabs;
pub mod termmode;
mod textinput;
mod ui;
mod update_ui;
mod updater;
mod vault_pw;
mod vault_ui;
mod viewer;
mod wizard;
mod ws_ui;

pub use app::{App, RunOutcome, pane_area};

/// `1 session`, `3 sessions`. Bentuk jamak = tunggal + "s" bila `many` kosong.
pub(crate) fn plural(n: usize, one: &str, many: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        _ if many.is_empty() => format!("{n} {one}s"),
        _ => format!("{n} {many}"),
    }
}

pub use prefix::{KeyOutcome, Prefix};

#[cfg(test)]
mod plural_tests {
    #[test]
    fn plural_forms() {
        assert_eq!(super::plural(1, "session", ""), "1 session");
        assert_eq!(super::plural(0, "session", ""), "0 sessions");
        assert_eq!(super::plural(3, "copy", "copies"), "3 copies");
    }
}
