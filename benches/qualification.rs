//! Run in release mode. Each mode can be sampled in a fresh process.
mod common;
use sigil::*;
use std::time::Instant;

#[cfg(windows)]
fn disk(skew: bool) {
    use std::{
        fs::File,
        io::{Read, Write},
        os::windows::fs::OpenOptionsExt,
    };
    const BLOCK: usize = 4096;
    let mut src = Catalog::parse(&common::generate(100000, skew))
        .unwrap()
        .canonical();
    let len = src.len();
    let expected = nexus::json::sha256_hex(src.as_bytes());
    let padded = len.next_multiple_of(BLOCK);
    src.extend(std::iter::repeat_n(' ', padded - len));
    let path = std::env::temp_dir().join(format!("sigil-qualify-{}.json", std::process::id()));
    let mut file = File::create_new(&path).unwrap();
    file.write_all(src.as_bytes()).unwrap();
    file.sync_all().unwrap();
    drop(file);
    drop(src);
    for mode in ["unbuffered", "prime", "warm"] {
        let start = Instant::now();
        let mut bytes = vec![0u8; padded + BLOCK];
        let offset = bytes.as_ptr().align_offset(BLOCK);
        let data = &mut bytes[offset..offset + padded];
        let mut options = File::options();
        options.read(true);
        if mode == "unbuffered" {
            options.custom_flags(0x20000000);
        } // FILE_FLAG_NO_BUFFERING
        options.open(&path).unwrap().read_exact(data).unwrap();
        let io = start.elapsed();
        let c = Catalog::parse(std::str::from_utf8(&data[..len]).unwrap()).unwrap();
        let first = c.matching(SymbolKind::Mark, "t:0").unwrap().next().unwrap();
        let elapsed = start.elapsed();
        assert_eq!(first.local_id, "0");
        assert_eq!(c.hash(), expected);
        println!(
            "disk skew={skew} mode={mode} bytes={len} read_us={} load_us={}",
            io.as_micros(),
            elapsed.as_micros()
        );
    }
    std::fs::remove_file(path).unwrap();
}

fn bulk() {
    let mut e = Editor::new(
        Catalog::parse(&common::generate(100000, true)).unwrap(),
        256,
    );
    let key = (SymbolKind::Mark, "t:0".to_owned());
    let rows: Vec<_> = e
        .catalog()
        .matching(key.0, &key.1)
        .unwrap()
        .cloned()
        .collect();
    let original = e.catalog().hash();
    let mut source = e.catalog().clone();
    let start = Instant::now();
    for pass in 0..10 {
        let remove = pass % 2 == 0;
        let changes = rows
            .iter()
            .map(|r| {
                if remove {
                    Edit::Detach(r.clone(), key.clone())
                } else {
                    Edit::Attach(r.clone(), key.clone())
                }
            })
            .collect();
        let batch = Batch {
            scope: "t:src".into(),
            expected_revision: pass,
            operation_id: pass.to_string(),
            edits: changes,
        };
        let t = Instant::now();
        let reply = e.writer("t:src").unwrap().submit(&batch).unwrap();
        let elapsed = t.elapsed();
        assert_eq!(reply.changed as usize, rows.len());
        assert_eq!(reply.revision, pass + 1);
        assert_eq!(e.writer("t:src").unwrap().submit(&batch).unwrap(), reply);
        let after: Vec<_> = e
            .catalog()
            .matching(key.0, &key.1)
            .unwrap()
            .cloned()
            .collect();
        if remove {
            assert!(after.is_empty());
        } else {
            assert_eq!(after, rows);
        }
        println!(
            "bulk pass={pass} edits={} submit_us={}",
            rows.len(),
            elapsed.as_micros()
        );
        if pass == 0 {
            source = e.catalog().clone();
        }
    }
    println!(
        "sustained edits={} including_retries_us={}",
        rows.len() * 10,
        start.elapsed().as_micros()
    );
    assert_eq!(e.catalog().hash(), original);
    for target in [
        &source,
        &Catalog::parse(&common::generate(100000, true)).unwrap(),
    ] {
        let t = Instant::now();
        let p = e.catalog().preview(target, "t:src", e.revision()).unwrap();
        let preview = t.elapsed();
        let a = e.writer("t:src").unwrap().submit(&p.batch).unwrap();
        let total = t.elapsed();
        assert_eq!(a.changed as usize, rows.len());
        assert_eq!(e.catalog().hash(), target.hash());
        println!(
            "import edits={} preview_us={} total_us={}",
            a.changed,
            preview.as_micros(),
            total.as_micros()
        );
    }
    assert_eq!(e.catalog().hash(), original);
    assert!(e.changes(0).is_err());
}

fn main() {
    if cfg!(debug_assertions) {
        return;
    }
    match std::env::var("SIGIL_PROBE")
        .unwrap_or_else(|_| "bulk".into())
        .as_str()
    {
        #[cfg(windows)]
        "disk" => disk(std::env::var_os("SIGIL_SKEW").is_some()),
        "bulk" => bulk(),
        _ => panic!("unsupported probe"),
    }
}
