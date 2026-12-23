//! Transport lewat proses lokal (`ProxyCommand`, M33): stdin/stdout proses
//! dipakai sebagai koneksi ke server SSH.

use std::process::Stdio;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite};
use tokio::process::{Child, Command};

/// Batas stderr proxy yang disimpan untuk pesan error.
const STDERR_MAX: usize = 4096;

/// Proses proxy yang sedang berjalan. Di-kill saat koneksi ditutup atau
/// struct ini di-drop.
pub(crate) struct ProxyProc {
    child: Mutex<Option<Child>>,
    stderr: Arc<Mutex<Vec<u8>>>,
}

impl ProxyProc {
    /// Hentikan proxy beserta proses anaknya (mis. perintah dengan pipe),
    /// karena proxy berjalan di process group sendiri.
    pub(crate) fn kill(&self) {
        if let Ok(mut g) = self.child.lock()
            && let Some(c) = g.as_mut()
        {
            if let Some(pid) = c.id() {
                let _ = std::process::Command::new("kill")
                    .args(["-KILL", "--", &format!("-{pid}")])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
            let _ = c.start_kill();
        }
    }

    /// Tambahkan stderr proses (atau status keluarnya) ke error handshake,
    /// karena penyebab sebenarnya biasanya ada di sana.
    pub(crate) fn explain(&self, e: anyhow::Error) -> anyhow::Error {
        let err = self
            .stderr
            .lock()
            .map(|b| String::from_utf8_lossy(&b).trim().to_string())
            .unwrap_or_default();
        let exited = self
            .child
            .lock()
            .ok()
            .and_then(|mut g| g.as_mut().and_then(|c| c.try_wait().ok().flatten()));
        match (err.is_empty(), exited) {
            (false, _) => e.context(format!("proxy command failed: {}", last_line(&err))),
            (true, Some(st)) => match st.code() {
                Some(n) => e.context(format!("proxy command exited with code {n}")),
                None => e.context(format!("proxy command stopped ({st})")),
            },
            (true, None) => e,
        }
    }
}

/// Baris terakhir yang tidak kosong (pesan error alat biasanya di sana).
fn last_line(s: &str) -> &str {
    s.lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or(s)
        .trim()
}

/// Jalankan `cmd` lewat `sh -c`. Mengembalikan stream (stdout untuk dibaca,
/// stdin untuk ditulis) dan pegangan prosesnya.
pub(crate) fn spawn(
    cmd: &str,
) -> Result<(
    impl AsyncRead + AsyncWrite + Unpin + Send + 'static,
    ProxyProc,
)> {
    let mut child = Command::new("sh")
        .arg("-c")
        .arg(cmd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        // Process group sendiri: `kill` bisa menghentikan seluruh pipeline,
        // dan Ctrl+C di terminal shelm tidak ikut sampai ke proxy.
        .process_group(0)
        .spawn()
        .context("failed to start proxy command")?;
    let stdin = child.stdin.take().context("proxy command has no stdin")?;
    let stdout = child.stdout.take().context("proxy command has no stdout")?;
    let stderr_buf = Arc::new(Mutex::new(Vec::new()));
    if let Some(mut err) = child.stderr.take() {
        let buf = stderr_buf.clone();
        tokio::spawn(async move {
            let mut chunk = [0u8; 1024];
            while let Ok(n) = err.read(&mut chunk).await {
                if n == 0 {
                    break;
                }
                let Ok(mut b) = buf.lock() else { break };
                b.extend_from_slice(&chunk[..n]);
                let over = b.len().saturating_sub(STDERR_MAX);
                b.drain(..over);
            }
        });
    }
    Ok((
        tokio::io::join(stdout, stdin),
        ProxyProc {
            child: Mutex::new(Some(child)),
            stderr: stderr_buf,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt;

    #[tokio::test]
    async fn stream_is_process_stdio() {
        let (mut s, p) = spawn("cat").unwrap();
        s.write_all(b"halo\n").await.unwrap();
        let mut buf = [0u8; 5];
        s.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"halo\n");
        p.kill();
    }

    #[tokio::test]
    async fn kill_stops_the_whole_pipeline() {
        let mark = format!("shelm-proxy-test-{}", std::process::id());
        let (_s, p) = spawn(&format!("sleep 30 | sleep 31 # {mark}")).unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        let pid = p.child.lock().unwrap().as_ref().unwrap().id().unwrap();
        let group = || {
            // Proses zombie (sudah mati, belum di-reap) tidak dihitung.
            std::process::Command::new("ps")
                .args(["-e", "-o", "pgid=,stat="])
                .output()
                .map(|o| {
                    String::from_utf8_lossy(&o.stdout)
                        .lines()
                        .filter_map(|l| {
                            let mut it = l.split_whitespace();
                            Some((it.next()?.parse::<u32>().ok()?, it.next()?.to_string()))
                        })
                        .filter(|(g, st)| *g == pid && !st.starts_with('Z'))
                        .count()
                })
                .unwrap_or(0)
        };
        assert!(group() >= 2, "pipeline berjalan di group proxy");
        p.kill();
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert_eq!(group(), 0, "semua proses di group berhenti");
    }

    #[tokio::test]
    async fn explain_uses_stderr() {
        let (_s, p) = spawn("echo 'ssh: Could not resolve hostname x' >&2; exit 255").unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        let e = p.explain(anyhow::anyhow!("connection closed"));
        assert_eq!(
            format!("{e:#}"),
            "proxy command failed: ssh: Could not resolve hostname x: connection closed"
        );
    }
}
