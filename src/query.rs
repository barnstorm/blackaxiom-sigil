use super::*;
use std::hash::BuildHasher;
use std::ops::Bound::*;
impl Browse for Catalog {
    fn select(
        &self,
        q: &Selection,
        after: Option<&str>,
        size: usize,
        budget: usize,
    ) -> Result<Page> {
        if !(1..=4096).contains(&size)
            || !(1..=1_000_000).contains(&budget)
            || q.all.len() + q.none.len() + q.any.as_ref().map_or(0, Vec::len) > 64
        {
            return Err(limit());
        }
        let resolve = |v: &[Key]| {
            v.iter()
                .map(|(k, id)| self.resolve(*k, id))
                .collect::<Result<BTreeSet<_>>>()
        };
        let all = resolve(&q.all)?;
        let none = resolve(&q.none)?;
        let any = q.any.as_deref().map(resolve).transpose()?;
        let token = |row: u32| format!("{row:x}.{:016x}", self.view.hash_one((q, row)));
        let stale = || err(Code::StaleCursor, "query or view changed");
        let start = if let Some(t) = after {
            let i = u32::from_str_radix(t.split('.').next().unwrap(), 16).map_err(|_| stale())?;
            if t != token(i) {
                return Err(stale());
            }
            Some(&self.refs.get(i as usize).ok_or_else(stale)?.key)
        } else {
            None
        };
        let mut out = Page {
            rows: vec![],
            next: None,
            inspected: 0,
        };
        let mut last = None;
        let mut visit = |i: u32| {
            if out.inspected == budget || out.rows.len() == size {
                out.next = last.map(token);
                return false;
            }
            last = Some(i);
            out.inspected += 1;
            let r = &self.refs[i as usize];
            let has = |s: &u32| r.edges.binary_search_by_key(s, |e| e.0).is_ok();
            if !r.retired
                && q.instance.as_ref().is_none_or(|x| x == &r.key.instance_id)
                && q.namespace.as_ref().is_none_or(|x| x == &r.key.namespace)
                && all.iter().all(has)
                && any.as_ref().is_none_or(|v| v.iter().any(has))
                && !none.iter().any(has)
            {
                out.rows.push((*r.key).clone())
            }
            true
        };
        let tail = |s: &u32| {
            let p = &self.postings[*s as usize];
            &p[start.map_or(0, |k| {
                p.partition_point(|i| &self.refs[*i as usize].key <= k)
            })..]
        };
        if let Some(s) = all.iter().min_by_key(|s| self.postings[**s as usize].len()) {
            for &i in tail(s) {
                if !visit(i) {
                    break;
                }
            }
        } else if let Some(group) = &any {
            let mut lists: Vec<_> = group.iter().map(tail).collect();
            while let Some(&i) = lists
                .iter()
                .filter_map(|v| v.first())
                .min_by_key(|i| &self.refs[**i as usize].key)
            {
                if !visit(i) {
                    break;
                }
                for list in &mut lists {
                    if list.first() == Some(&i) {
                        *list = &list[1..]
                    }
                }
            }
        } else {
            let domain = q
                .instance
                .as_ref()
                .ok_or_else(|| invalid("enumeration needs instance"))?;
            let lower = RecordRef {
                instance_id: domain.clone(),
                namespace: q.namespace.clone().unwrap_or_default(),
                local_id: String::new(),
            };
            let from = start.map_or(Included(&lower), |r| Excluded(r.as_ref()));
            for (r, &i) in self.by_ref.range::<RecordRef, _>((from, Unbounded)) {
                if r.instance_id != *domain
                    || q.namespace.as_ref().is_some_and(|ns| ns != &r.namespace)
                    || !visit(i)
                {
                    break;
                }
            }
        }
        Ok(out)
    }
}
