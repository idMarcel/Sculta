import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import {
  evalPipe,
  exportMesh,
  getSpec,
  getSpecTopic,
  loadSculta,
} from "../lib/index.mjs";

const wasmBytes = await readFile(new URL("../wasm/sculta.wasm", import.meta.url));
const module = await WebAssembly.compile(wasmBytes);
const sources = [
  ["module", module],
  ["bytes", wasmBytes],
  ["response", new Response(wasmBytes, { headers: { "content-type": "application/wasm" } })],
];

for (const [name, source] of sources) {
  const engine = await loadSculta(source);

  // Ordinary loads preserve identity; an explicit fresh load must not.
  assert.equal(await loadSculta(engine), engine, `${name}: cached engine identity`);
  const fresh = await loadSculta(engine, { fresh: true });
  assert.notEqual(fresh, engine, `${name}: fresh: true must instantiate a new ScultaEngine`);
  assert.equal(fresh.spec(), engine.spec(), `${name}: fresh engine spec`);

  // Simulate a persistent WASM trap without poisoning the compiled module.
  engine.exports = {
    ...engine.exports,
    sculta_session_new() {
      throw new WebAssembly.RuntimeError(`injected persistent session trap from ${name}`);
    },
  };
  const opts = { wasm: engine };
  await assert.rejects(
    evalPipe("a = box(1, 1, 1)", opts),
    new RegExp(`injected persistent session trap from ${name}`),
  );
  assert.equal(engine._trapped, true);

  // Every top-level helper must recover through a clean instance. This also
  // verifies that a consumed Response is not read a second time.
  const recovered = await evalPipe("a = box(1, 1, 1)", opts);
  assert.equal(recovered.ok, true, `${name}: evalPipe recovery`);
  assert.equal(recovered.parts.a.watertight, true, `${name}: recovered geometry`);
  const glb = await exportMesh("a = box(1, 1, 1)", "glb", opts);
  assert.equal(new TextDecoder().decode(glb.slice(0, 4)), "glTF", `${name}: exportMesh recovery`);
  assert.match(await getSpec(opts), /Sculta-Pipe/, `${name}: getSpec recovery`);
  assert.match(await getSpecTopic("deform", opts), /Deform/, `${name}: getSpecTopic recovery`);
}

// A raw instance has no compiled module to retain, so both direct and wrapped
// fresh loads must fail clearly instead of sharing the same WASM state.
const rawInstance = new WebAssembly.Instance(module);
const rawEngine = await loadSculta(rawInstance);
assert.equal(rawEngine.exports.memory, rawInstance.exports.memory);
await assert.rejects(
  loadSculta(rawInstance, { fresh: true }),
  /fresh.*raw WebAssembly\.Instance.*original WebAssembly\.Module/,
  "raw instance: fresh: true must require the original module",
);
await assert.rejects(
  loadSculta(rawEngine, { fresh: true }),
  /fresh.*compiled WebAssembly\.Module/,
  "wrapped raw engine: fresh: true must require the original module",
);

console.log("PASS: ScultaEngine fresh loads and top-level WASM trap recovery");
