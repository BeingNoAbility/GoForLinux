# GoForLinux Engineering Constitution (`AGENTS.md`)

> Fundamental principles for human engineers and AI agents working in this repository.
> This document states **invariants and values**, not step-by-step recipes. Any implementation that upholds these principles is welcome—and replacing current mechanisms with simpler, faster, or more reliable ones is explicitly encouraged.

---

## Article I — Reality Over Assumption

Do not design or modify OS, firmware, bootloader, installer, initramfs, runtime, or packaging integrations from memory, guesswork, or obsolete versions.

- Ground every upstream assumption in the actual target artifacts or authoritative upstream sources corresponding to the currently supported targets.
- When an integration breaks or behaves unexpectedly, inspect the real artifact or runtime state before proposing a fix.
- Verify against the real target versions rather than convenient proxies from older releases.

## Article II — Safety and Trust Boundaries

User data safety and cryptographic integrity take precedence over convenience and automation speed.

- **Conservative destruction**: Any unattended destructive operation (such as disk wiping) must prove its target unambiguously and fall back safely to interactive confirmation whenever ambiguity exists.
- **Host isolation**: Portable or roaming installations must avoid mutating or auto-mounting unrelated host disks.
- **Cryptographic continuity**: Preserve upstream trust chains (firmware Secure Boot, package signatures, signed catalogs) rather than disabling verification to make a flow pass.
- **Secret discipline**: Secrets (credentials, keys, authenticated URLs) must never leak into public configuration files, logs, build artifacts, shareable recipes, or installer traces.
- **Least privilege**: Keep host-side processes unprivileged by default; cross privilege boundaries narrowly and explicitly.

## Article III — Clear Separation, Stable Contracts, Present Tense

Keep boundaries clean so upstream changes stay localized and easy to reason about.

- **Separate declaration from execution**: Keep configuration generation declarative and concise; place complex target-side logic in typed, independently testable code rather than sprawling inline scripts.
- **Prefer public contracts over private internals**: Anchor integrations to documented, stable interfaces (firmware, kernel, init system, installer public contracts) whenever available rather than fragile distribution internals.
- **Stay present-tense**: Treat the currently supported target set as the active contract. Fix defects at their source (generation or image build) rather than accumulating runtime compatibility hacks or layered workarounds for broken artifacts.

## Article IV — Single Source of Truth and Artifact Integrity

Avoid split brains between configuration, code, tooling, and tests.

- **One authoritative catalog**: Supported targets, release identifiers, sources, and metadata should live in one verifiable source of truth, consumed dynamically by code, tests, and automation rather than duplicated as hardcoded constants.
- **Freshness across build boundaries**: Whenever one artifact embeds or packages another, guarantee the embedded artifact is rebuilt and verified before testing or shipping the consumer.

## Article V — Fastest Feasible Feedback and Regression Ratchet

Verify invariants as early and cheaply as fidelity allows, without confusing fast approximations for full proof.

- **Stratified verification**: Catch static syntax, schema, signature, layout, and ABI defects at static or isolated layers before spending time on full virtualized boots; reserve heavier end-to-end runs for behaviors that genuinely require real firmware, kernel, or installer execution.
- **Ratchet discipline**: Every real-world defect fixed should leave behind a deterministic, automated check at the lowest layer capable of catching that failure class, so regressions fail early rather than silently recurring.
- **Separate signal from harness noise**: Keep test harnesses honest—distinguish product regressions from virtualization artifacts without silently weakening real checks.

## Article VI — Freedom to Evolve

This constitution exists to protect correctness, safety, and maintainability—not to freeze today's implementation.

- **Principles are durable; implementations are replaceable**: Tools, directory layouts, injection mechanisms, verification scripts, and packaging formats documented elsewhere reflect current choices, not permanent mandates.
- **Improve freely within bounds**: If a contributor discovers a cleaner upstream interface, a leaner architecture, or a faster verification method that still satisfies Articles I–V, adopt it and delete the superseded mechanism.
- **Keep documents cleanly separated**: Do not mix timeless principles with current architecture snapshots, operational commands, design tradeoffs, or incident notes. Update the corresponding reference document when implementation changes.

---

## Reference Documentation Map

Each topic below lives in its own document so current details can evolve independently of this constitution:

| Document | Scope |
| :--- | :--- |
| [docs/architecture-and-mvp.md](docs/architecture-and-mvp.md) | Current system architecture, workspace layout, and subsystem boundaries |
| [docs/schemas.md](docs/schemas.md) | Current data contracts (`UserIntent`, recipes, catalog schemas) |
| [docs/distro-adapters.md](docs/distro-adapters.md) | Current distro adapter and target-side provisioning implementation |
| [docs/verification.md](docs/verification.md) | Current build order, verification layers, local commands, and CI quality gates |
| [docs/UPSTREAM_CONTRACTS.md](docs/UPSTREAM_CONTRACTS.md) | Current-release snapshot of observed upstream OS/installer/firmware contracts |
| [docs/design-tradeoffs.md](docs/design-tradeoffs.md) | Key architectural tradeoffs, alternatives considered, costs, and revisit triggers |
| [docs/case-studies.md](docs/case-studies.md) | Neutral engineering notes on past failure classes and non-overfitting boundaries |
