//! Rolling, secret-redacting file logger and diagnostic log tail reader.
//!
//! Ensures every desktop build (including release builds on Windows where stdout/stderr are
//! hidden under `windows_subsystem = "windows"`) records operational logs to a bounded
//! 3-file rolling set (`goforlinux.log`, `.1`, `.2`, max 2 MiB each) while strictly
//! scrubbing passwords, Wi-Fi PSKs, proxy credentials, `sha512crypt` hashes, and bearer tokens.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

pub const MAX_LOG_FILE_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_LOG_BACKUPS: usize = 2;
pub const LOG_FILENAME: &str = "goforlinux.log";

static ACTIVE_LOG_PATH: OnceLock<PathBuf> = OnceLock::new();

/// Platform-standard directory for GoForLinux operational logs:
/// - Windows: `%LOCALAPPDATA%\GoForLinux\logs`
/// - macOS: `~/Library/Logs/GoForLinux`
/// - Linux/other: `$XDG_DATA_HOME/goforlinux/logs` or `~/.local/share/goforlinux/logs`
pub fn default_log_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(base) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
            return PathBuf::from(base).join("GoForLinux").join("logs");
        }
        if let Some(home) = std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()) {
            return PathBuf::from(home)
                .join("AppData")
                .join("Local")
                .join("GoForLinux")
                .join("logs");
        }
        std::env::temp_dir().join("GoForLinux").join("logs")
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(home)
                .join("Library")
                .join("Logs")
                .join("GoForLinux");
        }
        let uid = unsafe { libc::geteuid() };
        std::env::temp_dir()
            .join(format!("goforlinux-{uid}"))
            .join("logs")
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(xdg).join("goforlinux").join("logs");
        }
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("goforlinux")
                .join("logs");
        }
        let uid = unsafe { libc::geteuid() };
        std::env::temp_dir()
            .join(format!("goforlinux-{uid}"))
            .join("logs")
    }
}

pub fn active_log_path() -> PathBuf {
    ACTIVE_LOG_PATH
        .get()
        .cloned()
        .unwrap_or_else(|| default_log_dir().join(LOG_FILENAME))
}

/// Scrub sensitive credentials from arbitrary log or diagnostic text before writing to disk.
///
/// Redacts:
/// 1. Authenticated URL credentials (`http://user:pass@host`, `https://`, `socks5://`, `socks5h://`)
/// 2. Unix crypt password hashes (`$6$...`, `$5$...`, `$y$...`, `$2a$...`, `$2b$...`)
/// 3. `Bearer <token>` headers/values
/// 4. Key-value & JSON secret fields (`password`, `passwd`, `password_hash`, `psk`, `wifi_psk`,
///    `wifi_password`, `passphrase`, `secret`, `token`, `auth_token`, `access_token`, `api_key`,
///    `keyMaterial`, `proxy_password`, `private_key`)
pub fn redact_secrets(input: &str) -> String {
    let step1 = redact_url_credentials(input);
    let step2 = redact_crypt_hashes(&step1);
    let step3 = redact_bearer_tokens(&step2);
    let step4 = redact_xml_secret_tags(&step3);
    redact_kv_secrets(&step4)
}

fn redact_xml_secret_tags(s: &str) -> String {
    let mut current = s.to_string();
    for tag in ["keyMaterial", "password", "passphrase", "sharedKey"] {
        let open_lc = format!("<{}>", tag.to_ascii_lowercase());
        let close_lc = format!("</{}>", tag.to_ascii_lowercase());
        let mut out = String::with_capacity(current.len());
        let lower = current.to_ascii_lowercase();
        let mut cursor = 0usize;
        while let Some(rel) = lower[cursor..].find(&open_lc) {
            let open_start = cursor + rel;
            let val_start = open_start + open_lc.len();
            out.push_str(&current[cursor..val_start]);
            if let Some(end_rel) = lower[val_start..].find(&close_lc) {
                let close_start = val_start + end_rel;
                out.push_str("[REDACTED]");
                out.push_str(&current[close_start..close_start + close_lc.len()]);
                cursor = close_start + close_lc.len();
            } else {
                out.push_str("[REDACTED]");
                cursor = current.len();
                break;
            }
        }
        out.push_str(&current[cursor..]);
        current = out;
    }
    current
}

