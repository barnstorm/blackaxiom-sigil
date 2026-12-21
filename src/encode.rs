//! Canonical order is part of NEXUS's contract. Append directly rather than
//! allocating a map and copying every identifier for each contribution.
use super::*;
use nexus::json::write_str as push;
pub(super) fn triple(r: &RecordRef, out: &mut String) {
    out.push_str("{\"instance_id\":");
    push(&r.instance_id, out);
    out.push_str(",\"local_id\":");
    push(&r.local_id, out);
    out.push_str(",\"namespace\":");
    push(&r.namespace, out);
    out.push('}');
}
pub(super) fn endpoint(k: &Key, out: &mut String) {
    out.push_str("{\"id\":");
    push(&k.1, out);
    out.push_str(",\"kind\":");
    push(k.0.as_str(), out);
    out.push('}');
}
impl Catalog {
    pub fn canonical(&self) -> String {
        let mut out = String::from("{\"associations\":[");
        let mut scratch = Vec::new();
        let mut first = true;
        for &i in self.by_ref.values() {
            let r = &self.refs[i as usize];
            scratch.clear();
            scratch.extend_from_slice(&r.edges);
            scratch.sort_unstable_by_key(|&(s, o)| (s, &self.scopes[o as usize]));
            for &(s, o) in &scratch {
                if !first {
                    out.push(',')
                }
                first = false;
                out.push_str("{\"reference\":");
                triple(&r.key, &mut out);
                out.push_str(",\"scope\":");
                push(&self.scopes[o as usize], &mut out);
                out.push_str(",\"symbol\":");
                endpoint(&self.keys[s as usize], &mut out);
                out.push('}');
            }
        }
        out.push_str("],\"format\":\"blackaxiom.sigil\",\"format_version\":1");
        if !self.imports.is_empty() {
            out.push_str(",\"imports\":");
            out.push_str(&json::encode(&Value::List(self.imports.clone())))
        }
        out.push_str(",\"marks\":[");
        for (i, m) in self.marks.iter().enumerate() {
            if i > 0 {
                out.push(',')
            }
            push(m, &mut out)
        }
        out.push_str("],\"package_id\":");
        push(&self.package, &mut out);
        if !self.private.is_empty() {
            out.push_str(",\"private_scopes\":[");
            for (i, m) in self.private.iter().enumerate() {
                if i > 0 {
                    out.push(',')
                }
                push(m, &mut out)
            }
            out.push(']')
        }
        out.push_str(",\"references\":[");
        for (pos, &i) in self.by_ref.values().enumerate() {
            if pos > 0 {
                out.push(',')
            }
            let r = &self.refs[i as usize];
            triple(&r.key, &mut out);
            out.pop();
            if r.retired {
                out.push_str(",\"retired\":true")
            }
            out.push_str(",\"scope\":");
            push(&self.scopes[r.owner as usize], &mut out);
            out.push('}');
        }
        out.push_str("],\"version\":");
        push(&self.version, &mut out);
        out.push('}');
        out
    }
}
