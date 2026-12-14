"""Generates the Sculta sources for the Colossus legs (two looks) and the five horizon-strider bodies,
runs sculta on each, and writes the GLBs into assets/colossus and assets/striders.
    python tools/sculta/build_walkers.py   (from hollow_frames/; SCULTA env var overrides the exe)"""
import os, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__)); ROOT = os.path.abspath(os.environ.get("OUT_ROOT", os.path.join(HERE, "out")))
SCULTA = os.environ.get("SCULTA", "sculta")
SRC = os.path.join(HERE, "src"); os.makedirs(SRC, exist_ok=True)
THIGH, SHIN = 37.5, 43.5

def mat(name, c, m=0.5, r=0.5): return '| mat("%s", color=(%.3f,%.3f,%.3f), metallic=%.2f, roughness=%.2f)' % (name, *c, m, r)
def box(x, y, z, at, extra=""):
    if "rot(" in extra: return "box(%g,%g,%g)%s | move(%g,%g,%g)" % (x, y, z, extra, *at)
    return "box(%g,%g,%g, at=(%g,%g,%g))%s" % (x, y, z, *at, extra)
def cylz(r, h, at, axis="z"):
    rot = {"z": "", "y": " | rot(90,0,0)", "x": " | rot(0,90,0)"}[axis]
    return "cyl(%g, %g)%s | move(%g,%g,%g)" % (r, h, rot, *at)
def union(parts): return "union([" + ",\n  ".join(parts) + "])"
def group(name, parts, material): return "%s = %s\n  %s\n" % (name, union(parts), material)

