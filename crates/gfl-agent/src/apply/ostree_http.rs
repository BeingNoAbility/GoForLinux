use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use std::thread::JoinHandle;
use std::time::Duration;

const MAX_HTTP_LINE_BYTES: usize = 8 * 1024;
const MAX_HTTP_HEADERS: usize = 64;
const MAX_CONCURRENT_CONNS: usize = 16;

/// Decode RFC 3986 percent-encoded bytes (`%XX`) in a URL path segment (preserving literal `+`
/// characters, which OSTree base64url delta directory names use!).
fn percent_decode_path(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = (bytes[i + 1] as char).to_digit(16)?;
            let lo = (bytes[i + 2] as char).to_digit(16)?;
            out.push(((hi << 4) | lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Resolve a URL request path safely under `canonical_root`, rejecting traversal (`..`, null bytes,
/// absolute escapes, or symlinks escaping `canonical_root`).
fn resolve_ostree_http_path(canonical_root: &Path, raw_target: &str) -> Option<PathBuf> {
    let path_only = raw_target.split('?').next().unwrap_or(raw_target);
    let decoded = percent_decode_path(path_only)?;
    if decoded.contains('\0') {
        return None;
    }
    let rel = decoded.trim_start_matches('/');
    if rel.is_empty() {
        return None;
    }
    let mut candidate = canonical_root.to_path_buf();
    for seg in rel.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return None;
        }
        candidate.push(seg);
    }
    let canon = fs::canonicalize(&candidate).ok()?;
    if canon.starts_with(canonical_root) && canon.is_file() {
        Some(canon)
    } else {
        None
    }
}

enum BoundedLine {
    Eof,
    TooLong,
    Line(String),
}

fn read_bounded_line<R: BufRead>(reader: &mut R, max_bytes: usize) -> io::Result<BoundedLine> {
    let mut buf = Vec::with_capacity(256);
    loop {
        let avail = reader.fill_buf()?;
        if avail.is_empty() {
            if buf.is_empty() {
                return Ok(BoundedLine::Eof);
            }
            return Ok(BoundedLine::Line(
                String::from_utf8_lossy(&buf).into_owned(),
            ));
        }
        if let Some(pos) = avail.iter().position(|&b| b == b'\n') {
            let take = pos + 1;
            if buf.len() + take > max_bytes {
                reader.consume(take);
                return Ok(BoundedLine::TooLong);
            }
            buf.extend_from_slice(&avail[..take]);
            reader.consume(take);
            return Ok(BoundedLine::Line(
                String::from_utf8_lossy(&buf).into_owned(),
            ));
        }
        let n = avail.len();
        if buf.len() + n > max_bytes {
            reader.consume(n);
            return Ok(BoundedLine::TooLong);
        }
        buf.extend_from_slice(avail);
        reader.consume(n);
    }
}

struct ActiveConnGuard(Arc<AtomicUsize>);

impl Drop for ActiveConnGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

fn serve_ostree_http_conn(
    mut stream: std::net::TcpStream,
    canonical_root: &Path,
    stop: &AtomicBool,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    // Slow USB 2.0 / large delta unpacks can pause libostree's socket reads for >60s.
    let _ = stream.set_write_timeout(Some(Duration::from_secs(300)));
    let Ok(read_stream) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(read_stream);

    loop {
        if stop.load(Ordering::Acquire) {
            break;
        }
        let req_raw = match read_bounded_line(&mut reader, MAX_HTTP_LINE_BYTES) {
            Ok(BoundedLine::Eof) | Err(_) => break,
            Ok(BoundedLine::TooLong) => {
                let _ = stream.write_all(
                    b"HTTP/1.1 414 URI Too Long\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
                break;
            }
            Ok(BoundedLine::Line(s)) => s,
        };
        let req_line = req_raw.trim_end_matches(['\r', '\n']);
        if req_line.is_empty() {
            continue;
        }
        let mut parts = req_line.split_whitespace();
        let method = parts.next().unwrap_or("").to_string();
        let target = parts.next().unwrap_or("").to_string();
        let version = parts.next().unwrap_or("HTTP/1.1");
        let mut close_conn = version.eq_ignore_ascii_case("HTTP/1.0");

        // Drain request headers until blank line with strict line-length and header-count bounds.
        let mut header_count = 0usize;
        loop {
            match read_bounded_line(&mut reader, MAX_HTTP_LINE_BYTES) {
                Ok(BoundedLine::Eof) | Err(_) => return,
                Ok(BoundedLine::TooLong) => {
                    let _ = stream.write_all(
                        b"HTTP/1.1 431 Request Header Fields Too Large\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                    return;
                }
                Ok(BoundedLine::Line(h_raw)) => {
                    let h = h_raw.trim_end_matches(['\r', '\n']);
                    if h.is_empty() {
                        break;
                    }
                    header_count += 1;
                    if header_count > MAX_HTTP_HEADERS {
                        let _ = stream.write_all(
                            b"HTTP/1.1 431 Request Header Fields Too Large\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        );
                        return;
                    }
                    if let Some((k, v)) = h.split_once(':')
                        && k.trim().eq_ignore_ascii_case("connection")
                    {
                        if v.to_ascii_lowercase().contains("close") {
                            close_conn = true;
                        } else if v.to_ascii_lowercase().contains("keep-alive") {
                            close_conn = false;
                        }
                    }
                }
            }
        }

        let conn_hdr = if close_conn { "close" } else { "keep-alive" };
        if method != "GET" && method != "HEAD" {
            let resp = format!(
                "HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: {conn_hdr}\r\n\r\n"
            );
            if stream.write_all(resp.as_bytes()).is_err() || close_conn {
                break;
            }
            continue;
        }

        let Some(file_path) = resolve_ostree_http_path(canonical_root, &target) else {
            let resp = format!(
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: {conn_hdr}\r\n\r\n"
            );
            if stream.write_all(resp.as_bytes()).is_err() || close_conn {
                break;
            }
            continue;
        };

        let Ok(mut f) = fs::File::open(&file_path) else {
            let resp = format!(
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: {conn_hdr}\r\n\r\n"
            );
            if stream.write_all(resp.as_bytes()).is_err() || close_conn {
                break;
            }
            continue;
        };
        let Ok(meta) = f.metadata() else {
            let resp = format!(
                "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: {conn_hdr}\r\n\r\n"
            );
            if stream.write_all(resp.as_bytes()).is_err() || close_conn {
                break;
            }
            continue;
        };
        let len = meta.len();
        let hdr = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {len}\r\nConnection: {conn_hdr}\r\n\r\n"
        );
        if stream.write_all(hdr.as_bytes()).is_err() {
            break;
        }
        if method == "GET" {
            let mut limited = (&mut f).take(len);
            match std::io::copy(&mut limited, &mut stream) {
                Ok(copied) if copied == len => {}
                _ => break,
            }
        }
        if stream.flush().is_err() || close_conn {
            break;
        }
    }
}

/// Ephemeral in-process read-only loopback HTTP/1.1 server for `GFLCACHE/.ostree/repo`.
///
/// Why HTTP loopback instead of `file://`:
/// Upstream `libostree` ONLY consumes `indexed-deltas` (`delta-indexes/` + `deltas/`) over HTTP(S)
/// remotes; over `file://` URLs, `ostree_repo_pull_with_options()` bypasses static deltas entirely
/// and demands unpacked `objects/xx/yyyy.dirtree` files (plus a `tmp/` directory). Serving our
/// prefetched Flathub static-delta mirror on `127.0.0.1:<ephemeral>` makes `flatpak install` pull
/// verified static deltas with full Flathub GPG verification and ZERO external internet access!
pub(super) struct LoopbackOstreeHttpServer {
    pub(super) addr: std::net::SocketAddr,
    stop: Arc<AtomicBool>,
    workers: Arc<Mutex<Vec<JoinHandle<()>>>>,
    handle: Option<JoinHandle<()>>,
}

impl LoopbackOstreeHttpServer {
    pub(super) fn start(repo_dir: &Path) -> io::Result<Self> {
        let canonical_root = Arc::new(fs::canonicalize(repo_dir)?);
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let workers: Arc<Mutex<Vec<JoinHandle<()>>>> = Arc::new(Mutex::new(Vec::new()));
        let active_conns = Arc::new(AtomicUsize::new(0));

        let stop_bg = Arc::clone(&stop);
        let workers_bg = Arc::clone(&workers);
        let handle = std::thread::spawn(move || {
            for conn in listener.incoming() {
                if stop_bg.load(Ordering::Acquire) {
                    break;
                }
                let Ok(mut stream) = conn else {
                    continue;
                };
                // Prune finished worker handles so long sessions do not accumulate threads.
                if let Ok(mut guard) = workers_bg.lock() {
                    let mut i = 0;
                    while i < guard.len() {
                        if guard[i].is_finished() {
                            let h = guard.swap_remove(i);
                            let _ = h.join();
                        } else {
                            i += 1;
                        }
                    }
                }
                let prev = active_conns.fetch_add(1, Ordering::AcqRel);
                if prev >= MAX_CONCURRENT_CONNS {
                    active_conns.fetch_sub(1, Ordering::AcqRel);
                    let _ = stream.write_all(
                        b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                    continue;
                }
                let root = Arc::clone(&canonical_root);
                let stop_conn = Arc::clone(&stop_bg);
                let conn_guard = ActiveConnGuard(Arc::clone(&active_conns));
                let jh = std::thread::spawn(move || {
                    let _guard = conn_guard;
                    serve_ostree_http_conn(stream, &root, &stop_conn);
                });
                if let Ok(mut guard) = workers_bg.lock() {
                    guard.push(jh);
                }
            }
        });
        Ok(Self {
            addr,
            stop,
            workers,
            handle: Some(handle),
        })
    }

    pub(super) fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }
}

impl Drop for LoopbackOstreeHttpServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = std::net::TcpStream::connect(self.addr);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        // Drain and join all in-flight worker threads so no open file descriptors keep
        // `GFLCACHE` busy (`EBUSY`) when the caller immediately unmounts it.
        if let Ok(mut guard) = self.workers.lock() {
            for h in guard.drain(..) {
                let _ = h.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_http_rejects_oversized_request_line_and_joins_cleanly() {
        let dir = std::env::temp_dir().join(format!("gfl-ostree-http-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("summary"), b"hello-ostree").unwrap();

        let srv = LoopbackOstreeHttpServer::start(&dir).unwrap();

        // 1. Valid GET works and honors exact Content-Length.
        let mut s = std::net::TcpStream::connect(srv.addr).unwrap();
        s.write_all(b"GET /summary HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
            .unwrap();
        let mut resp = String::new();
        s.read_to_string(&mut resp).unwrap();
        assert!(resp.starts_with("HTTP/1.1 200 OK\r\n"), "resp={resp}");
        assert!(resp.ends_with("hello-ostree"), "resp={resp}");

        // 2. Oversized request line returns 414 without unbounded allocation.
        let mut s2 = std::net::TcpStream::connect(srv.addr).unwrap();
        let huge = format!(
            "GET /{} HTTP/1.1\r\n\r\n",
            "a".repeat(MAX_HTTP_LINE_BYTES + 256)
        );
        s2.write_all(huge.as_bytes()).unwrap();
        let mut resp2 = String::new();
        s2.read_to_string(&mut resp2).unwrap();
        assert!(resp2.starts_with("HTTP/1.1 414 "), "resp2={resp2}");

        // 3. Too many headers returns 431.
        let mut s3 = std::net::TcpStream::connect(srv.addr).unwrap();
        let mut req3 = String::from("GET /summary HTTP/1.1\r\n");
        for i in 0..=MAX_HTTP_HEADERS {
            req3.push_str(&format!("X-H-{i}: v\r\n"));
        }
        req3.push_str("\r\n");
        s3.write_all(req3.as_bytes()).unwrap();
        let mut resp3 = String::new();
        s3.read_to_string(&mut resp3).unwrap();
        assert!(resp3.starts_with("HTTP/1.1 431 "), "resp3={resp3}");

        drop(srv);
        let _ = fs::remove_dir_all(&dir);
    }
}
