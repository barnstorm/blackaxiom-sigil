extends SceneTree
var cli: String
var catalog: String

func call_tool(args: Array) -> Variant:
    var result: Array = []
    var cmd = [args.pop_front(), catalog]
    cmd.append_array(args)
    var code = OS.execute(cli, cmd, result, true)
    if code != 0:
        push_error(str(result))
        return null
    return JSON.parse_string("".join(result))

func run() -> bool:
    var args = OS.get_cmdline_user_args()
    cli = args[0]
    catalog = args[1]
    var gltf = GLTFDocument.new()
    var state = GLTFState.new()
    if gltf.append_from_file(args[2],state) != OK: return false
    var model = gltf.generate_scene(state)
    if model == null: return false
    root.add_child(model)
    var ids = []
    for obj in state.json.nodes:
        if obj.get("extras",{}).has("sigil_id"):
            ids.append(obj.extras.sigil_id)
    if ids != ["bench7"]: return false
    var initial = args[3] == "initial"
    var matches = call_tool(["find","mark","coast:net_repair"])
    if matches == null or matches.size() != (1 if initial else 2): return false
    var asset = call_tool(["labels","art","asset",ids[0]])
    if asset == null or asset.size() != (2 if initial else 1): return false
    for id in ["p1","p2"]:
        var placement = model.duplicate()
        placement.position.x = -1 if id == "p1" else 1
        placement.set_meta("local_id",id)
        placement.set_meta("asset_id",ids[0])
        root.add_child(placement)
        if initial:
            if call_tool(["register","port","placement",id,"coast:scene"]) == null: return false
            if call_tool(["attach","port","placement",id,"mark","coast:net_repair","coast:scene"]) == null: return false
            if id=="p1" and call_tool(["attach","port","placement",id,"mark","coast:waterfront","coast:scene"]) == null: return false
        var labels = call_tool(["labels","port","placement",placement.get_meta("local_id")])
        if labels == null or labels.size() != (2 if id=="p1" else 1): return false
        print(args[3]," ",ids[0]," ",id," ",labels)
    return true

func _initialize() -> void:
    var ok = run()
    if ok: print("SIGIL_ART_OK")
    quit(0 if ok else 1)