def leg(look):
    M = look == "meridian"
    steel = (0.2, 0.21, 0.23) if M else (0.07, 0.07, 0.08)
    arm = (0.36, 0.2, 0.12) if M else (0.12, 0.1, 0.1)
    band = (0.62, 0.32, 0.1) if M else (0.5, 0.06, 0.05)
    glow = (1.0, 0.66, 0.3) if M else (1.0, 0.16, 0.08)
    thigh, shin = [], []
    # ---- thigh: origin at hip, down -Z
    t = [group("housing", [box(6, 5.2, 33, (0, 0, -19.5), " | bevel(vertical, 0.5, segs=2)")], mat("leg", steel, 0.55, 0.5))]
    plates = [box(0.9, 6.4, 26, (s * 3.3, 0, -18), " | bevel(vertical, 0.3, segs=2)") for s in (1, -1)]
    for i in range(6):  # riveted overlapping armour courses
        plates.append(box(1.1, 7.0, 3.6, (s := 3.6, 0, -6.5 - i * 4.7)))
        plates.append(box(1.1, 7.0, 3.6, (-3.6, 0, -6.5 - i * 4.7)))
    t.append(group("armor", plates, mat("armor", arm, 0.4 if M else 0.7, 0.8 if M else 0.4)))
    t.append(group("band", [box(7.6, 7, 12, (0, 0, -17), " | bevel(vertical, 0.4, segs=2)"), box(7.2, 6.6, 1.4, (0, 0, -4)), box(7.2, 6.6, 1.4, (0, 0, -33))], mat("band", band, 0.2, 0.7)))
    t.append(group("joint", [cylz(5, 8.4, (0, 0, 0), "y"), cylz(4.6, 9, (0, 0, -37.5), "y"), cylz(2.2, 9.8, (0, 0, 0), "y"),
        cylz(1.4, 10.2, (0, 0, -37.5), "y")] + [cylz(0.5, 0.9, (5 * __import__("math").cos(a), 4.7, 5 * __import__("math").sin(a)), "y") for a in [i * 0.785 for i in range(8)]], mat("joint", (0.11, 0.115, 0.12), 0.7, 0.45)))
    t.append(group("ram", [cylz(1.0, 30, (4.6, -1.6, -20)), cylz(1.0, 30, (4.6, 1.6, -20)), cylz(1.5, 16, (4.6, -1.6, -9)), cylz(1.5, 16, (4.6, 1.6, -9)),
        cylz(0.45, 28, (-4.4, -1.2, -19)), cylz(0.45, 28, (-4.4, 1.2, -19))], mat("ram", (0.45, 0.47, 0.5), 0.9, 0.3)))
    land = [box(9.4, 8.6, 0.3, (0, 0, -7 - n * 5.6)) for n in range(5)] + [box(5, 0.6, 30, (0, s * 3.4, -19)) for s in (1, -1)]
    if M:  # lashed salvage: a rail wheel on the knee, pipe runs, tank
        land += [cylz(3.0, 1.0, (0, 5.2, -37.5), "y"), cylz(0.6, 30, (-3.2, 4.4, -19)), cylz(0.6, 30, (-1.6, 4.4, -19)), cylz(2.0, 8, (-3.0, -4.4, -26))]
    else:  # spikes and hanging chain
        for i in range(7):
            land.append(box(0.9, 0.9, 4.5, (3.0 - 1.0 * (i % 2), 3.2 * (1 if i % 2 else -1), -5 - i * 4.4), ""))
            land.append(box(1.3, 1.3, 1.3, (-3.9, 0.0, -5 - i * 4.4), " | rot(45,45,0)"))
    t.append(group("dark", land, mat("dark", (0.11, 0.115, 0.12), 0.7, 0.5)))
    t.append(group("lit", [box(0.2, 1.0, 1.2, (-4.0, 1.6 - i * 0.7, -9 - i * 5.6)) for i in range(4)], mat("lit", glow, 0.0, 0.4)))
    thigh = "".join(t)
    # ---- shin: origin at the knee, down -Z, foot below the ankle
    s = [group("leg", [box(4.5, 4.2, 40.5, (0, 0, -22), " | bevel(vertical, 0.45, segs=2)")], mat("leg", steel, 0.55, 0.5))]
    s.append(group("armor", [box(1.0, 5.2, 7.0, (sx * 2.7, 0, -8 - i * 7.2)) for i in range(5) for sx in (1, -1)], mat("armor", arm, 0.4 if M else 0.7, 0.8 if M else 0.4)))
    s.append(group("band", [box(6.8, 1.2, 18, (0, sz * 2.9, -18)) for sz in (1, -1)] + [box(6.4, 6, 2, (0, 0, -6)), box(5.8, 5.4, 2, (0, 0, -36))], mat("band", band, 0.2, 0.7)))
    s.append(group("joint", [cylz(4.6, 9, (0, 0, 0), "y"), cylz(3.6, 6.6, (0, 0, -43.5), "y"), cylz(7.5, 3.0, (0, 0, -47)), cylz(5.4, 1.2, (0, 0, -45.6))], mat("joint", (0.11, 0.115, 0.12), 0.7, 0.45)))
    s.append(group("ram", [cylz(0.7, 34, (-3, -1.3, -23)), cylz(0.7, 34, (-3, 1.3, -23)), cylz(1.1, 14, (3.1, 0, -12)), cylz(0.5, 26, (3.1, 0, -30))], mat("ram", (0.45, 0.47, 0.5), 0.9, 0.3)))
    sl = [box(6.4, 7.6, 0.22, (0, 0, -8 - n * 5.4)) for n in range(6)]
    if not M: sl += [box(0.9, 0.9, 5, (sx * 2.6, 0, -14 - i * 7), "") for i in range(4) for sx in (1, -1)]
    s.append(group("dark", sl, mat("dark", (0.11, 0.115, 0.12), 0.7, 0.5)))
    claws = [box(3.0, 1.6, 4.0, (10, 0, -48.8), " | rot(0,25,0)"), box(3.0, 1.6, 4.0, (-10, 0, -48.8), " | rot(0,-25,0)"),
             box(1.6, 3.0, 4.0, (0, 10, -48.8), " | rot(-25,0,0)"), box(1.6, 3.0, 4.0, (0, -10, -48.8), " | rot(25,0,0)")]
    s.append(group("foot", [box(18, 3.8, 2, (0, 0, -47.8)), box(3.8, 18, 2, (0, 0, -47.8))] + claws, mat("foot", steel, 0.55, 0.5)))
    s.append(group("lit", [box(1.0, 1.0, 0.3, (sx * 2.3, 2.15, -4)) for sx in (1, -1)], mat("lit", glow, 0.0, 0.4)))
    return thigh, "".join(s)

