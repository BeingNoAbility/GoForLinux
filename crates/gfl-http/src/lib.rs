//! # gfl-http
//!
//! Shared HTTP transport utilities used across `gfl-catalog`, `gfl-mirror`, `gfl-download`,
//! `gfl-engine`, and `gfl-cli`:
//!
//! - [`build_client`] & [`safe_redirect_policy`]: rustls HTTP client blocking HTTPS -> HTTP
//!   protocol downgrades and excessive redirect chains.
//! - [`is_captive_html`]: unified captive-portal / HTML soft-404 detector inspecting both
//!   `Content-Type` headers and leading response bytes.
//! - [`read_bounded_bytes`]: streaming response reader with hard byte ceilings and cancellation.
//! - [`join_url`] & [`is_sha256_hex`]: canonical URL joining and digest format validation.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures::StreamExt;
use thiserror::Error;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Error)]
pub enum HttpReadError {
    #[error("operation cancelled by user")]
    Cancelled,
    #[error("response too large ({found} bytes > {limit}-byte safety cap)")]
    TooLarge { found: u64, limit: usize },
    #[error("response intercepted by an HTML captive portal or soft 404")]
    CaptivePortalHtml,
    #[error("HTTP stream error: {0}")]
    Transport(String),
}

/// Redirect policy enforcing at most `max_hops` redirects while refusing any `https://` ->
/// non-HTTPS (`http://`, etc.) protocol downgrade.
pub fn safe_redirect_policy(max_hops: usize) -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(move |attempt| {
        let had_https = attempt
            .previous()
            .iter()
            .any(|u| u.scheme().eq_ignore_ascii_case("https"));
        if had_https && !attempt.url().scheme().eq_ignore_ascii_case("https") {
            let msg = format!(
                "refusing insecure redirect downgrade from HTTPS to `{}`",
                attempt.url().scheme()
            );
            return attempt.error(msg);
        }
        if attempt.previous().len() > max_hops {
            return attempt.error(format!("too many redirects (exceeded {max_hops} hops)"));
        }
        attempt.follow()
    })
}

/// Shared HTTP client (rustls, safe redirects followed, explicit UA, 5s connect & 30s read timeout).
pub fn build_client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(concat!(
            "GoForLinux/",
            env!("CARGO_PKG_VERSION"),
            " (+https://github.com/BeingNoAbility/GoForLinux)"
        ))
        .connect_timeout(Duration::from_secs(5))
        .read_timeout(Duration::from_secs(30))
        .redirect(safe_redirect_policy(5))
        .build()
        .expect("reqwest client")
}

/// Join a base mirror URL and a relative path with exactly one `/`.
pub fn join_url(base: &str, rel: &str) -> String {
    format!(
        "{}/{}",
        base.trim_end_matches('/'),
        rel.trim_start_matches('/')
    )
}

/// Returns `true` when `s` is a valid 64-character ASCII hex SHA-256 digest.
pub fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// Detect HTML soft-404s or hotel/campus captive-portal login pages from optional `Content-Type`
/// header and leading body bytes.
///
/// Handles UTF-8 BOM, leading ASCII whitespace, leading HTML comments (`<!-- ... -->`),
/// `<!doctype html`, `<html`, `<head`, and `<script` tags.
pub fn is_captive_html(content_type: Option<&str>, prefix: &[u8]) -> bool {
    if let Some(ct) = content_type {
        let mime = ct.split(';').next().unwrap_or("").trim();
        if mime.eq_ignore_ascii_case("text/html")
            || mime.eq_ignore_ascii_case("application/xhtml+xml")
        {
            return true;
        }
    }
    is_html_body_prefix(prefix)
}

