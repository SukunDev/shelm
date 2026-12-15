//! Port forwarding: lokal (-L), remote (-R), dan dinamis (-D, SOCKS5).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, bail};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tracing::debug;

use crate::Connection;

/// Statistik satu forward.
#[derive(Default, Debug)]
pub struct ForwardStats {
    /// Koneksi yang sedang terbuka.
    pub active: AtomicU32,
    /// Total koneksi sejak dimulai.
    pub total: AtomicU64,
    /// Byte keluar (klien → tujuan) dan masuk.
    pub bytes_out: AtomicU64,
    pub bytes_in: AtomicU64,
    /// Error koneksi terakhir (mis. tujuan menolak).
    pub last_error: Mutex<Option<String>>,
}

impl ForwardStats {
    fn note_error(&self, e: impl std::fmt::Display) {
        *self.last_error.lock().unwrap() = Some(e.to_string());
    }
}

/// Peta port remote → (target lokal, statistik) untuk forward -R.
pub type RemoteRegistry = Arc<Mutex<HashMap<u32, ((String, u16), Arc<ForwardStats>)>>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Spec {
    Local {
        bind: (String, u16),
        target: (String, u16),
    },
    Remote {
        bind: (String, u16),
        target: (String, u16),
    },
    Dynamic {
        bind: (String, u16),
    },
}

/// Forward yang sedang berjalan. Hentikan dengan [`Running::stop`].
pub struct Running {
    pub stats: Arc<ForwardStats>,
    /// Port yang benar-benar dipakai (penting untuk -R dengan port 0).
    pub bound_port: u16,
    conn: Arc<Connection>,
    task: Option<JoinHandle<()>>,
    remote: Option<(String, u32)>,
}

impl Running {
    pub fn connection(&self) -> &Arc<Connection> {
        &self.conn
    }

    /// Hentikan listener; koneksi yang sedang berjalan ikut terputus.
    pub async fn stop(mut self) -> Arc<Connection> {
        if let Some(t) = self.task.take() {
            t.abort();
        }
        if let Some((addr, port)) = self.remote.take() {
            self.conn.remote_forwards.lock().unwrap().remove(&port);
            let _ = self.conn.cancel_tcpip_forward(addr, port).await;
        }
        self.conn.clone()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(t) = self.task.take() {
            t.abort();
        }
        if let Some((_, port)) = self.remote.take() {
            self.conn.remote_forwards.lock().unwrap().remove(&port);
        }
    }
}

/// Salin dua arah sambil mencatat byte.
async fn pipe<A, B>(a: A, b: B, stats: &ForwardStats)
where
    A: AsyncRead + AsyncWrite + Unpin,
    B: AsyncRead + AsyncWrite + Unpin,
{
    let (mut a, mut b) = (a, b);
    match tokio::io::copy_bidirectional(&mut a, &mut b).await {
        Ok((out, inn)) => {
            stats.bytes_out.fetch_add(out, Ordering::Relaxed);
            stats.bytes_in.fetch_add(inn, Ordering::Relaxed);
        }
        Err(e) => debug!(error = %e, "koneksi forward berakhir"),
    }
}

/// Buka channel direct-tcpip ke `host:port` lewat SSH lalu sambungkan ke `tcp`.
async fn relay(
    conn: Arc<Connection>,
    tcp: TcpStream,
    host: String,
    port: u16,
    stats: Arc<ForwardStats>,
) {
    let peer = tcp.peer_addr().ok();
    let (oa, op) = peer
        .map(|p| (p.ip().to_string(), p.port() as u32))
        .unwrap_or(("127.0.0.1".into(), 0));
    match conn
        .channel_open_direct_tcpip(host.clone(), port as u32, oa, op)
        .await
    {
        Ok(ch) => pipe(tcp, ch.into_stream(), &stats).await,
        Err(e) => stats.note_error(format!("{host}:{port}: {e}")),
    }
}

struct Guard(Arc<ForwardStats>);
impl Drop for Guard {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::Relaxed);
    }
}

