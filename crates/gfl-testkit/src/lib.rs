//! A minimal, dependency-light HTTP/1.1 mock server for deterministic network tests.
//!
//! Supports per-route status codes, artificial latency, bandwidth throttling,
//! mid-stream stalls (to simulate dying mirrors), `Range` requests and `HEAD`.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

#[derive(Clone, Debug)]
pub struct Route {
    pub status: u16,
    pub body: Vec<u8>,
    /// Delay before sending response headers (simulates latency / TTFB).
    pub delay: Duration,
    /// Throttle body transfer to roughly this many bytes per second.
    pub bytes_per_sec: Option<u64>,
    /// Send this many body bytes, then hang forever (simulates a stalled mirror).
    pub stall_after: Option<usize>,
    /// Honour `Range: bytes=N-[M]` with `206 Partial Content`.
    pub support_range: bool,
    /// Optional `Location` header (for 3xx).
    pub location: Option<String>,
}

impl Route {
    pub fn ok(body: impl Into<Vec<u8>>) -> Self {
        Self {
            status: 200,
            body: body.into(),
            delay: Duration::ZERO,
            bytes_per_sec: None,
            stall_after: None,
            support_range: true,
            location: None,
        }
    }

    pub fn status(code: u16) -> Self {
        Self {
            status: code,
            ..Self::ok(Vec::new())
        }
    }

    pub fn redirect(to: impl Into<String>) -> Self {
        Self {
            status: 302,
            location: Some(to.into()),
            ..Self::ok(Vec::new())
        }
    }

    pub fn with_delay(mut self, d: Duration) -> Self {
        self.delay = d;
        self
    }

    pub fn throttled(mut self, bytes_per_sec: u64) -> Self {
        self.bytes_per_sec = Some(bytes_per_sec);
        self
    }

    pub fn stall_after(mut self, bytes: usize) -> Self {
        self.stall_after = Some(bytes);
        self
    }

    pub fn without_range(mut self) -> Self {
        self.support_range = false;
        self
    }
}

#[derive(Default)]
struct State {
    routes: HashMap<String, Route>,
    hits: HashMap<String, usize>,
    ranges: Vec<(String, Option<String>)>,
    bodies: Vec<(String, Vec<u8>)>,
}

pub struct MockServer {
    addr: SocketAddr,
    state: Arc<Mutex<State>>,
    handle: JoinHandle<()>,
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

impl MockServer {
    pub async fn start(routes: impl IntoIterator<Item = (&'static str, Route)>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock server");
        let addr = listener.local_addr().unwrap();
        let state = Arc::new(Mutex::new(State {
            routes: routes
                .into_iter()
                .map(|(p, r)| (p.to_string(), r))
                .collect(),
            ..Default::default()
        }));
        let st = state.clone();
        let handle = tokio::spawn(async move {
            loop {
                let Ok((sock, _)) = listener.accept().await else {
                    break;
                };
                let st = st.clone();
                tokio::spawn(async move {
                    let _ = handle_conn(sock, st).await;
                });
            }
        });
        Self {
            addr,
            state,
            handle,
        }
    }

    /// `http://127.0.0.1:PORT` (no trailing slash).
    pub fn base(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn url(&self, path: &str) -> String {
        format!("{}{}", self.base(), path)
    }

    pub fn hits(&self, path: &str) -> usize {
        *self.state.lock().unwrap().hits.get(path).unwrap_or(&0)
    }

    /// All `(path, Range header)` pairs seen, in order.
    pub fn ranges(&self) -> Vec<(String, Option<String>)> {
        self.state.lock().unwrap().ranges.clone()
    }

    pub fn set_route(&self, path: &str, route: Route) {
        self.state
            .lock()
            .unwrap()
            .routes
            .insert(path.to_string(), route);
    }

    /// Request bodies received for `path`, in order.
    pub fn bodies(&self, path: &str) -> Vec<Vec<u8>> {
        let st = self.state.lock().unwrap();
        st.bodies
            .iter()
            .filter(|(p, _)| p == path)
            .map(|(_, b)| b.clone())
            .collect()
    }
}

async fn handle_conn(mut sock: TcpStream, state: Arc<Mutex<State>>) -> std::io::Result<()> {
    let mut buf = Vec::with_capacity(2048);
    let mut tmp = [0u8; 1024];
    loop {
        let n = sock.read(&mut tmp).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&tmp[..n]);
        if buf.windows(4).any(|w| w == b"\r\n\r\n") || buf.len() > 64 * 1024 {
            break;
        }
    }
    let text = String::from_utf8_lossy(&buf).to_string();
    let header_end = text.find("\r\n\r\n").map(|i| i + 4).unwrap_or(buf.len());
    let mut lines = text[..header_end].split("\r\n");
    let request_line = lines.next().unwrap_or_default();
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_string();
    let target = parts.next().unwrap_or("/").to_string();
    let path = target.split('?').next().unwrap_or("/").to_string();
    let mut range_header = None;
    let mut content_length = 0usize;
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            if k.trim().eq_ignore_ascii_case("range") {
                range_header = Some(v.trim().to_string());
            } else if k.trim().eq_ignore_ascii_case("content-length") {
                content_length = v.trim().parse().unwrap_or(0);
            }
        }
    }
    // Drain the request body so closing the socket never triggers a TCP RST.
    let mut body = buf[header_end.min(buf.len())..].to_vec();
    while body.len() < content_length {
        let n = sock.read(&mut tmp).await?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }

