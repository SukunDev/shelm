//! Masuk/keluar mode layar penuh shelm. Dipakai saat start/selesai dan saat
//! menyerahkan terminal ke `$EDITOR` sementara.

use std::io::stdout;

use crossterm::event::{
    DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste,
    EnableFocusChange, EnableMouseCapture, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
    PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};

/// Aktifkan mouse, bracketed paste, focus change, dan protokol keyboard
/// kitty (membedakan Ctrl+Backspace dari Ctrl+H, dan Esc dari Alt+…).
pub fn enable_extras() -> std::io::Result<()> {
    execute!(
        stdout(),
        EnableMouseCapture,
        EnableBracketedPaste,
        EnableFocusChange
    )?;
    if crossterm::terminal::supports_keyboard_enhancement().unwrap_or(false) {
        execute!(
            stdout(),
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
        )?;
    }
    Ok(())
}

/// Kebalikan [`enable_extras`]; error diabaikan.
pub fn disable_extras() {
    let _ = execute!(stdout(), PopKeyboardEnhancementFlags);
    let _ = execute!(
        stdout(),
        DisableMouseCapture,
        DisableBracketedPaste,
        DisableFocusChange
    );
}

/// Serahkan terminal ke program lain (mode normal, layar utama).
pub fn suspend() {
    disable_extras();
    let _ = execute!(stdout(), LeaveAlternateScreen);
    let _ = disable_raw_mode();
}

/// Ambil kembali terminal setelah [`suspend`].
pub fn resume() -> std::io::Result<()> {
    enable_raw_mode()?;
    execute!(stdout(), EnterAlternateScreen)?;
    enable_extras()
}
