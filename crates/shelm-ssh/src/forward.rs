//! Port forwarding: lokal (-L), remote (-R), dan dinamis (-D, SOCKS5).

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use anyhow::{Context as _, Result, bail};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tracing::debug;
use zeroize::Zeroizing;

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
        /// Autentikasi user/password (RFC 1929); `None` = tanpa autentikasi.
        auth: Option<SocksAuth>,
    },
}

/// Kredensial SOCKS5 yang diminta dari klien.
#[derive(Clone, PartialEq, Eq)]
pub struct SocksAuth {
    pub user: String,
    pub pass: Zeroizing<String>,
}

impl std::fmt::Debug for SocksAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SocksAuth")
            .field("user", &self.user)
            .field("pass", &"***")
            .finish()
    }
}

/// Bandingkan dua byte string tanpa bocor lewat waktu (selain panjangnya).
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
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

/// Pembungkus sisi klien (TCP) yang mencatat byte saat mengalir, bukan
/// setelah koneksi ditutup, agar kecepatan bisa dihitung secara live.
/// Dibaca dari klien = keluar (ke tujuan), ditulis ke klien = masuk.
struct Counted<'a, S> {
    inner: S,
    stats: &'a ForwardStats,
}

impl<S: AsyncRead + Unpin> AsyncRead for Counted<'_, S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let before = buf.filled().len();
        let res = Pin::new(&mut self.inner).poll_read(cx, buf);
        let n = (buf.filled().len() - before) as u64;
        if n > 0 {
            self.stats.bytes_out.fetch_add(n, Ordering::Relaxed);
        }
        res
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Counted<'_, S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        let res = Pin::new(&mut self.inner).poll_write(cx, buf);
        if let Poll::Ready(Ok(n)) = &res {
            self.stats.bytes_in.fetch_add(*n as u64, Ordering::Relaxed);
        }
        res
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

