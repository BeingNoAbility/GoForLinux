#!/usr/bin/env python3
"""Static production-code hygiene gate for GoForLinux CI.

Enforces two invariants from the v1.0 complexity audit without penalizing high-test files:
1. Counts Rust production LOC *after stripping `#[cfg(test)]` modules/items* so test-heavy
   files (e.g. `offline_cache/mod.rs`) are never penalized for thorough unit tests.
2. Enforces zero `#[allow(clippy::too_many_arguments)]` regressions in Rust sources.
"""

from __future__ import annotations

import pathlib
import re
import sys

REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent

# Production-only LOC hard ceilings (post-v1.0-rc.1 ratchet; excludes #[cfg(test)] blocks).
MAX_RUST_PROD_LOC = 2300
MAX_TSX_PROD_LOC = 1400

# Explicitly tracked legacy ceilings for high-essential-complexity Rust files (monotonically
# ratchet downward; any other file must remain <= MAX_RUST_PROD_LOC).
RUST_PROD_LOC_ALLOWLIST: dict[str, int] = {
    "crates/gfl-usb/src/togo.rs": 2400,
}

# Set to 0 after Workstream B2 removes all #[allow(clippy::too_many_arguments)].
MAX_TOO_MANY_ARGUMENTS_ALLOWS = 0


def strip_cfg_test_blocks(source: str) -> str:
    """Strip Rust `#[cfg(test)]` and `#[cfg(all(test, ...))]` items using brace tracking."""
    lines = source.splitlines(keepends=True)
    out: list[str] = []
    i = 0
    n = len(lines)
    cfg_test_re = re.compile(r"^\s*#\[cfg\((?:test|all\(test\b[^)]*\))\)\]")

    while i < n:
        if cfg_test_re.match(lines[i]):
            # Consume attribute line(s) until item body starts or semicolon terminates.
            i += 1
            depth = 0
            entered_block = False
            while i < n:
                line = lines[i]
                # Remove line comments and string literals naively to avoid brace noise.
                cleaned = re.sub(r"//.*", "", line)
                cleaned = re.sub(r'"(?:\\.|[^"\\])*"', '""', cleaned)
                for ch in cleaned:
                    if ch == "{":
                        depth += 1
                        entered_block = True
                    elif ch == "}":
                        depth = max(0, depth - 1)
                i += 1
                if entered_block and depth == 0:
                    break
                if not entered_block and ";" in cleaned and not cleaned.lstrip().startswith("#["):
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

    tsx_root = REPO_ROOT / "apps/desktop/web/src"
    for path in sorted(tsx_root.rglob("*.tsx")):
        rel = path.relative_to(REPO_ROOT).as_posix()
        raw = path.read_text(encoding="utf-8")
        loc = count_non_empty_lines(raw)
        if loc > MAX_TSX_PROD_LOC:
            failures.append(
                f"TSX LOC ceiling exceeded: {rel} has {loc} LOC (limit {MAX_TSX_PROD_LOC})"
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
        f"all TSX files <= {MAX_TSX_PROD_LOC} LOC."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
