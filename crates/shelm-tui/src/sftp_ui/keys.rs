//! Penanganan tombol pane SFTP: navigasi, input baris, dan konfirmasi.

use super::jobs::{Op, open_dir, start_copy, start_copy_to, viewer_jobs};
use super::*;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use shelm_ssh::files::{self, CopyMode};

use crate::app::App;
use crate::edit::EDIT_LIMIT;
use crate::layout::PaneId;
use crate::textinput::LineInput;

impl App {
    pub(crate) fn sftp_key(&mut self, id: PaneId, k: KeyEvent) {
        let mut jobs = Vec::new();
        let mut flash: Option<(String, bool)> = None;
        {
            let Some(v) = self.sftp_view_mut(id) else {
                return;
            };
            if let Some(vw) = &mut v.viewer {
                if vw.key(&k) == crate::viewer::ViewKey::Close {
                    v.viewer = None;
                } else {
                    jobs.extend(viewer_jobs(vw));
                }
            } else if v.input.is_some() {
                sftp_input_key(v, k, &mut jobs, &mut flash);
            } else {
                sftp_browse_key(v, k, &mut jobs, &mut flash);
            }
        }
        if let Some((m, e)) = flash {
            self.flash(m, e);
        }
        for j in jobs {
            self.run_job(id, j);
        }
    }

    pub(crate) fn sftp_paste(&mut self, id: PaneId, text: &str) {
        let Some(v) = self.sftp_view_mut(id) else {
            return;
        };
        if let Some(vw) = &mut v.viewer {
            if let Some(i) = &mut vw.search {
                for c in text.lines().next().unwrap_or("").chars() {
                    i.handle_key(&KeyEvent::from(KeyCode::Char(c)));
                }
            }
            return;
        }
        if v.input.is_none() {
            return self.sftp_drop(id, text);
        }
        let input = match &mut v.input {
            Some(SftpInput::Mkdir(i))
            | Some(SftpInput::Filter(i))
            | Some(SftpInput::Rename { input: i, .. })
            | Some(SftpInput::Chmod { input: i, .. })
            | Some(SftpInput::Chown { input: i, .. }) => i,
            _ => return,
        };
        for c in text.lines().next().unwrap_or("").chars() {
            input.handle_key(&KeyEvent::from(KeyCode::Char(c)));
        }
    }
}

