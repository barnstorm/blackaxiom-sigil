"""Run in Blender's background factory session. Create or revise a workbench."""
import bpy, json, pathlib, sys
root = pathlib.Path(sys.argv[sys.argv.index("--")+1])
source = root / "bench.blend"
changed = "--revise" in sys.argv
if changed:
    bpy.ops.wm.open_mainfile(filepath=str(source))
    bench = next(o for o in bpy.context.scene.objects if "sigil_id" in o)
    bench.name = "Oak joiner's bench"
    bench["marks"] = "coast:oak"
else:
    bpy.ops.wm.read_factory_settings(use_empty=True)
    def timber(name, xyz, size, color, parent=None):
        bpy.ops.mesh.primitive_cube_add(size=1, location=xyz)
        o = bpy.context.object
        o.name, o.dimensions, o.parent = name, size, parent
        bpy.ops.object.transform_apply(location=False,rotation=False,scale=True)
        mat = bpy.data.materials.new(name)
        mat.diffuse_color = (*color,1)
        o.data.materials.append(mat)
        b = o.modifiers.new("Rounded edges","BEVEL")
        b.width, b.segments = 0.009, 3
        return o
    bench = bpy.data.objects.new("Mending bench", None)
    bpy.context.collection.objects.link(bench)
    bench["sigil_id"], bench["marks"] = "bench7", "coast:oak coast:net_repair"
    wood=(0.27,0.12,0.045)
    for x in (-0.72,0.72):
        for y in (-0.26,0.26):
            timber("Leg",(x,y,0.42),(0.11,0.11,0.84),wood,bench)
        timber("Rail",(x,0,0.24),(0.09,0.60,0.1),wood,bench)
    timber("Brace",(0,0,0.24),(1.52,0.07,0.1),wood,bench)
    for i in range(4):
        timber("Board",(0,(i-1.5)*0.18,0.875),(1.8,0.176,0.07),(0.43+i*0.018,0.22,0.09),bench)
    bpy.ops.wm.save_as_mainfile(filepath=str(source))
doc=dict(format="blackaxiom.sigil",format_version=1,package_id="coast:pack",version="1",
         marks=["coast:oak","coast:net_repair","coast:waterfront"],references=[],associations=[])
seen=set()
for o in bpy.context.scene.objects:
    if "sigil_id" not in o: continue
    key=o["sigil_id"]
    if key in seen: raise ValueError("Duplicate persistent asset ID " + key)
    seen.add(key)
    ref=dict(instance_id="art",namespace="asset",local_id=key)
    doc["references"].append(dict(**ref,scope="coast:assets"))
    for mark in o["marks"].split():
        doc["associations"].append(dict(reference=ref,scope="coast:assets",symbol=dict(kind="mark",id=mark)))
(root/"source.json").write_text(json.dumps(doc),encoding="utf8")
bpy.ops.export_scene.gltf(filepath=str(root/("renamed.glb" if changed else "bench.glb")),export_format="GLB",export_extras=True)
