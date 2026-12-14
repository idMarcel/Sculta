import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const dir = mkdtempSync(join(tmpdir(), "sculta-freshness-"));
try {
  const requests = [];
  const send = (name, args) => requests.push({
    jsonrpc: "2.0", id: requests.length + 1, method: "tools/call",
    params: { name, arguments: args },
  });
  send("eval", { code: "a=box(1,1,1)", out: ["first.glb"] });
  send("eval", { code: "a=box(2,1,1)" });
  for (const ext of ["glb", "stl", "svg", "blend"]) {
    const path = "blocked." + ext;
    if (ext !== "blend") mkdirSync(join(dir, path));
    for (const scene of [false, true]) {
      send("export", { path, scene });
      send("inspect", {});
    }
  }
  send("eval", { code: "a=box(3,1,1)", scene: true, out: ["blocked.glb"] });
  send("inspect", {});
  send("export", { scene: true, paths: ["new.glb", "blocked.stl"] });
  send("inspect", {});
  const run = spawnSync(process.execPath, [fileURLToPath(new URL("../bin/sculta-mcp.mjs", import.meta.url))], {
    cwd: dir, encoding: "utf8", input: requests.map(r => JSON.stringify(r)).join("\n") + "\n",
    env: { ...process.env, SCULTA_MCP_ROOT: dir, SCULTA_MCP_LOG: "", BLENDER_BIN: join(dir, "missing-blender") },
  });
  assert.equal(run.status, 0, run.stderr);
  const results = run.stdout.trim().split("\n").map(line => JSON.parse(line).result);
  assert.equal(results.length, requests.length);
  assert.ok(!results[0].isError && !results[1].isError);
  for (let i = 2; i < results.length; i += 2) {
    assert.equal(results[i].isError, true, results[i].content[0].text);
    const sync = results[i + 1].content[0].text;
    const rev = i >= results.length - 4 ? 3 : 2;
    const exported = i === results.length - 2 ? "r3(ok)" : "r1(stale)";
    assert.ok(sync.includes(`rev=r${rev} render=none export=${exported}`), sync);
  }
  assert.equal(readFileSync(join(dir, "new.glb")).toString("ascii", 0, 4), "glTF");
} finally {
  rmSync(dir, { recursive: true, force: true });
}
