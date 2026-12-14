# Contributing to Sculta

Contributions are very welcome! Check [`ROADMAP.md`](ROADMAP.md) or the blueprints in [`contribute/`](contribute/README.md) to see what's planned.

*(If you're an AI agent, see [`AGENTS.md`](AGENTS.md) and [`SKILL.md`](SKILL.md).)*

## Build & Test

```bash
cargo test                # core unit, integration & fuzz-invariant tests
cargo build --release     # native CLI + MCP binaries
npm run build:wasm && npm test   # WASM bundle + npm smoke tests
```

Optional crates (excluded from `default-members`): `cargo build --release -p sculta-server`.

## Release checklist

Review changes on Mondays while development is active. Skip the release if there are no user-facing changes or the candidate fails verification.

1. Keep `main` on the next development version (for example, `0.4.8-dev`). For a release PR, set the stable version in the Cargo workspace, npm package and both lockfiles. Update the version examples in the documentation.
2. Run `npm run build:wasm && npm test` and commit the rebuilt `wasm/sculta.wasm`. The packed-package tests check the CLI, the version embedded in GLB exports and the examples in `SKILL.md`.
3. Wait for CI and test native packaging with the Linux and macOS/Windows workflows. Publish the GitHub release at the merged commit with a matching tag such as `v0.4.8`. This triggers the npm and native release workflows. To retry npm publication manually, select the same tag.
4. Verify the public npm package using `npx -y sculta-3d@latest --version`, run the documented examples against the registry tarball using `SCULTA_TARBALL=/path/to/package.tgz node tests/npm_docs_examples.mjs` from the tag, and check the native downloads and SHA-256 files.
5. Immediately open a follow-up PR to advance both manifests and lockfiles to the next `-dev` version. Rebuild and commit the WASM file again. Keep the published examples on the stable version.

## Repo Layout

- `crates/sculta-core` — mesh kernel, booleans, ops, UVs, spatial queries, preview renderer, import/export
- `crates/sculta-lang` — `Sculta-Pipe` DSL, parser, evaluator, GBNF grammar
- `crates/sculta-cli` / `sculta-mcp` / `sculta-wasm` — CLI, stdio MCP server, and `sculta` WASM package
- `crates/sculta-server` — opt-in headless HTTP worker
- `contribute/` — blueprints and notes for upcoming features and addons

## Four Rules to Keep in Mind

1. **Keep core tiny:** Core `sculta` stays ~1.7–1.8 MB native / ~0.8 MB WASM (pure Rust, minimal deps).
2. **Keep MCP compact:** Core `sculta-mcp` stays under **800 `o200k` tokens** (currently 723).
3. **Strict watertightness by default:** `--strict` must reject non-manifold, open-boundary, inverted-winding, `NaN`, or zero-volume results and roll back cleanly.
4. **Domain pipelines live in opt-in crates:** Big domain workflows (3D printing, UE5, etc.) go in their own workspace crate excluded from `default-members` (`0` bytes / `0` tokens added to core). Rigging, animation, map baking, and full PBR/EEVEE-class rendering are separate companion apps, not part of core Sculta.

## Sending Changes

- **Bug fix or small improvement?** Just open a PR with a test covering the change.
- **Big new feature, op, or addon crate?** Open a quick GitHub Issue first so we agree on the shape before you spend time building it.
- License: `GPL-3.0-or-later` ([`LICENSE`](LICENSE)).

## Licensing Your Contribution

Sculta is licensed under `GPL-3.0-or-later` and is moving to `MIT OR Apache-2.0` ([#362](https://github.com/wrong-nebula/sculta/issues/362)).

- **Dual inbound license:** by submitting a contribution, you agree it is licensed under **both** `GPL-3.0-or-later` **and** `MIT OR Apache-2.0`, so it can stay in the project under either license.
- **Sign off every commit** (`git commit -s`). This certifies the [Developer Certificate of Origin 1.1](https://developercertificate.org/): you wrote the change, or otherwise have the right to submit it under these terms. The sign-off adds a line like `Signed-off-by: Your Name <you@example.com>`. CI rejects PR commits without one; to fix older commits, run `git rebase --signoff origin/main` and force-push.
- **No copied code:** do not submit code copied, ported, or translated from GPL-only or otherwise incompatible sources (including Blender). Citing papers and public algorithms is fine.
