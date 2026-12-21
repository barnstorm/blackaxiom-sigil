"""Read the public sample pack using only Python's standard library."""
import argparse
import hashlib
import json
from pathlib import Path
import re


def digest(doc):
    encoded = json.dumps(doc, sort_keys=True, separators=(",", ":"), ensure_ascii=False)
    return hashlib.sha256(encoded.encode()).hexdigest()


def read(root):
    def load(name):
        path = (root / name).resolve(strict=True)
        if not path.is_relative_to(root):
            raise ValueError("path escapes pack")
        return json.loads(path.read_bytes())

    head = load("current.json")
    generation = head["generation"]
    if not re.fullmatch("[0-9a-f]{64}", generation):
        raise ValueError("invalid generation")
    manifest = load(generation + "/manifest.json")
    catalog = load(generation + "/catalog.json")
    if digest(manifest) != head["manifest_hash"] or digest(catalog) != generation:
        raise ValueError("hash mismatch")
    symbols = load(generation + "/symbols.json")
    if (manifest["content_hash"] != generation or
            manifest["definitions"] != {"catalog.json": generation, "symbols.json": digest(symbols)} or
            manifest["pack_id"] != catalog["package_id"] or manifest["version"] != catalog["version"]):
        raise ValueError("catalog or vocabulary differs from manifest")
    if catalog["format"] != "blackaxiom.sigil" or catalog["format_version"] != 1:
        raise ValueError("unsupported catalog")
    if catalog.get("private_scopes") or any(r.get("retired") for r in catalog["references"]):
        raise ValueError("expected a public export")

    def identity(r):
        return r["instance_id"], r["namespace"], r["local_id"]

    rows = {identity(r): set() for r in catalog["references"]}
    names = {("mark", m): set() for m in catalog["marks"]}
    for file in catalog.get("imports", []):
        for s in file["symbols"]:
            names.setdefault((s["kind"], s["id"]), set())
    for edge in catalog["associations"]:
        r = identity(edge["reference"])
        s = edge["symbol"]["kind"], edge["symbol"]["id"]
        rows[r].add(s)
        names[s].add(r)
    return generation, names, rows


if __name__ == "__main__":
    args = argparse.ArgumentParser()
    args.add_argument("pack", type=Path)
    generation, names, rows = read(args.parse_args().pack.resolve(strict=True))
    repair = names["mark", "coast:net_repair"]
    quay = names["mark", "coast:waterfront"]
    places = {("port", "placement", "p1"), ("port", "placement", "p2")}
    assert repair == places | {("art", "asset", "bench7"), ("art", "composition", "shed2"), ("audio", "clip", "loop3")}
    assert repair & quay == places
    assert rows["port", "placement", "p1"] == rows["port", "placement", "p2"]
    assert len(rows) == 6
    print(generation, sorted(repair))
