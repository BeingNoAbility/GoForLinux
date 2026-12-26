#!/usr/bin/env python3
"""Static production-code hygiene gate for GoForLinux CI.

Enforces three invariants from the v1.0 complexity audit without penalizing high-test files:
1. Counts Rust production LOC *after stripping `#[cfg(test)]` modules/items* using a Rust-aware
   lexer (handling `/* ... */` nested block comments, raw strings `r#"..."#`, normal strings, and
   character literals so braces inside literals never skew block depth).
2. Enforces production LOC caps on both `.tsx` and `.ts` frontend source files (with explicit
   monotonically-ratcheted legacy allowlist entries).
3. Enforces zero `#[allow(clippy::too_many_arguments)]` regressions in Rust sources.
"""

from __future__ import annotations

import pathlib
import re
import sys

REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent

# Production-only LOC hard ceilings (post-v1.0-rc.1 ratchet; excludes #[cfg(test)] blocks).
MAX_RUST_PROD_LOC = 2300
MAX_TSX_PROD_LOC = 1400
MAX_TS_PROD_LOC = 1400

# Explicitly tracked legacy ceilings (monotonically ratchet downward).
RUST_PROD_LOC_ALLOWLIST: dict[str, int] = {
    "crates/gfl-usb/src/togo.rs": 2400,
}
TS_PROD_LOC_ALLOWLIST: dict[str, int] = {
    "apps/desktop/web/src/stores/intentStore.ts": 1550,
    "apps/desktop/web/src/state/wizardStore.tsx": 1450,
}

# Set to 0 after Workstream B2 removes all #[allow(clippy::too_many_arguments)].
MAX_TOO_MANY_ARGUMENTS_ALLOWS = 0


def _scan_rust_braces_and_semicolon(
    line: str,
    block_comment_depth: int,
    raw_string_hashes: int | None,
) -> tuple[int, int, bool, int, int | None]:
    """Scan a single Rust line for `{`, `}`, `;` outside comments, raw/normal strings, and chars."""
    opens = 0
    closes = 0
    has_semi = False
    i = 0
    n = len(line)
    while i < n:
        ch = line[i]
        if block_comment_depth > 0:
            if ch == "/" and i + 1 < n and line[i + 1] == "*":
                block_comment_depth += 1
                i += 2
            elif ch == "*" and i + 1 < n and line[i + 1] == "/":
                block_comment_depth -= 1
                i += 2
            else:
                i += 1
            continue
        if raw_string_hashes is not None:
            if ch == '"':
                hashes = 0
                j = i + 1
                while j < n and line[j] == "#" and hashes < raw_string_hashes:
                    hashes += 1
                    j += 1
                if hashes == raw_string_hashes:
                    raw_string_hashes = None
                    i = j
                    continue
            i += 1
            continue
        # Line comment
        if ch == "/" and i + 1 < n and line[i + 1] == "/":
            break
        # Block comment start
        if ch == "/" and i + 1 < n and line[i + 1] == "*":
            block_comment_depth = 1
            i += 2
            continue
        # Raw string literal `r"..."`, `r#"..."#`, `br#"..."#`, `cr#"..."#`
        if ch in ("r", "b", "c"):
            r_idx = i + 1 if (ch in ("b", "c") and i + 1 < n and line[i + 1] == "r") else (i if ch == "r" else -1)
            if r_idx != -1 and (i == 0 or not (line[i - 1].isalnum() or line[i - 1] == "_")):
                j = r_idx + 1
                hashes = 0
                while j < n and line[j] == "#":
                    hashes += 1
                    j += 1
                if j < n and line[j] == '"':
                    raw_string_hashes = hashes
                    i = j + 1
                    continue
        # Normal / byte string literal
        if ch == '"' or (ch == "b" and i + 1 < n and line[i + 1] == '"'):
            i += 2 if ch == "b" else 1
            while i < n:
                if line[i] == "\\":
                    i += 2
                    continue
                if line[i] == '"':
                    i += 1
                    break
                i += 1
            continue
        # Character literal `'{'` / `'\''` (distinguished from lifetime `'a`)
        if ch == "'":
            if i + 2 < n and line[i + 1] == "\\":
                end_q = line.find("'", i + 3)
                if end_q != -1 and end_q - i <= 10:
                    i = end_q + 1
                    continue
            elif i + 2 < n and line[i + 2] == "'":
                i += 3
                continue
        if ch == "{":
            opens += 1
        elif ch == "}":
            closes += 1
        elif ch == ";":
            has_semi = True
        i += 1
    return opens, closes, has_semi, block_comment_depth, raw_string_hashes