def strider(kind):
    """Bodies in the original strider's units: head at +X, hip at the origin, ~+-60 long. Unshaded in game, so
    only the silhouette matters; z-up in Sculta."""
    P = []
    def part(parts): P.append(union(parts))
    if kind == "gantry":   # crane: tall narrow cab on a boxy carriage, long boom with a hanging hook
        part([box(40, 22, 30, (0, 0, 10)), box(26, 18, 40, (-4, 0, 48)), box(12, 14, 16, (22, 0, 62)),
              box(110, 4, 5, (50, 0, 74), " | rot(0,-10,0)"), box(4, 4, 80, (102, 0, 44)), box(10, 10, 4, (102, 0, 4)),
              box(60, 3, 3, (-40, 0, 76), " | rot(0,20,0)"), box(20, 20, 8, (-48, 0, 66))])
    elif kind == "cathedral":  # nave on a stilted undercroft, pinnacle spires and a flying-buttress fringe
        part([box(70, 28, 26, (0, 0, 6)), box(30, 24, 40, (-14, 0, 40))] +
             [cylz(2.4, 60 + 14 * (i % 3), (-30 + i * 10, (-1) ** i * 11, 26 + 30)) for i in range(8)] +
             [box(3, 3, 80, (6, 0, 66)), box(1.4, 40, 1.4, (6, 0, 94))] + [box(2, 2, 40, (x, y, 30), " | rot(%d,0,0)" % (25 * (1 if y > 0 else -1))) for x in (-24, 0, 24) for y in (-22, 22)])
    elif kind == "reaper":  # tiny hunched torso, long neck forward, scythe claws
        part([box(22, 14, 16, (0, 0, 6)), box(5, 5, 60, (18, 0, 36), " | rot(0,18,0)"), box(14, 10, 10, (34, 0, 70)),
              box(4, 4, 70, (-4, 0, 60), " | rot(0,-25,0)")] + [box(4, 3, 48, (40 + i * 3, i * 10, 50 - 4 * abs(i)), " | rot(0,%d,0)" % (28 + 8 * i)) for i in (-1, 0, 1)])
    elif kind == "tower":  # cooling-tower chassis, chimney stack and exhaust plume rods
        part([cylz(30, 36, (0, 0, 14)), cylz(22, 50, (0, 0, 52)), cylz(14, 40, (0, 0, 98)), cylz(7, 55, (-6, 0, 140)), cylz(3, 28, (14, 0, 120))] +
             [cylz(0.8, 40 + 6 * i, (-6 + i * 1.2, i * 2 - 4, 190 + 5 * i)) for i in range(5)] + [box(30, 8, 6, (20, 0, 4)), box(14, 40, 4, (0, 0, 78))])
    else:  # "spider": flat disc body with a dish array and a stinger tail
        part([cylz(40, 10, (0, 0, 0)), cylz(24, 14, (0, 0, 12)), cylz(30, 2, (22, 0, 34), "x") if False else cylz(18, 2, (24, 0, 30)),
              box(50, 5, 5, (-58, 0, 12), " | rot(0,-20,0)"), box(44, 5, 5, (-67, 0, 37), " | rot(0,50,0)"), box(10, 10, 10, (-50, 0, 53))] +
             [box(4, 4, 34, (x, y, 22), " | rot(%d,0,0)" % (-30 * (1 if y > 0 else -1))) for x in (6, 20, 34) for y in (-12, 12)])
    return "body = " + P[0] + "\n  " + mat("body", (0.2, 0.2, 0.2), 0.3, 0.7) + "\n"


# ---- hull dressing: game hull coordinates (underside y=0, deck y=9, head +X), mapped to Sculta's z-up
def gp(x, y, z): return (x, -z, y)
def gb(sx, sy, sz, at, rot=""):  # box sized in game axes
    return box(sx, sz, sy, gp(*at), rot)
