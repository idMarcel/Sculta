# Lost Rabbit Digital pipeline

First-pass models are made in Sculta, then exported for Godot 4.7.

| Step | Tool |
| --- | --- |
| Model, UVs, LODs, colliders, sockets | `sculta`, `sculta-gamedev compile` |
| Tiling PBR materials | `tools/lrd/material_maps.py` (MaterialCraft), then `--texture <material>=<folder>` |
| Baked lighting and AO atlas per room | `blender -b --python tools/lrd/bake_room.py -- in.glb out.glb` |
| Procedural animal skeletons and spring bones | `lrd_animal_actions` (`animal_skeleton.gd`) |
| Humanoid skeleton and spring bones | `lrd_npc_actions` (`humanoid_skeleton.gd`) |

## Still done in Blender

- Rigging and skinning of characters modelled in Sculta, and hand-made animation.
- Sculpting, Geometry Nodes, shader work and final renders.
- Retopology and hand-placed UVs for hero assets.

## Rigging a Sculta model

Sculta has no skeletons, so rigging is a Blender headless step over its `.glb` (Blender 5.0):

```sh
sculta eval --scene --out model.glb model.sculta          # one named node per part
blender -b --python tools/lrd/rig_model.py -- model.glb rig.json model_rigged.glb
```

- Author each movable thing as its own part (`forearm_l`, not one welded body). Every part must appear
  in `bind`; the script stops and lists any that do not.
- `rig.json` uses the same Z-up numbers as the `.sculta` file. See the docstring of
  `tools/lrd/rig_model.py` for the format.
- A part bound to one bone is rigid. A part bound to a list of bones bends along them (tails, aerials,
  torsos).
- For humanoids use the `SkeletonProfileHumanoid` bone names so Godot can retarget clips onto them.
- Animations become glTF clips. Spring bones cannot be stored in glTF, so they are written to
  `model_rigged.glb.springs.json`; copy `tools/lrd/springs.gd` into the game and call
  `apply(instance, path)`.

## Posing and previewing a rig without Blender

Sculta can pose a rigged model and draw it, so gestures and door or ramp animations are checked before Godot or Blender.
Posing is a preview only: `sculta eval --scene --out model.glb` still writes the rest pose, with or without a rig.

The rig is written in the `.sculta` script (or as JSON, below), in the same Z-up numbers as the model:

```
bone("Hips",  "",      (0, 0, 0.95), (0, 0, 1.05))     # name, parent ("" = root), head, tail. Parents come first.
bone("Spine", "Hips",  (0, 0, 1.05), (0, 0, 1.50))
bind("pelvis", "Hips")                                  # a part follows one bone rigidly
bind("torso", ["Hips", "Spine"])                        # or bends along several (nearest two bones, smooth)
pose("bow", "Spine", (35, 0, 0))                        # named pose: bone, (rx, ry, rz) degrees
key("wave", 0.5, "ElbowR", (0, 55, 0))                  # clip key: clip, time in seconds, bone, rotation
```

A rotation turns the bone about its `head` on the model's own axes (Euler XYZ, the same as `rot()`), and a child follows
its parent. A six-number tuple `(rx, ry, rz, ox, oy, oz)` also offsets the bone. Clip keys are interpolated linearly and
held before the first and after the last key. Parts with no `bind` stay where they are.

```sh
sculta render --pose rest  --view front -o rest.png  examples/rig/humanoid.sculta
sculta render --pose cheer --view front -o cheer.png examples/rig/humanoid.sculta
sculta render --pose bow   --view right -o bow.png   examples/rig/humanoid.sculta
sculta render --pose wave --frames 4 --view front --size 1024 -o wave_sheet.png examples/rig/humanoid.sculta
```

| Option | Meaning |
| --- | --- |
| `--pose NAME\|FILE[,..]` | `rest`, a pose or clip from the rig, or a pose file `{"Bone": [rx, ry, rz]}`. Draws all parts. |
| `--time T[,..]` | Seconds to sample a clip at (default 0). |
| `--frames N` | N evenly spaced samples, first key to last key. |
| `--cols N` | Contact sheet columns (default up to 4). |
| `--rig rig.json` | Use a JSON rig instead of the script's. |
| `--view`, `--camera` | As for any render. A sheet is one view (default `front`), laid out on one shared scale so a figure does not change size between cells. `--camera` is for a single pose. |

`eval --render out.png --pose ...` does the same after evaluating the script. The legend of a sheet (`1=wave@0.000s ...`)
is printed to stdout. The MCP `eval` and `export` tools take `pose` (comma list) and `frames` with a `.png` path.
`sculta spec --topic rig` prints the reference.

The JSON rig is the format `tools/lrd/rig_model.py` reads (`bones`, `bind`, `anims`; `springs` is ignored) plus an optional
`poses` map, so one file can drive both the preview and the Blender export.

Worked example, `examples/rig/humanoid.sculta` (hips, spine, two arms with elbows):

| rest | cheer | bow (right view) |
| --- | --- | --- |
| ![rest](assets/rig/rest.png) | ![cheer](assets/rig/cheer.png) | ![bow](assets/rig/bow.png) |

The `wave` clip at 0, 0.5, 1.0 and 1.5 s as one contact sheet:

![wave](assets/rig/wave_sheet.png)

Limits: bones turn about their head with Euler keys (interpolated per angle, not as quaternions, so keep single keys under
about 180 degrees); weighting is by distance to the two nearest bones of a part's `bind` list; rig statements are not
undone by `rollback`.

## Lessons from generating game parts in bulk (walkers)

`examples/lrd/build_walkers.py` writes nine `.sculta` files from Python helpers and builds them. What it taught:

- **Axes.** Sculta is Z-up, glTF and Godot are Y-up: a Sculta point `(x, y, z)` arrives in Godot as `(x, z, -y)`.
  Game "down" is Sculta `-z`; the game Z axis is Sculta `-y`. Write a `gp(x, y, z)` helper and author in game coordinates.
- **Rotation pivots.** `box(...) | rot(a,b,c) | move(...)` rotates about the part's own centre, then places it.
  `box(..., at=(...)) | rot(...)` rotates about the origin, which throws the part away from where `at` put it.
  For anything tilted, build at the origin, `rot`, then `move`.
- **Which `rot` is which.** `rot(0,t,0)` tilts in the game XY plane; `rot(t,0,0)` tilts in the game YZ plane;
  `rot(0,0,t)` spins about the vertical, which is almost never what a lean wanted.
- **Check for floating parts.** Render a front and a side view of every generated part and look for pieces that touch
  nothing. Most mistakes were a pole not reaching its sign or a barrel on the wrong rotation axis.
- Prefer built-in `cyl(axis=)`, `cone`, `array` and `mirror` over hand-placed rotated boxes where they fit.
- **Floating pieces.** `eval` now warns when one part has groups of shells with real gaps between them
  (`part 'x' has N groups of shells with gaps...`). It uses bounding boxes, so it never flags pieces that merely sit
  close. Scattered-prop parts (spikes, banners) trigger it on purpose; for a single object it means a piece misses its mount.
- **Game units.** Games read glTF as metres. `sculta-gamedev compile --height 1.8` fits a model's Z height, or
  `--scale 0.1` multiplies it; sockets scale with the model. The MCP `compile` tool takes `scale` and `height` too.
