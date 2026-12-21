use sigil::*;
use std::{collections::BTreeSet, fmt::Write, hint::black_box, time::Instant};
fn main() {
    let n: usize = std::env::args().nth(1).unwrap().parse().unwrap();
    assert!(n >= 1000 && n % 2 == 0);
    let mut src = String::from(
        r#"{"format":"blackaxiom.sigil","format_version":1,"package_id":"p:pack","version":"1","marks":["m:fixed","m:common","m:single"],"private_scopes":["p:hidden"],"references":["#,
    );
    for i in 0..n {
        if i > 0 {
            src.push(',')
        }
        write!(
            src,
            r#"{{"instance_id":"{}","namespace":"obj","local_id":"{i}","scope":"p:src"}}"#,
            i % 2
        )
        .unwrap();
    }
    src.push_str(r#"],"associations":["#);
    let mut edges = 0;
    let mut all = vec![];
    let mut fixed = BTreeSet::new();
    for i in 0..n {
        let mut add = |mark: &str, scope: &str| {
            if edges > 0 {
                src.push(',')
            }
            write!(src,r#"{{"scope":"{scope}","reference":{{"instance_id":"{}","namespace":"obj","local_id":"{i}"}},"symbol":{{"kind":"mark","id":"{mark}"}}}}"#,i%2).unwrap();
            edges += 1;
        };
        if i % 2 == 0 {
            add("m:common", "p:src");
            if i % 10 == 0 {
                add("m:common", "p:hidden")
            }
        }
        if i < 32 {
            add("m:fixed", "p:src");
            fixed.insert(i);
        }
        if i == 101 {
            add("m:single", "p:hidden")
        }
        all.push((i, i < 32));
    }
    src.push_str("]}");
    let path = std::env::temp_dir().join(format!("sigil-scale-{}.json", std::process::id()));
    let mut file = std::fs::File::create_new(&path).unwrap();
    std::io::Write::write_all(&mut file, src.as_bytes()).unwrap();
    file.sync_all().unwrap();
    drop(file);
    let bytes = src.len();
    drop(src);
    let k = SymbolKind::Mark;
    let start = Instant::now();
    let c = Catalog::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let first = c.matching(k, "m:fixed").unwrap().next().unwrap();
    println!(
        "n={n} bytes={bytes} load_after_write_us={} edges={edges} effective={} index_bytes={}",
        start.elapsed().as_micros(),
        n / 2 + 33,
        c.index_bytes()
    );
    assert_eq!(first.local_id, "0");
    std::fs::remove_file(path).unwrap();
    let expected: Vec<_> = fixed.iter().copied().collect();
    let mut rows: Vec<usize> = c
        .matching(k, "m:fixed")
        .unwrap()
        .map(|r| r.local_id.parse().unwrap())
        .collect();
    rows.sort_unstable();
    assert_eq!(rows, expected);
    assert_eq!(c.matching(k, "m:single").unwrap().count(), 1);
    let p = c.public().unwrap();
    assert_eq!(p.matching(k, "m:single").unwrap().count(), 0);
    assert_eq!(p.matching(k, "m:common").unwrap().count(), n / 2);
    assert_eq!(p.matching(k, "m:fixed").unwrap().count(), 32);
    let start = Instant::now();
    let mut sum = 0usize;
    for r in p.matching(k, "m:common").unwrap() {
        sum += r.local_id.parse::<usize>().unwrap();
    }
    assert_eq!(sum, (n / 2) * (n / 2 - 1));
    println!("enumerate_and_parse_us={}", start.elapsed().as_micros());
    let q = Selection {
        all: vec![(k, "m:common".into())],
        instance: Some("1".into()),
        ..Default::default()
    };
    let mut next = None;
    let mut inspected = 0;
    loop {
        let page = p.select(&q, next.as_deref(), 32, 61).unwrap();
        assert!(page.rows.is_empty() && page.inspected <= 61 && page.inspected > 0);
        inspected += page.inspected;
        next = page.next;
        if next.is_none() {
            break;
        }
    }
    assert_eq!(inspected, n / 2);
    let timer = |runs: usize, mut f: Box<dyn FnMut() -> usize + '_>| {
        let t = Instant::now();
        for _ in 0..runs {
            assert_eq!(black_box(f()), 32)
        }
        t.elapsed().as_nanos() / runs as u128
    };
    println!(
        "mean_ns/32 rows fixed list sigil={} set={} scan={} rejected_inspected={inspected}",
        timer(
            10000,
            Box::new(|| p.matching(k, "m:fixed").unwrap().map(black_box).count())
        ),
        timer(10000, Box::new(|| fixed.iter().map(black_box).count())),
        timer(
            10000,
            Box::new(|| black_box(&all)
                .iter()
                .filter(|x| x.1)
                .map(black_box)
                .count())
        )
    );
}
