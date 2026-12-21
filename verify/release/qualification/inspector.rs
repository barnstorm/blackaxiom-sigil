use sigil::*;
use std::{hint::black_box, io::Write, sync::Arc, time::Instant};
fn main() {
    let mut src = String::from(
        r#"{"format":"blackaxiom.sigil","format_version":1,"package_id":"p:pack","version":"1","marks":["m:test","m:edit"],"references":["#,
    );
    use std::fmt::Write as _;
    for i in 0..100000 {
        if i > 0 {
            src.push(',')
        }
        write!(
            src,
            r#"{{"instance_id":"p","namespace":"obj","local_id":"{i}","scope":"p:src"}}"#
        )
        .unwrap();
    }
    src.push_str(r#"],"associations":[]}"#);
    let c = Catalog::parse(&src).unwrap();
    let old = Arc::new(c.clone());
    let mut e = Editor::new(c, 256);
    let r = RecordRef::new("p", "obj", "0").unwrap();
    let k = (SymbolKind::Mark, "m:edit".to_string());
    let mut ts = vec![];
    std::thread::scope(|s| {
        for _ in 0..2 {
            let c = old.clone();
            let ref0 = &r;
            s.spawn(move || {
                for _ in 0..500000 {
                    assert!(black_box(c.symbols(ref0).unwrap().next()).is_none())
                }
            });
        }
        for i in 0..10000 {
            let start = Instant::now();
            let cmd = if i % 2 == 0 {
                Edit::Attach(r.clone(), k.clone())
            } else {
                Edit::Detach(r.clone(), k.clone())
            };
            let receipt = e
                .writer("p:src")
                .unwrap()
                .submit(&Batch {
                    scope: "p:src".into(),
                    expected_revision: i,
                    operation_id: i.to_string(),
                    edits: vec![cmd],
                })
                .unwrap();
            assert_eq!(receipt.changed, 1);
            assert_eq!(
                e.catalog().labels(&r).unwrap().len(),
                usize::from(i % 2 == 0)
            );
            ts.push(start.elapsed().as_nanos());
        }
    });
    ts.sort_unstable();
    println!("100k registrations, sparse, 10k single edits to inspector, two pinned reader threads: p50 {} ns p95 {} ns p99 {} ns worst {} ns",ts[5000],ts[9500],ts[9900],ts[9999]);
    assert!(e.changes(0).is_err());
    let t = Instant::now();
    let view = e.catalog().clone();
    println!(
        "snapshot after gap {:?} revision {}",
        t.elapsed(),
        e.revision()
    );
    let t = Instant::now();
    let data = nexus::json::encode(&e.checkpoint());
    let path = std::env::temp_dir().join(format!("sigil-stress-{}.json", std::process::id()));
    let mut file = std::fs::File::create_new(&path).unwrap();
    file.write_all(data.as_bytes()).unwrap();
    file.sync_all().unwrap();
    drop(file);
    println!(
        "checkpoint encode + durable flush {} bytes {:?}",
        data.len(),
        t.elapsed()
    );
    let t = Instant::now();
    let restored = Editor::restore(
        &nexus::json::parse(&std::fs::read_to_string(&path).unwrap()).unwrap(),
        256,
    )
    .unwrap();
    println!("read + integrity + restore {:?}", t.elapsed());
    assert_eq!(view.hash(), restored.catalog().hash());
    assert_eq!(restored.revision(), 10000);
    std::fs::remove_file(path).unwrap();
}
