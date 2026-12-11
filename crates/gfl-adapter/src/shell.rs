//! Shell quoting helpers. Every user-controlled value that reaches a shell script goes
//! through [`sh_quote`]; there is no other path.

/// POSIX single-quote a string: `it's` → `'it'\''s'`. Safe for any byte sequence
/// except NUL (rejected by validation).
pub fn sh_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for c in s.chars() {
        if c == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(c);
        }
    }
    out.push('\'');
    out
}

/// Builder for a sourced `KEY=value` / `KEY=( ... )` bash environment file.
#[derive(Default)]
pub struct EnvFile {
    lines: Vec<String>,
}

impl EnvFile {
    pub fn new(header: &str) -> Self {
        let mut f = Self::default();
        for l in header.lines() {
            f.lines.push(format!("# {l}"));
        }
        f
    }

    fn check_key(key: &str) {
        assert!(
            key.chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'),
            "invalid env key {key}"
        );
    }

    pub fn var(&mut self, key: &str, value: &str) -> &mut Self {
        Self::check_key(key);
        self.lines.push(format!("{key}={}", sh_quote(value)));
        self
    }

    pub fn flag(&mut self, key: &str, on: bool) -> &mut Self {
        self.var(key, if on { "1" } else { "0" })
    }

    pub fn array<S: AsRef<str>>(&mut self, key: &str, items: &[S]) -> &mut Self {
        Self::check_key(key);
        let body: Vec<String> = items.iter().map(|s| sh_quote(s.as_ref())).collect();
        if body.is_empty() {
            self.lines.push(format!("{key}=()"));
        } else {
            self.lines
                .push(format!("{key}=(\n  {}\n)", body.join("\n  ")));
        }
        self
    }

    pub fn render(&self) -> String {
        let mut s = self.lines.join("\n");
        s.push('\n');
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting() {
        assert_eq!(sh_quote("abc"), "'abc'");
        assert_eq!(sh_quote("it's"), "'it'\\''s'");
        assert_eq!(sh_quote("$(reboot) `id` \"x\""), "'$(reboot) `id` \"x\"'");
    }

    #[test]
    fn env_file_is_valid_bash() {
        let mut e = EnvFile::new("test");
        e.var("A", "x'y $z")
            .flag("B", true)
            .array("C", &["one", "two words", "it's"])
            .array::<&str>("D", &[]);
        let out = e.render();
        assert_eq!(
            out,
            "# test\nA='x'\\''y $z'\nB='1'\nC=(\n  'one'\n  'two words'\n  'it'\\''s'\n)\nD=()\n"
        );

        #[cfg(unix)]
        {
            let script = format!("{out}\nprintf '%s|' \"$A\" \"$B\" \"${{C[@]}}\" \"${{#D[@]}}\"");
            let o = std::process::Command::new("bash")
                .arg("-c")
                .arg(&script)
                .output()
                .unwrap();
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
            assert_eq!(
                String::from_utf8_lossy(&o.stdout),
                "x'y $z|1|one|two words|it's|0|"
            );
        }
    }
}
