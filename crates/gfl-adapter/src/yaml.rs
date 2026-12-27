//! Minimal pure-Rust `serde_json::Value` -> YAML 1.2 block serializer.
//!
//! Replaces the deprecated `serde_yaml` (`unsafe-libyaml` C bindings / CVE-2026-155448) for
//! write-only Subiquity `#cloud-config` `user-data` rendering with zero C dependencies.

use serde_json::Value;

/// Serialize any [`serde_json::Value`] into valid, canonical YAML 1.2 block text ending with `\n`.
pub fn to_yaml_string(value: &Value) -> String {
    let mut out = String::new();
    emit_value(value, 0, &mut out);
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

fn push_indent(out: &mut String, indent: usize) {
    for _ in 0..indent {
        out.push(' ');
    }
}

fn is_safe_plain_key(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('-')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        && !is_yaml_reserved_word(s)
}

fn is_yaml_reserved_word(s: &str) -> bool {
    matches!(
        s.to_ascii_lowercase().as_str(),
        "true" | "false" | "yes" | "no" | "on" | "off" | "null" | "~" | ".inf" | "-.inf" | ".nan"
    )
}

fn is_safe_plain_scalar(s: &str) -> bool {
    if s.is_empty() || is_yaml_reserved_word(s) {
        return false;
    }
    let bytes = s.as_bytes();
    if bytes[0].is_ascii_whitespace()
        || bytes[bytes.len() - 1].is_ascii_whitespace()
        || matches!(
            bytes[0],
            b'!' | b'&'
                | b'*'
                | b'{'
                | b'}'
                | b'['
                | b']'
                | b','
                | b'#'
                | b'?'
                | b':'
                | b'-'
                | b'|'
                | b'>'
                | b'@'
                | b'`'
                | b'%'
                | b'\''
                | b'"'
                | b'$'
        )
    {
        return false;
    }
    // Reject numeric-looking strings so YAML parsers never coerce them into int/float.
    if s.parse::<f64>().is_ok()
        || s.starts_with("0x")
        || s.starts_with("0X")
        || s.starts_with("0o")
        || s.starts_with("0b")
    {
        return false;
    }
    // Reject control chars, newlines, quotes, backslashes, comments, or mapping indicators.
    if s.chars()
        .any(|c| c.is_control() || matches!(c, '"' | '\'' | '\\' | '#' | '{' | '}' | '[' | ']'))
    {
        return false;
    }
    if s.contains(": ") || s.ends_with(':') {
        return false;
    }
    true
}

fn can_use_literal_block(s: &str) -> bool {
    s.contains('\n')
        && !s.contains('\r')
        && !s.starts_with(' ')
        && s.chars().all(|c| c == '\n' || c == '\t' || !c.is_control())
}

fn emit_quoted_string(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn emit_scalar_string(s: &str, block_indent: usize, out: &mut String) {
    if can_use_literal_block(s) {
        let chomp = if s.ends_with('\n') {
            if s.ends_with("\n\n") { "|+" } else { "|" }
        } else {
            "|-"
        };
        out.push_str(chomp);
        out.push('\n');
        let trimmed = s.strip_suffix('\n').unwrap_or(s);
        for line in trimmed.split('\n') {
            if !line.is_empty() {
                push_indent(out, block_indent);
                out.push_str(line);
            }
            out.push('\n');
        }
    } else if is_safe_plain_scalar(s) {
        out.push_str(s);
        out.push('\n');
    } else {
        emit_quoted_string(s, out);
        out.push('\n');
    }
}

fn emit_inline_scalar(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&n.to_string()),
        Value::String(s) => {
            if is_safe_plain_scalar(s) {
                out.push_str(s);
            } else {
                emit_quoted_string(s, out);
            }
        }
        Value::Array(arr) if arr.is_empty() => out.push_str("[]"),
        Value::Object(map) if map.is_empty() => out.push_str("{}"),
        _ => unreachable!("non-scalar passed to emit_inline_scalar"),
    }
}

fn emit_key(key: &str, out: &mut String) {
    if is_safe_plain_key(key) {
        out.push_str(key);
    } else {
        emit_quoted_string(key, out);
    }
}

