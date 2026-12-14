"""Rig and animate a Sculta .glb (issue #4).

    blender -b --python tools/lrd/rig_model.py -- model.glb rig.json model_rigged.glb

The rig spec uses Sculta coordinates (Z up, the same numbers as in the .sculta file):

    {"bones":  [{"name": "Hips", "parent": "", "head": [0,0,0.9], "tail": [0,0,1.0]}, ...],
     "bind":   {"part_name": "Hips", "tail": ["tail_1", "tail_2", "tail_3"]},
     "springs":[{"root": "tail_1", "end": "tail_3", "stiffness": 1.2, "drag": 0.3}],
     "anims":  {"walk": {"length": 1.0, "tracks": {"LeftUpperLeg": [[0, 30,0,0], [0.5, -30,0,0], [1, 30,0,0]]}}}}

A part bound to one bone moves rigidly with it; a part bound to several is weighted smoothly
along them. Animation keys are [time_s, x, y, z] rotations in degrees about the model's own axes;
a key with 7 numbers also offsets the bone. Springs are written to <out>.springs.json for
tools/lrd/springs.gd, since glTF cannot carry them. Every mesh part must be bound.
"""
import json
import math
import sys

import bpy
from mathutils import Euler, Vector

src, spec_path, dst = sys.argv[sys.argv.index("--") + 1:][:3]
spec = json.load(open(spec_path))
FPS = 30

bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.import_scene.gltf(filepath=src)
scene = bpy.context.scene
scene.render.fps = FPS
meshes = [o for o in scene.objects if o.type == "MESH"]

missing = [o.name for o in meshes if o.name not in spec["bind"]]
if missing:
    sys.exit("parts with no bone in 'bind': " + ", ".join(sorted(missing)))

arm = bpy.data.objects.new("Skeleton", bpy.data.armatures.new("Skeleton"))
scene.collection.objects.link(arm)
bpy.context.view_layer.objects.active = arm
bpy.ops.object.mode_set(mode="EDIT")
segments = {}
for b in spec["bones"]:
    eb = arm.data.edit_bones.new(b["name"])
    eb.head, eb.tail = Vector(b["head"]), Vector(b["tail"])
    if b.get("parent"):
        eb.parent = arm.data.edit_bones[b["parent"]]
    segments[b["name"]] = (Vector(b["head"]), Vector(b["tail"]))
bpy.ops.object.mode_set(mode="OBJECT")


def distance(p, a, b):
    ab = b - a
    t = max(0.0, min(1.0, (p - a).dot(ab) / max(ab.length_squared, 1e-9)))
    return (p - (a + ab * t)).length


for o in meshes:
    world = o.matrix_world.copy()
    o.parent = None
    o.data = o.data.copy()
    o.data.transform(world)
    o.matrix_world.identity()
    target = spec["bind"][o.name]
    names = [target] if isinstance(target, str) else target
    groups = {n: o.vertex_groups.new(name=n) for n in names}
    for v in o.data.vertices:
        if len(names) == 1:
            groups[names[0]].add([v.index], 1.0, "REPLACE")
            continue
        near = sorted((distance(v.co, *segments[n]), n) for n in names)[:2]
        w = [1.0 / max(d, 1e-4) ** 4 for d, _ in near]
        for (d, n), k in zip(near, w):
            groups[n].add([v.index], k / sum(w), "REPLACE")

bpy.ops.object.select_all(action="DESELECT")
for o in meshes:
    o.select_set(True)
bpy.context.view_layer.objects.active = meshes[0]
if len(meshes) > 1:
    bpy.ops.object.join()
body = bpy.context.view_layer.objects.active
body.name = "Body"
body.parent = arm
body.modifiers.new("Armature", "ARMATURE").object = arm
for o in [o for o in scene.objects if o not in (arm, body)]:
    bpy.data.objects.remove(o)

arm.animation_data_create()
for name, anim in spec.get("anims", {}).items():
    action = bpy.data.actions.new(name)
    arm.animation_data.action = action
    for bone, keys in anim["tracks"].items():
        pose = arm.pose.bones[bone]
        pose.rotation_mode = "QUATERNION"
        rest = arm.data.bones[bone].matrix_local.to_quaternion()
        for key in keys:
            frame = 1 + round(key[0] * FPS)
            turn = Euler([math.radians(a) for a in key[1:4]], "XYZ").to_quaternion()
            pose.rotation_quaternion = rest.inverted() @ turn @ rest
            pose.keyframe_insert("rotation_quaternion", frame=frame)
            if len(key) == 7:
                pose.location = rest.inverted() @ Vector(key[4:7])
                pose.keyframe_insert("location", frame=frame)
    track = arm.animation_data.nla_tracks.new()
    track.name = name
    track.strips.new(name, 1, action)
    arm.animation_data.action = None
    for pose in arm.pose.bones:
        pose.rotation_quaternion = (1, 0, 0, 0)
        pose.location = (0, 0, 0)

bpy.ops.export_scene.gltf(filepath=dst, export_format="GLB", export_animation_mode="NLA_TRACKS")
json.dump(spec.get("springs", []), open(dst + ".springs.json", "w"), indent=1)
print("RIGGED", dst, "bones", len(spec["bones"]), "anims", len(spec.get("anims", {})))
