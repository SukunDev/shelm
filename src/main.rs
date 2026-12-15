//! `shelm` — SSH workspace untuk terminal.

use std::io::stdout;

use anyhow::Result;
use crossterm::event::{
    DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste,
    EnableFocusChange, EnableMouseCapture, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
    PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use shelm_core::Paths;
use shelm_tui::App;

fn init_logging(paths: &Paths) -> Option<tracing_appender::non_blocking::WorkerGuard> {
    let dir = paths.log_dir();
    std::fs::create_dir_all(&dir).ok()?;
    let (writer, guard) =
        tracing_appender::non_blocking(tracing_appender::rolling::never(dir, "shelm.log"));
    tracing_subscriber::fmt()
        .with_writer(writer)
        .with_ansi(false)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("SHELM_LOG")
                .unwrap_or_else(|_| "info".into()),
        )
        .init();
    Some(guard)
}

fn disable_extras() {
    let _ = execute!(stdout(), PopKeyboardEnhancementFlags);
    let _ = execute!(
        stdout(),
        DisableMouseCapture,
        DisableBracketedPaste,
        DisableFocusChange
    );
}

#[tokio::main]
async fn main() -> Result<()> {
    if let Some(arg) = std::env::args().nth(1) {
        match arg.as_str() {
            "-V" | "--version" => println!("shelm {}", env!("CARGO_PKG_VERSION")),
            _ => println!("shelm — SSH workspace untuk terminal.\nJalankan `shelm` tanpa argumen."),
        }
        return Ok(());
    }

    let paths = Paths::discover()?;
    let _log_guard = init_logging(&paths);
    let screen = crossterm::terminal::size()?;
    let app = App::new(paths, screen)?;

    let mut terminal = ratatui::init();
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        disable_extras();
        prev_hook(info);
    }));
    execute!(
        stdout(),
        EnableMouseCapture,
        EnableBracketedPaste,
        EnableFocusChange
    )?;
    // Protokol keyboard kitty (kitty, foot, WezTerm, Ghostty, Alacritty):
    // membedakan Ctrl+Backspace dari Ctrl+H, dan Esc dari Alt+…
    if crossterm::terminal::supports_keyboard_enhancement().unwrap_or(false) {
        execute!(
            stdout(),
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
        )?;
    }

    let result = app.run(&mut terminal).await;

    disable_extras();
    ratatui::restore();
    result
}
