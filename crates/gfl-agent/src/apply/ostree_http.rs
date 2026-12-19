use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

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

fn serve_ostree_http_conn(mut stream: std::net::TcpStream, canonical_root: &Path) {
    use std::io::{BufRead, BufReader, Write};
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(60)));
    let Ok(read_stream) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(read_stream);
    let mut line = String::new();

    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let req_line = line.trim_end_matches(['\r', '\n']);
        if req_line.is_empty() {
            continue;
        }
        let mut parts = req_line.split_whitespace();
        let method = parts.next().unwrap_or("").to_string();
        let target = parts.next().unwrap_or("").to_string();
        let version = parts.next().unwrap_or("HTTP/1.1");
        let mut close_conn = version.eq_ignore_ascii_case("HTTP/1.0");

        // Drain request headers until blank line.
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => return,
                Ok(_) => {
                    let h = line.trim_end_matches(['\r', '\n']);
                    if h.is_empty() {
                        break;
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
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        let hdr = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {len}\r\nConnection: {conn_hdr}\r\n\r\n"
        );
        if stream.write_all(hdr.as_bytes()).is_err() {
            break;
        }
        if method == "GET" && std::io::copy(&mut f, &mut stream).is_err() {
            break;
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
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl LoopbackOstreeHttpServer {
    pub(super) fn start(repo_dir: &Path) -> io::Result<Self> {
        let canonical_root = std::sync::Arc::new(fs::canonicalize(repo_dir)?);
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_bg = std::sync::Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            for conn in listener.incoming() {
                if stop_bg.load(std::sync::atomic::Ordering::SeqCst) {
                    break;
                }
                if let Ok(stream) = conn {
                    let root = std::sync::Arc::clone(&canonical_root);
                    std::thread::spawn(move || serve_ostree_http_conn(stream, &root));
                }
            }
        });
        Ok(Self {
            addr,
            stop,
            handle: Some(handle),
        })
    }

    pub(super) fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }
}

impl Drop for LoopbackOstreeHttpServer {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = std::net::TcpStream::connect(self.addr);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}
