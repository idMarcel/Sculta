import { choice, expect, host, test } from "@anomaly/tear/mbt";
import { loadSculta, type ScultaSession } from "../lib/index.mjs";
import { editGlb } from "./glb-fixture.ts";

type Action = { mode: "MASK" | "BLEND" | "OPAQUE"; cutoff?: number; alpha: number };
const scene = host<ScultaSession, Action, [string, number | null, number]>({
  async open() { return (await loadSculta()).createSession(); },
  act(s, { mode, cutoff, alpha }) {
    s.eval('a = box(1,2,3) | mat("label", color=(1,1,1))');
    s.insertAsset("label.glb", editGlb(s.exportSceneBytes("glb"), doc => {
      const mat = doc.materials[0];
      mat.alphaMode = mode;
      mat.alphaCutoff = cutoff;
      mat.pbrMetallicRoughness.baseColorFactor[3] = alpha;
    }));
    s.eval('del("a")\nload_scene("label.glb")\na = a | move(2,0,0)', { strict: true });
    const bytes = Buffer.from(s.exportSceneBytes("glb"));
    const doc = JSON.parse(bytes.toString("utf8", 20, 20 + bytes.readUInt32LE(12)));
    const mat = doc.materials[doc.meshes[0].primitives[0].material];
    return [mat.alphaMode ?? "OPAQUE", mat.alphaCutoff ?? null, mat.pbrMetallicRoughness.baseColorFactor[3]];
  },
  close: s => s.free(),
});

export default test<Action, undefined, { scene: typeof scene }>({
  id: "glb-alpha",
  hosts: { scene },
  maxSteps: 1,
  choices: () => [1, 0.25].flatMap(alpha => [
    choice<Action>({ mode: "BLEND", alpha }),
    choice<Action>({ mode: "OPAQUE", alpha }),
    choice<Action>({ mode: "MASK", alpha }),
    choice<Action>({ mode: "MASK", cutoff: 0.75, alpha }),
  ]),
  act(w, a) { w.hosts.scene.send(a); },
  reply(_w, { action: { mode, alpha, cutoff } }, result) {
    expect(result, "roundtrip-alpha-mode").toEqual([
      mode, mode === "MASK" ? cutoff ?? 0.5 : null, mode === "OPAQUE" ? 1 : alpha,
    ]);
  },
});