/// Salin dua arah sambil mencatat byte. `a` adalah sisi klien (TCP).
async fn pipe<A, B>(a: A, b: B, stats: &ForwardStats)
where
    A: AsyncRead + AsyncWrite + Unpin,
    B: AsyncRead + AsyncWrite + Unpin,
{
    let mut a = Counted { inner: a, stats };
    let mut b = b;
    if let Err(e) = tokio::io::copy_bidirectional(&mut a, &mut b).await {
        debug!(error = %e, "koneksi forward berakhir");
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
        .with_context(|| format!("failed to bind {host}:{port} (port already in use?)"))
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
        Spec::Dynamic { bind: b, auth } => {
            let listener = bind(&b).await?;
            let bound_port = listener.local_addr()?.port();
            let (c, s) = (conn.clone(), stats.clone());
            let auth = auth.map(Arc::new);
            let task = tokio::spawn(async move {
                while let Ok((tcp, _)) = listener.accept().await {
                    let (c, s, a) = (c.clone(), s.clone(), auth.clone());
                    tokio::spawn(async move {
                        let _g = track(&s);
                        if let Err(e) = socks5(c, tcp, s.clone(), a.as_deref()).await {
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
                        "server rejected forward {host}:{port}; check AllowTcpForwarding/GatewayPorts"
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

/// Server SOCKS5 minimal: perintah CONNECT, tanpa autentikasi atau dengan
/// user/password.
async fn socks5(
    conn: Arc<Connection>,
    mut tcp: TcpStream,
    stats: Arc<ForwardStats>,
    auth: Option<&SocksAuth>,
) -> Result<()> {
    let (host, port) = socks5_handshake(&mut tcp, auth).await?;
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

/// Negosiasi SOCKS5 sampai permintaan CONNECT; mengembalikan tujuan. Bila
/// `auth` diset, klien wajib login user/password (RFC 1929).
pub async fn socks5_handshake<S: AsyncRead + AsyncWrite + Unpin>(
    s: &mut S,
    auth: Option<&SocksAuth>,
) -> Result<(String, u16)> {
    let mut head = [0u8; 2];
    s.read_exact(&mut head).await?;
    if head[0] != 5 {
        bail!("not SOCKS5 (version {})", head[0]);
    }
    let mut methods = vec![0u8; head[1] as usize];
    s.read_exact(&mut methods).await?;
    match auth {
        None if methods.contains(&0) => s.write_all(&[5, 0]).await?,
        None => {
            s.write_all(&[5, 0xff]).await?;
            bail!("SOCKS client requested authentication (this forward has none)");
        }
        Some(_) if !methods.contains(&2) => {
            s.write_all(&[5, 0xff]).await?;
            bail!("SOCKS client did not send user/password");
        }
        Some(want) => {
            s.write_all(&[5, 2]).await?;
            socks5_login(s, want).await?;
        }
    }
    let mut req = [0u8; 4];
    s.read_exact(&mut req).await?;
    if req[1] != 1 {
        s.write_all(&[5, 7, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
        bail!("SOCKS command {} not supported", req[1]);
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
            String::from_utf8(name).context("invalid domain name")?
        }
        4 => {
            let mut a = [0u8; 16];
            s.read_exact(&mut a).await?;
            std::net::Ipv6Addr::from(a).to_string()
        }
        t => bail!("unknown SOCKS address type {t}"),
    };
    let mut port = [0u8; 2];
    s.read_exact(&mut port).await?;
    Ok((host, u16::from_be_bytes(port)))
}

/// Subnegosiasi user/password (RFC 1929).
async fn socks5_login<S: AsyncRead + AsyncWrite + Unpin>(
    s: &mut S,
    want: &SocksAuth,
) -> Result<()> {
    let mut ver = [0u8; 2];
    s.read_exact(&mut ver).await?;
    if ver[0] != 1 {
        bail!("unknown SOCKS auth version {}", ver[0]);
    }
    let mut user = vec![0u8; ver[1] as usize];
    s.read_exact(&mut user).await?;
    let mut plen = [0u8; 1];
    s.read_exact(&mut plen).await?;
    let mut pass = Zeroizing::new(vec![0u8; plen[0] as usize]);
    s.read_exact(&mut pass).await?;
    // Evaluasi keduanya agar waktu tidak membedakan user salah vs password salah.
    let user_ok = ct_eq(&user, want.user.as_bytes());
    let pass_ok = ct_eq(&pass, want.pass.as_bytes());
    if user_ok & pass_ok {
        s.write_all(&[1, 0]).await?;
        Ok(())
    } else {
        s.write_all(&[1, 1]).await?;
        bail!("SOCKS login rejected (wrong user/password)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn pipe_counts_bytes_while_open() {
        // klien <-> [a | pipe | b] <-> tujuan
        let (mut client, a) = tokio::io::duplex(1024);
        let (b, mut target) = tokio::io::duplex(1024);
        let stats = Arc::new(ForwardStats::default());
        let s = stats.clone();
        let task = tokio::spawn(async move { pipe(a, b, &s).await });

        client.write_all(b"hello").await.unwrap();
        let mut buf = [0u8; 5];
        target.read_exact(&mut buf).await.unwrap();
        target.write_all(b"world!!").await.unwrap();
        let mut buf = [0u8; 7];
        client.read_exact(&mut buf).await.unwrap();

        // Koneksi masih terbuka, tapi byte sudah tercatat.
        assert_eq!(stats.bytes_out.load(Ordering::Relaxed), 5);
        assert_eq!(stats.bytes_in.load(Ordering::Relaxed), 7);

        drop(client);
        drop(target);
        task.await.unwrap();
        assert_eq!(stats.bytes_out.load(Ordering::Relaxed), 5);
        assert_eq!(stats.bytes_in.load(Ordering::Relaxed), 7);
    }

    #[tokio::test]
    async fn socks5_domain_request() {
        let (mut client, mut server) = tokio::io::duplex(256);
        let srv = tokio::spawn(async move { socks5_handshake(&mut server, None).await });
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
        let srv = tokio::spawn(async move { socks5_handshake(&mut server, None).await });
        client
            .write_all(&[5, 1, 0, 5, 1, 0, 1, 10, 0, 0, 5, 0x15, 0x38])
            .await
            .unwrap();
        assert_eq!(srv.await.unwrap().unwrap(), ("10.0.0.5".to_string(), 5432));

        let (mut client, mut server) = tokio::io::duplex(256);
        let srv = tokio::spawn(async move { socks5_handshake(&mut server, None).await });
        client.write_all(&[4, 1]).await.unwrap();
        assert!(srv.await.unwrap().is_err());

        let (mut client, mut server) = tokio::io::duplex(256);
        let srv = tokio::spawn(async move { socks5_handshake(&mut server, None).await });
        client.write_all(&[5, 1, 2]).await.unwrap();
        assert!(srv.await.unwrap().is_err());
    }

    fn auth() -> SocksAuth {
        SocksAuth {
            user: "budi".into(),
            pass: Zeroizing::new("rahasia".into()),
        }
    }

    /// Jalankan handshake dengan auth: klien menawarkan `methods`, lalu
    /// (bila server memilih 0x02) login dengan `user`/`pass`.
    async fn login(methods: &[u8], user: &str, pass: &str) -> (Vec<u8>, Result<(String, u16)>) {
        let (mut client, mut server) = tokio::io::duplex(512);
        let srv = tokio::spawn(async move { socks5_handshake(&mut server, Some(&auth())).await });
        let mut hello = vec![5, methods.len() as u8];
        hello.extend_from_slice(methods);
        client.write_all(&hello).await.unwrap();
        let mut got = vec![0u8; 2];
        client.read_exact(&mut got).await.unwrap();
        if got == [5, 2] {
            let mut req = vec![1, user.len() as u8];
            req.extend_from_slice(user.as_bytes());
            req.push(pass.len() as u8);
            req.extend_from_slice(pass.as_bytes());
            // Permintaan CONNECT ke 10.0.0.5:5432 (dikirim langsung; server
            // hanya membacanya bila login berhasil).
            req.extend_from_slice(&[5, 1, 0, 1, 10, 0, 0, 5, 0x15, 0x38]);
            client.write_all(&req).await.unwrap();
            let mut status = [0u8; 2];
            client.read_exact(&mut status).await.unwrap();
            got.extend_from_slice(&status);
        }
        (got, srv.await.unwrap())
    }

    #[tokio::test]
    async fn socks5_auth_accepts_right_credentials() {
        let (reply, res) = login(&[0, 2], "budi", "rahasia").await;
        assert_eq!(reply, [5, 2, 1, 0]);
        assert_eq!(res.unwrap(), ("10.0.0.5".to_string(), 5432));
    }

    #[tokio::test]
    async fn socks5_auth_rejects_wrong_credentials() {
        let (reply, res) = login(&[2], "budi", "salah").await;
        assert_eq!(reply, [5, 2, 1, 1]);
        assert!(res.is_err());
        let (reply, res) = login(&[2], "badu", "rahasia").await;
        assert_eq!(reply, [5, 2, 1, 1]);
        assert!(res.is_err());
    }

    #[tokio::test]
    async fn socks5_auth_rejects_client_without_userpass() {
        let (reply, res) = login(&[0], "", "").await;
        assert_eq!(reply, [5, 0xff]);
        assert!(res.is_err());
    }

    #[test]
    fn socks_auth_debug_hides_password() {
        let s = format!("{:?}", auth());
        assert!(s.contains("budi") && !s.contains("rahasia"));
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
        assert!(!ct_eq(b"abc", b"ab"));
    }
}
