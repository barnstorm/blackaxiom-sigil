//! Semantic associations. The mutable catalog belongs to a trusted editor.
//! Give untrusted clients a filtered projection, never the backing catalog.
pub use nexus::{association::Discovery, RecordRef, SymbolKind};
use nexus::{
    json,
    message::{req, req_int, req_str},
    ErrorCode as Code, LabelSpace, NexusError, QualifiedId, Result, Symbol, Value, Vocabulary,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
type Key = (SymbolKind, String);
fn err(code: Code, s: impl Into<String>) -> NexusError {
    NexusError::new(code, s)
}
fn invalid(s: impl Into<String>) -> NexusError {
    err(Code::InvalidSchema, s)
}
fn limit() -> NexusError {
    err(Code::WorkLimitReached, "catalog limit exceeded")
}
fn unknown() -> NexusError {
    err(Code::UnknownReference, "unknown endpoint")
}
fn check(v: &Value, fields: &[&str]) -> Result<()> {
    for k in v.as_map().ok_or_else(|| invalid("expected object"))?.keys() {
        if !fields.contains(&k.as_str()) {
            return Err(invalid(format!("unexpected field {k}")));
        }
    }
    Ok(())
}
fn list<'a>(v: &'a Value, k: &str) -> Result<&'a [Value]> {
    v.get(k)
        .and_then(Value::as_list)
        .ok_or_else(|| invalid(format!("expected array: {k}")))
}
fn opt<'a>(v: &'a Value, k: &str) -> Result<&'a [Value]> {
    if v.get(k).is_some() {
        list(v, k)
    } else {
        Ok(&[])
    }
}
fn name(s: &str) -> Result<&str> {
    if s.len() > 4096 {
        return Err(limit());
    }
    QualifiedId::parse(s)?;
    Ok(s)
}
fn string(v: &Value) -> Result<&str> {
    v.as_str().ok_or_else(|| invalid("expected string"))
}
fn reference(v: &Value) -> Result<RecordRef> {
    let r = RecordRef::from_value(v)?;
    if r.instance_id
        .chars()
        .any(|c| c.is_whitespace() || c.is_control())
        || r.instance_id.len() + r.namespace.len() + r.local_id.len() > 4096
    {
        return Err(invalid("invalid reference"));
    }
    Ok(r)
}
pub fn symbol_value((k, id): &Key) -> Value {
    Value::map([("kind", k.as_str().into()), ("id", id.as_str().into())])
}
fn symbol(v: &Value) -> Result<Key> {
    check(v, &["kind", "id"])?;
    Ok((
        SymbolKind::parse(string(req(v, "kind")?)?).ok_or_else(|| invalid("unknown kind"))?,
        req_str(v, "id")?,
    ))
}
fn scope(v: &Value) -> Result<String> {
    Ok(name(string(req(v, "scope")?)?)?.to_owned())
}
#[derive(Clone)]
struct Registration {
    key: Arc<RecordRef>,
    owner: u32,
    retired: bool,
    // symbol row, contributing scope row
    edges: Vec<(u32, u32)>,
}
#[derive(Clone)]
pub struct Catalog {
    view: std::collections::hash_map::RandomState,
    package: String,
    version: String,
    imports: Vec<Value>,
    marks: Vec<String>,
    private: BTreeSet<String>,
    vocab: Arc<Vocabulary>,
    space: Arc<LabelSpace>,
    keys: Arc<Vec<Key>>,
    by_key: Arc<HashMap<(SymbolKind, nexus::Label), u32>>,
    scopes: Vec<String>,
    scope_index: HashMap<String, u32>,
    refs: Vec<Registration>,
    by_ref: BTreeMap<Arc<RecordRef>, u32>,
    domains: HashMap<String, HashMap<String, u32>>,
    contributions: usize,
    postings: Vec<Vec<u32>>,
}
impl Catalog {
    pub fn parse(text: &str) -> Result<Self> {
        if text.len() > 2047 * 1024 * 1024 {
            return Err(limit());
        }
        decode::parse(text)
    }
    pub fn from_value(v: &Value) -> Result<Self> {
        check(
            v,
            &[
                "format",
                "format_version",
                "package_id",
                "version",
                "marks",
                "imports",
                "private_scopes",
                "references",
                "associations",
            ],
        )?;
        if req_str(v, "format")? != "blackaxiom.sigil" || req_int(v, "format_version")? != 1 {
            return Err(err(
                Code::IncompatibleVersion,
                "expected blackaxiom.sigil v1",
            ));
        }
        let package = req_str(v, "package_id")?;
        name(&package)?;
        let version = req_str(v, "version")?;
        if version.is_empty() {
            return Err(invalid("empty version"));
        }
        let mut imports = opt(v, "imports")?.to_vec();
        imports.sort_by_cached_key(|p| {
            p.get("package_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned()
        });
        let mut vocab = Vocabulary::new();
        let mut packs = BTreeSet::from([package.clone()]);
        for f in &imports {
            let mut part = Vocabulary::new();
            part.add_file(f)?;
            let id = req_str(f, "package_id")?;
            name(&id)?;
            if !packs.insert(id)
                || req_str(f, "version")?.is_empty()
                || part.hash() != req_str(f, "hash")?
                || part.len() != list(f, "symbols")?.len()
            {
                return Err(invalid("duplicate or unpinned symbol file"));
            }
            for s in part.symbols() {
                if let Some(old) = vocab.get(s.kind, &s.id) {
                    if old.owner != s.owner || old.version != s.version || old.hash != s.hash {
                        return Err(err(Code::IncompatibleVersion, "conflicting symbol pin"));
                    }
                }
            }
            vocab.add_file(f)?;
        }
        let mut marks = vec![];
        for m in list(v, "marks")? {
            let id = name(string(m)?)?;
            if vocab.contains(SymbolKind::Mark, id) {
                return Err(err(Code::DuplicateConflict, "duplicate mark"));
            }
            vocab.define(Symbol::new(
                SymbolKind::Mark,
                id,
                &package,
                &version,
                Value::map([]),
            )?)?;
            marks.push(id.to_owned());
        }
        marks.sort();
        if !vocab.unresolved_in_definitions().is_empty() {
            return Err(unknown());
        }
        let space = LabelSpace::from_vocabulary(&vocab);
        let mut keys: Vec<Key> = vocab.symbols().map(|s| (s.kind, s.id.clone())).collect();
        keys.sort_by(|a, b| (a.0.as_str(), &a.1).cmp(&(b.0.as_str(), &b.1)));
        let by_key = keys
            .iter()
            .enumerate()
            .map(|(i, (k, id))| ((*k, space.find(id).unwrap()), i as u32))
            .collect();
        let mut private = BTreeSet::new();
        for x in opt(v, "private_scopes")? {
            if !private.insert(name(string(x)?)?.to_string()) {
                return Err(invalid("repeated private scope"));
            }
        }
        let mut c = Self {
            view: Default::default(),
            package,
            version,
            imports,
            marks,
            private,
            vocab: Arc::new(vocab),
            space: Arc::new(space),
            postings: vec![vec![]; keys.len()],
            keys: Arc::new(keys),
            by_key: Arc::new(by_key),
            refs: vec![],
            by_ref: BTreeMap::new(),
            domains: HashMap::new(),
            contributions: 0,
            scopes: vec![],
            scope_index: HashMap::new(),
        };
        if list(v, "references")?.len() > 4_000_000 || list(v, "associations")?.len() > 32_000_000 {
            return Err(limit());
        }
        for (i, r) in list(v, "references")?.iter().enumerate() {
            check(
                r,
                &["instance_id", "namespace", "local_id", "scope", "retired"],
            )?;
            let key = reference(r)?;
            let owner = c.intern_scope(&scope(r)?);
            if c.domain_owner(&key).is_some_and(|o| o != owner) {
                return Err(err(
                    Code::DuplicateConflict,
                    format!("references/{i} conflicting domain owner"),
                ));
            }
            if c.by_ref.contains_key(&key) {
                return Err(err(
                    Code::DuplicateConflict,
                    format!("references/{i} duplicate {key}"),
                ));
            }
            let retired = match r.get("retired") {
                None => false,
                Some(Value::Bool(b)) => *b,
                _ => return Err(invalid("retired must be boolean")),
            };
            c.insert_ref(key, owner, retired);
        }
        for (i, a) in list(v, "associations")?.iter().enumerate() {
            check(a, &["reference", "symbol", "scope"])?;
            let r = req(a, "reference")?;
            check(r, &["instance_id", "namespace", "local_id"])?;
            let row = *c.by_ref.get(&reference(r)?).ok_or_else(|| {
                err(
                    Code::UnknownReference,
                    format!("associations/{i}/reference"),
                )
            })?;
            let (k, id) = symbol(req(a, "symbol")?)?;
            let sid = c
                .resolve(k, &id)
                .map_err(|_| err(Code::UnknownReference, format!("associations/{i}/symbol")))?;
            let scope = c.intern_scope(&scope(a)?);
            c.refs[row as usize].edges.push((sid, scope));
        }
        c.finish()
    }
    fn finish(mut self) -> Result<Self> {
        let c = &mut self;
        c.contributions = c.refs.iter().map(|r| r.edges.len()).sum();
        for &rid in c.by_ref.values() {
            let r = &mut c.refs[rid as usize];
            r.edges.sort_unstable();
            if r.edges.windows(2).any(|w| w[0] == w[1]) {
                return Err(err(
                    Code::DuplicateConflict,
                    format!("duplicate association on {}", r.key),
                ));
            }
            if !r.retired {
                for &(s, _) in &r.edges {
                    let p = &mut c.postings[s as usize];
                    if p.last() != Some(&rid) {
                        p.push(rid)
                    }
                }
            }
        }
        Ok(self)
    }
    fn intern_scope(&mut self, s: &str) -> u32 {
        *self.scope_index.entry(s.to_owned()).or_insert_with(|| {
            let n = self.scopes.len() as u32;
            self.scopes.push(s.into());
            n
        })
    }
    fn domain_owner(&self, key: &RecordRef) -> Option<u32> {
        self.domains
            .get(&key.instance_id)?
            .get(&key.namespace)
            .copied()
    }
    fn insert_ref(&mut self, key: RecordRef, owner: u32, retired: bool) -> u32 {
        if self.domain_owner(&key).is_none() {
            self.domains
                .entry(key.instance_id.clone())
                .or_default()
                .insert(key.namespace.clone(), owner);
        }
        let id = self.refs.len() as u32;
        let key = Arc::new(key);
        self.by_ref.insert(key.clone(), id);
        self.refs.push(Registration {
            key,
            owner,
            retired,
            edges: vec![],
        });
        id
    }
    pub fn vocabulary(&self) -> &Vocabulary {
        &self.vocab
    }
    pub fn package_id(&self) -> &str {
        &self.package
    }
    pub fn version(&self) -> &str {
        &self.version
    }
    pub fn label_space(&self) -> &LabelSpace {
        &self.space
    }
    fn resolve(&self, k: SymbolKind, id: &str) -> Result<u32> {
        self.space
            .find(id)
            .and_then(|l| self.by_key.get(&(k, l)).copied())
            .ok_or_else(unknown)
    }
    fn active(&self, key: &RecordRef) -> Result<u32> {
        self.by_ref
            .get(key)
            .copied()
            .filter(|i| !self.refs[*i as usize].retired)
            .ok_or_else(unknown)
    }
    pub fn references(&self) -> impl Iterator<Item = &RecordRef> {
        self.by_ref
            .iter()
            .filter(|(_, i)| !self.refs[**i as usize].retired)
            .map(|(r, _)| r.as_ref())
    }
    pub fn matching(
        &self,
        k: SymbolKind,
        id: &str,
    ) -> Result<impl ExactSizeIterator<Item = &RecordRef>> {
        let s = self.resolve(k, id)?;
        Ok(self.postings[s as usize]
            .iter()
            .map(|i| self.refs[*i as usize].key.as_ref()))
    }
    pub fn symbols(&self, r: &RecordRef) -> Result<impl Iterator<Item = &Key>> {
        let row = self.active(r)?;
        let mut last = None;
        Ok(self.refs[row as usize]
            .edges
            .iter()
            .filter_map(move |&(s, _)| {
                if last == Some(s) {
                    None
                } else {
                    last = Some(s);
                    Some(&self.keys[s as usize])
                }
            }))
    }
    pub fn export(&self) -> Value {
        let mut refs = vec![];
        let mut associations = vec![];
        for &row in self.by_ref.values() {
            let r = &self.refs[row as usize];
            let owner = &self.scopes[r.owner as usize];
            let key = r.key.to_value();
            let mut doc = key.clone();
            if let Value::Map(m) = &mut doc {
                m.insert("scope".into(), owner.as_str().into());
                if r.retired {
                    m.insert("retired".into(), true.into());
                }
            }
            refs.push(doc);
            let mut edges = r.edges.clone();
            edges.sort_unstable_by_key(|&(s, o)| (s, &self.scopes[o as usize]));
            for (s, o) in edges {
                let scope = &self.scopes[o as usize];
                associations.push(Value::map([
                    ("reference", key.clone()),
                    ("scope", scope.as_str().into()),
                    ("symbol", symbol_value(&self.keys[s as usize])),
                ]));
            }
        }
        let mut doc = Value::map([
            ("format", "blackaxiom.sigil".into()),
            ("format_version", 1.into()),
            ("package_id", self.package.as_str().into()),
            ("version", self.version.as_str().into()),
            (
                "marks",
                Value::List(self.marks.iter().cloned().map(Value::from).collect()),
            ),
            ("references", Value::List(refs)),
            ("associations", Value::List(associations)),
        ]);
        if let Value::Map(m) = &mut doc {
            if !self.imports.is_empty() {
                m.insert("imports".into(), Value::List(self.imports.clone()));
            }
            if !self.private.is_empty() {
                m.insert(
                    "private_scopes".into(),
                    Value::List(self.private.iter().cloned().map(Value::from).collect()),
                );
            }
        }
        doc
    }
    pub fn public(&self) -> Result<Self> {
        self.clone().into_public()
    }
    /// Trusted hosts may explicitly grant additional source scopes.
    pub fn permitted(&self, grants: &BTreeSet<String>) -> Result<Self> {
        let mut projection = self.clone();
        projection.private.retain(|s| !grants.contains(s));
        projection.into_public()
    }
    pub fn into_public(mut self) -> Result<Self> {
        self.view = Default::default();
        if self.private.is_empty() && !self.refs.iter().any(|r| r.retired) {
            return Ok(self);
        }
        let hidden: Vec<_> = self
            .scopes
            .iter()
            .map(|s| self.private.contains(s))
            .collect();
        self.refs.retain_mut(|r| {
            if r.retired || hidden[r.owner as usize] {
                return false;
            }
            r.edges.retain(|&(_, o)| !hidden[o as usize]);
            true
        });
        self.private.clear();
        self.domains.clear();
        for r in &self.refs {
            if self.domain_owner(&r.key).is_none() {
                self.domains
                    .entry(r.key.instance_id.clone())
                    .or_default()
                    .insert(r.key.namespace.clone(), r.owner);
            }
        }
        self.by_ref = self
            .refs
            .iter()
            .enumerate()
            .map(|(i, r)| (r.key.clone(), i as u32))
            .collect();
        for posting in &mut self.postings {
            posting.clear()
        }
        self.finish()
    }
    pub fn hash(&self) -> String {
        json::sha256_hex(self.canonical().as_bytes())
    }
    pub fn pinned(text: &str, expected: &str) -> Result<Self> {
        let c = Self::parse(text)?;
        if c.hash() != expected {
            return Err(err(Code::IncompatibleVersion, "catalog hash mismatch"));
        }
        Ok(c)
    }
}
impl Discovery for Catalog {
    fn find(&self, k: SymbolKind, id: &str) -> Result<Vec<RecordRef>> {
        Ok(self.matching(k, id)?.cloned().collect())
    }
    fn labels(&self, r: &RecordRef) -> Result<Vec<Key>> {
        Ok(self.symbols(r)?.cloned().collect())
    }
}

pub use nexus::association::{
    Applied, Batch, Browse, Changes, Edit, Invalidation, Page, Selection, Writer,
};
mod editor;
mod query;
pub use editor::*;

mod source;
pub use source::*;
mod abi;
mod decode;
impl Catalog {
    /// Heap capacities of both posting directions, including vector headers.
    /// Excludes the reference identity dictionary and declaration text.
    pub fn index_bytes(&self) -> usize {
        self.refs
            .iter()
            .map(|r| std::mem::size_of_val(&r.edges) + 8 * r.edges.capacity())
            .sum::<usize>()
            + self
                .postings
                .iter()
                .map(|p| std::mem::size_of_val(p) + 4 * p.capacity())
                .sum::<usize>()
    }
}
mod provider;
pub use provider::Snapshot;
mod encode;