/// Byte-only HTML prefix sniff (for cached files or contexts where `Content-Type` is absent).
pub fn is_html_body_prefix(prefix: &[u8]) -> bool {
    let mut s = prefix.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(prefix);
    loop {
        s = s.trim_ascii_start();
        if let Some(after_comment) = s.strip_prefix(b"<!--")
            && let Some(end_idx) = after_comment.windows(3).position(|w| w == b"-->")
        {
            s = &after_comment[end_idx + 3..];
            continue;
        }
        break;
    }

    if s.len() >= 14 && s[..14].eq_ignore_ascii_case(b"<!doctype html") {
        return true;
    }
    if s.len() >= 9 && s[..9].eq_ignore_ascii_case(b"<!doctype") {
        let after = s[9..].trim_ascii_start();
        if after.len() != s.len() - 9
            && after.len() >= 4
            && after[..4].eq_ignore_ascii_case(b"html")
        {
            return true;
        }
    }
    for tag in [
        b"<html".as_slice(),
        b"<head".as_slice(),
        b"<script".as_slice(),
    ] {
        if s.len() >= tag.len() && s[..tag.len()].eq_ignore_ascii_case(tag) {
            let next = s.get(tag.len()).copied();
            if next.is_none_or(|b| b.is_ascii_whitespace() || b == b'>' || b == b'/') {
                return true;
            }
        }
    }
    false
}

/// Extract the `Content-Type` header string from a `reqwest::Response`.
pub fn response_content_type(resp: &reqwest::Response) -> Option<&str> {
    resp.headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
}

