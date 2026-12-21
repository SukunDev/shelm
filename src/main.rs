//! `shelm` — SSH workspace untuk terminal.

use anyhow::Result;
use shelm_core::Paths;
use shelm_tui::{App, RunOutcome, termmode};

fn init_logging(paths: &Paths) -> Option<tracing_appender::non_blocking::WorkerGuard> {
    let dir = paths.log_dir();
    std::fs::create_dir_all(&dir).ok()?;
    // shelm.log tidak dirotasi oleh tracing; batasi di sini saat start.
    let _ = shelm_core::cleanup::rotate_if_big(&dir.join("shelm.log"), 5 * 1024 * 1024);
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

#[tokio::main]
async fn main() -> Result<()> {
    if let Some(arg) = std::env::args().nth(1) {
        match arg.as_str() {
            "-V" | "--version" => println!("shelm {}", env!("CARGO_PKG_VERSION")),
            "keys" => print!("{}", shelm_tui::actions::default_keys_toml()),
            _ => println!(
                "shelm — SSH workspace for the terminal.\n\n\
                 Usage:\n  shelm             open shelm\n  \
                 shelm keys        list every action and its default keys\n  \
                 shelm --version   show the version"
            ),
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
        termmode::disable_extras();
        prev_hook(info);
    }));
    termmode::enable_extras()?;

    let result = app.run(&mut terminal).await;

    termmode::disable_extras();
    ratatui::restore();
    match result? {
        RunOutcome::Quit => Ok(()),
        // Update terpasang: ganti proses ini dengan binary baru. Sesi
        // dipulihkan dari snapshot yang baru saja disimpan.
        RunOutcome::Restart(exe) => {
            use std::os::unix::process::CommandExt;
            let err = std::process::Command::new(&exe).exec();
            anyhow::bail!("failed to restart {}: {err}", exe.display())
        }
    }
}
