# AGENTS.md — SigmaOS-mk-build-deps

```sh
cargo build
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

## Rules

- No unsafe code (`#![forbid(unsafe_code)]`).
- No hardcoded secrets — env vars or secret manager only.
- GPL-3.0-or-later. SigmaOS identity only; no upstream project references.
- Single `main` branch; feature branches only for work needing tests.
- Tests follow AAA pattern.
- Component manifest: `COMPONENT.toml`. Interconnect: `tools-sigmaos.sh`.
- NO DEMO & NO STUB — real working code only.

## Component notes

- mk-build-deps(1)-compatible: parses `debian/control` deb822 stanzas,
  extracts `Build-Depends` + `Build-Depends-Indep`, resolves
  alternatives (`a | b`, first applicable wins), version constraints
  `(rel ver)` — dropped from the install argv like upstream —
  architecture qualifiers `[amd64]`/`[!arm64]`/`[linux-any]`,
  `:any`/`:native` suffixes, `${var}` deps skipped, and profile
  restrictions `<nocheck>`/`<!nocheck>`.
- Emits `apt-get install -y --no-install-recommends` (or
  `aptitude install -y --without-recommends` via `--tool=`);
  `--install` executes, default prints the command, `--print` lists
  package names only.

## Repository Skill

- Read `.agents/skills/sigmaos-mk-build-deps-maintenance/SKILL.md` before changing code, tests, manifests, or documentation.
- Also load `~/.agents/skills/sigmaos-universal-component-maintenance/SKILL.md` (universal rules for all SigmaOS repos).
- Also load `~/.agents/skills/sigmaos-engineering-principles-extended/SKILL.md` (domain-specific rules).
- Also load `.agents/skills/sigmaos-debian-mint-parity/SKILL.md`, `.agents/skills/sigmaos-testing-and-verification/SKILL.md`, and `.agents/skills/sigmaos-docs-wiki-and-security/SKILL.md`.
