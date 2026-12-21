use sigil::*;
use std::collections::{BTreeMap, BTreeSet};
const COAST: &str = include_str!("../fixtures/coast.json");
fn batch(scope: &str, rev: u64, edits: Vec<Edit>) -> Batch {
    Batch {
        scope: scope.into(),
        expected_revision: rev,
        operation_id: format!("b{rev}"),
        edits,
    }
}
fn oak() -> (SymbolKind, String) {
    (SymbolKind::Mark, "coast:oak".into())
}
#[test]
fn bounded_history_and_epoch_barrier() {
    let c = Catalog::parse(COAST).unwrap();
    let mut e = Editor::new(c, 16);
    let k = RecordRef::new("port", "placement", "p3").unwrap();
    let wrong = batch("other:editor", 0, vec![Edit::Register(k.clone())]);
    assert!(e.writer("other:editor").unwrap().submit(&wrong).is_err());
    let scope = "coast:scene";
    let b = batch(
        scope,
        0,
        vec![Edit::Register(k.clone()), Edit::Attach(k, oak())],
    );
    e.writer(scope).unwrap().submit(&b).unwrap();
    assert!(e.changes_through(0, 1, 1).is_err());
    assert_eq!(e.changes_through(0, 1, 2).unwrap().len(), 2);
    let rev = e.rotate_receipts().unwrap();
    assert_eq!(rev, 2);
    let mut copy = Editor::restore(&e.checkpoint(), 16).unwrap();
    assert_eq!(
        copy.writer(scope).unwrap().submit(&b).unwrap_err().code,
        nexus::ErrorCode::RevisionConflict
    );
    assert_eq!(
        copy.changes(1).unwrap_err().code,
        nexus::ErrorCode::HistoryGap
    );
    assert_eq!(copy.catalog().hash(), e.catalog().hash());
}
#[test]
fn generated_edits_match_set_model_in_both_directions() {
    let c = Catalog::parse(COAST).unwrap();
    let mut e = Editor::new(c, 24);
    let rows: Vec<_> = (0..64)
        .map(|i| RecordRef::new("extra", "obj", format!("r{}", i * 17 % 64)).unwrap())
        .collect();
    let scope = "extra:scene";
    let initial = batch(scope, 0, rows.iter().cloned().map(Edit::Register).collect());
    e.writer(scope).unwrap().submit(&initial).unwrap();
    let mut model: BTreeMap<_, BTreeSet<_>> =
        rows.iter().map(|r| (r.clone(), BTreeSet::new())).collect();
    let mut seed = 27u32;
    for step in 0..400 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let r = rows[(seed >> 26) as usize].clone();
        let owner = if seed & 256 == 0 {
            scope
        } else {
            "private:labels"
        };
        let key = (
            SymbolKind::Mark,
            ["coast:net_repair", "coast:oak", "coast:waterfront"][(seed % 3) as usize].to_string(),
        );
        let contributions = model.get_mut(&r).unwrap();
        let pair = (key.clone(), owner);
        let edit = if contributions.remove(&pair) {
            Edit::Detach(r, key)
        } else {
            contributions.insert(pair);
            Edit::Attach(r, key)
        };
        let mut b = batch(owner, e.revision(), vec![edit.clone(), edit]);
        b.operation_id = format!("step{step}");
        e.writer(owner).unwrap().submit(&b).unwrap();
        if step % 11 != 0 {
            continue;
        }
        for (r, set) in &model {
            let expected: BTreeSet<_> = set.iter().map(|(sym, _)| sym.clone()).collect();
            assert_eq!(
                e.catalog().labels(r).unwrap(),
                expected.into_iter().collect::<Vec<_>>()
            );
        }
        let q = Selection {
            instance: Some("extra".into()),
            any: Some(vec![
                oak(),
                oak(),
                (SymbolKind::Mark, "coast:net_repair".into()),
            ]),
            none: vec![(SymbolKind::Mark, "coast:waterfront".into())],
            ..Default::default()
        };
        let expected: Vec<_> = model
            .iter()
            .filter(|(_, set)| {
                set.iter().any(|(s, _)| q.any.as_ref().unwrap().contains(s))
                    && !set.iter().any(|(s, _)| q.none.contains(s))
            })
            .map(|(r, _)| r.clone())
            .collect();
        let mut got = vec![];
        let mut token = None;
        for _ in 0..40 {
            let page = e.catalog().select(&q, token.as_deref(), 3, 2).unwrap();
            assert!(page.inspected <= 2);
            got.extend(page.rows);
            token = page.next;
            if token.is_none() {
                break;
            }
        }
        assert_eq!(got, expected);
        let rebuilt = Catalog::parse(&e.catalog().canonical()).unwrap();
        assert_eq!(rebuilt.select(&q, None, 100, 1000).unwrap().rows, expected);
    }
}
#[test]
fn concurrent_writers_at_one_revision_have_one_winner() {
    use std::sync::{Barrier, Mutex};
    let shared = Mutex::new(Editor::new(Catalog::parse(COAST).unwrap(), 8));
    let start = Barrier::new(2);
    let won = std::thread::scope(|s| {
        let jobs: Vec<_> = ["p1", "p2"]
            .into_iter()
            .map(|id| {
                s.spawn({
                    let shared = &shared;
                    let start = &start;
                    move || {
                        let mut b = batch(
                            "coast:scene",
                            0,
                            vec![Edit::Attach(
                                RecordRef::new("port", "placement", id).unwrap(),
                                oak(),
                            )],
                        );
                        b.operation_id = id.into();
                        start.wait();
                        shared
                            .lock()
                            .unwrap()
                            .writer("coast:scene")
                            .unwrap()
                            .submit(&b)
                            .is_ok()
                    }
                })
            })
            .collect();
        jobs.into_iter()
            .map(|j| usize::from(j.join().unwrap()))
            .sum::<usize>()
    });
    assert_eq!(won, 1);
    assert_eq!(shared.lock().unwrap().changes(0).unwrap().len(), 1);
}