    let route = {
        let mut st = state.lock().unwrap();
        *st.hits.entry(path.clone()).or_default() += 1;
        st.ranges.push((path.clone(), range_header.clone()));
        st.bodies.push((path.clone(), body));
        st.routes.get(&path).cloned()
    };
    let Some(route) = route else {
        let resp = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        sock.write_all(resp.as_bytes()).await?;
        return Ok(());
    };

    if !route.delay.is_zero() {
        tokio::time::sleep(route.delay).await;
    }

    let total = route.body.len();
    let (status, start, end) = match (&range_header, route.support_range, route.status) {
        (Some(r), true, 200) => match parse_range(r, total) {
            Some((s, e)) => (206, s, e),
            None => {
                let resp = format!(
                    "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                sock.write_all(resp.as_bytes()).await?;
                return Ok(());
            }
        },
        _ => (route.status, 0, total),
    };

    let reason = match status {
        200 => "OK",
        206 => "Partial Content",
        302 => "Found",
        404 => "Not Found",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Status",
    };
    let len = end - start;
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Length: {len}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n"
    );
    if status == 206 {
        head.push_str(&format!(
            "Content-Range: bytes {start}-{}/{total}\r\n",
            end.saturating_sub(1)
        ));
    }
    if let Some(loc) = &route.location {
        head.push_str(&format!("Location: {loc}\r\n"));
    }
    head.push_str("\r\n");
    sock.write_all(head.as_bytes()).await?;
    if method == "HEAD" {
        return Ok(());
    }

    let body = &route.body[start..end];
    let chunk = 4096usize;
    let mut sent = 0usize;
    while sent < body.len() {
        if let Some(limit) = route.stall_after
            && sent >= limit
        {
            // Hang without closing: the client must detect the stall itself.
            tokio::time::sleep(Duration::from_secs(3600)).await;
            return Ok(());
        }
        let mut n = chunk.min(body.len() - sent);
        if let Some(limit) = route.stall_after {
            n = n.min(limit.saturating_sub(sent).max(1));
        }
        sock.write_all(&body[sent..sent + n]).await?;
        sent += n;
        if let Some(bps) = route.bytes_per_sec {
            let micros = (n as u64).saturating_mul(1_000_000) / bps.max(1);
            tokio::time::sleep(Duration::from_micros(micros)).await;
        }
    }
    sock.flush().await?;
    Ok(())
}

/// Parse `bytes=N-` / `bytes=N-M` into a half-open `[start, end)` range.
fn parse_range(h: &str, total: usize) -> Option<(usize, usize)> {
    let spec = h.strip_prefix("bytes=")?;
    let (a, b) = spec.split_once('-')?;
    let start: usize = a.trim().parse().ok()?;
    let end = if b.trim().is_empty() {
        total
    } else {
        (b.trim().parse::<usize>().ok()? + 1).min(total)
    };
    if start >= total || start >= end {
        return None;
    }
    Some((start, end))
}

#[cfg(test)]
mod tests {
    use super::parse_range;

    #[test]
    fn ranges() {
        assert_eq!(parse_range("bytes=0-", 10), Some((0, 10)));
        assert_eq!(parse_range("bytes=2-4", 10), Some((2, 5)));
        assert_eq!(parse_range("bytes=5-100", 10), Some((5, 10)));
        assert_eq!(parse_range("bytes=10-", 10), None);
    }
}
