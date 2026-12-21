use serde_json::{json, Value};
use std::{fs, process::Command};
#[test]
fn cli_edit_receipts_recovery_and_pack_integrity() {
    let dir = std::env::temp_dir().join(format!(
        "sigil-cli-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&dir).unwrap();
    let call = |ok: bool, args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_sigil"))
            .current_dir(&dir)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.success(), ok, "{args:?} {out:?}");
        serde_json::from_slice::<Value>(if ok { &out.stdout } else { &out.stderr }).unwrap()
    };
    let good = |args: &[&str]| call(true, args);
    let bad = |args: &[&str]| call(false, args);
    fs::write(dir.join("source"), include_str!("../fixtures/coast.json")).unwrap();
    assert_eq!(
        good(&["find", "source", "mark", "coast:net_repair"])
            .as_array()
            .unwrap()
            .len(),
        6
    );
    good(&["checkpoint", "source", "work"]);
    let p = good(&["preview", "work", "source", "coast:assets", "--complete"]);
    let b = json!({"scope":"coast:local","operation_id":"first","expected_revision":0,
 "edits":[{"op":"attach","reference":{"instance_id":"port","namespace":"placement","local_id":"p1"},"symbol":{"kind":"mark","id":"coast:oak"}}]});
    fs::write(dir.join("batch"), b.to_string()).unwrap();
    for _ in 0..2 {
        assert_eq!(good(&["apply", "work", "batch"])["revision"], 1);
    }
    assert_eq!(
        good(&["status", "work", "coast:local", "first"])["changed"],
        1
    );
    assert_eq!(
        good(&["labels", "work", "port", "placement", "p1"])
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert_eq!(
        good(&["labels", "work", "port", "placement", "p2"])
            .as_array()
            .unwrap()
            .len(),
        2
    );
    bad(&[
        "import",
        "work",
        "source",
        "coast:assets",
        "--complete",
        p["digest"].as_str().unwrap(),
    ]);
    bad(&["import", "work", "source", "coast:assets", "--partial"]);
    good(&["export", "work", "public"]);
    assert!(!fs::read_to_string(dir.join("public"))
        .unwrap()
        .contains("inland"));
    assert_eq!(
        good(&["find", "public", "mark", "coast:net_repair"])
            .as_array()
            .unwrap()
            .len(),
        5
    );
    let hash = good(&["validate", "public"])["hash"].clone();
    good(&["pack", "work", "out"]);
    assert_eq!(good(&["verify-pack", "out"]), hash);
    let gen = dir.join("out").join(hash.as_str().unwrap());
    for file in ["catalog.json", "manifest.json", "symbols.json"] {
        let f = gen.join(file);
        let original = fs::read(&f).unwrap();
        fs::write(&f, b"{}").unwrap();
        bad(&["verify-pack", "out"]);
        fs::write(&f, original).unwrap();
    }
    fs::write(dir.join("out/current.json"), r#"{"generation":"../work"}"#).unwrap();
    bad(&["verify-pack", "out"]);
    good(&[
        "detach",
        "work",
        "port",
        "placement",
        "p1",
        "mark",
        "coast:oak",
        "coast:local",
    ]);
    fs::write(dir.join("work"), b"{").unwrap();
    bad(&["validate", "work"]);
    fs::copy(dir.join("work.previous"), dir.join("work")).unwrap();
    assert_eq!(
        good(&["status", "work", "coast:local", "first"])["revision"],
        1
    );
    fs::remove_dir_all(dir).unwrap();
}
