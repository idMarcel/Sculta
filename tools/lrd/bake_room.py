"""Bake lighting and ambient occlusion of a Sculta .glb into one texture atlas (issue #3).

    blender -b --python tools/lrd/bake_room.py -- room.glb room_baked.glb [--size 1024] [--samples 64] [--ao 0.5]

Lights in the .glb are kept; with none, a sun and a soft sky are added. The result is one mesh with
one unlit material (KHR_materials_unlit), so Godot draws it with no lights at all.
"""
import argparse
import json
import math
import struct
import sys

import bpy


def args():
    p = argparse.ArgumentParser()
    p.add_argument("src")
    p.add_argument("dst")
    p.add_argument("--size", type=int, default=1024)
    p.add_argument("--samples", type=int, default=64)
    p.add_argument("--ao", type=float, default=0.5, help="how strongly occlusion darkens, 0 to 1")
    return p.parse_args(sys.argv[sys.argv.index("--") + 1:])


def make_unlit(path):
    """Mark every material in the .glb unlit."""
    data = open(path, "rb").read()
    n = struct.unpack_from("<I", data, 12)[0]
    doc = json.loads(data[20:20 + n])
    for m in doc.get("materials", []):
        m.setdefault("extensions", {})["KHR_materials_unlit"] = {}
    used = doc.setdefault("extensionsUsed", [])
    if "KHR_materials_unlit" not in used:
        used.append("KHR_materials_unlit")
    body = json.dumps(doc, separators=(",", ":")).encode()
    body += b" " * (-len(body) % 4)
    rest = data[20 + n:]
    head = struct.pack("<III", 0x46546C67, 2, 20 + len(body) + len(rest))
    open(path, "wb").write(head + struct.pack("<II", len(body), 0x4E4F534A) + body + rest)


def bake(obj, image, kind, **extra):
    for mat in obj.data.materials:
        nodes = mat.node_tree.nodes
        node = nodes.new("ShaderNodeTexImage")
        node.image = image
        nodes.active = node
    bpy.ops.object.bake(type=kind, margin=8, **extra)


def main():
    a = args()
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.gltf(filepath=a.src)
    scene = bpy.context.scene
    meshes = [o for o in scene.objects if o.type == "MESH" and not o.name.endswith(("-col", "-colonly", "-convcolonly"))]
    if not meshes:
        sys.exit("no meshes in " + a.src)
    for o in [o for o in scene.objects if o.type == "MESH" and o not in meshes]:
        bpy.data.objects.remove(o)

    bpy.ops.object.select_all(action="DESELECT")
    for o in meshes:
        o.select_set(True)
    bpy.context.view_layer.objects.active = meshes[0]
    if len(meshes) > 1:
        bpy.ops.object.join()
    obj = bpy.context.view_layer.objects.active
    bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)

    # A fresh, non-overlapping layout for the atlas.
    layer = obj.data.uv_layers.new(name="bake")
    obj.data.uv_layers.active = layer
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="SELECT")
    bpy.ops.uv.smart_project(angle_limit=math.radians(66), island_margin=0.01)
    bpy.ops.object.mode_set(mode="OBJECT")

    if not any(o.type == "LIGHT" for o in scene.objects):
        sun = bpy.data.objects.new("sun", bpy.data.lights.new("sun", "SUN"))
        sun.data.energy = 3.0
        sun.data.angle = math.radians(8)
        sun.rotation_euler = (math.radians(45), 0, math.radians(35))
        scene.collection.objects.link(sun)
    world = bpy.data.worlds.new("sky")
    world.use_nodes = True
    sky = world.node_tree.nodes["Background"]
    sky.inputs["Color"].default_value = (0.6, 0.7, 0.85, 1)
    sky.inputs["Strength"].default_value = 0.7
    scene.world = world

    scene.render.engine = "CYCLES"
    scene.cycles.samples = a.samples

    lit = bpy.data.images.new("lit", a.size, a.size, alpha=False)
    bake(obj, lit, "DIFFUSE", pass_filter={"DIRECT", "INDIRECT", "COLOR"})
    if a.ao > 0:
        ao = bpy.data.images.new("ao", a.size, a.size, alpha=False, is_data=True)
        bake(obj, ao, "AO")
        light = list(lit.pixels)
        dark = list(ao.pixels)
        for i in range(0, len(light), 4):
            k = 1.0 - a.ao * (1.0 - dark[i])
            light[i:i + 3] = [light[i] * k, light[i + 1] * k, light[i + 2] * k]
        lit.pixels = light
    lit.pack()

    # One plain textured material, one UV layer.
    mat = bpy.data.materials.new("baked")
    mat.use_nodes = True
    tex = mat.node_tree.nodes.new("ShaderNodeTexImage")
    tex.image = lit
    bsdf = mat.node_tree.nodes["Principled BSDF"]
    mat.node_tree.links.new(tex.outputs["Color"], bsdf.inputs["Base Color"])
    obj.data.materials.clear()
    obj.data.materials.append(mat)
    for poly in obj.data.polygons:
        poly.material_index = 0
    for other in [u.name for u in obj.data.uv_layers if u.name != "bake"]:
        obj.data.uv_layers.remove(obj.data.uv_layers[other])
    for o in [o for o in scene.objects if o != obj]:
        bpy.data.objects.remove(o)

    bpy.ops.export_scene.gltf(filepath=a.dst, export_format="GLB")
    make_unlit(a.dst)
    print("BAKED", a.dst, f"{a.size}px")


main()
