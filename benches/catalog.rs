use sigil::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::{fmt::Write, hint::black_box, time::Instant};
struct Meter;
static ALLOCS: AtomicUsize = AtomicUsize::new(0);
#[global_allocator]
static HEAP: Meter = Meter;
unsafe impl GlobalAlloc for Meter {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        ALLOCS.fetch_add(1, Relaxed);
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        System.dealloc(p, l)
    }
}
fn time(label: &str, n: usize, mut f: impl FnMut()) {
    let mut t = Vec::with_capacity(n);
    let before = ALLOCS.load(Relaxed);
    let total = Instant::now();
    for _ in 0..n {
        let start = Instant::now();
        f();
        t.push(start.elapsed().as_nanos())
    }
    let elapsed = total.elapsed();
    let allocs = ALLOCS.load(Relaxed) - before;
    if matches!(label, "find" | "labels") {
        assert_eq!(allocs, 0)
    }
    t.sort_unstable();
    println!(
        "{label}: ns p50={} p95={} p99={} worst={} allocations={allocs} ops/s={:.0}",
        t[n / 2],
        t[n * 95 / 100],
        t[n * 99 / 100],
        t[n - 1],
        n as f64 / elapsed.as_secs_f64()
    )
}
fn main() {
    if cfg!(debug_assertions) {
        return;
    }
    let n: usize = std::env::var("SIGIL_N")
        .unwrap_or_else(|_| "100000".into())
        .parse()
        .unwrap();
    let m = if n >= 1000000 {
        50000
    } else if n >= 100000 {
        10000
    } else {
        100
    };
    let skew = std::env::var_os("SIGIL_SKEW").is_some();
    let mut s = String::from(
        r#"{"format":"blackaxiom.sigil","format_version":1,"package_id":"test:pack","version":"1","marks":["#,
    );
    for i in 0..m {
        if i > 0 {
            s.push(',')
        }
        write!(s, "\"t:{i}\"").unwrap()
    }
    s.push_str("],\"references\":[");
    for i in 0..n {
        if i > 0 {
            s.push(',')
        }
        write!(
            s,
            r#"{{"instance_id":"{}","namespace":"obj","local_id":"{i}","scope":"t:src"}}"#,
            i % 2
        )
        .unwrap()
    }
    s.push_str("],\"associations\":[");
    for i in 0..n {
        for j in 0..8 {
            if i + j > 0 {
                s.push(',')
            }
            let x = if skew && i % 2 == 0 && j > 0 {
                1 + (i * 13 + j) % (m - 1)
            } else if skew && i % 2 == 0 && j == 0 {
                0
            } else {
                (i * 13 + j) % m
            };
            write!(s,r#"{{"scope":"t:src","reference":{{"instance_id":"{}","namespace":"obj","local_id":"{i}"}},"symbol":{{"kind":"mark","id":"t:{x}"}}}}"#,i%2).unwrap()
        }
    }
    s.push_str("]}");
    let start = Instant::now();
    let c = Catalog::parse(&s).unwrap();
    let k = SymbolKind::Mark;
    assert!(c.matching(k, "t:0").unwrap().next().is_some());
    println!(
        "{n} rows, {} bytes, skew {skew}, load {:?}, index bytes {}",
        s.len(),
        start.elapsed(),
        c.index_bytes()
    );
    drop(s);
    let r = RecordRef::new("0", "obj", "0").unwrap();
    assert_eq!(c.symbols(&r).unwrap().count(), 8);
    time("labels", 10000, || {
        black_box(c.symbols(&r).unwrap().count());
    });
    time("find", 10000, || {
        for x in c.matching(k, "t:0").unwrap().take(32) {
            black_box(x);
        }
    });
    let q = Selection {
        all: vec![(k, "t:1".into()), (k, "t:2".into()), (k, "t:3".into())],
        none: vec![(k, "t:6".into())],
        ..Default::default()
    };
    let expected: Vec<_> = c
        .references()
        .filter(|r| {
            let labels = c.labels(r).unwrap();
            q.all.iter().all(|s| labels.contains(s)) && !q.none.iter().any(|s| labels.contains(s))
        })
        .take(32)
        .cloned()
        .collect();
    let answer = c.select(&q, None, 32, 1000).unwrap();
    assert_eq!(answer.rows, expected);
    println!(
        "intersection inspected={} matches={}",
        answer.inspected,
        expected.len()
    );
    time("select", 10000, || {
        black_box(c.select(&q, None, 32, 1000).unwrap());
    });
    let mut e = Editor::new(c, 2048);
    time("write 100", 500, || {
        let rev = e.revision();
        let edits = (0..100)
            .map(|i| {
                let r = RecordRef::new((i % 2).to_string(), "obj", i.to_string()).unwrap();
                let s = (k, format!("t:{}", (i * 13 + 11) % m));
                if rev.is_multiple_of(2) {
                    Edit::Attach(r, s)
                } else {
                    Edit::Detach(r, s)
                }
            })
            .collect();
        let a = e
            .writer("t:other")
            .unwrap()
            .submit(&Batch {
                scope: "t:other".into(),
                operation_id: rev.to_string(),
                expected_revision: rev,
                edits,
            })
            .unwrap();
        assert_eq!(a.changed, 100);
    });
}
