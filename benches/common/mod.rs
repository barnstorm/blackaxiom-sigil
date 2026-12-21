use std::fmt::Write;
pub fn generate(n: usize, skew: bool) -> String {
    let m = if n >= 1000000 {
        50000
    } else if n >= 100000 {
        10000
    } else {
        100
    };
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
    s
}