fn emit_value(value: &Value, indent: usize, out: &mut String) {
    match value {
        Value::Null | Value::Bool(_) | Value::Number(_) => {
            emit_inline_scalar(value, out);
            out.push('\n');
        }
        Value::String(s) => emit_scalar_string(s, indent + 2, out),
        Value::Array(arr) => {
            if arr.is_empty() {
                out.push_str("[]\n");
                return;
            }
            for item in arr {
                push_indent(out, indent);
                out.push('-');
                match item {
                    Value::Object(map) if !map.is_empty() => {
                        let mut first = true;
                        for (k, v) in map {
                            if first {
                                out.push(' ');
                                first = false;
                            } else {
                                push_indent(out, indent + 2);
                            }
                            emit_mapping_entry(k, v, indent + 2, out);
                        }
                    }
                    Value::Array(nested) if !nested.is_empty() => {
                        out.push('\n');
                        emit_value(item, indent + 2, out);
                    }
                    Value::String(s) => {
                        out.push(' ');
                        emit_scalar_string(s, indent + 2, out);
                    }
                    _ => {
                        out.push(' ');
                        emit_inline_scalar(item, out);
                        out.push('\n');
                    }
                }
            }
        }
        Value::Object(map) => {
            if map.is_empty() {
                out.push_str("{}\n");
                return;
            }
            for (k, v) in map {
                push_indent(out, indent);
                emit_mapping_entry(k, v, indent, out);
            }
        }
    }
}

fn emit_mapping_entry(key: &str, val: &Value, indent: usize, out: &mut String) {
    emit_key(key, out);
    match val {
        Value::Object(map) if !map.is_empty() => {
            out.push_str(":\n");
            emit_value(val, indent + 2, out);
        }
        Value::Array(arr) if !arr.is_empty() => {
            // Emit zero-extra-indent sequence items matching PyYAML / serde_yaml convention.
            out.push_str(":\n");
            emit_value(val, indent, out);
        }
        Value::String(s) => {
            out.push_str(": ");
            emit_scalar_string(s, indent + 2, out);
        }
        _ => {
            out.push_str(": ");
            emit_inline_scalar(val, out);
            out.push('\n');
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn emits_canonical_yaml_for_autoinstall_structures_and_special_scalars() {
        let doc = json!({
            "autoinstall": {
                "version": 1,
                "refresh-installer": { "update": false },
                "identity": {
                    "realname": "Alex: Dev #1",
                    "username": "alex",
                    "password": "$y$j9T$saltsaltsalt$hashhashhash",
                    "pin_str": "12345",
                    "bool_str": "yes",
                },
                "apt": {
                    "primary": [{ "arches": ["default"], "uri": "https://mirrors.ustc.edu.cn/ubuntu" }],
                    "disable_suites": ["security"],
                },
                "interactive-sections": ["storage"],
                "late-commands": [
                    "set -eu\necho \"hello\"\n",
                    "curtin in-target --target=/target -- /usr/local/bin/gfl-agent apply --stage install || true",
                ],
                "empty_arr": [],
                "empty_obj": {},
            }
        });
        let yaml = to_yaml_string(&doc);
        assert!(yaml.contains("autoinstall:\n"));
        assert!(yaml.contains("  version: 1\n"));
        assert!(yaml.contains("  refresh-installer:\n    update: false\n"));
        assert!(yaml.contains("    realname: \"Alex: Dev #1\"\n"));
        assert!(yaml.contains("    password: \"$y$j9T$saltsaltsalt$hashhashhash\"\n"));
        assert!(yaml.contains("    pin_str: \"12345\"\n"));
        assert!(yaml.contains("    bool_str: \"yes\"\n"));
        assert!(yaml.contains("  interactive-sections:\n  - storage\n"));
        assert!(yaml.contains("  late-commands:\n  - |\n    set -eu\n    echo \"hello\"\n"));
        assert!(yaml.contains("  empty_arr: []\n"));
        assert!(yaml.contains("  empty_obj: {}\n"));
    }
}
