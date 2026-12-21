"""Rehearse an upgrade and recovery using two independently extracted Windows distributions."""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory
from reader import read, digest


def require(condition, msg):
    if not condition:
        raise RuntimeError(msg)


def verify(root):
    for line in (root / "SHA256SUMS").read_text(encoding="utf-8-sig").splitlines():
        checksum, name = line.split("  ", 1)
        path = (root / name).resolve(strict=True)
        require(path.is_relative_to(root), "invalid package path")
        require(hashlib.sha256(path.read_bytes()).hexdigest() == checksum.lower(), name)
    for name in ("blackaxiom-sigil/Cargo.lock", "blackaxiom-nexus/Cargo.lock"):
        require((root / name).is_file(), "missing " + name)
    exe = root / "bin/sigil.exe"
    return hashlib.sha256(exe.read_bytes()).hexdigest()


def run(root, *args, reject=False):
    p = subprocess.run([root / "bin/sigil.exe", *args], capture_output=True)
    require(p.returncode == int(reject), f"{args} exit {p.returncode} {p.stderr}")
    value = json.loads(p.stderr if reject else p.stdout)
    if reject:
        require(value.get("code"), "expected a structured refusal")
    return value


def save(path, value):
    path.write_text(json.dumps(value), encoding="utf-8")
    return path


def drill(old, new, tmp):
    before, after = verify(old), verify(new)
    require(before != after, "two different binaries required")
    print("previous", before, "candidate", after)
    seed = old / "blackaxiom-sigil/fixtures/coast.json"
    previous, active, recovered = [tmp / name for name in ("previous", "active", "recovered")]
    run(old, "checkpoint", seed, previous)
    require(len(run(old, "find", previous, "mark", "coast:net_repair")) == 6, "T04")
    old_pin = run(old, "pack", previous, tmp / "previous-pack")
    shutil.copyfile(previous, active)
    ref = dict(instance_id="port", namespace="placement", local_id="p1")
    oak = dict(kind="mark", id="coast:oak")
    batch = dict(scope="coast:local", operation_id="manual", expected_revision=0,
                 edits=[dict(op="attach", reference=ref, symbol=oak)])
    local = save(tmp / "manual.json", batch)
    first = run(new, "apply", active, local)
    require(first["revision"] == first["changed"] == 1, "first commit")
    require(run(new, "apply", active, local) == first, "lost reply")
    changed = dict(batch, edits=[])
    run(new, "apply", active, save(tmp / "conflict.json", changed), reject=True)
    source = json.loads(seed.read_bytes())
    source["associations"] = [a for a in source["associations"] if not (
        a["reference"]["local_id"] == "bench7" and a["symbol"]["id"] == "coast:net_repair")]
    src = save(tmp / "artist.json", source)
    args = (src, "coast:assets", "--complete")
    preview = run(new, "preview", active, *args)
    require(len(preview["batch"]["edits"]) == 1, "expected one source change")
    require(run(old, "preview", active, *args) == preview, "prior preview diverged")
    imported = save(tmp / "imported.json", preview["batch"])
    second = run(new, "import", active, *args, preview["digest"])
    require(second["revision"] == 2, "source commit")
    run(new, "import", active, *args, preview["digest"], reject=True)
    require(not run(new, "preview", active, *args)["batch"]["edits"], "reimport drift")
    final = run(new, "validate", active)
    expected = run(new, "pack", active, tmp / "active-pack")
    require(expected != old_pin, "pin must change")
    generation = run(new, "verify-pack", tmp / "active-pack")
    require(generation == read(tmp / "active-pack")[0], "independent reader disagrees")
    # An internally consistent envelope cannot make an impossible receipt valid.
    broken = json.loads(active.read_bytes())
    broken["body"]["receipts"][0]["changed"] = 100001
    broken["hash"] = digest(broken["body"])
    run(new, "validate", save(tmp / "bad-receipt", broken), reject=True)
    # Preserve both the failed generation and its receipt ledger. Recover in a new directory.
    active.write_bytes(active.read_bytes()[:100])
    run(new, "validate", active, reject=True)
    symbols = tmp / "active-pack" / generation / "symbols.json"
    original = symbols.read_bytes()
    symbols.write_bytes(b"{}")
    run(new, "verify-pack", tmp / "active-pack", reject=True)
    try:
        read(tmp / "active-pack")
    except ValueError:
        pass
    else:
        raise RuntimeError("independent reader accepted broken vocabulary")
    symbols.write_bytes(original)
    failed = tmp / "active-pack" / generation / "catalog.json"
    failed.write_bytes(b"{")
    run(new, "verify-pack", tmp / "active-pack", reject=True)
    try:
        read(tmp / "active-pack")
    except ValueError:
        pass
    else:
        raise RuntimeError("independent reader accepted torn data")
    require(run(old, "verify-pack", tmp / "previous-pack") == old_pin["content_hash"], "old pin")
    shutil.copyfile(previous, recovered)
    run(old, "apply", recovered, imported, reject=True)  # cannot skip the acknowledged edit
    for path, ack in [(local, first), (imported, second)]:
        payload = json.loads(path.read_bytes())
        args = ("status", recovered, payload["scope"], payload["operation_id"])
        require(run(old, *args) is None, "unexpected receipt")
        require(run(old, "apply", recovered, path) == ack, "receipt mismatch")
        require(run(old, "apply", recovered, path) == ack, "retry mismatch")
        require(run(old, *args) == {k: ack[k] for k in ("changed", "revision")}, "status")
    for tool in (old, new):
        require(run(tool, "validate", recovered) == final, "wrong hash or revision")
        require(len(run(tool, "find", recovered, "mark", "coast:net_repair")) == 5, "T04 recovery")
        require(oak in run(tool, "labels", recovered, "port", "placement", "p1"), "lost local edit")
        require(oak not in run(tool, "labels", recovered, "port", "placement", "p2"), "edit leaked")
        require(not run(tool, "preview", recovered, src, "coast:assets", "--complete")["batch"]["edits"],
                "replay did not restore source")
    require(run(old, "pack", recovered, tmp / "recovered-pack") == expected, "manifest mismatch")
    require(run(old, "verify-pack", tmp / "recovered-pack") == generation, "wrong restored generation")
    require(read(tmp / "recovered-pack")[0] == generation, "reader refused restored pack")
    require((before, after) == (verify(old), verify(new)), "distributions changed during drill")
    print("ROLLBACK_OK", final, "public generation", generation, "two acknowledgements reconciled")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("previous", type=Path)
    parser.add_argument("candidate", type=Path)
    args = parser.parse_args()
    with TemporaryDirectory(prefix="sigil-drill-") as tmp:
        drill(args.previous.resolve(), args.candidate.resolve(), Path(tmp))
