use nexus::{json, ErrorCode as Code, NexusError, Result, Value};
use sigil::*;
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};
fn error(msg: impl ToString) -> NexusError {
    NexusError::new(Code::InvalidSchema, msg.to_string())
}
fn read(path: &Path) -> Result<String> {
    let mut s = String::new();
    File::open(path)
        .map_err(error)?
        .take(268435457)
        .read_to_string(&mut s)
        .map_err(error)?;
    if s.len() > 268435456 {
        return Err(error("source too large"));
    }
    Ok(s)
}
fn side(path: &Path, suffix: &str) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(suffix);
    p.into()
}
fn lock(path: &Path) -> Result<File> {
    let f = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(side(path, ".sigil-lock"))
        .map_err(error)?;
    f.try_lock()
        .map_err(|_| NexusError::new(Code::RevisionConflict, "another editor holds the file"))?;
    Ok(f)
}
fn write(path: &Path, v: &Value) -> Result<()> {
    write_text(path, &json::encode(v))
}
fn write_text(path: &Path, s: &str) -> Result<()> {
    let tmp = side(path, &format!(".{}.tmp", std::process::id()));
    let mut f = File::options()
        .create_new(true)
        .write(true)
        .open(&tmp)
        .map_err(error)?;
    f.write_all(s.as_bytes()).map_err(error)?;
    f.sync_all().map_err(error)?;
    drop(f);
    if read(&tmp)? != s {
        return Err(error("verification failed"));
    }
    fs::rename(tmp, path).map_err(error)?;
    #[cfg(unix)]
    File::open(
        path.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    )
    .and_then(|f| f.sync_all())
    .map_err(error)?;
    Ok(())
}
fn run(args: &[String]) -> Result<Value> {
    let arg = |i: usize| {
        args.get(i)
            .map(String::as_str)
            .ok_or_else(|| error("missing argument (see sigil --help)"))
    };
    let action = arg(0)?;
    let path = Path::new(arg(1)?);
    if action == "verify-pack" {
        let root = path.canonicalize().map_err(error)?;
        let load = |file: PathBuf| -> Result<String> {
            let p = file.canonicalize().map_err(error)?;
            if !p.starts_with(&root) {
                return Err(error("outside package root"));
            }
            read(&p)
        };
        let current = json::parse(&load(root.join("current.json"))?)?;
        let hash = nexus::message::req_str(&current, "generation")?;
        if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(error("invalid generation"));
        }
        let gen = root.join(&hash);
        let manifest = json::parse(&load(gen.join("manifest.json"))?)?;
        let c = Catalog::pinned(&load(gen.join("catalog.json"))?, &hash)?;
        if manifest != c.manifest()?.to_value()
            || nexus::message::req_str(&current, "manifest_hash")? != json::hash(&manifest)
            || json::parse(&load(gen.join("symbols.json"))?)?
                != c.vocabulary().to_file(c.package_id(), c.version())
        {
            return Err(error("invalid manifest or vocabulary"));
        }
        return Ok(hash.into());
    }
    let edit = matches!(
        action,
        "register" | "retire" | "reinstate" | "attach" | "detach" | "import" | "apply"
    );
    let _guard = if edit { Some(lock(path)?) } else { None };
    let original = read(path)?;
    let v = if edit || original.contains("sigil.checkpoint.1") {
        json::parse(&original)?
    } else {
        Value::Null
    };
    let durable = v.get("format").and_then(Value::as_str) == Some("sigil.checkpoint.1");
    let mut state = if durable {
        Editor::restore(&v, 4096)?
    } else if v == Value::Null {
        Editor::new(Catalog::parse(&original)?, 4096)
    } else {
        Editor::new(Catalog::from_value(&v)?, 4096)
    };
    let c = state.catalog();
    let r = || RecordRef::new(arg(2)?, arg(3)?, arg(4)?);
    let sym = |i| {
        Ok::<_, NexusError>((
            SymbolKind::parse(arg(i)?).ok_or_else(|| error("unknown kind"))?,
            arg(i + 1)?.to_owned(),
        ))
    };
    let output = |value: Value| -> Result<Value> {
        let dst = Path::new(arg(2)?);
        if dst.exists()
            && dst.canonicalize().map_err(error)? == path.canonicalize().map_err(error)?
        {
            return Err(error("output must differ from input"));
        }
        let _lock = lock(dst)?;
        write(dst, &value)?;
        Ok(json::hash(&value).into())
    };
    let batch = match action {
        "validate" => {
            return Ok(Value::map([
                ("hash", c.hash().into()),
                ("revision", (state.revision() as i64).into()),
            ]))
        }
        "find" => {
            let (k, id) = sym(2)?;
            return Ok(Value::List(
                c.matching(k, &id)?.map(RecordRef::to_value).collect(),
            ));
        }
        "labels" => return Ok(Value::List(c.symbols(&r()?)?.map(symbol_value).collect())),
        "select" => {
            let q = parse_selection(&json::parse(arg(2)?)?)?;
            let mut out = vec![];
            let mut cursor = None;
            loop {
                let p = c.select(&q, cursor.as_deref(), 4096, 100000)?;
                out.extend(p.rows.iter().map(RecordRef::to_value));
                cursor = p.next;
                if cursor.is_none() {
                    break;
                }
            }
            return Ok(Value::List(out));
        }
        "inspect" => return Ok(c.export()),
        "export" => return output(c.public()?.export()),
        "checkpoint" => return output(state.checkpoint()),
        "pack" => {
            let dir = Path::new(arg(2)?);
            let public = c.public()?;
            let hash = public.hash();
            let gen = dir.join(&hash);
            fs::create_dir_all(&gen).map_err(error)?;
            let _guard = lock(&dir.join("current"))?;
            let manifest = public.manifest()?.to_value();
            if gen.canonicalize().map_err(error)?.parent()
                != Some(dir.canonicalize().map_err(error)?.as_path())
            {
                return Err(error("generation escaped root"));
            }
            write_text(&gen.join("catalog.json"), &public.canonical())?;
            write(
                &gen.join("symbols.json"),
                &public
                    .vocabulary()
                    .to_file(public.package_id(), public.version()),
            )?;
            write(&gen.join("manifest.json"), &manifest)?;
            write(
                &dir.join("current.json"),
                &Value::map([
                    ("generation", hash.into()),
                    ("manifest_hash", json::hash(&manifest).into()),
                ]),
            )?;
            return Ok(manifest);
        }
        "preview" | "import" => {
            if arg(4)? != "--complete" {
                return Err(error("use --complete for source replacement"));
            }
            let src = Catalog::parse(&read(Path::new(arg(2)?))?)?;
            let p = c.preview(&src, arg(3)?, state.revision())?;
            if action == "preview" {
                return Ok(Value::map([
                    ("digest", p.digest.into()),
                    ("batch", batch_value(&p.batch)),
                ]));
            }
            if arg(5)? != p.digest {
                return Err(NexusError::new(Code::RevisionConflict, "stale preview"));
            }
            p.batch
        }
        "apply" => {
            if !durable {
                return Err(error("apply requires a checkpoint for durable receipts"));
            }
            parse_batch(&json::parse(&read(Path::new(arg(2)?))?)?)?
        }
        "status" => {
            let receipt = state.writer(arg(2)?)?.status(arg(3)?)?;
            return Ok(receipt.map_or(Value::Null, |a| {
                Value::map([
                    ("revision", (a.revision as i64).into()),
                    ("changed", (a.changed as i64).into()),
                ])
            }));
        }
        "register" | "retire" | "reinstate" | "attach" | "detach" => {
            let (e, n) = match action {
                "register" => (Edit::Register(r()?), 5),
                "retire" => (Edit::Retire(r()?), 5),
                "reinstate" => (Edit::Reinstate(r()?), 5),
                "attach" => (Edit::Attach(r()?, sym(5)?), 7),
                _ => (Edit::Detach(r()?, sym(5)?), 7),
            };
            if args.len() > n + 1 {
                return Err(error("too many arguments"));
            }
            Batch {
                scope: args
                    .get(n)
                    .cloned()
                    .unwrap_or_else(|| c.package_id().to_string()),
                operation_id: json::hash(&Value::List(
                    args.iter()
                        .cloned()
                        .map(Value::from)
                        .chain([Value::from(state.revision() as i64)])
                        .collect(),
                )),
                expected_revision: state.revision(),
                edits: vec![e],
            }
        }
        _ => return Err(error("unknown operation")),
    };
    let receipt = state.writer(&batch.scope)?.submit(&batch)?;
    let doc = if durable {
        state.checkpoint()
    } else {
        state.catalog().export()
    };
    if doc != v {
        if read(path)? != original {
            return Err(NexusError::new(Code::RevisionConflict, "file changed"));
        }
        write(&side(path, ".previous"), &v)?;
        if read(path)? != original {
            return Err(NexusError::new(Code::RevisionConflict, "file changed"));
        }
        write(path, &doc)?;
    }
    Ok(Value::map([
        ("changed", (receipt.changed as i64).into()),
        ("revision", (receipt.revision as i64).into()),
        ("operation_id", batch.operation_id.into()),
    ]))
}
fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0] == "--help" {
        println!(
            "sigil COMMAND FILE [arguments]
validate | inspect | find KIND ID | labels INSTANCE NS LOCAL | select JSON
register|retire|reinstate INSTANCE NS LOCAL [SCOPE]
attach|detach INSTANCE NS LOCAL KIND ID [SCOPE]
preview SOURCE SCOPE --complete | import SOURCE SCOPE --complete DIGEST
export OUTPUT | pack DIR | verify-pack DIR | checkpoint OUTPUT | apply BATCH | status SCOPE OPERATION"
        );
        return;
    }
    match run(&args) {
        Ok(v) => println!("{}", json::encode(&v)),
        Err(e) => {
            eprintln!(
                "{}",
                json::encode(&Value::map([
                    ("code", e.code.as_str().into()),
                    ("message", e.message.into())
                ]))
            );
            std::process::exit(1)
        }
    }
}