pub(super) fn sftp_browse_key(
    v: &mut SftpView,
    k: KeyEvent,
    jobs: &mut Vec<Job>,
    flash: &mut Option<(String, bool)>,
) {
    let show = v.show_hidden;
    let side = v.active;
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    let rows = v.panels[side].rows(show);
    let n = rows.len();
    let p = &mut v.panels[side];
    match k.code {
        KeyCode::Tab | KeyCode::BackTab => v.active = 1 - side,
        KeyCode::Char('j') | KeyCode::Down => {
            p.selected = (p.selected + 1).min(n.saturating_sub(1))
        }
        KeyCode::Char('k') | KeyCode::Up => p.selected = p.selected.saturating_sub(1),
        KeyCode::PageDown => p.selected = (p.selected + 10).min(n.saturating_sub(1)),
        KeyCode::PageUp => p.selected = p.selected.saturating_sub(10),
        KeyCode::Char('g') | KeyCode::Home => p.selected = 0,
        KeyCode::Char('G') | KeyCode::End => p.selected = n.saturating_sub(1),
        KeyCode::Enter | KeyCode::Char('l') | KeyCode::Right => match rows.get(p.selected) {
            Some(Row::Up) => {
                let from = p.cwd.rsplit('/').next().map(str::to_string);
                let up = files::parent(&p.cwd);
                open_dir(v, side, up, from, jobs);
            }
            Some(Row::Entry(i)) if p.entries[*i].is_dir => {
                let path = files::join(&p.cwd, &p.entries[*i].name);
                open_dir(v, side, path, None, jobs);
            }
            _ => {}
        },
        KeyCode::Backspace | KeyCode::Char('h') | KeyCode::Left => {
            if p.cwd != "/" {
                let from = p
                    .cwd
                    .trim_end_matches('/')
                    .rsplit('/')
                    .next()
                    .map(str::to_string);
                let up = files::parent(&p.cwd);
                open_dir(v, side, up, from, jobs);
            }
        }
        KeyCode::Char('~') => {
            let home = match side {
                LOCAL => std::env::var("HOME").unwrap_or_else(|_| "/".into()),
                _ => v.remote_home.clone(),
            };
            open_dir(v, side, home, None, jobs);
        }
        KeyCode::Char(' ') | KeyCode::Insert => {
            if let Some(Row::Entry(i)) = rows.get(p.selected) {
                let name = p.entries[*i].name.clone();
                if !p.marked.remove(&name) {
                    p.marked.insert(name);
                }
            }
            p.selected = (p.selected + 1).min(n.saturating_sub(1));
        }
        KeyCode::Char('a') => {
            if p.marked.is_empty() {
                p.marked = rows
                    .iter()
                    .filter_map(|r| match r {
                        Row::Entry(i) => Some(p.entries[*i].name.clone()),
                        _ => None,
                    })
                    .collect();
            } else {
                p.marked.clear();
            }
        }
        KeyCode::Char('.') => v.show_hidden = !v.show_hidden,
        KeyCode::Char('r') if ctrl => open_dir(v, side, v.panels[side].cwd.clone(), None, jobs),
        KeyCode::Char('R') => open_dir(v, side, v.panels[side].cwd.clone(), None, jobs),
        KeyCode::Char('/') => v.input = Some(SftpInput::Filter(LineInput::new(p.filter.clone()))),
        KeyCode::Esc if !p.filter.is_empty() => {
            p.filter.clear();
            p.selected = 0;
        }
        KeyCode::Char('m') | KeyCode::F(7) => {
            v.input = Some(SftpInput::Mkdir(LineInput::default()))
        }
        KeyCode::Char('r') | KeyCode::F(2) => {
            if let Some(Row::Entry(i)) = rows.get(p.selected) {
                let name = p.entries[*i].name.clone();
                v.input = Some(SftpInput::Rename {
                    from: name.clone(),
                    input: LineInput::new(name),
                });
            }
        }
        KeyCode::Char('e') | KeyCode::F(4) => {
            if let Some(Row::Entry(i)) = rows.get(p.selected) {
                let e = &p.entries[*i];
                if e.is_dir {
                    return;
                }
                if e.size > EDIT_LIMIT {
                    *flash = Some(("File too large to edit (max 10 MB)".into(), true));
                    return;
                }
                jobs.push(Job::FetchEdit {
                    side,
                    fs: p.fs.clone(),
                    path: files::join(&p.cwd, &e.name),
                });
            }
        }
        KeyCode::Char('v') | KeyCode::F(3) => {
            if let Some(Row::Entry(i)) = rows.get(p.selected) {
                let e = &p.entries[*i];
                if e.is_dir {
                    return;
                }
                if e.size > crate::viewer::PAGED_LIMIT {
                    *flash = Some(("File too large to view (max 2 GB)".into(), true));
                    return;
                }
                *flash = Some((format!("Opening {}…", e.name), false));
                jobs.push(Job::FetchView {
                    fs: p.fs.clone(),
                    path: files::join(&p.cwd, &e.name),
                    name: e.name.clone(),
                });
            }
        }
        KeyCode::Char('p') => {
            let items = p.targets(show);
            if items.is_empty() {
                return;
            }
            let init = match (p.marked.is_empty(), rows.get(p.selected)) {
                (true, Some(Row::Entry(i))) => p.entries[*i]
                    .perms
                    .map(|m| format!("{:o}", m & 0o7777))
                    .unwrap_or_default(),
                _ => String::new(),
            };
            v.input = Some(SftpInput::Chmod {
                items,
                input: LineInput::new(init),
            });
        }
        KeyCode::Char('o') => {
            let items = p.targets(show);
            if !items.is_empty() {
                v.input = Some(SftpInput::Chown {
                    items,
                    input: LineInput::default(),
                });
            }
        }
        KeyCode::Char('D') | KeyCode::Delete | KeyCode::F(8) => {
            let items = p.targets(show);
            if !items.is_empty() {
                v.input = Some(SftpInput::ConfirmDelete(items));
            }
        }
        KeyCode::Char('c') | KeyCode::F(5) => {
            let items = p.targets(show);
            request_copy(v, items, jobs, flash);
        }
        KeyCode::Char('T') => copy_again(v, jobs, flash),
        KeyCode::Char('C') => {
            let mut n = 0;
            for t in v
                .transfers
                .iter()
                .filter(|t| t.state == TransferState::Running)
            {
                t.progress.cancel();
                n += 1;
            }
            if n > 0 {
                *flash = Some((
                    format!("Canceling {}…", crate::plural(n, "transfer", "")),
                    false,
                ));
            }
        }
        _ => {}
    }
}

