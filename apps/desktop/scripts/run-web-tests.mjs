#!/usr/bin/env node
/**
 * Universal Node 18 / 20 / 22+ TypeScript test runner for `apps/desktop/web`.
 *
 * - On Node >= 22.6 (where `--experimental-strip-types` is supported natively and
 *   `globalThis.crypto` is built in), runs `node --experimental-strip-types --test ...` directly.
 * - On Node 18 / 20 (before `--experimental-strip-types`), bundles `tests/workbench.test.ts`
 *   into a disposable OS temp directory using Vite's already-installed `esbuild` binary and
 *   runs `node --test` (passing `--experimental-global-webcrypto` on Node 18).
 */

import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const webDir = path.resolve(__dirname, "../web");
const testEntry = path.join(webDir, "tests/workbench.test.ts");

const [majorStr, minorStr] = process.versions.node.split(".");
const major = Number(majorStr);
const minor = Number(minorStr);

const supportsStripTypes = major > 22 || (major === 22 && minor >= 6);

if (supportsStripTypes) {
  const res = spawnSync(
    process.execPath,
    ["--experimental-strip-types", "--test", testEntry],
    { cwd: webDir, stdio: "inherit" },
  );
  process.exit(res.status ?? 1);
}

const esbuildBin = path.join(
  webDir,
  "node_modules",
  ".bin",
  process.platform === "win32" ? "esbuild.cmd" : "esbuild",
);
const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "gfl-web-tests-"));
const bundledOut = path.join(tmpDir, "workbench.bundled.mjs");
const repoRoot = path.resolve(webDir, "../../..");

let exitCode = 1;
try {
  execFileSync(
    esbuildBin,
    [
      testEntry,
      "--bundle",
      "--platform=node",
      "--format=esm",
      `--define:process.env.GFL_REPO_ROOT=${JSON.stringify(repoRoot)}`,
      `--outfile=${bundledOut}`,
    ],
    { cwd: webDir, stdio: "inherit" },
  );

  const nodeArgs =
    major <= 18
      ? ["--experimental-global-webcrypto", "--test", bundledOut]
      : ["--test", bundledOut];
  const res = spawnSync(process.execPath, nodeArgs, {
    cwd: webDir,
    stdio: "inherit",
  });
  exitCode = res.status ?? 1;
} finally {
  try {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  } catch {
    // ignore cleanup error
  }
}

process.exit(exitCode);
