mod common;
use sigil::*;
use std::sync::Arc;
// Measure live Rust allocations separately so accounting does not affect I/O timings.
mod memory {
    use std::{
        alloc::{GlobalAlloc, Layout, System},
        sync::atomic::{AtomicUsize, Ordering::Relaxed},
    };
    static LIVE: AtomicUsize = AtomicUsize::new(0);
    static PEAK: AtomicUsize = AtomicUsize::new(0);
    pub struct Meter;
    unsafe impl GlobalAlloc for Meter {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            let p = System.alloc(l);
            if !p.is_null() {
                PEAK.fetch_max(LIVE.fetch_add(l.size(), Relaxed) + l.size(), Relaxed);
            }
            p
        }
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            LIVE.fetch_sub(l.size(), Relaxed);
            System.dealloc(p, l)
        }
    }
    pub fn live() -> usize {
        LIVE.load(Relaxed)
    }
    pub fn reset() {
        PEAK.store(live(), Relaxed)
    }
    pub fn peak() -> usize {
        PEAK.load(Relaxed)
    }
}
#[global_allocator]
static HEAP: memory::Meter = memory::Meter;

fn main() {
    if cfg!(debug_assertions) {
        return;
    }
    use memory::*;
    let base = live();
    let mut e = Editor::new(
        Catalog::parse(&common::generate(1_000_000, true)).unwrap(),
        256,
    );
    let steady = live() - base;
    let mut pinned = vec![];
    let r = RecordRef::new("0", "obj", "0").unwrap();
    let k = (SymbolKind::Mark, "t:21".to_owned());
    reset();
    for pass in 0..5 {
        pinned.push(Arc::new(e.catalog().clone()));
        let edit = if pass % 2 == 0 {
            Edit::Attach(r.clone(), k.clone())
        } else {
            Edit::Detach(r.clone(), k.clone())
        };
        e.writer("t:local")
            .unwrap()
            .submit(&Batch {
                scope: "t:local".into(),
                operation_id: pass.to_string(),
                expected_revision: pass,
                edits: vec![edit],
            })
            .unwrap();
        for (i, c) in pinned.iter().enumerate() {
            assert_eq!(c.labels(&r).unwrap().contains(&k), i % 2 == 1);
        }
        println!(
            "pinned={} steady={steady} live={} peak={}",
            pass + 1,
            live() - base,
            peak() - base
        );
        if pass == 0 {
            assert!(peak() - base <= 2 * steady);
        }
    }
    drop(pinned);
    println!("released live={}", live() - base);
    assert!(live() - base < steady + 1_000_000);
}