/// Stream a `reqwest::Response` into memory with a hard `max_bytes` cap, optional captive-portal
/// HTML rejection, and cooperative cancellation via either [`AtomicBool`] or [`CancellationToken`].
pub async fn read_bounded_bytes(
    resp: reqwest::Response,
    max_bytes: usize,
    reject_html: bool,
    cancel_flag: Option<&AtomicBool>,
    cancel_token: Option<&CancellationToken>,
) -> Result<Vec<u8>, HttpReadError> {
    let is_cancelled = || {
        cancel_flag.is_some_and(|f| f.load(Ordering::Relaxed))
            || cancel_token.is_some_and(CancellationToken::is_cancelled)
    };
    if is_cancelled() {
        return Err(HttpReadError::Cancelled);
    }
    let content_type = response_content_type(&resp).map(str::to_string);
    if reject_html && is_captive_html(content_type.as_deref(), &[]) {
        return Err(HttpReadError::CaptivePortalHtml);
    }
    if let Some(cl) = resp.content_length()
        && cl > max_bytes as u64
    {
        return Err(HttpReadError::TooLarge {
            found: cl,
            limit: max_bytes,
        });
    }

    let mut out = Vec::new();
    let mut stream = resp.bytes_stream();
    loop {
        if is_cancelled() {
            return Err(HttpReadError::Cancelled);
        }
        let next_chunk = match (cancel_token, cancel_flag) {
            (Some(tok), Some(_)) => {
                tokio::select! {
                    biased;
                    _ = tok.cancelled() => return Err(HttpReadError::Cancelled),
                    c = stream.next() => c,
                    _ = tokio::time::sleep(Duration::from_millis(200)) => {
                        continue;
                    }
                }
            }
            (Some(tok), None) => {
                tokio::select! {
                    biased;
                    _ = tok.cancelled() => return Err(HttpReadError::Cancelled),
                    c = stream.next() => c,
                }
            }
            (None, Some(_)) => {
                tokio::select! {
                    c = stream.next() => c,
                    _ = tokio::time::sleep(Duration::from_millis(200)) => {
                        continue;
                    }
                }
            }
            (None, None) => stream.next().await,
        };
        let Some(chunk) = next_chunk else {
            break;
        };
        if is_cancelled() {
            return Err(HttpReadError::Cancelled);
        }
        let chunk = chunk.map_err(|e| HttpReadError::Transport(e.to_string()))?;
        let next_len = out.len().saturating_add(chunk.len());
        if next_len > max_bytes {
            return Err(HttpReadError::TooLarge {
                found: next_len as u64,
                limit: max_bytes,
            });
        }
        out.extend_from_slice(&chunk);
    }
    if reject_html && is_captive_html(content_type.as_deref(), &out[..out.len().min(512)]) {
        return Err(HttpReadError::CaptivePortalHtml);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gfl_testkit::{MockServer, Route};
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    const TEST_CA_DER_HEX: &str = "3082018030820125a003020102021402971136f5692490bd0d720225ca9cad2f85123f300a06082a8648ce3d04030230143112301006035504030c0947464c5465737443413020170d3236313231323233313335325a180f32313236313131383233313335325a30143112301006035504030c0947464c5465737443413059301306072a8648ce3d020106082a8648ce3d030107034200045eedcefc20744030c764f7214f7a03c547370b79636995c507557e59543f27e48ab82916ce83ef4b16f81f5a9ad24fcc278b5cc5fffba845e488323301a200c1a3533051301d0603551d0e041604147cdfadf77977b02d4d4c09786194453aa67b8c2b301f0603551d230418301680147cdfadf77977b02d4d4c09786194453aa67b8c2b300f0603551d130101ff040530030101ff300a06082a8648ce3d04030203490030460221009a9ae8fb9bd39588ac4a42d848774520ab592b95df30d39db11af87a6bc41565022100eddd2607b44d7b0ca05ff422bcdb12ab9c57c0aa914d7c191752d1519dd8e2ba";
    const TEST_LEAF_DER_HEX: &str = "308201bc30820162a0030201020214476e24d4b5d6f8b93dff4e62f4ac5074db785d9d300a06082a8648ce3d04030230143112301006035504030c0947464c5465737443413020170d3236313231323233313335325a180f32313236313131383233313335325a30143112301006035504030c096c6f63616c686f73743059301306072a8648ce3d020106082a8648ce3d03010703420004899d5be418dcb3e3c01b99b1e20c3924f8bf70d25761116350e4d5205c8b1ea27247b991ad2703669968ca428418bf261ae6ad3326abd6fef0f87a29b16158a0a3818f30818c300c0603551d130101ff04023000301a0603551d110413301187047f00000182096c6f63616c686f7374300b0603551d0f04040302078030130603551d25040c300a06082b06010505070301301d0603551d0e04160414bae610ee07e08a6f38c0c7291a8cbc08c4bc0b4c301f0603551d230418301680147cdfadf77977b02d4d4c09786194453aa67b8c2b300a06082a8648ce3d0403020348003045022100de0530f510c4229b330de9abba3ccad383b4cbba1852b661c966eba5ce201b0602204286963416d3831384cb95c2b2f54fa44db8dbe423a2ae2763acf3fbd836ccdf";
    const TEST_KEY_DER_HEX: &str = "308187020100301306072a8648ce3d020106082a8648ce3d030107046d306b02010104204b54b5ac8a5d60767b9fcc36bc50804b043efd3ab44a71e46e34b371f9ec9f9fa14403420004899d5be418dcb3e3c01b99b1e20c3924f8bf70d25761116350e4d5205c8b1ea27247b991ad2703669968ca428418bf261ae6ad3326abd6fef0f87a29b16158a0";

    #[test]
    fn captive_html_detects_content_type_comments_head_and_script() {
        assert!(is_captive_html(Some("text/html; charset=utf-8"), b"ok"));
        assert!(is_captive_html(Some("application/xhtml+xml"), b"ok"));
        assert!(is_captive_html(
            None,
            b"<!-- portal -->\n<html><body>Login</body>"
        ));
        assert!(is_captive_html(None, b"\xef\xbb\xbf  <HEAD><meta></head>"));
        assert!(is_captive_html(
            None,
            b"<script>location.href='/login'</script>"
        ));
        assert!(is_captive_html(None, b"<!DOCTYPE   HTML>"));
        assert!(!is_captive_html(
            Some("application/octet-stream"),
            b"!<arch>\n"
        ));
        assert!(!is_captive_html(
            Some("text/plain"),
            b"-----BEGIN PGP SIGNED MESSAGE-----"
        ));
    }

    #[tokio::test]
    async fn safe_redirect_policy_blocks_https_to_http_downgrade() {
        use rustls_pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
        use tokio_rustls::TlsAcceptor;

        let http_target = MockServer::start([("/insecure", Route::ok("HTTP_BODY"))]).await;
        let http_downgrade_url = http_target.url("/insecure");

        let ca_der = hex::decode(TEST_CA_DER_HEX).unwrap();
        let leaf_der = hex::decode(TEST_LEAF_DER_HEX).unwrap();
        let key_der = hex::decode(TEST_KEY_DER_HEX).unwrap();

        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let tls_cfg = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![CertificateDer::from(leaf_der)],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key_der)),
            )
            .unwrap();
        let acceptor = TlsAcceptor::from(Arc::new(tls_cfg));

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let https_addr = listener.local_addr().unwrap();
        let https_base = format!("https://{https_addr}");
        let downgrade_loc = http_downgrade_url.clone();

        let srv_task = tokio::spawn(async move {
            loop {
                let Ok((tcp, _)) = listener.accept().await else {
                    break;
                };
                let acceptor = acceptor.clone();
                let downgrade_to = downgrade_loc.clone();
                tokio::spawn(async move {
                    let Ok(mut tls) = acceptor.accept(tcp).await else {
                        return;
                    };
                    let mut buf = [0u8; 2048];
                    let Ok(n) = tls.read(&mut buf).await else {
                        return;
                    };
                    if n == 0 {
                        return;
                    }
                    let resp = format!(
                        "HTTP/1.1 302 Found\r\nLocation: {downgrade_to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                    let _ = tls.write_all(resp.as_bytes()).await;
                    let _ = tls.shutdown().await;
                });
            }
        });

        let root_cert = reqwest::Certificate::from_der(&ca_der).unwrap();
        let client = reqwest::Client::builder()
            .add_root_certificate(root_cert)
            .redirect(safe_redirect_policy(2))
            .build()
            .unwrap();

        let err = client
            .get(format!("{https_base}/downgrade"))
            .send()
            .await
            .expect_err("HTTPS -> HTTP downgrade must be rejected");
        assert!(err.is_redirect(), "{err:?}");
        assert_eq!(http_target.hits("/insecure"), 0);
        srv_task.abort();
    }

    #[tokio::test]
    async fn read_bounded_bytes_cancels_promptly_on_stalled_stream() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut req = [0u8; 1024];
                    let _ = sock.read(&mut req).await;
                    // Send HTTP headers claiming 1024 bytes, then stall indefinitely!
                    let _ = sock
                        .write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: 1024\r\n\r\nPART",
                        )
                        .await;
                    tokio::time::sleep(Duration::from_secs(60)).await;
                });
            }
        });

        let client = build_client();

        // 1. CancellationToken aborts a stalled stream immediately.
        let resp1 = client
            .get(format!("http://{addr}/stall"))
            .send()
            .await
            .unwrap();
        let tok = CancellationToken::new();
        let tok_fire = tok.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(80)).await;
            tok_fire.cancel();
        });
        let start = std::time::Instant::now();
        let err1 = read_bounded_bytes(resp1, 4096, false, None, Some(&tok))
            .await
            .unwrap_err();
        assert!(matches!(err1, HttpReadError::Cancelled), "{err1:?}");
        assert!(start.elapsed() < Duration::from_secs(2));

        // 2. AtomicBool aborts a stalled stream within <= 1s via 200ms select polling.
        let resp2 = client
            .get(format!("http://{addr}/stall"))
            .send()
            .await
            .unwrap();
        let flag = Arc::new(AtomicBool::new(false));
        let flag_fire = Arc::clone(&flag);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(80)).await;
            flag_fire.store(true, Ordering::SeqCst);
        });
        let start2 = std::time::Instant::now();
        let err2 = read_bounded_bytes(resp2, 4096, false, Some(&flag), None)
            .await
            .unwrap_err();
        assert!(matches!(err2, HttpReadError::Cancelled), "{err2:?}");
        assert!(start2.elapsed() < Duration::from_secs(2));

        srv.abort();
    }
}
