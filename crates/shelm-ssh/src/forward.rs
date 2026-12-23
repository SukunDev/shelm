//! Port forwarding: lokal (-L), remote (-R), dan dinamis (-D, SOCKS5 dan
//! SOCKS4/4a). L/R juga bisa ke / dari Unix socket (M36).

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use anyhow::{Context as _, Result, bail};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::{TcpListener, TcpStream, UnixListener, UnixStream};
use tokio::task::JoinHandle;
use tracing::debug;
use zeroize::Zeroizing;

pub use shelm_core::forwards::Endpoint;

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

/// Kunci forward -R di server: port TCP atau path Unix socket.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RemoteKey {
    Port(u32),
    Path(String),
}

/// Peta forward -R → (target lokal, statistik).
pub type RemoteRegistry = Arc<Mutex<HashMap<RemoteKey, (Endpoint, Arc<ForwardStats>)>>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Spec {
    Local {
        bind: Endpoint,
        target: Endpoint,
    },
    Remote {
        bind: Endpoint,
        target: Endpoint,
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
    /// Port yang benar-benar dipakai (penting untuk -R dengan port 0);
    /// 0 untuk Unix socket.
    pub bound_port: u16,
    /// Ujung yang dibuka (port asli atau path socket).
    pub bound: Endpoint,
    conn: Arc<Connection>,
    task: Option<JoinHandle<()>>,
    /// Forward -R: (alamat bind, kunci registry).
    remote: Option<(String, RemoteKey)>,
    /// Socket lokal yang dibuat forward ini; dihapus saat berhenti.
    socket_file: Option<std::path::PathBuf>,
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
        if let Some((addr, key)) = self.remote.take() {
            self.conn.remote_forwards.lock().unwrap().remove(&key);
            let _ = match key {
                RemoteKey::Port(port) => self.conn.cancel_tcpip_forward(addr, port).await,
                RemoteKey::Path(path) => self.conn.cancel_streamlocal_forward(path).await,
            };
        }
        if let Some(f) = self.socket_file.take() {
            let _ = std::fs::remove_file(f);
        }
        self.conn.clone()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(t) = self.task.take() {
            t.abort();
        }
        if let Some((_, key)) = self.remote.take() {
            self.conn.remote_forwards.lock().unwrap().remove(&key);
        }
        if let Some(f) = self.socket_file.take() {
            let _ = std::fs::remove_file(f);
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

/// Buka channel ke `target` di sisi server: direct-tcpip untuk alamat TCP,
/// direct-streamlocal untuk Unix socket.
async fn open_target(
    conn: &Connection,
    target: &Endpoint,
    (oa, op): (String, u32),
) -> std::result::Result<russh::Channel<russh::client::Msg>, russh::Error> {
    match target {
        Endpoint::Tcp(h, p) => {
            conn.channel_open_direct_tcpip(h.clone(), *p as u32, oa, op)
                .await
        }
        Endpoint::Unix(path) => conn.channel_open_direct_streamlocal(path.clone()).await,
    }
}

/// Sambungkan klien lokal ke `target` lewat SSH. `origin` = alamat klien.
async fn relay<S: AsyncRead + AsyncWrite + Unpin>(
    conn: Arc<Connection>,
    client: S,
    origin: (String, u32),
    target: Endpoint,
    stats: Arc<ForwardStats>,
) {
    match open_target(&conn, &target, origin).await {
        Ok(ch) => pipe(client, ch.into_stream(), &stats).await,
        Err(e) => stats.note_error(format!("{target}: {e}")),
    }
}

/// Siapkan path socket lokal: socket lama yang tidak dipakai lagi dihapus;
/// socket yang masih hidup atau file biasa membuat forward gagal.
async fn prepare_socket(path: &str) -> Result<()> {
    use std::os::unix::fs::FileTypeExt;
    match std::fs::symlink_metadata(path) {
        Err(_) => Ok(()),
        Ok(m) if !m.file_type().is_socket() => {
            bail!("{path} already exists and is not a socket")
        }
        Ok(_) if UnixStream::connect(path).await.is_ok() => {
            bail!("socket {path} is already in use")
        }
        Ok(_) => std::fs::remove_file(path)
            .with_context(|| format!("failed to remove old socket {path}")),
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

async fn bind_unix(path: &str) -> Result<UnixListener> {
    use std::os::unix::fs::PermissionsExt;
    prepare_socket(path).await?;
    let l = UnixListener::bind(path).with_context(|| format!("failed to create socket {path}"))?;
    // Hanya user ini yang boleh memakai socket-nya.
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
        .with_context(|| format!("failed to set permissions on {path}"))?;
    Ok(l)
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
        Spec::Local {
            bind: Endpoint::Tcp(h, p),
            target,
        } => {
            let listener = bind(&(h.clone(), p)).await?;
            let bound_port = listener.local_addr()?.port();
            let (c, s) = (conn.clone(), stats.clone());
            let task = tokio::spawn(async move {
                while let Ok((tcp, peer)) = listener.accept().await {
                    let (c, s, t) = (c.clone(), s.clone(), target.clone());
                    let origin = (peer.ip().to_string(), peer.port() as u32);
                    tokio::spawn(async move {
                        let _g = track(&s);
                        relay(c, tcp, origin, t, s.clone()).await;
                    });
                }
            });
            Ok(Running {
                stats,
                bound_port,
                bound: Endpoint::Tcp(h, bound_port),
                conn,
                task: Some(task),
                remote: None,
                socket_file: None,
            })
        }
        Spec::Local {
            bind: Endpoint::Unix(path),
            target,
        } => {
            let listener = bind_unix(&path).await?;
            let (c, s) = (conn.clone(), stats.clone());
            let task = tokio::spawn(async move {
                while let Ok((sock, _)) = listener.accept().await {
                    let (c, s, t) = (c.clone(), s.clone(), target.clone());
                    tokio::spawn(async move {
                        let _g = track(&s);
                        relay(c, sock, ("127.0.0.1".into(), 0), t, s.clone()).await;
                    });
                }
            });
            Ok(Running {
                stats,
                bound_port: 0,
                bound: Endpoint::Unix(path.clone()),
                conn,
                task: Some(task),
                remote: None,
                socket_file: Some(path.into()),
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
                bound: Endpoint::Tcp(b.0.clone(), bound_port),
                conn,
                task: Some(task),
                remote: None,
                socket_file: None,
            })
        }
        Spec::Remote {
            bind: Endpoint::Unix(path),
            target,
        } => {
            conn.streamlocal_forward(path.clone())
                .await
                .with_context(|| {
                    format!(
                        "server rejected forward {path}; check AllowStreamLocalForwarding/StreamLocalBindUnlink"
                    )
                })?;
            let key = RemoteKey::Path(path.clone());
            conn.remote_forwards
                .lock()
                .unwrap()
                .insert(key.clone(), (target, stats.clone()));
            Ok(Running {
                stats,
                bound_port: 0,
                bound: Endpoint::Unix(path),
                conn,
                task: None,
                remote: Some((String::new(), key)),
                socket_file: None,
            })
        }
        Spec::Remote {
            bind: Endpoint::Tcp(host, port),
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
                .insert(RemoteKey::Port(port), (target, stats.clone()));
            Ok(Running {
                stats,
                bound_port: port as u16,
                bound: Endpoint::Tcp(host.clone(), port as u16),
                conn,
                task: None,
                remote: Some((host, RemoteKey::Port(port))),
                socket_file: None,
            })
        }
    }
}

/// Dipanggil handler saat server membuka channel forwarded-tcpip /
/// forwarded-streamlocal.
pub(crate) async fn accept_remote(
    registry: &RemoteRegistry,
    channel: russh::Channel<russh::client::Msg>,
    key: RemoteKey,
    reply: russh::client::ChannelOpenHandle,
) {
    let entry = registry.lock().unwrap().get(&key).cloned();
    let Some((target, stats)) = entry else {
        reply
            .reject(russh::ChannelOpenFailure::AdministrativelyProhibited)
            .await;
        return;
    };
    reply.accept().await;
    tokio::spawn(async move {
        let _g = track(&stats);
        let res = match &target {
            Endpoint::Tcp(h, p) => TcpStream::connect((h.as_str(), *p))
                .await
                .map(|t| Box::new(t) as Box<dyn Stream>),
            Endpoint::Unix(path) => UnixStream::connect(path)
                .await
                .map(|u| Box::new(u) as Box<dyn Stream>),
        };
        match res {
            Ok(local) => pipe(local, channel.into_stream(), &stats).await,
            Err(e) => stats.note_error(format!("{target}: {e}")),
        }
    });
}

/// Stream lokal (TCP atau Unix) untuk relay -R.
trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}

/// Server SOCKS minimal: perintah CONNECT. SOCKS5 tanpa autentikasi atau
/// dengan user/password; SOCKS4/4a hanya untuk forward tanpa autentikasi.
async fn socks5(
    conn: Arc<Connection>,
    mut tcp: TcpStream,
    stats: Arc<ForwardStats>,
    auth: Option<&SocksAuth>,
) -> Result<()> {
    let (host, port, ver) = socks_handshake(&mut tcp, auth).await?;
    let (ok, refused): (&[u8], &[u8]) = if ver == 4 {
        // 0x5a = diizinkan, 0x5b = ditolak.
        (&[0, 0x5a, 0, 0, 0, 0, 0, 0], &[0, 0x5b, 0, 0, 0, 0, 0, 0])
    } else {
        // 0x05 = connection refused.
        (
            &[5, 0, 0, 1, 0, 0, 0, 0, 0, 0],
            &[5, 5, 0, 1, 0, 0, 0, 0, 0, 0],
        )
    };
    match conn
        .channel_open_direct_tcpip(host.clone(), port as u32, "127.0.0.1", 0)
        .await
    {
        Ok(ch) => {
            tcp.write_all(ok).await?;
            pipe(tcp, ch.into_stream(), &stats).await;
            Ok(())
        }
        Err(e) => {
            let _ = tcp.write_all(refused).await;
            bail!("{host}:{port}: {e}")
        }
    }
}

/// Negosiasi SOCKS sampai permintaan CONNECT; mengembalikan (tujuan, port,
/// versi 4 / 5). Bila `auth` diset, klien wajib login user/password
/// (RFC 1929), sehingga SOCKS4 ditolak.
pub async fn socks_handshake<S: AsyncRead + AsyncWrite + Unpin>(
    s: &mut S,
    auth: Option<&SocksAuth>,
) -> Result<(String, u16, u8)> {
    let mut ver = [0u8; 1];
    s.read_exact(&mut ver).await?;
    match ver[0] {
        5 => {
            let (h, p) = socks5_rest(s, auth).await?;
            Ok((h, p, 5))
        }
        4 => {
            let (h, p) = socks4_rest(s, auth).await?;
            Ok((h, p, 4))
        }
        v => bail!("not a SOCKS request (version {v})"),
    }
}

/// Baca string berakhiran NUL (maks 255 byte), seperti USERID SOCKS4.
async fn read_cstr<S: AsyncRead + Unpin>(s: &mut S) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let mut b = [0u8; 1];
        s.read_exact(&mut b).await?;
        if b[0] == 0 {
            return Ok(out);
        }
        if out.len() >= 255 {
            bail!("SOCKS4 user ID or host name too long (max 255 bytes)");
        }
        out.push(b[0]);
    }
}

/// SOCKS4 / 4a setelah byte versi: `CD DSTPORT DSTIP USERID\0 [HOST\0]`.
async fn socks4_rest<S: AsyncRead + AsyncWrite + Unpin>(
    s: &mut S,
    auth: Option<&SocksAuth>,
) -> Result<(String, u16)> {
    let mut req = [0u8; 7];
    s.read_exact(&mut req).await?;
    let _user = read_cstr(s).await?;
    let reject = [0u8, 0x5b, 0, 0, 0, 0, 0, 0];
    if auth.is_some() {
        s.write_all(&reject).await?;
        bail!("SOCKS4 client refused; this forward needs SOCKS5 with user/password");
    }
    if req[0] != 1 {
        s.write_all(&reject).await?;
        bail!("SOCKS command {} not supported", req[0]);
    }
    let port = u16::from_be_bytes([req[1], req[2]]);
    let ip = [req[3], req[4], req[5], req[6]];
    // 0.0.0.x (x != 0) = SOCKS4a: nama host menyusul.
    let host = if ip[..3] == [0, 0, 0] && ip[3] != 0 {
        String::from_utf8(read_cstr(s).await?).context("invalid domain name")?
    } else {
        std::net::Ipv4Addr::from(ip).to_string()
    };
    Ok((host, port))
}

/// SOCKS5 setelah byte versi.
async fn socks5_rest<S: AsyncRead + AsyncWrite + Unpin>(
    s: &mut S,
    auth: Option<&SocksAuth>,
) -> Result<(String, u16)> {
    let mut n = [0u8; 1];
    s.read_exact(&mut n).await?;
    let mut methods = vec![0u8; n[0] as usize];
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
        let srv = tokio::spawn(async move {
            socks_handshake(&mut server, None)
                .await
                .map(|(h, p, _)| (h, p))
        });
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
        let srv = tokio::spawn(async move {
            socks_handshake(&mut server, None)
                .await
                .map(|(h, p, _)| (h, p))
        });
        client
            .write_all(&[5, 1, 0, 5, 1, 0, 1, 10, 0, 0, 5, 0x15, 0x38])
            .await
            .unwrap();
        assert_eq!(srv.await.unwrap().unwrap(), ("10.0.0.5".to_string(), 5432));

        let (mut client, mut server) = tokio::io::duplex(256);
        let srv = tokio::spawn(async move {
            socks_handshake(&mut server, None)
                .await
                .map(|(h, p, _)| (h, p))
        });
        client.write_all(&[6, 1]).await.unwrap();
        assert!(srv.await.unwrap().is_err());

        let (mut client, mut server) = tokio::io::duplex(256);
        let srv = tokio::spawn(async move {
            socks_handshake(&mut server, None)
                .await
                .map(|(h, p, _)| (h, p))
        });
        client.write_all(&[5, 1, 2]).await.unwrap();
        assert!(srv.await.unwrap().is_err());
    }

    #[tokio::test]
    async fn socks4_and_4a_requests() {
        // SOCKS4: CONNECT 10.0.0.5:5432, user "u".
        let (mut client, mut server) = tokio::io::duplex(256);
        let srv = tokio::spawn(async move { socks_handshake(&mut server, None).await });
        client
            .write_all(&[4, 1, 0x15, 0x38, 10, 0, 0, 5, b'u', 0])
            .await
            .unwrap();
        assert_eq!(srv.await.unwrap().unwrap(), ("10.0.0.5".into(), 5432, 4));
        // SOCKS4a: IP 0.0.0.1, lalu nama host.
        let (mut client, mut server) = tokio::io::duplex(256);
        let srv = tokio::spawn(async move { socks_handshake(&mut server, None).await });
        let mut req = vec![4, 1, 0x01, 0xbb, 0, 0, 0, 1, 0];
        req.extend_from_slice(b"example.com\0");
        client.write_all(&req).await.unwrap();
        assert_eq!(srv.await.unwrap().unwrap(), ("example.com".into(), 443, 4));
    }

    #[tokio::test]
    async fn socks4_rejected_when_auth_required() {
        let (mut client, mut server) = tokio::io::duplex(256);
        let srv = tokio::spawn(async move { socks_handshake(&mut server, Some(&auth())).await });
        client
            .write_all(&[4, 1, 0, 80, 10, 0, 0, 5, 0])
            .await
            .unwrap();
        let mut reply = [0u8; 8];
        client.read_exact(&mut reply).await.unwrap();
        assert_eq!(reply[1], 0x5b);
        assert!(srv.await.unwrap().is_err());
    }

    #[tokio::test]
    async fn unix_socket_preparation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.sock");
        let p = path.to_str().unwrap().to_string();
        // Belum ada: boleh.
        prepare_socket(&p).await.unwrap();
        // Socket hidup: ditolak.
        let l = bind_unix(&p).await.unwrap();
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&p).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(
            prepare_socket(&p)
                .await
                .unwrap_err()
                .to_string()
                .contains("in use")
        );
        // Socket basi (listener sudah ditutup): dihapus.
        drop(l);
        // Proses anak dari test lain bisa sesaat mewarisi fd listener
        // (fork sebelum exec), jadi beri beberapa kesempatan.
        let mut res = prepare_socket(&p).await;
        for _ in 0..40 {
            if res.is_ok() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            res = prepare_socket(&p).await;
        }
        res.unwrap();
        assert!(!path.exists());
        // File biasa: ditolak.
        std::fs::write(&path, b"x").unwrap();
        assert!(
            prepare_socket(&p)
                .await
                .unwrap_err()
                .to_string()
                .contains("not a socket")
        );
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
        let srv = tokio::spawn(async move {
            socks_handshake(&mut server, Some(&auth()))
                .await
                .map(|(h, p, _)| (h, p))
        });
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
