#!/usr/bin/env python3
"""Cook a MaterialCraft material into the maps `sculta-gamedev --texture` reads.

    python tools/lrd/material_maps.py brick.sbs out/brick --size 1024
    sculta-gamedev compile wall.sculta --out wall.glb --texture stone=out/brick

MaterialCraft writes occlusion, roughness and metallic as separate images; glTF
wants them packed into one (R, G, B), which needs Pillow. Set MATERIALCRAFT_CLI
if materialcraft-cli is not on PATH.
"""

import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

from PIL import Image


def find_cli():
    cli = os.environ.get("MATERIALCRAFT_CLI") or shutil.which("materialcraft-cli")
    if not cli:
        sys.exit("materialcraft-cli not found: add it to PATH or set MATERIALCRAFT_CLI")
    return cli


def pack_orm(folder):
    """Writes <name>_orm.png from whichever of the three maps exist."""
    found = {}
    for key in ("ambientocclusion", "roughness", "metallic"):
        hits = sorted(folder.glob(f"*{key}.png"))
        if len(hits) > 1:
            sys.exit(f"{folder} holds several {key} maps; use a folder per material")
        if hits:
            found[key] = hits[0]
    if not found:
        return None
    size = Image.open(next(iter(found.values()))).size
    # Missing channels: unoccluded, fully rough, not metal.
    channels = [
        Image.open(found[key]).convert("L").resize(size) if key in found else Image.new("L", size, fill)
        for key, fill in (("ambientocclusion", 255), ("roughness", 255), ("metallic", 0))
    ]
    first = next(iter(found))
    out = folder / f"{found[first].stem[:-len(first)]}orm.png"
    Image.merge("RGB", channels).save(out)
    return out


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("source", help=".sbs, .mcraft, .mcmat or 'sample'")
    parser.add_argument("out", type=Path, help="folder for this one material")
    parser.add_argument("--size", default="1024")
    parser.add_argument("--set", action="append", default=[], metavar="ID=VALUE", help="graph input")
    args = parser.parse_args()

    command = [find_cli(), "export", args.source, str(args.out), "--profile", "maps",
               "--normal-format", "opengl", "--size", args.size]
    for value in args.set:
        command += ["--set", value]
    subprocess.run(command, check=True)
    print(f"packed {pack_orm(args.out)}")


if __name__ == "__main__":
    main()
