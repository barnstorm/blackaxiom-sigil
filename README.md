# SIGIL

Give an existing object a name other tools can discover. SIGIL stores associations between a NEXUS symbol and a stable reference. A host resolves that reference and checks whether it can be used.

## Try the catalog

The Windows candidate includes `bin/sigil.exe`. From the extracted `blackaxiom-sigil` folder you can skip the build and set `$tool = "../bin/sigil.exe"`. Python 3.9+, PowerShell 7 and Clang are only needed for the packaging exercise. To build from source, place the matching `blackaxiom-nexus` and `blackaxiom-sigil` directories next to one another. Use Rust 1.89 or newer. From the SIGIL directory run the following in PowerShell.

```powershell
cargo build --release --locked
$tool = "./target/release/sigil.exe"
Copy-Item fixtures/coast.json local.json
& $tool find local.json mark coast:net_repair
& $tool attach local.json port placement p1 mark coast:oak coast:local
& $tool labels local.json port placement p1
& $tool detach local.json port placement p1 mark coast:oak coast:local
& $tool export local.json player.json
& $tool find player.json mark coast:net_repair
& $tool pack local.json output
& $tool verify-pack output
```

Expect six matches in the editor, three labels after attaching oak to p1, then five matches in the public export. The inland placement is private. The model and its placements each have their own annotations. Use the [smallest catalog](SPECIFICATION.md#sg01-source-and-canonical-portable-catalog) to start with just one object. Use `register FILE INSTANCE NAMESPACE LOCAL SCOPE` to add another. A domain (instance plus namespace) has one registration owner. Other scopes may contribute labels.

## Runtime

Use a public export for players. Keep the trusted source, checkpoints, backups and editor commands private. A public pack includes the entire declared vocabulary. Never put secrets into a mark or an imported definition. Check the expected catalog hash from your trusted project manifest with `Catalog::pinned` before serving a pack. `verify-pack` checks internal consistency. Whoever controls the directory can replace its manifest.

```rust
use sigil::{Catalog, Discovery, SymbolKind};
let src = include_str!("fixtures/coast.json");
let view = Catalog::parse(src)?.into_public()?;
let places = view.find(SymbolKind::Mark, "coast:net_repair")?;
assert_eq!(places.len(), 5);
# Ok::<(), nexus::NexusError>(())
```

For repeated reads use the borrowing iterators `symbols` and `matching`. The NEXUS `Discovery` interface also works with a game's own provider. `Browse::select` uses a positive list or an explicit instance. Continue while `next` exists, including after an empty page. Replace a bound `Snapshot` on authorization changes. Drop old handles and any host caches as part of revocation. An exported file cannot be revoked remotely.

The [header](include/sigil.h) describes the native read interface. Call `sigil_abi_version()` before opening a catalog. Pass a UTF-8 object or array of objects to `sigil_query`. A bulk call permits up to 4096 requests and 4096 total results. Release successful buffers with `sigil_free`. See [the C client](tests/smoke.c).

## Author and recover

A plain file works for an artist. Use `checkpoint INPUT STATE` before durable multi-edit work. `apply STATE BATCH` takes [this shape](schemas/batch.schema.json). On a lost reply use `status STATE SCOPE ID` or retry exactly the same batch. The revision in an ordinary source file starts at zero each time it opens. Checkpoints carry revisions and receipts across restarts.

Preview a full import with `preview STATE SOURCE SCOPE --complete`. Review the changes and pass the digest to `import STATE SOURCE SCOPE --complete DIGEST`. A changed source or target invalidates that preview. A preview refuses a registration takeover or a replacement over 100,000 edits. Split larger changes into explicit batches and preview the complete source again. Only omit a registration from a complete source when it should be retired. Use explicit batches for partial updates. A replacement that would orphan another owner's work is refused. A trusted editor can retain retired references in a draft and use `Catalog::remap` with each owner's approval.

Keep the previous executable, dependency lock and last verified generation. Pause writers during recovery. Preserve damaged files before copying `.previous` to a new path. Validate the copy, reconcile receipts with acknowledged operations, then republish and verify in isolation. The previous checkpoint can predate a successful write. Never roll back acknowledged edits silently.

## Integration and compatibility

* [Specification](SPECIFICATION.md) and [catalog schema](schemas/catalog.schema.json) describe the portable file. Runtime validation also checks identities, dependencies, ownership and pins.
* [Blender and Godot](examples/art/run.ps1) take `-Blender`, `-Godot` and `-Sigil` executable paths. The script creates a new editable bench and source sidecar in a temporary directory, then reimports a renamed GLB with one fewer mark.
* SCRIBE can author catalogs with `scribe sigil` or Studio. The SDK's `examples/sigil` includes scene, political and factory examples plus an independent reader. Neither is required by the library.
* The matching NEXUS reads v2 and v3 symbol files. Marks require v3. Existing v2 projects retain their encoding. Update exhaustive Rust matches for `SymbolKind::Mark` before upgrading. Keep legacy projects on their previous binaries if they cannot read v3.
* Run `cargo test --locked --all-targets` and `cargo bench --locked --bench catalog`. Set `SIGIL_N` and optionally `SIGIL_SKEW=1` for other sizes. See [verification](verify/release/README.md).