fn track(stats: &Arc<ForwardStats>) -> Guard {
    stats.active.fetch_add(1, Ordering::Relaxed);
    stats.total.fetch_add(1, Ordering::Relaxed);
    Guard(stats.clone())
}

async fn bind((host, port): &(String, u16)) -> Result<TcpListener> {
    TcpListener::bind((host.as_str(), *port))
        .await
        .with_context(|| format!("gagal membuka {host}:{port} (port sudah dipakai?)"))
}

/// Mulai forward di atas `conn`.
pub async fn start(conn: Arc<Connection>, spec: Spec) -> Result<Running> {
    let stats = Arc::new(ForwardStats::default());
    match spec {
        Spec::Local { bind: b, target } => {
            let listener = bind(&b).await?;
            let bound_port = listener.local_addr()?.port();
            let (c, s) = (conn.clone(), stats.clone());
            let task = tokio::spawn(async move {
                while let Ok((tcp, _)) = listener.accept().await {
                    let (c, s, (h, p)) = (c.clone(), s.clone(), target.clone());
                    tokio::spawn(async move {
                        let _g = track(&s);
                        relay(c, tcp, h, p, s.clone()).await;
                    });
                }
            });
            Ok(Running {
                stats,
                bound_port,
                conn,
                task: Some(task),
                remote: None,
            })
        }
        Spec::Dynamic { bind: b } => {
            let listener = bind(&b).await?;
            let bound_port = listener.local_addr()?.port();
            let (c, s) = (conn.clone(), stats.clone());
            let task = tokio::spawn(async move {
                while let Ok((tcp, _)) = listener.accept().await {
                    let (c, s) = (c.clone(), s.clone());
                    tokio::spawn(async move {
                        let _g = track(&s);
                        if let Err(e) = socks5(c, tcp, s.clone()).await {
                            s.note_error(format!("SOCKS: {e:#}"));
                        }
                    });
                }
            });
            Ok(Running {
                stats,
                bound_port,
                conn,
                task: Some(task),
                remote: None,
            })
        }
        Spec::Remote {
            bind: (host, port),
            target,
        } => {
            let assigned = conn
                .tcpip_forward(host.clone(), port as u32)
                .await
                .with_context(|| {
                    format!(
                        "server menolak forward {host}:{port}; cek AllowTcpForwarding/GatewayPorts"
                    )
                })?;
            let port = if port == 0 { assigned } else { port as u32 };
            conn.remote_forwards
                .lock()
                .unwrap()
                .insert(port, (target, stats.clone()));
            Ok(Running {
                stats,
                bound_port: port as u16,
                conn,
                task: None,
                remote: Some((host, port)),
            })
        }
    }
}

/// Dipanggil handler saat server membuka channel forwarded-tcpip.
pub(crate) async fn accept_remote(
    registry: &RemoteRegistry,
    channel: russh::Channel<russh::client::Msg>,
    connected_port: u32,
    reply: russh::client::ChannelOpenHandle,
) {
    let entry = registry.lock().unwrap().get(&connected_port).cloned();
    let Some(((host, port), stats)) = entry else {
        reply
            .reject(russh::ChannelOpenFailure::AdministrativelyProhibited)
            .await;
        return;
    };
    reply.accept().await;
    tokio::spawn(async move {
        let _g = track(&stats);
        match TcpStream::connect((host.as_str(), port)).await {
            Ok(tcp) => pipe(tcp, channel.into_stream(), &stats).await,
            Err(e) => stats.note_error(format!("{host}:{port}: {e}")),
        }
    });
}