/// `T`: salin ulang dari awal file yang checksum-nya beda setelah resume
/// (transfer terbaru yang punya file seperti itu), M44.
fn copy_again(v: &mut SftpView, jobs: &mut Vec<Job>, flash: &mut Option<(String, bool)>) {
    let Some(t) = v.transfers.iter_mut().rev().find(|t| !t.retry.is_empty()) else {
        *flash = Some(("No files with a checksum mismatch".into(), false));
        return;
    };
    let pairs = std::mem::take(&mut t.retry);
    let src_side = 1 - t.dst_side;
    // Satu transfer per folder tujuan (copy rekursif bisa punya banyak).
    let mut groups: Vec<(String, Vec<Item>)> = Vec::new();
    for c in &pairs {
        let dir = files::parent(&c.dst);
        let item = Item {
            path: c.src.clone(),
            is_dir: false,
            size: c.size,
        };
        match groups.iter_mut().find(|(d, _)| *d == dir) {
            Some((_, items)) => items.push(item),
            None => groups.push((dir, vec![item])),
        }
    }
    for (dir, items) in groups {
        start_copy_to(v, src_side, items, dir, CopyMode::Overwrite, jobs);
    }
    *flash = Some((
        format!(
            "Copying {} again from the start",
            crate::plural(pairs.len(), "file", "")
        ),
        false,
    ));
}

/// Salin `items` dari panel aktif ke panel seberang; tanya dulu bila ada
/// nama yang sudah ada di tujuan. Dipakai `c`, drag antar panel, dan drop.
pub(super) fn request_copy(
    v: &mut SftpView,
    items: Vec<Item>,
    jobs: &mut Vec<Job>,
    flash: &mut Option<(String, bool)>,
) {
    if items.is_empty() {
        return;
    }
    let other = &v.panels[1 - v.active];
    if other.loading || other.error.is_some() {
        *flash = Some(("Destination panel not ready".into(), true));
        return;
    }
    let clash = items
        .iter()
        .filter(|it| {
            let name = it.path.rsplit('/').next().unwrap_or("");
            other.entries.iter().any(|e| e.name == name)
        })
        .count();
    if clash > 0 {
        v.input = Some(SftpInput::ConfirmOverwrite { items, clash });
    } else {
        start_copy(v, items, CopyMode::Overwrite, jobs);
    }
}