def strip_cfg_test_blocks(source: str) -> str:
    """Strip Rust `#[cfg(test)]` and `#[cfg(all(test, ...))]` items using Rust-aware brace tracking."""
    lines = source.splitlines(keepends=True)
    out: list[str] = []
    i = 0
    n = len(lines)
    cfg_test_re = re.compile(r"^\s*#\[cfg\((?:test|all\(test\b[^)]*\))\)\]")

    while i < n:
        if cfg_test_re.match(lines[i]):
            i += 1
            depth = 0
            entered_block = False
            block_comment_depth = 0
            raw_string_hashes: int | None = None
            while i < n:
                line = lines[i]
                opens, closes, has_semi, block_comment_depth, raw_string_hashes = (
                    _scan_rust_braces_and_semicolon(line, block_comment_depth, raw_string_hashes)
                )
                if opens > 0:
                    entered_block = True
                depth = max(0, depth + opens - closes)
                i += 1
                if entered_block and depth == 0 and block_comment_depth == 0 and raw_string_hashes is None:
                    break
                if (
                    not entered_block
                    and has_semi
                    and block_comment_depth == 0
                    and raw_string_hashes is None
                    and not line.lstrip().startswith("#[")
                ):
                    break
            continue
        out.append(lines[i])
        i += 1
    return "".join(out)


def count_non_empty_lines(text: str) -> int:
    return sum(1 for ln in text.splitlines() if ln.strip())


def main() -> int:
    failures: list[str] = []
    too_many_args_hits: list[str] = []

    rust_roots = [REPO_ROOT / "crates", REPO_ROOT / "apps/desktop/src-tauri/src"]
    for root in rust_roots:
        for path in sorted(root.rglob("*.rs")):
            rel = path.relative_to(REPO_ROOT).as_posix()
            # Skip integration test files under /tests/
            if "/tests/" in f"/{rel}":
                continue
            raw = path.read_text(encoding="utf-8")
            prod = strip_cfg_test_blocks(raw)
            prod_loc = count_non_empty_lines(prod)
            limit = RUST_PROD_LOC_ALLOWLIST.get(rel, MAX_RUST_PROD_LOC)
            if prod_loc > limit:
                failures.append(
                    f"Rust production LOC ceiling exceeded: {rel} has {prod_loc} non-test LOC (limit {limit})"
                )
            for lineno, line in enumerate(raw.splitlines(), 1):
                if "clippy::too_many_arguments" in line:
                    too_many_args_hits.append(f"{rel}:{lineno}: {line.strip()}")

    web_src = REPO_ROOT / "apps/desktop/web/src"
    for path in sorted(list(web_src.rglob("*.tsx")) + list(web_src.rglob("*.ts"))):
        rel = path.relative_to(REPO_ROOT).as_posix()
        raw = path.read_text(encoding="utf-8")
        loc = count_non_empty_lines(raw)
        default_limit = MAX_TSX_PROD_LOC if path.suffix == ".tsx" else MAX_TS_PROD_LOC
        limit = TS_PROD_LOC_ALLOWLIST.get(rel, default_limit)
        if loc > limit:
            failures.append(
                f"Frontend LOC ceiling exceeded: {rel} has {loc} LOC (limit {limit})"
            )

    if len(too_many_args_hits) > MAX_TOO_MANY_ARGUMENTS_ALLOWS:
        failures.append(
            f"Found {len(too_many_args_hits)} #[allow(clippy::too_many_arguments)] (limit {MAX_TOO_MANY_ARGUMENTS_ALLOWS}):\n  "
            + "\n  ".join(too_many_args_hits[:15])
        )

    if failures:
        print("CODE HYGIENE GATE FAILED:", file=sys.stderr)
        for msg in failures:
            print(f"  - {msg}", file=sys.stderr)
        return 1

    print(
        f"CODE HYGIENE GATE PASSED: 0 too_many_arguments allows, "
        f"all Rust non-test files <= {MAX_RUST_PROD_LOC} LOC (allowlist honored), "
        f"all TS/TSX files <= {MAX_TSX_PROD_LOC} LOC (allowlist honored)."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
