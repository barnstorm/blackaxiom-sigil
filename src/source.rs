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
        let own = |c: &Catalog| {
            let mut regs = BTreeSet::new();
            let mut links = BTreeSet::new();
            for r in &c.refs {
                if r.retired {
                    continue;
                }
                if c.scopes[r.owner as usize] == scope {
                    regs.insert((*r.key).clone());
                }
                for &(s, o) in &r.edges {
                    if c.scopes[o as usize] == scope {
                        links.insert(((*r.key).clone(), c.keys[s as usize].clone()));
                    }
                }
            }
            (regs, links)
        };
        let (old, links) = own(self);
        let (new, next) = own(src);
        let mut edits = vec![];
        for k in new.difference(&old) {
            if self.by_ref.contains_key(k) {
                return Err(err(
                    Code::DuplicateConflict,
                    "registration collision or retired identity",
                ));
            }
            edits.push(Register(k.clone()));
        }
        for (r, s) in links.difference(&next) {
            edits.push(Detach(r.clone(), s.clone()))
        }
        for (r, s) in next.difference(&links) {
            if !new.contains(r) {
                self.active(r)?;
            }
            edits.push(Attach(r.clone(), s.clone()))
        }
        for k in old.difference(&new) {
            let r = &self.refs[self.active(k)? as usize];
            if r.edges
                .iter()
                .any(|&(_, o)| self.scopes[o as usize] != scope)
            {
                return Err(err(
                    Code::PreconditionFailed,
                    format!("repair dependent associations on {k} before retirement"),
                ));
            }
            edits.push(Retire(k.clone()))
        }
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
