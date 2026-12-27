"""Checks shared by the Podman release commands and their offline tests."""
import datetime
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tarfile
import tomllib
import urllib.request

ROOT = Path(__file__).resolve().parents[1]
LOCK = "usr/share/doc/schematron/Cargo.lock"
KEV = "https://www.cisa.gov/sites/default/files/feeds/known_exploited_vulnerabilities.json"


def require(condition, message):
    if not condition:
        raise SystemExit(f"error: {message}")


def revision(root=ROOT):
    def git(*args):
        return subprocess.check_output(["git", *args], cwd=root)

    head = git("rev-parse", "--verify", "HEAD").decode().strip()
    # Include even ignored files under the paths admitted by .containerignore.
    paths = ["Containerfile", ".containerignore", "rust-toolchain.toml"]
    for line in (root / ".containerignore").read_text().splitlines():
        if line.startswith("!") and not line.startswith("!.container-cache/"):
            paths.append(line[1:].removesuffix("/**"))
    changed = git("diff", "--name-only", head, "--", *paths) + git("ls-files", "--others", "--", *paths)
    require(not changed, f"uncommitted container inputs: {os.fsdecode(changed)}")
    return head


def digest(data):
    return "sha256:" + hashlib.sha256(data).hexdigest()


def verify_archive(path, version, commit, arch):
    with tarfile.open(path) as archive:
        def blob(descriptor):
            key = descriptor["digest"]
            data = archive.extractfile("blobs/" + key.replace(":", "/")).read()
            require(digest(data) == key, f"OCI blob does not match {key}")
            return data

        descriptor, = json.load(archive.extractfile("index.json"))["manifests"]
        manifest = json.loads(blob(descriptor))
        config = json.loads(blob(manifest["config"]))
        labels = config["config"]["Labels"]
        require(config["os"] == "linux" and config["architecture"] == arch, "wrong OCI platform")
        for name, expected in (("version", version), ("revision", commit)):
            require(labels.get("org.opencontainers.image." + name) == expected,
                    f"image {name} differs from checkout")
        # The scratch runtime has a single COPY layer.
        import io
        layer, = manifest["layers"]
        with tarfile.open(fileobj=io.BytesIO(blob(layer))) as files:
            lock = files.extractfile(LOCK).read()
        require(lock == (ROOT / "schematron-cli/Cargo.lock").read_bytes(), "image Cargo.lock differs")


def check_manifest(raw, expected):
    actual = digest(raw)
    require(expected and actual == expected, f"manifest digest mismatch: expected {expected}, got {actual}")
    return actual


def check_pin(reference):
    tag, expected = reference.split("@")
    raw = subprocess.check_output(["skopeo", "inspect", "--raw", "docker://" + tag])
    print(tag, check_manifest(raw, expected))


def check_invoice(report, invalid):
    pattern, = report["patterns"]
    rule, = pattern["rules"]
    require(pattern["id"] == "structure" and rule["context"] == "invoice"
            and rule["location"] == "/invoice[1]", "unexpected invoice rule")
    assertions = rule["assertions"]
    require(isinstance(assertions, list), "missing assertions array")
    actual = [(a["kind"], a["test"]) for a in assertions]
    require(actual == ([("FailedAssert", "@id")] if invalid else []),
            f"unexpected invoice findings: {actual}")


def exploited_ids():
    if source := os.environ.get("CONTAINER_KEV_FILE"):
        catalog = json.loads(Path(source).read_bytes())
    else:
        require(os.environ.get("CONTAINER_OFFLINE") != "1", "offline findings require CONTAINER_KEV_FILE")
        with urllib.request.urlopen(KEV, timeout=30) as response:
            catalog = json.load(response)
    ids = {entry["cveID"] for entry in catalog["vulnerabilities"]}
    require(ids and len(ids) == catalog["count"], "incomplete KEV catalog")
    return ids


def check_scan(report, exceptions, lock, catalog=exploited_ids):
    today = datetime.date.today()
    valid = {e["id"] for e in exceptions["exceptions"] if datetime.date.fromisoformat(e["expires"]) >= today}
    expected = {(p["name"], p["version"]) for p in lock["package"]}
    results = report["Results"]
    records = [r for r in results if r.get("Type") == "cargo" and r["Target"].lstrip("/") == LOCK]
    require(len(records) == 1, "expected one embedded Cargo.lock scan")
    found = {(p["Name"], p["Version"]) for p in records[0]["Packages"]}
    require(found and found == expected,
            f"Cargo.lock coverage differs: missing={expected-found}, unexpected={found-expected}")
    findings = [v for r in results for v in (r.get("Vulnerabilities") or [])]
    known = catalog() if findings else set()
    for v in findings:
        vid = v["VulnerabilityID"]
        # Advisories can use a GHSA/RUSTSEC identifier with CVEs in aliases or references.
        cves = set(re.findall(r"CVE-\d{4}-\d+", json.dumps(v).upper()))
        require(not (known & cves or v.get("KnownExploited") or v.get("KEV")),
                f"known exploited vulnerability {vid} {known & cves}")
        if v["Severity"].upper() in ("HIGH", "CRITICAL"):
            require(not v.get("FixedVersion"), f"fixable high or critical finding {vid}")
            require(vid in valid, f"unreviewed high or critical finding {vid}")
    print(f"scan OK: cataloged_cargo_packages={len(found)} blocking=0")


if __name__ == "__main__":
    command, *args = sys.argv[1:]
    if command == "revision":
        print(revision())
    elif command == "archive":
        verify_archive(*args)
    elif command == "pin":
        check_pin(*args)
    elif command == "invoice":
        check_invoice(json.load(sys.stdin), args[0] == "bad")
    elif command == "scan":
        check_scan(json.loads(Path(args[0]).read_bytes()), json.loads(Path(args[1]).read_bytes()),
                   tomllib.loads((ROOT / "schematron-cli/Cargo.lock").read_text()))
    else:
        raise SystemExit("unknown container check")