fn redact_url_credentials(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(pos) = rest.find("://") {
        let scheme_end = pos + 3;
        out.push_str(&rest[..scheme_end]);
        let after = &rest[scheme_end..];
        // Scan up to the end of the URL token (whitespace, quotes, angle brackets, or query/fragment)
        // so passwords containing `/`, `]`, or `)` are still caught before the `@host` delimiter.
        let tok_end = after
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '?' | '#'))
            .unwrap_or(after.len());
        let candidate = &after[..tok_end];
        if let Some(at) = candidate.rfind('@') {
            out.push_str("***:***@");
            out.push_str(&candidate[at + 1..]);
            rest = &after[tok_end..];
        } else {
            let auth_end = after
                .find(|c: char| {
                    c.is_whitespace()
                        || matches!(c, '/' | '?' | '#' | '"' | '\'' | ',' | ')' | ']' | '}')
                })
                .unwrap_or(after.len());
            out.push_str(&after[..auth_end]);
            rest = &after[auth_end..];
        }
    }
    out.push_str(rest);
    out
}

fn redact_crypt_hashes(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'$' {
            let rem = &s[i..];
            let matched_prefix = ["$6$", "$5$", "$y$", "$2a$", "$2b$", "$2y$", "$1$"]
                .iter()
                .find(|&&p| rem.starts_with(p));
            if let Some(prefix) = matched_prefix {
                let after = &rem[prefix.len()..];
                let token_len = after
                    .find(|c: char| {
                        c.is_whitespace()
                            || matches!(c, '"' | '\'' | ',' | ';' | ')' | ']' | '}' | '<' | '>')
                    })
                    .unwrap_or(after.len());
                let token = &after[..token_len];
                // Genuine crypt hash contains another `$` separating salt and hash (or long payload).
                if token.len() >= 12 && token.contains('$') {
                    out.push_str("[REDACTED_HASH]");
                    i += prefix.len() + token_len;
                    continue;
                }
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn redact_bearer_tokens(s: &str) -> String {
    let lower = s.to_ascii_lowercase();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while let Some(rel) = lower[i..].find("bearer ") {
        let pos = i + rel;
        // Require word boundary before "bearer"
        let boundary_ok = pos == 0
            || !s.as_bytes()[pos - 1].is_ascii_alphanumeric() && s.as_bytes()[pos - 1] != b'_';
        out.push_str(&s[i..pos]);
        if !boundary_ok {
            out.push_str(&s[pos..pos + 7]);
            i = pos + 7;
            continue;
        }
        out.push_str(&s[pos..pos + 7]);
        let after = &s[pos + 7..];
        let tok_len = after
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';' | ')' | '}'))
            .unwrap_or(after.len());
        if tok_len > 0 {
            out.push_str("[REDACTED]");
        }
        i = pos + 7 + tok_len;
    }
    out.push_str(&s[i..]);
    out
}

const SECRET_FIELD_NAMES: &[&str] = &[
    "secrets_passphrase",
    "login_passphrase",
    "password_sha512",
    "password_hash",
    "wifi_password",
    "wifipassword",
    "proxy_password",
    "proxypassword",
    "refresh_token",
    "access_token",
    "accesstoken",
    "private_key",
    "privatekey",
    "keymaterial",
    "auth_token",
    "authtoken",
    "passphrase",
    "wifi_psk",
    "wifipsk",
    "password",
    "api_key",
    "apikey",
    "passwd",
    "secret",
    "token",
    "psk",
];

fn redact_kv_secrets(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if let Some((key_end, is_quoted_key)) = match_secret_key_at(s, i) {
            let mut j = key_end;
            if is_quoted_key && j < bytes.len() && bytes[j] == b'"' {
                j += 1;
            }
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && (bytes[j] == b':' || bytes[j] == b'=') {
                let sep = bytes[j];
                j += 1;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < bytes.len() {
                    // Handle Rust Debug `Some("multi word secret")` / `Some('...')` wrappers so
                    // multi-word values inside `Some(...)` are completely scrubbed.
                    if s[j..].starts_with("Some(\"") || s[j..].starts_with("Some('") {
                        j += 5;
                    }
                    if bytes[j] == b'"' || bytes[j] == b'\'' {
                        let quote = bytes[j];
                        let mut k = j + 1;
                        while k < bytes.len() {
                            if bytes[k] == b'\\' && k + 1 < bytes.len() {
                                k += 2;
                                continue;
                            }
                            if bytes[k] == quote {
                                break;
                            }
                            k += 1;
                        }
                        if k < bytes.len() && bytes[k] == quote {
                            out.push_str(&s[i..=j]);
                            out.push_str("[REDACTED]");
                            out.push(quote as char);
                            i = k + 1;
                            continue;
                        } else {
                            // Unclosed quote before end of buffer: still scrub defensively!
                            out.push_str(&s[i..=j]);
                            out.push_str("[REDACTED]");
                            i = bytes.len();
                            continue;
                        }
                    } else if sep == b'=' || sep == b':' {
                        // Unquoted value: preserve literal `null`, `true`, `false`, or empty `{`/`[`
                        let val_start = j;
                        let val_end = s[val_start..]
                            .find(|c: char| {
                                c.is_whitespace() || matches!(c, ',' | ';' | '}' | ']' | ')')
                            })
                            .map(|off| val_start + off)
                            .unwrap_or(bytes.len());
                        let val = &s[val_start..val_end];
                        let is_non_secret_literal = val.is_empty()
                            || matches!(val, "null" | "true" | "false" | "None" | "Some")
                            || val.starts_with('{')
                            || val.starts_with('[');
                        if !is_non_secret_literal {
                            out.push_str(&s[i..val_start]);
                            out.push_str("[REDACTED]");
                            i = val_end;
                            continue;
                        }
                    }
                }
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn match_secret_key_at(s: &str, pos: usize) -> Option<(usize, bool)> {
    let bytes = s.as_bytes();
    let (key_start, quoted) = if bytes[pos] == b'"' {
        (pos + 1, true)
    } else {
        if pos > 0 && (bytes[pos - 1].is_ascii_alphanumeric() || bytes[pos - 1] == b'_') {
            return None;
        }
        (pos, false)
    };
    let mut key_end = key_start;
    while key_end < bytes.len()
        && (bytes[key_end].is_ascii_alphanumeric() || bytes[key_end] == b'_')
    {
        key_end += 1;
    }
    if key_end == key_start {
        return None;
    }
    if quoted && (key_end >= bytes.len() || bytes[key_end] != b'"') {
        return None;
    }
    let token = &bytes[key_start..key_end];
    for &name in SECRET_FIELD_NAMES {
        let name_bytes = name.as_bytes();
        let exact = token.len() == name_bytes.len() && token.eq_ignore_ascii_case(name_bytes);
        let suffix = token.len() > name_bytes.len()
            && token[token.len() - name_bytes.len() - 1] == b'_'
            && token[token.len() - name_bytes.len()..].eq_ignore_ascii_case(name_bytes);
        if exact || suffix {
            return Some((key_end, quoted));
        }
    }
    None
}

/// Recursively redact secrets inside a `serde_json::Value` tree without ever invalidating JSON.
pub fn redact_json_value(val: &mut serde_json::Value) {
    match val {
        serde_json::Value::String(s) => {
            *s = redact_secrets(s);
        }
        serde_json::Value::Array(items) => {
            for item in items {
                redact_json_value(item);
            }
        }
        serde_json::Value::Object(map) => {
            for (k, v) in map.iter_mut() {
                let key_l = k.to_ascii_lowercase();
                let is_secret_key = SECRET_FIELD_NAMES
                    .iter()
                    .any(|&sn| key_l == sn || key_l.ends_with(&format!("_{sn}")));
                if is_secret_key {
                    match v {
                        serde_json::Value::String(s) if !s.is_empty() => {
                            *s = "[REDACTED]".to_string();
                        }
                        _ => redact_json_value(v),
                    }
                } else {
                    redact_json_value(v);
                }
            }
        }
        _ => {}
    }
}

struct RollingState {
    path: PathBuf,
    max_bytes: u64,
    max_backups: usize,
    file: Option<File>,
    written: u64,
}

const MAX_PENDING_LINE_BYTES: usize = 64 * 1024;

impl RollingState {
    fn open_private_log_file(path: &Path, append: bool) -> io::Result<File> {
        let mut opts = OpenOptions::new();
        opts.create(true).write(true);
        if append {
            opts.append(true);
        } else {
            opts.truncate(true);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let file = opts.open(path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
        }
        Ok(file)
    }

    fn open(path: PathBuf, max_bytes: u64, max_backups: usize) -> io::Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
            }
        }
        let file = Self::open_private_log_file(&path, true)?;
        let written = file.metadata().map(|m| m.len()).unwrap_or(0);
        Ok(Self {
            path,
            max_bytes: max_bytes.max(1024),
            max_backups,
            file: Some(file),
            written,
        })
    }

    fn rotate_if_needed(&mut self, incoming: u64) -> io::Result<()> {
        if self.written + incoming <= self.max_bytes {
            return Ok(());
        }
        // Close active handle before renaming (mandatory on Windows!).
        self.file.take();
        if self.max_backups > 0 {
            let oldest = rotated_path(&self.path, self.max_backups);
            let _ = fs::remove_file(&oldest);
            for idx in (1..self.max_backups).rev() {
                let src = rotated_path(&self.path, idx);
                let dst = rotated_path(&self.path, idx + 1);
                if src.exists() {
                    let _ = fs::rename(&src, &dst);
                }
            }
            if self.path.exists() {
                let _ = fs::rename(&self.path, rotated_path(&self.path, 1));
            }
        } else {
            let _ = fs::remove_file(&self.path);
        }
        let fresh = Self::open_private_log_file(&self.path, false)?;
        self.file = Some(fresh);
        self.written = 0;
        Ok(())
    }

    fn flush_line_bytes(&mut self, raw: &[u8]) -> io::Result<()> {
        if raw.is_empty() {
            return Ok(());
        }
        let text = String::from_utf8_lossy(raw);
        let clean = redact_secrets(&text);
        let bytes = clean.as_bytes();
        self.rotate_if_needed(bytes.len() as u64)?;
        if let Some(f) = self.file.as_mut() {
            f.write_all(bytes)?;
            self.written += bytes.len() as u64;
        }
        Ok(())
    }

    fn flush_file(&mut self) -> io::Result<()> {
        if let Some(f) = self.file.as_mut() {
            f.flush()?;
        }
        Ok(())
    }
}

fn rotated_path(base: &Path, idx: usize) -> PathBuf {
    let mut os = base.as_os_str().to_os_string();
    os.push(format!(".{idx}"));
    PathBuf::from(os)
}

#[derive(Clone)]
pub struct RedactingRollingWriter {
    inner: Arc<Mutex<RollingState>>,
}

impl RedactingRollingWriter {
    pub fn open(path: PathBuf, max_bytes: u64, max_backups: usize) -> io::Result<Self> {
        Ok(Self {
            inner: Arc::new(Mutex::new(RollingState::open(
                path,
                max_bytes,
                max_backups,
            )?)),
        })
    }
}

/// Per-event buffered guard so multi-chunk `tracing_subscriber` writes from concurrent threads
/// never interleave mid-line or split `key=secret` pairs before redaction.
pub struct RollingGuard {
    inner: Arc<Mutex<RollingState>>,
    pending_line: Vec<u8>,
}

impl RollingGuard {
    fn flush_complete_lines(&mut self) -> io::Result<()> {
        while let Some(nl) = self.pending_line.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.pending_line.drain(..=nl).collect();
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.flush_line_bytes(&line)?;
        }
        if self.pending_line.len() >= MAX_PENDING_LINE_BYTES {
            let chunk = std::mem::take(&mut self.pending_line);
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.flush_line_bytes(&chunk)?;
        }
        Ok(())
    }
}

impl Write for RollingGuard {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.pending_line.extend_from_slice(buf);
        self.flush_complete_lines()?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if !self.pending_line.is_empty() {
            let rem = std::mem::take(&mut self.pending_line);
            guard.flush_line_bytes(&rem)?;
        }
        guard.flush_file()
    }
}

