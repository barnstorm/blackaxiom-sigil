use super::*;
use std::collections::VecDeque;
use Edit::*;
pub(crate) const MAX_EDITS: usize = 100_000;
/// Local trusted editor. Issue only a bound writer to a source.
pub struct Editor {
    catalog: Catalog,
    rev: u64,
    receipts: HashMap<(String, String), (String, Applied)>,
    events: VecDeque<Invalidation>,
    floor: u64,
    retention: usize,
}
pub struct Scoped<'a> {
    editor: &'a mut Editor,
    scope: String,
}
fn key(e: &Edit) -> &RecordRef {
    match e {
        Register(r) | Retire(r) | Reinstate(r) | Attach(r, _) | Detach(r, _) => r,
    }
}
fn op(e: &Edit) -> &'static str {
    match e {
        Register(_) => "register",
        Retire(_) => "retire",
        Reinstate(_) => "reinstate",
        Attach(..) => "attach",
        Detach(..) => "detach",
    }
}
pub fn batch_value(b: &Batch) -> Value {
    Value::map([
        ("scope", b.scope.as_str().into()),
        ("operation_id", b.operation_id.as_str().into()),
        ("expected_revision", (b.expected_revision as i64).into()),
        (
            "edits",
            Value::List(
                b.edits
                    .iter()
                    .map(|e| {
                        let mut v =
                            Value::map([("op", op(e).into()), ("reference", key(e).to_value())]);
                        if let Attach(_, s) | Detach(_, s) = e {
                            if let Value::Map(m) = &mut v {
                                m.insert("symbol".into(), symbol_value(s));
                            }
                        }
                        v
                    })
                    .collect(),
            ),
        ),
    ])
}
pub fn parse_batch(v: &Value) -> Result<Batch> {
    check(v, &["scope", "operation_id", "expected_revision", "edits"])?;
    let mut edits = vec![];
    let input = list(v, "edits")?;
    if input.len() > MAX_EDITS {
        return Err(limit());
    }
    for e in input {
        let t = req(e, "reference")?;
        check(t, &["instance_id", "namespace", "local_id"])?;
        let r = reference(t)?;
        let action = req_str(e, "op")?;
        if matches!(action.as_str(), "attach" | "detach") {
            check(e, &["op", "reference", "symbol"])?
        } else {
            check(e, &["op", "reference"])?
        }
        edits.push(match action.as_str() {
            "register" => Register(r),
            "retire" => Retire(r),
            "reinstate" => Reinstate(r),
            "attach" => Attach(r, symbol(req(e, "symbol")?)?),
            "detach" => Detach(r, symbol(req(e, "symbol")?)?),
            _ => return Err(invalid("unknown edit")),
        })
    }
    Ok(Batch {
        scope: scope(v)?,
        operation_id: req_str(v, "operation_id")?,
        expected_revision: req_int(v, "expected_revision")?
            .try_into()
            .map_err(|_| invalid("negative revision"))?,
        edits,
    })
}
impl Editor {
    pub fn new(catalog: Catalog, retention: usize) -> Self {
        Self {
            catalog,
            rev: 0,
            retention,
            receipts: HashMap::new(),
            events: VecDeque::new(),
            floor: 0,
        }
    }
    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }
    pub fn revision(&self) -> u64 {
        self.rev
    }
    pub fn writer(&mut self, scope: &str) -> Result<Scoped<'_>> {
        name(scope)?;
        Ok(Scoped {
            editor: self,
            scope: scope.to_owned(),
        })
    }
    fn apply(&mut self, b: &Batch) -> Result<Applied> {
        if b.operation_id.is_empty()
            || b.operation_id.len() > 512
            || b.expected_revision >= i64::MAX as u64
            || b.edits.len() > MAX_EDITS
        {
            return Err(limit());
        }
        let hash = batch_hash(b);
        let receipt = (b.scope.clone(), b.operation_id.clone());
        if let Some((old, a)) = self.receipts.get(&receipt) {
            return if *old == hash {
                Ok(a.clone())
            } else {
                Err(err(Code::DuplicateConflict, "operation id reused"))
            };
        }
        if b.expected_revision != self.rev {
            return Err(err(Code::RevisionConflict, "refresh before editing"));
        }
        if self.receipts.len() >= 1_000_000 {
            return Err(limit());
        }
        let c = &mut self.catalog;
        let owner = c
            .scope_index
            .get(&b.scope)
            .copied()
            .unwrap_or(c.scopes.len() as u32);
        // Stage only touched rows. No mutable index operation precedes the last refusal.
        let mut staged = BTreeMap::<&RecordRef, (Option<u32>, Registration)>::new();
        let mut seen = HashMap::with_capacity(b.edits.len());
        for e in &b.edits {
            let k = key(e);
            let sid = match e {
                Attach(_, s) | Detach(_, s) => Some(c.resolve(s.0, &s.1)?),
                _ => None,
            };
            if let Some(prev) = seen.insert((k, sid), op(e)) {
                if prev != op(e) {
                    return Err(err(Code::DuplicateConflict, "contradictory edits"));
                }
                continue;
            }
            let row = c.by_ref.get(k).copied();
            let old = row.map(|i| &c.refs[i as usize]);
            if matches!(e, Register(_)) {
                reference(&k.to_value())?;
                if c.domain_owner(k).is_some_and(|o| o != owner) {
                    return Err(err(
                        Code::NotAuthorised,
                        "registration domain owner required",
                    ));
                }
                if let Some(r) = old {
                    if r.retired || r.owner != owner {
                        return Err(err(Code::DuplicateConflict, "identity reserved"));
                    }
                } else {
                    staged.insert(
                        k,
                        (
                            None,
                            Registration {
                                key: Arc::new(k.clone()),
                                owner,
                                retired: false,
                                edges: vec![],
                            },
                        ),
                    );
                }
                continue;
            }
            let (_, r) = match staged.entry(k) {
                std::collections::btree_map::Entry::Vacant(v) => {
                    let prior = old.ok_or_else(unknown)?;
                    let mut edges = Vec::with_capacity(prior.edges.len() + 1);
                    edges.extend_from_slice(&prior.edges);
                    v.insert((
                        row,
                        Registration {
                            key: prior.key.clone(),
                            owner: prior.owner,
                            retired: prior.retired,
                            edges,
                        },
                    ))
                }
                std::collections::btree_map::Entry::Occupied(v) => v.into_mut(),
            };
            match e {
                Retire(_) | Reinstate(_) => {
                    if owner != r.owner {
                        return Err(err(Code::NotAuthorised, "registration owner required"));
                    }
                    r.retired = matches!(e, Retire(_))
                }
                Attach(..) | Detach(..) => {
                    if r.retired {
                        return Err(unknown());
                    }
                    let edge = (sid.unwrap(), owner);
                    match (r.edges.binary_search(&edge), e) {
                        (Err(p), Attach(..)) => r.edges.insert(p, edge),
                        (Ok(p), Detach(..)) => {
                            r.edges.remove(p);
                        }
                        _ => (),
                    }
                }
                _ => unreachable!(),
            }
        }
        let mut contributions = c.contributions;
        let mut total = c.refs.len();
        for (i, row) in staged.values() {
            if let Some(i) = i {
                contributions -= c.refs[*i as usize].edges.len()
            } else {
                total += 1;
            }
            contributions += row.edges.len();
        }
        if contributions > 32_000_000 || total > 4_000_000 {
            return Err(limit());
        }
        c.contributions = contributions;
        // Dense imports may change thousands of rows in a popular list.
        // Collect their ordered changes and merge once instead of repeatedly
        // shifting the same tail. Small interactive edits stay in place.
        let bulk = staged.len() >= 1024;
        let mut deferred = HashMap::<u32, Vec<(u32, bool)>>::new();
        let mut changed = 0;
        for (k, (existing, new)) in staged {
            let id = existing.unwrap_or_else(|| c.insert_ref(k.clone(), owner, false));
            let old = &c.refs[id as usize];
            if existing.is_some() && old.edges == new.edges && old.retired == new.retired {
                continue;
            }
            changed += 1;
            let before = existing.is_some() && !old.retired;
            let after = !new.retired;
            let mut notify = |symbol, present| {
                self.events.push_back(Invalidation {
                    reference: k.clone(),
                    symbol,
                    present,
                    revision: self.rev + 1,
                });
                if self.events.len() > self.retention {
                    self.floor = self.events.pop_front().unwrap().revision;
                }
            };
            if before != after {
                notify(None, after)
            }
            // Merge sorted contribution runs directly. Each effective pair can emit at most one event.
            let mut a = if old.retired {
                &[][..]
            } else {
                old.edges.as_slice()
            };
            let mut z = if new.retired {
                &[][..]
            } else {
                new.edges.as_slice()
            };
            while !a.is_empty() || !z.is_empty() {
                let x = a.first().map_or(u32::MAX, |e| e.0);
                let y = z.first().map_or(u32::MAX, |e| e.0);
                let s = x.min(y);
                while a.first().is_some_and(|e| e.0 == s) {
                    a = &a[1..];
                }
                while z.first().is_some_and(|e| e.0 == s) {
                    z = &z[1..];
                }
                if x == y {
                    continue;
                }
                let yes = y == s;
                let p = &mut c.postings[s as usize];
                if bulk && p.len() >= 1024 {
                    deferred.entry(s).or_default().push((id, yes));
                } else {
                    let i = p.partition_point(|i| c.refs[*i as usize].key < new.key);
                    if yes {
                        p.insert(i, id)
                    } else {
                        p.remove(i);
                    }
                }
                notify(Some(c.keys[s as usize].clone()), yes)
            }
            c.refs[id as usize] = new;
        }
        for (s, changes) in deferred {
            let list = &mut c.postings[s as usize];
            // For sparse updates, avoid a full rebuild of an unrelated long list.
            let refs = &c.refs;
            if changes.len() < 128 {
                for (id, add) in changes {
                    let i = list.partition_point(|i| refs[*i as usize].key < refs[id as usize].key);
                    if add {
                        list.insert(i, id);
                    } else {
                        list.remove(i);
                    }
                }
                continue;
            }
            let added = changes.iter().filter(|(_, add)| *add).count();
            let mut merged = Vec::with_capacity(list.len() + 2 * added - changes.len());
            let mut rest = list.as_slice();
            for (id, add) in changes {
                let split = rest.partition_point(|i| refs[*i as usize].key < refs[id as usize].key);
                merged.extend_from_slice(&rest[..split]);
                rest = &rest[split..];
                if add {
                    merged.push(id);
                } else {
                    debug_assert_eq!(rest.first(), Some(&id));
                    rest = &rest[1..];
                }
            }
            merged.extend_from_slice(rest);
            *list = merged;
        }
        if changed > 0 {
            c.intern_scope(&b.scope);
            c.view = Default::default();
            self.rev += 1;
        }
        let applied = Applied {
            changed,
            revision: self.rev,
        };
        self.receipts.insert(receipt, (hash, applied.clone()));
        Ok(applied)
    }
    /// Invalidate all old expected revisions before pruning any receipts.
    /// Persist this checkpoint before accepting commands from the next epoch.
    pub fn rotate_receipts(&mut self) -> Result<u64> {
        if self.rev >= i64::MAX as u64 - 1 {
            return Err(limit());
        }
        self.rev += 1;
        self.floor = self.rev;
        self.receipts.clear();
        self.events.clear();
        self.catalog.view = Default::default();
        Ok(self.rev)
    }
    /// Refuse an oversized interval in full. Never split an atomic revision.
    pub fn changes_through(
        &self,
        after: u64,
        through: u64,
        max: usize,
    ) -> Result<Vec<Invalidation>> {
        if after < self.floor {
            return Err(err(Code::HistoryGap, "reload snapshot"));
        }
        if through > self.rev || after > through {
            return Err(err(Code::StaleCursor, "invalid revision range"));
        }
        let start = self.events.partition_point(|e| e.revision <= after);
        let end = self.events.partition_point(|e| e.revision <= through);
        if end - start > max {
            return Err(limit());
        }
        Ok(self.events.range(start..end).cloned().collect())
    }
    pub fn checkpoint(&self) -> Value {
        let mut receipts: Vec<_> = self
            .receipts
            .iter()
            .map(|((scope, id), (hash, a))| {
                Value::map([
                    ("scope", scope.as_str().into()),
                    ("operation_id", id.as_str().into()),
                    ("hash", hash.as_str().into()),
                    ("changed", (a.changed as i64).into()),
                    ("revision", (a.revision as i64).into()),
                ])
            })
            .collect();
        receipts.sort();
        let body = Value::map([
            ("catalog", self.catalog.export()),
            ("receipts", Value::List(receipts)),
            ("revision", (self.rev as i64).into()),
        ]);
        Value::map([
            ("format", "sigil.checkpoint.1".into()),
            ("hash", json::hash(&body).into()),
            ("body", body),
        ])
    }
    pub fn restore(v: &Value, retention: usize) -> Result<Self> {
        check(v, &["format", "hash", "body"])?;
        let body = req(v, "body")?;
        check(body, &["catalog", "receipts", "revision"])?;
        if req_str(v, "format")? != "sigil.checkpoint.1" || req_str(v, "hash")? != json::hash(body)
        {
            return Err(invalid("checkpoint integrity"));
        }
        let mut ed = Self::new(Catalog::from_value(req(body, "catalog")?)?, retention);
        ed.rev = req_int(body, "revision")?
            .try_into()
            .map_err(|_| invalid("revision"))?;
        ed.floor = ed.rev;
        let receipts = list(body, "receipts")?;
        if receipts.len() > 1_000_000 {
            return Err(limit());
        }
        let mut changes = std::collections::HashSet::new();
        for r in receipts {
            check(r, &["scope", "operation_id", "hash", "changed", "revision"])?;
            let id = req_str(r, "operation_id")?;
            let hash = req_str(r, "hash")?;
            if id.is_empty()
                || id.len() > 512
                || hash.len() != 64
                || !hash.bytes().all(|b| b.is_ascii_hexdigit())
            {
                return Err(invalid("invalid receipt identity or digest"));
            }
            let a = Applied {
                changed: req_int(r, "changed")?
                    .try_into()
                    .map_err(|_| invalid("changed"))?,
                revision: req_int(r, "revision")?
                    .try_into()
                    .map_err(|_| invalid("revision"))?,
            };
            if a.revision > ed.rev
                || a.changed > MAX_EDITS
                || (a.changed != 0 && (a.revision == 0 || !changes.insert(a.revision)))
                || ed.receipts.insert((scope(r)?, id), (hash, a)).is_some()
            {
                return Err(invalid("receipt"));
            }
        }
        Ok(ed)
    }
}
impl Writer for Scoped<'_> {
    fn submit(&mut self, b: &Batch) -> Result<Applied> {
        if self.scope != b.scope {
            return Err(err(Code::NotAuthorised, "wrong scope"));
        }
        self.editor.apply(b)
    }
    fn status(&self, id: &str) -> Result<Option<Applied>> {
        Ok(self
            .editor
            .receipts
            .get(&(self.scope.clone(), id.into()))
            .map(|r| r.1.clone()))
    }
}
impl Changes for Editor {
    fn changes(&self, after: u64) -> Result<Vec<Invalidation>> {
        self.changes_through(after, self.rev, self.retention)
    }
}
fn batch_hash(b: &Batch) -> String {
    use nexus::json::write_str as push;
    use std::fmt::Write;
    let mut out = String::with_capacity(128 + b.edits.len() * 144);
    out.push_str("{\"edits\":[");
    for (i, e) in b.edits.iter().enumerate() {
        if i > 0 {
            out.push(',')
        }
        out.push_str("{\"op\":");
        push(op(e), &mut out);
        out.push_str(",\"reference\":");
        encode::triple(key(e), &mut out);
        if let Attach(_, s) | Detach(_, s) = e {
            out.push_str(",\"symbol\":");
            encode::endpoint(s, &mut out)
        }
        out.push('}');
    }
    write!(
        out,
        "],\"expected_revision\":{},\"operation_id\":",
        b.expected_revision
    )
    .unwrap();
    push(&b.operation_id, &mut out);
    out.push_str(",\"scope\":");
    push(&b.scope, &mut out);
    out.push('}');
    json::sha256_hex(out.as_bytes())
}
#[test]
fn canonical_batch() {
    let r = RecordRef::new("test", "type", "a:b\"").unwrap();
    let b = Batch {
        scope: "a:s".into(),
        operation_id: "a\nb".into(),
        expected_revision: 123,
        edits: vec![
            Register(r.clone()),
            Attach(r, (SymbolKind::Mark, "a:oak".into())),
        ],
    };
    assert_eq!(batch_hash(&b), json::hash(&batch_value(&b)));
}