def gc(r, h, at, axis="y"):  # cylinder along a game axis
    a = {"y": "z", "x": "x", "z": "y"}[axis]
    return cylz(r, h, gp(*at), a)
def gs(r, at): return "sphere(%g) | move(%g,%g,%g)" % (r, *gp(*at))
DECK = 9.0

def dressing(look):
    import math
    M = look == "meridian"
    st = (0.2, 0.21, 0.23); dk = (0.11, 0.115, 0.12)
    rust = (0.36, 0.2, 0.12) if M else (0.1, 0.085, 0.085)
    acc = (0.62, 0.32, 0.1) if M else (0.5, 0.05, 0.04)
    glow = (1.0, 0.66, 0.3) if M else (1.0, 0.14, 0.06)
    out = []
    # bucket wheel / grinder wheel on the jaw
    wheel = [gc(9.0, 1.6, (53, DECK + 0.0, 0), "x"), gc(2.6, 3.2, (53, DECK, 0), "x")]
    for i in range(14):
        a = i / 14 * math.tau
        wheel.append(gb(2.2, 3.4 if M else 5.0, 1.4, (53, DECK + math.sin(a) * 9.4, math.cos(a) * 9.4), " | rot(%d,0,0)" % round(math.degrees(a))))
    for i in range(7):
        a = i / 7 * math.tau
        wheel.append(gb(1.0, 0.8, 8.4, (53, DECK + math.sin(a) * 4.7, math.cos(a) * 4.7), " | rot(%d,0,0)" % round(math.degrees(a) + 90)))
    out.append(group("wheel", wheel, mat("wheel", st if M else dk, 0.7, 0.45)))
    out.append(group("wheel_hub", [gc(1.6, 4.4, (53, DECK, 0), "x"), gs(1.8, (55, DECK, 0))], mat("hub", glow, 0.0, 0.4)))
    # stacks (cantilevered outside the rails) with flared caps
    stacks = []
    for sz in (1, -1):
        for x in (-24, -8, 8, 24):
            h = 30 + (x % 7)
            stacks += [gc(1.5, h, (x, DECK + h / 2 - 8, sz * 25.5)), gc(2.1, 1.6, (x, DECK + h - 8, sz * 25.5)),
                       gb(2.4, 0.8, 4.2, (x, DECK - 6, sz * 24.2)), gb(0.8, 8, 0.8, (x, DECK - 9, sz * 23.8), " | rot(%d,0,0)" % (sz * 30))]
    out.append(group("stacks", stacks, mat("stack", rust, 0.5, 0.8)))
    out.append(group("stack_glow", [gc(1.2, 0.5, (x, DECK + 30 + (x % 7) - 8, sz * 25.5)) for sz in (1, -1) for x in (-24, -8, 8, 24)], mat("stack_glow", glow, 0.0, 0.4)))
    if M:  # wind turbine on the tail, solar rafts on the roofs, tank farm and lifeboats beneath
        tur = [gc(0.9, 80, (-39, DECK + 40, 0)), gc(1.6, 4, (-37, DECK + 80, 0), "x"), gb(5, 1.2, 5, (-39, DECK + 0.6, 0))]
        for i in range(3):
            a = i * 120 + 20
            tur.append(gb(0.6, 22, 2.4, (-34.5, DECK + 80 + 11 * math.cos(math.radians(a)), 11 * math.sin(math.radians(a))), " | rot(%d,0,0)" % (a - 90 + 90)))
        out.append(group("turbine", tur, mat("turbine", (0.75, 0.74, 0.7), 0.3, 0.6)))
        sol = [(-14 + i * 8, DECK + 40 + (i % 2) * 4, (-1) ** i * 6) for i in range(5)]
        out.append(group("solar", [gb(7, 0.3, 4.2, a, " | rot(0,-18,0)") for a in sol], mat("solar", (0.1, 0.18, 0.3), 0.8, 0.2)))
        out.append(group("solar_masts", [gb(0.4, a[1] - DECK - 4, 0.4, (a[0], DECK + 2 + (a[1] - DECK - 4) / 2 - 0.2, a[2])) for a in sol], mat("mast", dk, 0.7, 0.5)))
        out.append(group("tanks", [gs(3.6, (-24 + i * 12, -1.0, (-1) ** i * 8)) for i in range(5)] + [gb(0.8, 4, 0.8, (-24 + i * 12, 2, (-1) ** i * 8)) for i in range(5)], mat("tank", (0.17, 0.3, 0.31), 0.5, 0.6)))
        out.append(group("boats", [gb(8, 2, 2.6, (x, DECK - 5, sz * 25.6)) for sz in (1, -1) for x in (-30, 0, 30)] + [gb(0.5, 3.2, 3.0, (x + dx, DECK - 2.6, sz * 24.2)) for sz in (1, -1) for x in (-30, 0, 30) for dx in (-3, 3)], mat("boat", acc, 0.2, 0.7)))
    else:  # mortars, spikes, horns, banners, wrecking ball
        mort = []
        for x in (30, 12):
            for sz in (1, -1):
                ry = DECK + (15.5 if x == 30 else 14.5); mort += [gc(3.4, 3.0, (x, ry, sz * 10)), gb(1.9, 11, 1.9, (x + 2.6, ry + 6.0, sz * 10), " | rot(0,-28,0)"), gb(2.6, 1.2, 2.6, (x + 5.2, ry + 11.2, sz * 10))]
        out.append(group("mortars", mort, mat("mortar", st, 0.7, 0.45)))
        out.append(group("spikes", [gb(0.9, 6.0, 0.9, (-40 + i * 3.2, DECK - 2.5, sz * 24.0), " | rot(%d,0,0)" % (sz * 62)) for sz in (1, -1) for i in range(26)], mat("spike", (0.07, 0.07, 0.08), 0.8, 0.35)))
        out.append(group("horns", [gb(3.2, 18, 3.2, (38, DECK + 14 + 8.5, sz * 12.1), " | rot(%d,0,0)" % (sz * 20)) for sz in (1, -1)] +
                         [gb(2.2, 9, 2.2, (38, DECK + 14 + 21.0, sz * 19.5), " | rot(%d,0,0)" % (sz * 55)) for sz in (1, -1)], mat("horn", (0.13, 0.12, 0.12), 0.5, 0.6)))
        out.append(group("banners", [gb(0.15, 10, 5, (-30 + i * 20, DECK + 17, sz * 21)) for i in range(4) for sz in (1, -1)] + [gc(0.3, 24, (-30 + i * 20, DECK + 12, sz * 21)) for i in range(4) for sz in (1, -1)], mat("banner", (0.4, 0.04, 0.03), 0.0, 0.9)))
        out.append(group("chains", [gc(0.3, 14, (-43.5 - (i % 2) * 0.6, DECK - 3 - 7, -3 + i * 1.5)) for i in range(5)] + [gs(4.0, (-44, DECK - 3 - 16, 0))], mat("chain", dk, 0.8, 0.5)))
        out.append(group("jaw_teeth", [gb(1.6, 6, 1.4, (47.4, DECK - 4, -8 + i * 2.7), " | rot(0,12,0)") for i in range(7)], mat("tooth", (0.55, 0.53, 0.5), 0.3, 0.6)))
    return "".join(out)

jobs = []
for look in ("meridian", "tithe"):
    th, sh = leg(look)
    jobs += [("colossus_%s_thigh" % look, th, "colossus"), ("colossus_%s_shin" % look, sh, "colossus"), ("colossus_%s_hull" % look, dressing(look), "colossus")]
for k in ("gantry", "cathedral", "reaper", "tower", "spider"):
    jobs.append(("strider_" + k, strider(k), "striders"))
for name, text, folder in jobs:
    p = os.path.join(SRC, name + ".sculta"); open(p, "w").write(text)
    out = os.path.join(ROOT, "assets", folder); os.makedirs(out, exist_ok=True)
    r = subprocess.run([SCULTA, "eval", "--scene", "--out", os.path.join(out, name + ".glb"), "--render", os.path.join(SRC, name + ".png"), p], capture_output=True, text=True)
    print(name, "OK" if r.returncode == 0 else "FAIL\n" + r.stdout[-400:] + r.stderr[-600:])
