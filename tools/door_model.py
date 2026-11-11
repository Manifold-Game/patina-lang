"""Write the stand-in door model for the Patina test mods: an original, generated glTF.

`tests/mods/test-patina/assets/test/models/props/door.glb`: a door leaf one block wide
and two high, hung on a node named `hinge` at its left edge, so turning the `hinge`
part (`entity.model.part("hinge").turn(...)`) swings the leaf about the hinge's yaw
axis. Nodes: `door` (the root) > `hinge` (a joint at x = -0.5) and `leaf` (the mesh,
skinned wholly to `hinge`, so it moves with the joint). The leaf is a box 1 x 2 x 0.125
centred on the door, in one colour.

Run from the repository root: `python tools/door_model.py`.
"""

import json
import struct
from pathlib import Path

OUT = Path("tests/mods/test-patina/assets/test/models/props/door.glb")

W, H, D = 1.0, 2.0, 0.125


def box():
    """Positions, normals and indices of a box spanning x 0..W, y 0..H, z -D/2..D/2."""
    x0, x1, y0, y1, z0, z1 = -W / 2, W / 2, 0.0, H, -D / 2, D / 2
    faces = [
        ((0, 0, 1), [(x0, y0, z1), (x1, y0, z1), (x1, y1, z1), (x0, y1, z1)]),
        ((0, 0, -1), [(x1, y0, z0), (x0, y0, z0), (x0, y1, z0), (x1, y1, z0)]),
        ((1, 0, 0), [(x1, y0, z1), (x1, y0, z0), (x1, y1, z0), (x1, y1, z1)]),
        ((-1, 0, 0), [(x0, y0, z0), (x0, y0, z1), (x0, y1, z1), (x0, y1, z0)]),
        ((0, 1, 0), [(x0, y1, z1), (x1, y1, z1), (x1, y1, z0), (x0, y1, z0)]),
        ((0, -1, 0), [(x0, y0, z0), (x1, y0, z0), (x1, y0, z1), (x0, y0, z1)]),
    ]
    pos, nrm, uv, idx = [], [], [], []
    for n, quad in faces:
        base = len(pos)
        for i, p in enumerate(quad):
            pos.append(p)
            nrm.append(n)
            uv.append([(0, 1), (1, 1), (1, 0), (0, 0)][i])
        idx += [base, base + 1, base + 2, base, base + 2, base + 3]
    return pos, nrm, uv, idx


def main():
    pos, nrm, uv, idx = box()
    blob = b"".join(struct.pack("<3f", *p) for p in pos)
    n_off = len(blob)
    blob += b"".join(struct.pack("<3f", *n) for n in nrm)
    uv_off = len(blob)
    blob += b"".join(struct.pack("<2f", *t) for t in uv)
    j_off = len(blob)
    blob += b"".join(struct.pack("<4B", 0, 0, 0, 0) for _ in pos)
    w_off = len(blob)
    blob += b"".join(struct.pack("<4f", 1.0, 0.0, 0.0, 0.0) for _ in pos)
    ibm_off = len(blob)
    # The inverse of the hinge's bind transform (a translation by -W/2): column-major.
    blob += struct.pack("<16f", 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, W / 2, 0, 0, 1)
    i_off = len(blob)
    blob += b"".join(struct.pack("<H", i) for i in idx)
    while len(blob) % 4:
        blob += b"\0"
    gltf = {
        "asset": {"version": "2.0", "generator": "patina-lang tools/door_model.py"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [
            {"name": "door", "children": [1, 2]},
            {"name": "hinge", "translation": [-W / 2, 0.0, 0.0]},
            {"name": "leaf", "mesh": 0, "skin": 0},
        ],
        "meshes": [
            {
                "name": "leaf",
                "primitives": [
                    {
                        "attributes": {
                            "POSITION": 0,
                            "NORMAL": 1,
                            "TEXCOORD_0": 2,
                            "JOINTS_0": 4,
                            "WEIGHTS_0": 5,
                        },
                        "indices": 3,
                        "material": 0,
                    }
                ],
            }
        ],
        "skins": [{"joints": [1], "inverseBindMatrices": 6, "skeleton": 1}],
        "materials": [
            {
                "name": "door",
                "pbrMetallicRoughness": {
                    "baseColorFactor": [0.55, 0.36, 0.2, 1.0],
                    "metallicFactor": 0.0,
                    "roughnessFactor": 0.9,
                },
            }
        ],
        "buffers": [{"byteLength": len(blob)}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": n_off, "target": 34962},
            {"buffer": 0, "byteOffset": n_off, "byteLength": uv_off - n_off, "target": 34962},
            {"buffer": 0, "byteOffset": uv_off, "byteLength": j_off - uv_off, "target": 34962},
            {"buffer": 0, "byteOffset": i_off, "byteLength": len(idx) * 2, "target": 34963},
            {"buffer": 0, "byteOffset": j_off, "byteLength": w_off - j_off, "target": 34962},
            {"buffer": 0, "byteOffset": w_off, "byteLength": ibm_off - w_off, "target": 34962},
            {"buffer": 0, "byteOffset": ibm_off, "byteLength": 64},
        ],
        "accessors": [
            {
                "bufferView": 0,
                "componentType": 5126,
                "count": len(pos),
                "type": "VEC3",
                "min": [-W / 2, 0.0, -D / 2],
                "max": [W / 2, H, D / 2],
            },
            {"bufferView": 1, "componentType": 5126, "count": len(nrm), "type": "VEC3"},
            {"bufferView": 2, "componentType": 5126, "count": len(uv), "type": "VEC2"},
            {"bufferView": 3, "componentType": 5123, "count": len(idx), "type": "SCALAR"},
            {"bufferView": 4, "componentType": 5121, "count": len(pos), "type": "VEC4"},
            {"bufferView": 5, "componentType": 5126, "count": len(pos), "type": "VEC4"},
            {"bufferView": 6, "componentType": 5126, "count": 1, "type": "MAT4"},
        ],
    }
    js = json.dumps(gltf, separators=(",", ":")).encode()
    while len(js) % 4:
        js += b" "
    out = struct.pack("<III", 0x46546C67, 2, 12 + 8 + len(js) + 8 + len(blob))
    out += struct.pack("<II", len(js), 0x4E4F534A) + js
    out += struct.pack("<II", len(blob), 0x004E4942) + blob
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_bytes(out)
    print(f"wrote {OUT} ({len(out)} bytes)")


if __name__ == "__main__":
    main()