impl Drop for RollingGuard {
    fn drop(&mut self) {
        if !self.pending_line.is_empty() {
            let rem = std::mem::take(&mut self.pending_line);
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let _ = guard.flush_line_bytes(&rem);
            let _ = guard.flush_file();
        }
    }
}

impl<'a> MakeWriter<'a> for RedactingRollingWriter {
    type Writer = RollingGuard;

    fn make_writer(&'a self) -> Self::Writer {
        RollingGuard {
            inner: Arc::clone(&self.inner),
            pending_line: Vec::with_capacity(256),
        }
    }
}

#[derive(Clone, Copy)]
struct RedactingStderrMakeWriter;

struct RedactingStderrGuard {
    buf: Vec<u8>,
}

impl RedactingStderrGuard {
    fn flush_buf(&mut self) -> io::Result<()> {
        if self.buf.is_empty() {
            return Ok(());
        }
        let raw = std::mem::take(&mut self.buf);
        let clean = redact_secrets(&String::from_utf8_lossy(&raw));
        let mut stderr = io::stderr().lock();
        stderr.write_all(clean.as_bytes())?;
        stderr.flush()
    }
}

impl Write for RedactingStderrGuard {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.buf.extend_from_slice(buf);
        if self.buf.contains(&b'\n') || self.buf.len() >= MAX_PENDING_LINE_BYTES {
            self.flush_buf()?;
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.flush_buf()
    }
}

