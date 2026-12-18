//! Emulasi terminal shelm: parser VT + grid (alacritty_terminal), renderer ke
//! `ratatui::Buffer`, dan encoder input keyboard/mouse ke escape sequence.

mod alacritty;
mod backend;
pub mod input;
pub mod logtext;
pub mod palette;
mod render;

pub use alacritty::AlacrittyBackend;
pub use backend::{
    CursorInfo, GridPos, InputMode, MouseEnc, MouseMode, TermEvent, TerminalBackend,
};
