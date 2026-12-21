use super::*;
use Edit::*;
pub struct Preview {
    pub batch: Batch,
    pub digest: String,
}
impl Catalog {
    /// Compute the difference for exactly one complete source. Other registrations
    /// in the snapshot serve only as anchors for this writer's contributions.
    pub fn preview(&self, src: &Catalog, scope: &str, revision: u64) -> Result<Preview> {
        name(scope)?;
        if self.package != src.package
            || self.version != src.version
            || self.private != src.private
            || self.imports != src.imports
            || self.marks != src.marks
        {
            return Err(err(
                Code::IncompatibleVersion,
                "source vocabulary or visibility changed",
            ));
        }
        // Equal pinned vocabularies have identical sorted symbol rows. Scope
        // rows, in contrast, are interned in input order in each catalog.
        let owner = self.scope_index.get(scope).copied();
        let incoming = src.scope_index.get(scope).copied();
        let mut edits = Vec::new();
        let mut push = |edit| -> Result<()> {
            if edits.len() >= MAX_EDITS {
                return Err(limit());
            }
            edits.push(edit);
            Ok(())
        };
        let mut left = self.by_ref.iter().peekable();
        let mut right = src.by_ref.iter().peekable();
        // Visit each identity once. Only changed associations need owned keys.
        while left.peek().is_some() || right.peek().is_some() {
            let key = match (left.peek(), right.peek()) {
                (Some((a, _)), Some((b, _))) => *a.min(b),
                (Some((a, _)), None) | (None, Some((a, _))) => *a,
                _ => unreachable!(),
            };
            let prior = left
                .next_if(|(r, _)| *r == key)
                .map(|(_, i)| &self.refs[*i as usize]);
            let next = right
                .next_if(|(r, _)| *r == key)
                .map(|(_, i)| &src.refs[*i as usize])
                .filter(|r| !r.retired);
            let old = prior.filter(|r| !r.retired);
            let had = old.is_some_and(|r| Some(r.owner) == owner);
            let has = next.is_some_and(|r| Some(r.owner) == incoming);
            if has && !had {
                if prior.is_some() || self.domain_owner(key).is_some_and(|o| Some(o) != owner) {
                    return Err(err(
                        Code::DuplicateConflict,
                        "registration collision or retired identity",
                    ));
                }
                push(Register((**key).clone()))?;
            }
            if had && next.is_some() && !has {
                return Err(err(
                    Code::DuplicateConflict,
                    "source changed the registration owner",
                ));
            }
            let retiring = had && !has;
            if let Some(r) = old {
                for &(s, o) in &r.edges {
                    if Some(o) != owner {
                        if retiring {
                            return Err(err(
                                Code::PreconditionFailed,
                                format!("repair dependent associations on {key} before retirement"),
                            ));
                        }
                    } else if !incoming.is_some_and(|id| {
                        next.is_some_and(|n| n.edges.binary_search(&(s, id)).is_ok())
                    }) {
                        push(Detach((**key).clone(), self.keys[s as usize].clone()))?;
                    }
                }
            }
            if let Some(r) = next {
                for &(s, o) in &r.edges {
                    if Some(o) != incoming {
                        continue;
                    }
                    if !has && old.is_none() {
                        return Err(unknown());
                    }
                    if !owner.is_some_and(|id| {
                        old.is_some_and(|n| n.edges.binary_search(&(s, id)).is_ok())
                    }) {
                        push(Attach((**key).clone(), self.keys[s as usize].clone()))?;
                    }
                }
            }
            if retiring {
                push(Retire((**key).clone()))?;
            }
        }
        // Keep old serialized batch order for existing preview digests and receipts.
        fn order(e: &Edit) -> (u8, &RecordRef, Option<&Key>) {
            match e {
                Register(r) => (0, r, None),
                Detach(r, s) => (1, r, Some(s)),
                Attach(r, s) => (2, r, Some(s)),
                Retire(r) => (3, r, None),
                Reinstate(_) => unreachable!(),
            }
        }
        edits.sort_unstable_by(|a, b| order(a).cmp(&order(b)));
        let digest = json::hash(&Value::List(vec![
            self.hash().into(),
            src.hash().into(),
            scope.into(),
            (revision as i64).into(),
        ]));
        Ok(Preview {
            batch: Batch {
                operation_id: digest.clone(),
                scope: scope.into(),
                expected_revision: revision,
                edits,
            },
            digest,
        })
    }
    pub fn manifest(&self) -> Result<nexus::ContentManifest> {
        let mut m = nexus::ContentManifest::new(&self.package, &self.version, &self.hash())?;
        m.definitions
            .insert("catalog.json".into(), m.content_hash.clone());
        m.add_definition(
            "symbols.json",
            &self.vocab.to_file(&self.package, &self.version),
        );
        m.schema_versions.insert("blackaxiom.sigil".into(), 1);
        m.required_capabilities
            .insert(nexus::association::READ.into());
        for f in &self.imports {
            m.dependencies
                .insert(req_str(f, "package_id")?, req_str(f, "version")?);
        }
        m.add_engine_section(
            "sigil",
            Value::map([
                ("catalog", "catalog.json".into()),
                ("symbols", "symbols.json".into()),
            ]),
        );
        Ok(m)
    }
    pub fn remap(
        &self,
        from: &RecordRef,
        to: RecordRef,
        authorized: &BTreeSet<String>,
    ) -> Result<Self> {
        reference(&to.to_value())?;
        if self.by_ref.contains_key(&to) {
            return Err(err(Code::DuplicateConflict, "target already registered"));
        }
        let i = self.active(from)? as usize;
        let r = &self.refs[i];
        for o in std::iter::once(r.owner).chain(r.edges.iter().map(|e| e.1)) {
            if !authorized.contains(&self.scopes[o as usize]) {
                return Err(err(Code::NotAuthorised, "missing remap approval"));
            }
        }
        let mut out = self.clone();
        out.refs[i].key = Arc::new(to);
        out.by_ref.remove(from);
        out.by_ref.insert(out.refs[i].key.clone(), i as u32);
        out.insert_ref(from.clone(), r.owner, true);
        Self::from_value(&out.export())
    }
}
pub fn parse_selection(v: &Value) -> Result<Selection> {
    check(v, &["all", "any", "none", "instance", "namespace"])?;
    let terms = |k| opt(v, k)?.iter().map(symbol).collect::<Result<Vec<_>>>();
    let text = |k| {
        v.get(k)
            .map(string)
            .transpose()
            .map(|s| s.map(str::to_string))
    };
    Ok(Selection {
        all: terms("all")?,
        any: v.get("any").map(|_| terms("any")).transpose()?,
        none: terms("none")?,
        instance: text("instance")?,
        namespace: text("namespace")?,
    })
}
/// JSON boundary for local trusted tooling and native read handles.
pub fn query(c: &Catalog, v: &Value) -> Result<Value> {
    match string(req(v, "op")?)? {
        "labels" => {
            let rows: Vec<_> = c
                .symbols(&reference(req(v, "reference")?)?)?
                .take(4097)
                .map(symbol_value)
                .collect();
            if rows.len() > 4096 {
                return Err(limit());
            }
            Ok(Value::List(rows))
        }
        "find" => {
            let (k, id) = symbol(req(v, "symbol")?)?;
            let hits = c.matching(k, &id)?;
            if hits.len() > 4096 {
                return Err(limit());
            }
            Ok(Value::List(hits.map(RecordRef::to_value).collect()))
        }
        "select" => {
            let num = |k, n| {
                v.get(k).map_or(Ok(n), |x| {
                    x.as_int()
                        .and_then(|i| usize::try_from(i).ok())
                        .ok_or_else(limit)
                })
            };
            let page = c.select(
                &parse_selection(req(v, "query")?)?,
                v.get("after").map(string).transpose()?,
                num("limit", 100)?,
                num("budget", 10000)?,
            )?;
            Ok(Value::map([
                (
                    "rows",
                    Value::List(page.rows.iter().map(RecordRef::to_value).collect()),
                ),
                ("next", page.next.map_or(Value::Null, Value::from)),
                ("inspected", (page.inspected as i64).into()),
            ]))
        }
        _ => Err(invalid("unknown query")),
    }
}
