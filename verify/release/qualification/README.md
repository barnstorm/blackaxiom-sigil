# Windows qualification

Same Windows reference machine as [the first measurements](../README.md), NTFS on AMD-RAID Array 1. These measurements cover the trusted local editor and immutable reader. Run `python verify/budgets.py` to check the saved thresholds, run counts and seven synthetic failures. Raw times below are local observations.

| Probe | Observations |
|---|---|
| [Canonical package on disk](disk.txt) | 100k registrations, 800k contributions. Five uniform and five skewed launches. Windows unbuffered reads through first lookup took 0.935–1.542 s and warm reads 0.985–1.404 s. Each launch verifies the resulting hash. FILE_FLAG_NO_BUFFERING bypasses the OS file cache. The controller may still cache data. |
| [Warm operations](warm-new.txt) | Across ten runs, worst p95 was 0.2 µs for eight labels, 0.3 µs for 32 matches, 13.4 µs for a filtered intersection and 0.409 ms for 100 edits. Single-key reads allocated nothing. |
| [Retained snapshots](pins.txt) | Five runs at 1M registrations and 8M contributions. Live Rust allocations were 317 MB steady and peaked at 480 MB with one prior view held, 1.51× steady. Five old views raised the peak to 1,133 MB. Dropping them returned live allocations to 317 MB. This measures allocated layouts and excludes allocator overhead. Keep one prior generation when possible. |
| [Initial import](bulk-before.txt) and [revised import](bulk-after.txt) | One initial run and five revised runs. Each applied 500,400 changes to a popular symbol, retried every batch and checked exact restoration. Each revised run took 1.80–1.95 s including retries. Two complete-source previews per run each changed 50,040 rows. Initial previews took 2.59–3.08 s. Revised previews took 0.46–1.01 s with median 0.516 s. The editor compares ordered records directly and merges dense posting changes. Times exclude persistence. |
| [Inspector and durable checkpoint](inspection.txt) | 100k sparse rows, 10k single edits and two readers. Edit to label p95 was 3.6 µs. Encoding and syncing the 8.7 MB checkpoint took 285 ms, read and restore 507 ms. |
| [Studio](studio-draw.txt) | Five new blank projects in headless Edge, one mark, one reference. 60 undo and 60 redo actions. Click to updated drawer after two animation frames had nearest-rank p95 of 113.4 and 116.7 ms. Includes the local server. This measures the browser rendering cycle on a small project. |
| [Scale](scale.txt) | Five pairs of 1k and 100k catalogs. 32 results, duplicate owners, private-only contribution and unmarked rows. A filtered query exhausted 50k candidates within 61 inspections per page. |

## Reproduce

Run each command in the SIGIL checkout with the pinned NEXUS sibling. Use five independent launches. Set SIGIL_N to 100000. Run disk and catalog with SIGIL_SKEW unset, then set to 1.

```powershell
$env:SIGIL_PROBE='disk'
cargo bench --locked --bench qualification
cargo bench --locked --bench catalog
$env:SIGIL_PROBE='bulk'
cargo bench --locked --bench qualification
cargo bench --locked --bench pinned
python verify/studio.py --scribe $scribe --sigil $sigil --cycles 12
```

For the two supplemental probes, copy [inspector.rs](inspector.rs) and [scale.rs](scale.rs) to the examples directory of a disposable extracted copy. Use `cargo run --release --locked --example inspector` and `cargo run --release --locked --example scale -- 100000` with both input sizes.

## Restore rehearsal

Use `python verify/rollback.py PREVIOUS_EXTRACTED NEW_EXTRACTED` with two different compatible Windows distributions. The drill verifies their checksums, commits a local change and an import, damages the checkpoint and pack in a temporary directory, restores the old generation, and reconciles both acknowledgments using the older binary. It compares revisions, public and private hashes, independent reader output, and placement labels before allowing recovery. The drill models data loss after a write. Power interruption and device failure remain hardware-specific.
