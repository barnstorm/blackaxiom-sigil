use super::*;
use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    ptr, slice, str,
};
#[repr(C)]
pub struct Buffer {
    data: *mut u8,
    len: usize,
}
fn run(f: impl FnOnce() -> Result<()>) -> i32 {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(())) => 0,
        Ok(Err(e)) => e.code.abi_status(),
        Err(_) => 99,
    }
}
unsafe fn text<'a>(p: *const u8, n: usize) -> Result<&'a str> {
    if p.is_null() || n > 256 * 1024 * 1024 {
        return Err(invalid("input"));
    }
    str::from_utf8(slice::from_raw_parts(p, n)).map_err(|_| invalid("utf8"))
}
#[no_mangle]
pub extern "C" fn sigil_abi_version() -> u32 {
    1
}
#[no_mangle]
pub unsafe extern "C" fn sigil_open(p: *const u8, n: usize, out: *mut *mut Catalog) -> i32 {
    if out.is_null() {
        return 1;
    }
    *out = ptr::null_mut();
    run(|| {
        let c = Catalog::parse(text(p, n)?)?.into_public()?;
        *out = Box::into_raw(Box::new(c));
        Ok(())
    })
}
#[no_mangle]
pub unsafe extern "C" fn sigil_query(
    c: *const Catalog,
    p: *const u8,
    n: usize,
    out: *mut Buffer,
) -> i32 {
    if out.is_null() {
        return 1;
    }
    *out = Buffer {
        data: ptr::null_mut(),
        len: 0,
    };
    run(|| {
        let c = c.as_ref().ok_or_else(|| invalid("null catalog"))?;
        let v = json::parse(text(p, n)?)?;
        let results = match &v {
            Value::List(v) if v.len() <= 4096 => {
                let mut remaining = 4096usize;
                let mut results = Vec::with_capacity(v.len());
                for q in v {
                    let answer = query(c, q)?;
                    let rows = answer
                        .as_list()
                        .or_else(|| answer.get("rows").and_then(Value::as_list))
                        .ok_or_else(limit)?;
                    remaining = remaining.checked_sub(rows.len()).ok_or_else(limit)?;
                    results.push(answer);
                }
                Value::List(results)
            }
            Value::List(_) => return Err(limit()),
            _ => query(c, &v)?,
        };
        let bytes = json::encode(&results).into_bytes().into_boxed_slice();
        *out = Buffer {
            len: bytes.len(),
            data: Box::into_raw(bytes) as *mut u8,
        };
        Ok(())
    })
}
#[no_mangle]
pub unsafe extern "C" fn sigil_free(b: Buffer) {
    if !b.data.is_null() {
        drop(Box::from_raw(ptr::slice_from_raw_parts_mut(b.data, b.len)))
    }
}
#[no_mangle]
pub unsafe extern "C" fn sigil_close(c: *mut Catalog) {
    if !c.is_null() {
        drop(Box::from_raw(c))
    }
}