pub(super) fn sftp_input_key(
    v: &mut SftpView,
    k: KeyEvent,
    jobs: &mut Vec<Job>,
    flash: &mut Option<(String, bool)>,
) {
    let side = v.active;
    let Some(input) = v.input.as_mut() else {
        return;
    };
    let field = match input {
        SftpInput::Mkdir(i)
        | SftpInput::Filter(i)
        | SftpInput::Rename { input: i, .. }
        | SftpInput::Chmod { input: i, .. }
        | SftpInput::Chown { input: i, .. } => Some(i),
        _ => None,
    };
    if let Some(field) = field {
        match k.code {
            KeyCode::Esc => {
                if matches!(input, SftpInput::Filter(_)) {
                    v.panels[side].filter.clear();
                }
                v.input = None;
            }
            KeyCode::Enter => {
                let p = &v.panels[side];
                match v.input.take() {
                    Some(SftpInput::Mkdir(i)) => {
                        let name = i.text().trim().to_string();
                        if !name.is_empty() && !name.contains('/') {
                            jobs.push(Job::Op {
                                side,
                                fs: p.fs.clone(),
                                op: Op::Mkdir(files::join(&p.cwd, &name)),
                                select: Some(name),
                            });
                        }
                    }
                    Some(SftpInput::Chmod { items, input }) => match parse_chmod(input.text()) {
                        Some(mode) => {
                            let fs = p.fs.clone();
                            v.panels[side].marked.clear();
                            jobs.push(Job::Op {
                                side,
                                fs,
                                op: Op::Chmod(items, mode),
                                select: None,
                            });
                        }
                        None => {
                            *flash = Some((
                                "Invalid mode: use 3–4 octal digits, e.g. 644, 0755 or -R 755/644"
                                    .into(),
                                true,
                            ));
                            v.input = Some(SftpInput::Chmod { items, input });
                        }
                    },
                    Some(SftpInput::Chown { items, input }) => match parse_chown(input.text()) {
                        Some(spec) => {
                            let fs = p.fs.clone();
                            let conn = fs.is_remote().then(|| v.conn.clone());
                            v.panels[side].marked.clear();
                            jobs.push(Job::Op {
                                side,
                                fs,
                                op: Op::Chown { items, spec, conn },
                                select: None,
                            });
                        }
                        None => {
                            *flash = Some((
                                "Invalid owner: use user, user:group or :group".into(),
                                true,
                            ));
                            v.input = Some(SftpInput::Chown { items, input });
                        }
                    },
                    Some(SftpInput::Rename { from, input }) => {
                        let to = input.text().trim().to_string();
                        if !to.is_empty() && to != from && !to.contains('/') {
                            let op =
                                Op::Rename(files::join(&p.cwd, &from), files::join(&p.cwd, &to));
                            jobs.push(Job::Op {
                                side,
                                fs: p.fs.clone(),
                                op,
                                select: Some(to),
                            });
                        }
                    }
                    _ => {}
                }
            }
            _ => {
                field.handle_key(&k);
                if let SftpInput::Filter(i) = input {
                    let f = i.text().to_string();
                    let p = &mut v.panels[side];
                    p.filter = f;
                    p.selected = 0;
                }
            }
        }
        return;
    }
    // Konfirmasi y/n (overwrite: o/y/Enter, r = resume). `t`/`l` (timpa/
    // lanjutkan) tetap diterima sebagai alias lama.
    let yes = matches!(k.code, KeyCode::Char('y') | KeyCode::Enter);
    let overwrite = yes || is_overwrite_key(k.code);
    let resume = is_resume_key(k.code);
    match v.input.take() {
        Some(SftpInput::EditConflict(job)) if is_overwrite_key(k.code) => {
            jobs.push(Job::PushEdit { job, force: true });
        }
        Some(SftpInput::EditConflict(job)) => {
            let path = job.keep_copy();
            *flash = Some((format!("Not saved to server · local copy at {path}"), false));
        }
        Some(SftpInput::ConfirmDelete(items)) if yes => {
            let p = &v.panels[side];
            jobs.push(Job::Op {
                side,
                fs: p.fs.clone(),
                op: Op::Delete(items),
                select: None,
            });
        }
        Some(SftpInput::ConfirmOverwrite { items, .. }) if resume => {
            start_copy(v, items, CopyMode::Resume, jobs)
        }
        Some(SftpInput::ConfirmOverwrite { items, .. }) if overwrite => {
            start_copy(v, items, CopyMode::Overwrite, jobs)
        }
        _ => {}
    }
}

fn is_overwrite_key(code: KeyCode) -> bool {
    matches!(code, KeyCode::Char('o' | 't'))
}

fn is_resume_key(code: KeyCode) -> bool {
    matches!(code, KeyCode::Char('r' | 'l'))
}

#[cfg(test)]
mod key_tests {
    use super::*;

    #[test]
    fn conflict_keys_accept_new_and_legacy_letters() {
        for c in ['o', 't'] {
            assert!(is_overwrite_key(KeyCode::Char(c)));
            assert!(!is_resume_key(KeyCode::Char(c)));
        }
        for c in ['r', 'l'] {
            assert!(is_resume_key(KeyCode::Char(c)));
            assert!(!is_overwrite_key(KeyCode::Char(c)));
        }
        assert!(!is_overwrite_key(KeyCode::Char('n')));
    }
}