impl Drop for RedactingStderrGuard {
    fn drop(&mut self) {
        let _ = self.flush_buf();
    }
}

impl<'a> MakeWriter<'a> for RedactingStderrMakeWriter {
    type Writer = RedactingStderrGuard;

    fn make_writer(&'a self) -> Self::Writer {
        RedactingStderrGuard {
            buf: Vec::with_capacity(256),
        }
    }
}

/// Initialize dual tracing subscriber (redacted stderr + secret-redacting rolling file log).
pub fn init_logging() {
    let log_path = default_log_dir().join(LOG_FILENAME);
    let _ = ACTIVE_LOG_PATH.set(log_path.clone());

    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,reqwest=warn,hyper=warn"));

    match RedactingRollingWriter::open(log_path.clone(), MAX_LOG_FILE_BYTES, MAX_LOG_BACKUPS) {
        Ok(file_writer) => {
            let file_layer = tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_target(false)
                .with_writer(file_writer);
            let stderr_layer = tracing_subscriber::fmt::layer()
                .with_target(false)
                .with_writer(RedactingStderrMakeWriter);
            let _ = tracing_subscriber::registry()
                .with(filter)
                .with(file_layer)
                .with(stderr_layer)
                .try_init();
        }
        Err(_) => {
            let _ = tracing_subscriber::fmt()
                .with_env_filter(filter)
                .with_target(false)
                .with_writer(RedactingStderrMakeWriter)
                .try_init();
        }
    }
}

