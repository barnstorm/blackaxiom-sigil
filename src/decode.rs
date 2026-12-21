//! Decode the large association array directly to row numbers. Keep the
//! ordinary NEXUS decoder for the much smaller vocabulary and registration tables.
use super::*;
use serde::{
    de::{Deserializer, SeqAccess, Visitor},
    Deserialize,
};
use serde_json::value::RawValue;
use std::borrow::Cow;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Root<'a> {
    #[serde(borrow)]
    format: &'a RawValue,
    format_version: &'a RawValue,
    package_id: &'a RawValue,
    version: &'a RawValue,
    marks: &'a RawValue,
    references: &'a RawValue,
    associations: &'a RawValue,
    #[serde(default, deserialize_with = "present")]
    imports: Option<&'a RawValue>,
    #[serde(default, deserialize_with = "present")]
    private_scopes: Option<&'a RawValue>,
}
fn present<'a, D: Deserializer<'a>>(d: D) -> std::result::Result<Option<&'a RawValue>, D::Error> {
    Deserialize::deserialize(d).map(Some)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Triple<'a> {
    #[serde(borrow)]
    instance_id: Cow<'a, str>,
    #[serde(borrow)]
    namespace: Cow<'a, str>,
    #[serde(borrow)]
    local_id: Cow<'a, str>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Name<'a> {
    #[serde(borrow)]
    kind: Cow<'a, str>,
    #[serde(borrow)]
    id: Cow<'a, str>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Link<'a> {
    #[serde(borrow)]
    reference: Triple<'a>,
    #[serde(borrow)]
    scope: Cow<'a, str>,
    #[serde(borrow)]
    symbol: Name<'a>,
}
struct Links<'a>(&'a mut Catalog, &'a mut Option<NexusError>);
impl<'de> Visitor<'de> for Links<'_> {
    type Value = ();
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("association list")
    }
    fn visit_seq<A: SeqAccess<'de>>(
        self,
        mut seq: A,
    ) -> std::result::Result<Self::Value, A::Error> {
        let c = self.0;
        // Stop the sequence with a deserializer error so its trailing-data
        // check cannot overwrite the first application-level refusal.
        let mut reject = |e: NexusError| {
            let cause = <A::Error as serde::de::Error>::custom(&e);
            *self.1 = Some(e);
            cause
        };
        let lookup: HashMap<_, _> = c
            .by_ref
            .iter()
            .map(|(r, i)| {
                (
                    (
                        r.instance_id.as_str(),
                        r.namespace.as_str(),
                        r.local_id.as_str(),
                    ),
                    *i,
                )
            })
            .collect();
        let symbols: HashMap<_, _> = c
            .keys
            .iter()
            .enumerate()
            .map(|(i, (k, id))| ((k.as_str(), id.as_str()), i as u32))
            .collect();
        let mut n = 0;
        while let Some(link) = seq.next_element::<Link>()? {
            if n >= 32_000_000 {
                return Err(reject(limit()));
            }
            let r = link.reference;
            let Some(&row) = lookup.get(&(
                r.instance_id.as_ref(),
                r.namespace.as_ref(),
                r.local_id.as_ref(),
            )) else {
                return Err(reject(err(
                    Code::UnknownReference,
                    format!("associations/{n}/reference"),
                )));
            };
            let Some(&sid) = symbols.get(&(link.symbol.kind.as_ref(), link.symbol.id.as_ref()))
            else {
                return Err(reject(err(
                    Code::UnknownReference,
                    format!("associations/{n}/symbol"),
                )));
            };
            let owner = if let Some(o) = c.scope_index.get(link.scope.as_ref()) {
                *o
            } else {
                if let Err(e) = name(&link.scope) {
                    return Err(reject(e));
                }
                let o = c.scopes.len() as u32;
                c.scopes.push(link.scope.to_string());
                c.scope_index.insert(link.scope.into_owned(), o);
                o
            };
            c.refs[row as usize].edges.push((sid, owner));
            n += 1;
        }
        Ok(())
    }
}
pub(super) fn parse(s: &str) -> Result<Catalog> {
    if !s.trim_start().starts_with('{') {
        return Err(invalid("catalog must be an object"));
    }
    let bad = |e: serde_json::Error| invalid(e.to_string());
    let r: Root = serde_json::from_str(s).map_err(bad)?;
    let mut doc = Value::map([
        ("format", json::parse(r.format.get())?),
        ("format_version", json::parse(r.format_version.get())?),
        ("package_id", json::parse(r.package_id.get())?),
        ("version", json::parse(r.version.get())?),
        ("marks", json::parse(r.marks.get())?),
        ("references", json::parse(r.references.get())?),
        ("associations", Value::List(vec![])),
    ]);
    if let Value::Map(m) = &mut doc {
        for (k, val) in [("imports", r.imports), ("private_scopes", r.private_scopes)] {
            if let Some(v) = val {
                m.insert(k.into(), json::parse(v.get())?);
            }
        }
    }
    let mut c = Catalog::from_value(&doc)?;
    drop(doc);
    let raw = r.associations.get();
    // Derived struct deserializers accept tuples. Reject any nested array in
    // this table by delegating unusual inputs to the strict schema decoder.
    if raw.get(1..).is_some_and(|x| x.contains('[')) {
        return Catalog::from_value(&json::parse(s)?);
    }
    let mut refusal = None;
    serde_json::Deserializer::from_str(raw)
        .deserialize_seq(Links(&mut c, &mut refusal))
        .map_err(|e| refusal.unwrap_or_else(|| bad(e)))?;
    c.finish()
}