/// Server SOCKS5 minimal (tanpa autentikasi, perintah CONNECT).
async fn socks5(conn: Arc<Connection>, mut tcp: TcpStream, stats: Arc<ForwardStats>) -> Result<()> {
    let (host, port) = socks5_handshake(&mut tcp).await?;
    match conn
        .channel_open_direct_tcpip(host.clone(), port as u32, "127.0.0.1", 0)
        .await
    {
        Ok(ch) => {
            tcp.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
            pipe(tcp, ch.into_stream(), &stats).await;
            Ok(())
        }
        Err(e) => {
            // 0x05 = connection refused.
            let _ = tcp.write_all(&[5, 5, 0, 1, 0, 0, 0, 0, 0, 0]).await;
            bail!("{host}:{port}: {e}")
        }
    }
}

/// Negosiasi SOCKS5 sampai permintaan CONNECT; mengembalikan tujuan.
pub async fn socks5_handshake<S: AsyncRead + AsyncWrite + Unpin>(
    s: &mut S,
) -> Result<(String, u16)> {
    let mut head = [0u8; 2];
    s.read_exact(&mut head).await?;
    if head[0] != 5 {
        bail!("bukan SOCKS5 (versi {})", head[0]);
    }
    let mut methods = vec![0u8; head[1] as usize];
    s.read_exact(&mut methods).await?;
    if !methods.contains(&0) {
        s.write_all(&[5, 0xff]).await?;
        bail!("klien SOCKS meminta autentikasi (tidak didukung)");
    }
    s.write_all(&[5, 0]).await?;
    let mut req = [0u8; 4];
    s.read_exact(&mut req).await?;
    if req[1] != 1 {
        s.write_all(&[5, 7, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
        bail!("perintah SOCKS {} tidak didukung", req[1]);
    }
    let host = match req[3] {
        1 => {
            let mut a = [0u8; 4];
            s.read_exact(&mut a).await?;
            std::net::Ipv4Addr::from(a).to_string()
        }
        3 => {
            let mut len = [0u8; 1];
            s.read_exact(&mut len).await?;
            let mut name = vec![0u8; len[0] as usize];
            s.read_exact(&mut name).await?;
            String::from_utf8(name).context("nama domain tidak valid")?
        }
        4 => {
            let mut a = [0u8; 16];
            s.read_exact(&mut a).await?;
            std::net::Ipv6Addr::from(a).to_string()
        }
        t => bail!("tipe alamat SOCKS {t} tidak dikenal"),
    };
    let mut port = [0u8; 2];
    s.read_exact(&mut port).await?;
    Ok((host, u16::from_be_bytes(port)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn socks5_domain_request() {
        let (mut client, mut server) = tokio::io::duplex(256);
        let srv = tokio::spawn(async move { socks5_handshake(&mut server).await });
        client.write_all(&[5, 1, 0]).await.unwrap();
        let mut resp = [0u8; 2];
        client.read_exact(&mut resp).await.unwrap();
        assert_eq!(resp, [5, 0]);
        let mut req = vec![5, 1, 0, 3, 11];
        req.extend_from_slice(b"example.com");
        req.extend_from_slice(&443u16.to_be_bytes());
        client.write_all(&req).await.unwrap();
        assert_eq!(
            srv.await.unwrap().unwrap(),
            ("example.com".to_string(), 443)
        );
    }

    #[tokio::test]
    async fn socks5_ipv4_and_rejects() {
        let (mut client, mut server) = tokio::io::duplex(256);
        let srv = tokio::spawn(async move { socks5_handshake(&mut server).await });
        client
            .write_all(&[5, 1, 0, 5, 1, 0, 1, 10, 0, 0, 5, 0x15, 0x38])
            .await
            .unwrap();
        assert_eq!(srv.await.unwrap().unwrap(), ("10.0.0.5".to_string(), 5432));

        let (mut client, mut server) = tokio::io::duplex(256);
        let srv = tokio::spawn(async move { socks5_handshake(&mut server).await });
        client.write_all(&[4, 1]).await.unwrap();
        assert!(srv.await.unwrap().is_err());

        let (mut client, mut server) = tokio::io::duplex(256);
        let srv = tokio::spawn(async move { socks5_handshake(&mut server).await });
        client.write_all(&[5, 1, 2]).await.unwrap();
        assert!(srv.await.unwrap().is_err());
    }
}
