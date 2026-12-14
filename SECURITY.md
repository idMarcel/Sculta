# Security Policy

## Reporting a Vulnerability

Please do not report security-sensitive findings as public issues.

**Preferred channel:** GitHub private vulnerability reporting —
<https://github.com/wrong-nebula/sculta/security/advisories/new>.

> If that link 404s, the repository toggle under **Settings → Code security →
> Private vulnerability reporting** is not enabled yet (tracked in #379). Until it
> is, open a draft issue titled `[security]` with the details hidden in a
> collapsed section, or contact the maintainer (`@wrong-nebula`) directly.

Please include:

- the affected version or commit (`sculta --version`, `git describe`),
- a minimal reproducer — a Sculta-Pipe script, an input file (STEP, GLB, OBJ,
  STL, 3MF, height grid), or an MCP request,
- observed vs. expected behavior, and
- a suggested fix, if you have one.

## What Counts

Sculta parses untrusted input and runs inside MCP servers, HTTP workers and
edge runtimes, so these are especially welcome:

- out-of-bounds reads/writes, panics, or hangs on crafted input files,
- path escapes or writes outside `--root` in the CLI, MCP servers and sandbox,
- unbounded allocations driven by attacker-controlled counts or multiplicities,
- anything that breaks the watertightness or manifold invariants `--strict`
  relies on.

## Scope

- `crates/` — mesh kernel, Sculta-Pipe DSL, CLI, MCP servers, WASM package,
  HTTP server, print and CAD addons
- the npm package `sculta-3d` and the published `wasm/sculta.wasm`
- `sandbox/` — the offline Python sandbox kit