/// Read up to the last `max_bytes` of the active log file (and `.1` if active file is short),
/// returning `(log_path_display, redacted_tail)`.
pub fn read_redacted_log_tail(max_bytes: usize) -> (String, String) {
    let path = active_log_path();
    let tail = read_redacted_log_tail_from(&path, max_bytes);
    (path.to_string_lossy().into_owned(), tail)
}

pub fn read_redacted_log_tail_from(path: &Path, max_bytes: usize) -> String {
    let read_tail = |p: &Path, limit: usize| -> String {
        let Ok(mut f) = File::open(p) else {
            return String::new();
        };
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        let take = (limit as u64).min(len);
        if len > take {
            let _ = f.seek(SeekFrom::Start(len - take));
        }
        let mut buf = Vec::with_capacity(take as usize);
        if f.read_to_end(&mut buf).is_err() {
            return String::new();
        }
        let mut s = String::from_utf8_lossy(&buf).into_owned();
        if len > take
            && let Some(nl) = s.find('\n')
        {
            s = s[nl + 1..].to_string();
        }
        s
    };

    let current = read_tail(path, max_bytes);
    let combined = if current.len() < max_bytes / 2 {
        let prev = read_tail(&rotated_path(path, 1), max_bytes - current.len());
        if prev.is_empty() {
            current
        } else {
            format!("{prev}\n{current}")
        }
    } else {
        current
    };
    redact_secrets(&combined)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_secrets_scrubs_passwords_psk_proxy_creds_hashes_and_tokens() {
        let sample = concat!(
            "proxy=http://alice:Sup3rSecret!@127.0.0.1:7890 ",
            "socks=socks5h://bob:p@ss@10.0.0.2:1080 ",
            "\"password\": \"hunter2\", \"wifi_psk\": \"MyWifiPass99\", ",
            "password_hash=$6$rounds=656000$saltsalt$abcdefghijklmnop1234567890 ",
            "Authorization: Bearer ghp_1234567890abcdef ",
            "\"password_configured\": true"
        );
        let out = redact_secrets(sample);
        for leaked in [
            "Sup3rSecret!",
            "alice:",
            "bob:p@ss",
            "hunter2",
            "MyWifiPass99",
            "abcdefghijklmnop1234567890",
            "ghp_1234567890abcdef",
        ] {
            assert!(
                !out.contains(leaked),
                "secret `{leaked}` leaked into redacted output: {out}"
            );
        }
        assert!(out.contains("http://***:***@127.0.0.1:7890"));
        assert!(out.contains("socks5h://***:***@10.0.0.2:1080"));
        assert!(out.contains("Bearer [REDACTED]"));
        assert!(out.contains("[REDACTED_HASH]"));
        assert!(out.contains("\"password_configured\": true"));
    }

    #[test]
    fn rolling_writer_rotates_and_redacts_at_max_bytes() {
        let td = tempfile::tempdir().unwrap();
        let log_path = td.path().join("goforlinux.log");
        let writer = RedactingRollingWriter::open(log_path.clone(), 1024, 2).unwrap();

        for idx in 0..40 {
            let mut w = writer.make_writer();
            writeln!(
                w,
                "line={idx:02} password=\"SecretPass{idx}\" proxy=https://u:pw{idx}@proxy.local:8080 padding=0123456789abcdef0123456789abcdef"
            )
            .unwrap();
            w.flush().unwrap();
        }

        assert!(log_path.is_file(), "active log file must exist");
        assert!(
            rotated_path(&log_path, 1).is_file(),
            "first rotated backup (.1) must exist"
        );
        assert!(
            rotated_path(&log_path, 2).is_file(),
            "second rotated backup (.2) must exist"
        );
        assert!(
            !rotated_path(&log_path, 3).exists(),
            "backups beyond MAX_LOG_BACKUPS must not accumulate"
        );

        for p in [
            log_path.clone(),
            rotated_path(&log_path, 1),
            rotated_path(&log_path, 2),
        ] {
            let body = fs::read_to_string(&p).unwrap();
            assert!(!body.contains("SecretPass"), "password leaked in {p:?}");
            assert!(!body.contains("u:pw"), "proxy creds leaked in {p:?}");
            assert!(body.contains("[REDACTED]"));
            assert!(body.contains("https://***:***@proxy.local:8080"));
        }

        let tail = read_redacted_log_tail_from(&log_path, 2048);
        assert!(tail.contains("line=39"));
        assert!(!tail.contains("SecretPass"));
    }

    #[test]
    fn redact_secrets_handles_multibyte_cjk_emoji_and_camelcase_without_panicking() {
        let samples = [
            r#"无法打开 C:\测试用户\下载\ubuntu.iso"#,
            "制作已安全取消，未写入目标设备",
            "日本語エラー: 権限が拒否されました",
            "한국어 오류: 디스크 공간 부족 🚀",
            r#"路径="C:\测试用户\下载\" password="中文密码Secret99" wifiPassword="WiFiKey88" proxy=http://用户:秘密@127.0.0.1:7890"#,
        ];
        for s in samples {
            let out = redact_secrets(s);
            assert!(!out.contains("中文密码Secret99"), "leaked in: {out}");
            assert!(!out.contains("WiFiKey88"), "leaked in: {out}");
            assert!(!out.contains("用户:秘密"), "leaked in: {out}");
        }

        let mut json_val = serde_json::json!({
            "last_build_error": r#"无法读取 C:\测试用户\下载\bazzite.raw.zst.part00"#,
            "password_sha512": "raw-placeholder-secret",
            "wifiPassword": "CamelCaseWifiSecret",
            "proxyPassword": "CamelCaseProxySecret",
            "password_configured": true,
        });
        redact_json_value(&mut json_val);
        let serialized = serde_json::to_string(&json_val).unwrap();
        assert!(serialized.contains("测试用户"));
        assert_eq!(json_val["password_sha512"], "[REDACTED]");
        assert_eq!(json_val["wifiPassword"], "[REDACTED]");
        assert_eq!(json_val["proxyPassword"], "[REDACTED]");
        assert_eq!(json_val["password_configured"], true);
    }

    #[test]
    fn rolling_writer_isolates_concurrent_multi_chunk_events_without_secret_splits() {
        let td = tempfile::tempdir().unwrap();
        let log_path = td.path().join("concurrent.log");
        let writer = RedactingRollingWriter::open(log_path.clone(), 64 * 1024, 1).unwrap();

        let mut handles = Vec::new();
        for tid in 0..8 {
            let w_factory = writer.clone();
            handles.push(std::thread::spawn(move || {
                for iter in 0..25 {
                    let mut g = w_factory.make_writer();
                    // Split key and secret across separate `write_all` calls as tracing_subscriber does.
                    g.write_all(format!("INFO tid={tid} iter={iter} password=").as_bytes())
                        .unwrap();
                    std::thread::yield_now();
                    g.write_all(format!("\"SplitSecret_{tid}_{iter}\"\n").as_bytes())
                        .unwrap();
                }
            }));
        }
        for h in handles {
            h.join().unwrap();
        }

        let body = fs::read_to_string(&log_path).unwrap();
        assert!(
            !body.contains("SplitSecret_"),
            "split secret leaked across concurrent writes: {body}"
        );
        assert_eq!(body.lines().count(), 8 * 25);
    }

    #[test]
    fn redacts_multiword_some_xml_keymaterial_and_slash_url_credentials() {
        let sample = concat!(
            "WifiConfig { psk: Some(\"my multi word wifi secret\"), ssid: \"Home\" } ",
            "<sharedKey><keyMaterial>XmlSecretPass 2026!</keyMaterial></sharedKey> ",
            "proxy=http://alice:p/a]s)s@proxy.corp.example:8080/api"
        );
        let out = redact_secrets(sample);
        assert!(
            !out.contains("multi word"),
            "leaked Some(...) secret: {out}"
        );
        assert!(
            !out.contains("wifi secret"),
            "leaked Some(...) secret: {out}"
        );
        assert!(
            !out.contains("XmlSecretPass"),
            "leaked XML keyMaterial secret: {out}"
        );
        assert!(
            !out.contains("p/a]s)s"),
            "leaked URL password with /]): {out}"
        );
        assert!(
            out.contains("***:***@proxy.corp.example:8080/api"),
            "URL host/path should stay intact: {out}"
        );
    }
}
