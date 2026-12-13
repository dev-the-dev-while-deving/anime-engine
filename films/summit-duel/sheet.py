"""Render the pose library as a contact sheet: python3 sheet.py [front|side] [vrm] [poses...]"""
import json, subprocess, sys
from poses import POSES, to_kalaa
view = sys.argv[1] if len(sys.argv) > 1 else "front"
vrm = sys.argv[2] if len(sys.argv) > 2 else "vroid-sample.vrm"
names = sys.argv[3:] or list(POSES)
objs = [{"name": "ground", "mesh": "plane", "scale": [80, 1, 80], "material": {"color": "#e6e8f0", "shade": "#aab0c8", "line_width": 0}}]
for i, n in enumerate(names):
    p = dict(POSES[n]); root = p.pop("root", [0, 0, 0])
    x = (i - (len(names) - 1) / 2) * 1.7
    yaw = 0 if view == "front" else 90
    objs.append({"name": n, "mesh": {"gltf": f"../../samples/{vrm}"}, "position": [x + root[0], root[1], root[2]], "rotation_deg": [0, yaw, 0], "plant": 0.0, "pose": to_kalaa(p)})
    objs.append({"name": n + "_sw", "mesh": "sword", "attach": {"to": n, "joint": "rightHand"}, "position": [-0.07, -0.01, 0.0], "rotation_deg": [0, 0, 90],
                 "material": {"color": "#ffffff", "shade": "#8d9ab8", "line_width": 1.2}})
w = len(names) * 1.7
shot = {"style": {"preset": "tv-anime", "key_azimuth_deg": 60 if view == "front" else 120}, "camera": {"eye": [0, 1.0, w * 0.75 + 1.5], "target": [0, 0.85, 0], "fov_deg": 45}, "objects": objs}
json.dump(shot, open("/tmp/sheet.json", "w"))
subprocess.run(["cp", "/tmp/sheet.json", "sheet.json"])
subprocess.run(["../../target/release/kalaa", "render", "sheet.json", "-o", f"../../out/sheet-{view}-{names[0]}.png", "--width", "1600", "--height", "620", "--scale", "1"], check=True)
subprocess.run(["rm", "sheet.json"])
