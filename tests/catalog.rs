use nexus::{json, ErrorCode as E, Value};
use sigil::*;
const F: &str = include_str!("../fixtures/coast.json");
fn cat() -> Catalog {
    Catalog::parse(F).unwrap()
}
fn mark(s: &str) -> (SymbolKind, String) {
    (SymbolKind::Mark, format!("coast:{s}"))
}
fn p1() -> RecordRef {
    RecordRef::new("port", "placement", "p1").unwrap()
}
fn matches(c: &Catalog) -> Vec<RecordRef> {
    c.find(SymbolKind::Mark, "coast:net_repair").unwrap()
}
fn submit(e: &mut Editor, s: &str, id: &str, edits: Vec<Edit>) -> nexus::Result<Applied> {
    let b = Batch {
        scope: s.into(),
        operation_id: id.into(),
        expected_revision: e.revision(),
        edits,
    };
    e.writer(s)?.submit(&b)
}
#[test]
fn identity_public_and_pins() {
    let c = cat();
    assert_eq!(matches(&c).len(), 6);
    assert_eq!(
        c.labels(&p1()).unwrap(),
        vec![mark("net_repair"), mark("waterfront")]
    );
    let p = c.public().unwrap();
    assert_eq!(matches(&p).len(), 5);
    assert!(!json::encode(&p.export()).contains("inland"));
    assert_eq!(
        p.labels(&RecordRef::new("inland", "placement", "p1").unwrap())
            .unwrap_err()
            .code,
        E::UnknownReference
    );
    assert_eq!(p.public().unwrap().hash(), p.hash());
    let more = Catalog::parse(&F.replacen(
        "\"coast:net_repair\"",
        "\"a:earlier\",\"coast:net_repair\"",
        1,
    ))
    .unwrap();
    assert_ne!(
        c.label_space().find("coast:net_repair"),
        more.label_space().find("coast:net_repair")
    );
    assert_eq!(matches(&more), matches(&c));
    assert!(Catalog::pinned(F, &p.hash()).is_err());
    assert_eq!(Catalog::pinned(F, &c.hash()).unwrap().hash(), c.hash());
    assert!(Catalog::parse(&F.replace("bench7", "other").replacen("other", "bench7", 1)).is_err());
    assert!(Catalog::parse(&F.replacen("p2", "p1", 1)).is_err());
}
#[test]
fn typed_symbols_and_versions() {
    let mut v = nexus::Vocabulary::new();
    v.define(
        nexus::Symbol::new(
            SymbolKind::Resource,
            "coast:oak",
            "wood:pack",
            "1",
            Value::map([]),
        )
        .unwrap(),
    )
    .unwrap();
    let file = v.to_file("wood:pack", "1");
    let with = F.replacen("{", &format!("{{\"imports\":[{}],", json::encode(&file)), 1);
    let c = Catalog::parse(&with).unwrap();
    assert!(c
        .find(SymbolKind::Resource, "coast:oak")
        .unwrap()
        .is_empty());
    assert_eq!(c.find(SymbolKind::Mark, "coast:oak").unwrap().len(), 1);
    assert!(Catalog::parse(&with.replace(&v.hash(), "wrong")).is_err());
}
#[test]
fn sets_paging_and_stale() {
    let c = cat();
    for all in [
        vec![],
        vec![mark("waterfront")],
        vec![mark("net_repair"), mark("waterfront")],
    ] {
        for any in [
            None,
            Some(vec![]),
            Some(vec![mark("net_repair"), mark("oak")]),
        ] {
            for none in [vec![], vec![mark("oak")], vec![mark("waterfront")]] {
                let q = Selection {
                    all: all.clone(),
                    any: any.clone(),
                    none,
                    instance: if all.is_empty() && any.is_none() {
                        Some("port".into())
                    } else {
                        None
                    },
                    ..Default::default()
                };
                let expected: Vec<_> = c
                    .references()
                    .filter(|r| {
                        let labels = c.labels(r).unwrap();
                        q.instance.as_ref().is_none_or(|n| n == &r.instance_id)
                            && q.all.iter().all(|s| labels.contains(s))
                            && q.any
                                .as_ref()
                                .is_none_or(|v| v.iter().any(|s| labels.contains(s)))
                            && !q.none.iter().any(|s| labels.contains(s))
                    })
                    .cloned()
                    .collect();
                let mut seen = vec![];
                let mut cursor = None;
                for _ in 0..9 {
                    let page = c.select(&q, cursor.as_deref(), 1, 1).unwrap();
                    assert!(page.inspected <= 1);
                    seen.extend(page.rows);
                    cursor = page.next;
                    if cursor.is_none() {
                        break;
                    }
                    assert_eq!(
                        c.public()
                            .unwrap()
                            .select(&q, cursor.as_deref(), 1, 1)
                            .unwrap_err()
                            .code,
                        E::StaleCursor
                    )
                }
                assert!(cursor.is_none());
                assert_eq!(seen, expected);
            }
        }
    }
}
#[test]
fn batches_retry_recovery_and_gap() {
    let mut e = Editor::new(cat(), 1);
    let scope = "coast:scene";
    let before = e.catalog().hash();
    let add = Edit::Attach(p1(), mark("oak"));
    assert!(submit(
        &mut e,
        scope,
        "bad",
        vec![add.clone(), Edit::Detach(p1(), mark("unknown"))]
    )
    .is_err());
    assert_eq!(before, e.catalog().hash());
    assert!(e.changes(0).unwrap().is_empty());
    let batch = Batch {
        scope: scope.into(),
        operation_id: "edit1".into(),
        expected_revision: 0,
        edits: vec![add],
    };
    assert_eq!(parse_batch(&batch_value(&batch)).unwrap(), batch);
    assert!(e.writer("other:scope").unwrap().submit(&batch).is_err());
    let a = e.writer(scope).unwrap().submit(&batch).unwrap();
    assert_eq!(e.changes(0).unwrap().len(), 1);
    assert_eq!(e.catalog().labels(&p1()).unwrap().len(), 3);
    assert_eq!(
        e.writer(scope)
            .unwrap()
            .submit(&Batch {
                operation_id: "other".into(),
                ..batch.clone()
            })
            .unwrap_err()
            .code,
        E::RevisionConflict
    );
    let check = e.checkpoint();
    let mut copy = Editor::restore(&check, 1).unwrap();
    assert_eq!(copy.writer(scope).unwrap().submit(&batch).unwrap(), a);
    assert_eq!(
        copy.writer(scope).unwrap().status("edit1").unwrap(),
        Some(a)
    );
    assert_eq!(
        submit(&mut copy, scope, "edit1", vec![]).unwrap_err().code,
        E::DuplicateConflict
    );
    assert!(Editor::restore(
        &json::parse(&json::encode(&check).replace("bench7", "wrong")).unwrap(),
        1
    )
    .is_err());
    submit(&mut e, scope, "del", vec![Edit::Retire(p1())]).unwrap();
    assert_eq!(e.changes(0).unwrap_err().code, E::HistoryGap);
    assert_eq!(matches(e.catalog()).len(), 5);
    assert!(submit(&mut e, scope, "reuse", vec![Edit::Register(p1())]).is_err());
    submit(&mut e, scope, "restore", vec![Edit::Reinstate(p1())]).unwrap();
    assert_eq!(matches(e.catalog()).len(), 6);
}
#[test]
fn source_ownership_and_reimport() {
    let mut e = Editor::new(cat(), 64);
    let k = mark("net_repair");
    let owner = "coast:scene";
    submit(
        &mut e,
        "other:editor",
        "second",
        vec![Edit::Attach(p1(), k.clone())],
    )
    .unwrap();
    assert!(e.changes(0).unwrap().is_empty());
    let mut src = Editor::new(cat(), 64);
    submit(
        &mut src,
        owner,
        "first",
        vec![Edit::Detach(p1(), k.clone())],
    )
    .unwrap();
    let preview = e
        .catalog()
        .preview(src.catalog(), owner, e.revision())
        .unwrap();
    e.writer(owner).unwrap().submit(&preview.batch).unwrap();
    assert!(e.changes(0).unwrap().is_empty());
    assert_eq!(matches(e.catalog()).len(), 6);
    assert!(e
        .catalog()
        .preview(src.catalog(), owner, e.revision())
        .unwrap()
        .batch
        .edits
        .is_empty());
    submit(
        &mut e,
        "other:editor",
        "remove",
        vec![Edit::Detach(p1(), k)],
    )
    .unwrap();
    assert_eq!(matches(e.catalog()).len(), 5);
    assert_eq!(e.changes(0).unwrap().len(), 1);
    assert_eq!(e.catalog().hash(), src.catalog().hash());
    let next = RecordRef::new("port", "placement", "new").unwrap();
    assert!(cat()
        .remap(&p1(), next.clone(), &Default::default())
        .is_err());
    let moved = cat()
        .remap(&p1(), next.clone(), &[owner.to_string()].into())
        .unwrap();
    assert_eq!(moved.labels(&next).unwrap(), cat().labels(&p1()).unwrap());
    assert!(moved.labels(&p1()).is_err());
}
#[test]
fn snapshots_are_bound_to_grant_and_revision() {
    use nexus::{association, Observer, Provider};
    let c = cat();
    let admin = Observer::unrestricted("studio");
    let player = Observer::scoped("p", &[]);
    let mut snapshot = Snapshot::new("test:port", &c, admin.clone()).unwrap();
    assert!(!snapshot.describe().has(association::WRITE));
    let old = snapshot.get_frontier(association::READ).unwrap();
    let q = json::parse(
        r#"{"op":"select","query":{"all":[{"kind":"mark","id":"coast:net_repair"}]},"limit":1}"#,
    )
    .unwrap();
    let answer = snapshot.query_at(Some(&old), &q, &admin).unwrap();
    let mut resume = q.clone();
    if let Value::Map(m) = &mut resume {
        m.insert("after".into(), answer.items[0].get("next").unwrap().clone());
    }
    snapshot.rebind(&c, player.clone()).unwrap();
    assert_eq!(
        snapshot.query_at(None, &q, &admin).unwrap_err().code,
        E::NotAuthorised
    );
    assert_eq!(
        snapshot.query_at(Some(&old), &q, &player).unwrap_err().code,
        E::StaleCursor
    );
    assert_eq!(
        snapshot.query_at(None, &resume, &player).unwrap_err().code,
        E::StaleCursor
    );
    let clean = Snapshot::new("test:port", &c.public().unwrap(), player.clone()).unwrap();
    assert_eq!(
        snapshot.get_frontier(association::READ),
        clean.get_frontier(association::READ)
    );
}
#[test]
fn decoders_agree() {
    let cases = [
        F.to_string(),
        F.replace("bench7", "bench\\u0037"),
        F.replace("p1", "p[1"),
        F.replace("private_scopes", "bad_field"),
        F.replacen("\"scope\":", "\"scope\":\"bad:owner\",\"scope\":", 1),
        F.replace("\"mark\"", "\"bogus\""),
    ];
    for s in cases {
        let a = Catalog::parse(&s);
        let b = json::parse(&s).and_then(|v| Catalog::from_value(&v));
        assert_eq!(a.is_ok(), b.is_ok());
        if let Ok(a) = a {
            assert_eq!(a.export(), b.unwrap().export())
        }
    }
}
#[test]
fn canonical_catalog() {
    let mut e = Editor::new(cat(), 16);
    submit(&mut e, "coast:scene", "retire", vec![Edit::Retire(p1())]).unwrap();
    for c in [cat(), cat().public().unwrap(), e.catalog().clone()] {
        assert_eq!(json::encode(&c.export()), c.canonical());
        assert_eq!(c.hash(), json::hash(&c.export()))
    }
}
