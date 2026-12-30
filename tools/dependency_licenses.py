#!/usr/bin/env python3
"""Audit pinned dependencies and generate offline, product-specific notices.

Read-only inputs. No network access, package installation, compilation or
execution of third-party source. Only license texts are copied from archives.
"""

import argparse
import base64
import collections
import csv
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import re
import subprocess
import sys
import tarfile
from urllib.parse import urlsplit

ROOT = Path(__file__).resolve().parents[1]
DESKTOP = ROOT / "apps/desktop"
SOURCES = ROOT / "tools/dependency_license_sources.json"
WORKSPACES = [("cli", ROOT, "sophy"), ("desktop", DESKTOP / "src-tauri", "sophy-desktop"),
              ("fuzz", ROOT / "fuzz", "sophy-fuzz")]
CRATES_IO = "registry+https://github.com/rust-lang/crates.io-index"
TEXT = re.compile(r"^(?:licen[cs]es?|copying|notices?|copyright|unlicense|third[-_]?party)(?:[-_. ]|$)", re.I)
# Generated CSS and JS may include material from these dev-only packages.
GENERATORS = {"tailwindcss", "vite", "esbuild", "rollup", "@vitejs/plugin-react", "@tailwindcss/vite"}


class Invalid(Exception):
    pass


def require(ok, message):
    if not ok:
        raise Invalid(message)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def file_hash(path, *algorithms):
    hashes = [hashlib.new(a) for a in algorithms or ("sha256",)]
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1 << 20), b""):
            for h in hashes:
                h.update(block)
    return [h.hexdigest() for h in hashes]


def rel(path):
    return path.relative_to(ROOT).as_posix()


def save(path, obj):
    path.write_text(json.dumps(obj, indent=2, sort_keys=True, ensure_ascii=False) + "\n", encoding="utf-8")


def run(argv):
    result = subprocess.run(argv, cwd=ROOT, capture_output=True, timeout=120)
    # Cargo diagnostics and package IDs can contain absolute home paths.
    require(result.returncode == 0, f"{argv[0]} {argv[1]} failed. Check the pinned toolchain and offline caches.")
    return result.stdout.decode().strip()


def public_source(url, hosts):
    p = urlsplit(url)
    require(p.scheme == "https" and p.netloc in hosts and not p.query and not p.fragment,
            "expected a public HTTPS source with no credentials or query")
    return url


def info(kind, name, version, license_id, url):
    return {"id": f"{kind}:{name}@{version}", "ecosystem": kind, "name": name,
            "version": version, "license": license_id, "source": url,
            "roles": [], "all_platform_roles": [], "texts": [], "notes": [],
            "sha256": None, "verification": "unavailable"}


class Inventory:
    def __init__(self, product):
        self.products = {"cli", "desktop"} if product == "all" else {product}
        self.rows = []
        self.texts = {}
        self.issues = []
        self.locks = {}
        self.local = {}
        pinned = json.loads(SOURCES.read_bytes())
        require(pinned["schema"] == 1, "unknown license source schema")
        self.sdk = pinned["webview2"]
        self.native = {}
        self.pins = pinned["sources"]
        self.bodies = {digest: text.encode() for digest, text in pinned["texts"].items()}
        for digest, body in self.bodies.items():
            require(sha(body) == digest, "supplemental license text digest mismatch")

    def attach(self, row, filename, body, basis, **extra):
        require(0 < len(body) <= 4 << 20 and b"\x00" not in body, f"invalid notice in {row['id']}")
        digest = sha(body)
        self.texts[digest] = body
        item = {"file": filename, "sha256": digest, "basis": basis, **extra}
        if item not in row["texts"]:
            row["texts"].append(item)

    def supplement(self, row):
        key = f"{row['ecosystem']}:{row['name']}@{row['version']}"
        for ref in self.pins.get(key, []):
            attrs = dict(ref)
            public_source(ref["url"], {"raw.githubusercontent.com", "registry.npmjs.org"})
            if "git_commit" in ref:
                require("/" + ref["git_commit"] + "/" in ref["url"], f"unpinned source for {key}")
                if row["ecosystem"] == "cargo":
                    require(row.get("git_commit") == ref["git_commit"], f"source mismatch for {key}")
            if ref["basis"] == "verified-npm-archive":
                require(row["source"] == ref["url"] and row["integrity"] == ref["integrity"],
                        f"npm lock changed for {key}")
                row.update(sha256=ref["archive_sha256"], verification="previously-verified-archive")
            body = self.bodies[attrs.pop("sha256")]
            self.attach(row, attrs.pop("file"), body, attrs.pop("basis"), **attrs)
        if key.startswith("cargo:objc2") or row["name"] in ("block2", "dispatch2"):
            row["notes"].append("Upstream LICENSE.md discusses Apple SDK terms. Review before Apple distribution.")
        if key.startswith("cargo:libfuzzer-sys@"):
            row["notes"].append("The crate declares NCSA for libfuzzer. Vendored LLVM headers also cite Apache-2.0 WITH LLVM-exception.")
        if key.startswith("npm:lucide-react@"):
            row["notes"].append("The bundled text includes Feather MIT attribution as well as the Lucide ISC license.")

    def add(self, row):
        self.supplement(row)
        row["selected"] = any(role in (f"{app}:product", f"{app}:generated") for role in row["roles"]
                              for app in self.products)
        row["texts"].sort(key=lambda item: (item["file"], item["sha256"]))
        if not row["license"] or not row["texts"]:
            self.issues.append(row["id"] + " has no declared license or license file")
        if row["selected"] and row["verification"] == "unavailable":
            self.issues.append(row["id"] + " is selected but its package is unavailable")
        self.rows.append(row)


def cargo_lock(path):
    # Parse only Cargo's generated v4 package scalars. Cross-check the entire
    # package set and source types against locked metadata, including path crates.
    content = path.read_text(encoding="utf-8")
    require(re.search(r"(?m)^version = 4$", content), "expected Cargo.lock version 4")
    result = {}
    for block in content.split("[[package]]")[1:]:
        fields = dict(re.findall(r'(?m)^(name|version|checksum|source) = "([^"\n]+)"$', block))
        key = (fields["name"], fields["version"])
        require(key not in result, "ambiguous package source in " + rel(path))
        if "source" in fields:
            require(fields["source"] == CRATES_IO and re.fullmatch("[0-9a-f]{64}", fields["checksum"]),
                    "unrecognized registry or missing checksum in " + rel(path))
        result[key] = fields.get("checksum")
    return result


def metadata(workspace, target=None):
    args = ["cargo", "metadata", "--locked", "--offline", "--format-version=1",
            "--manifest-path", rel(workspace / "Cargo.toml")]
    if target:
        args.extend(["--filter-platform", target])
    return json.loads(run(args))


def cargo_roles(graph, app, root_name):
    packages = {p["id"]: p for p in graph["packages"]}
    nodes = {n["id"]: n for n in graph["resolve"]["nodes"]}
    root, = (p["id"] for p in graph["packages"] if not p["source"] and p["name"] == root_name)
    pending = [(root, "test" if app == "fuzz" else "product")]
    assigned = collections.defaultdict(set)
    while pending:
        key, role = pending.pop()
        if app + ":" + role in assigned[key]:
            continue
        assigned[key].add(app + ":" + role)
        for dep in nodes[key]["deps"]:
            dest = dep["pkg"]
            proc_macro = any("proc-macro" in t["kind"] for t in packages[dest]["targets"])
            for edge in dep["dep_kinds"]:
                next_role = role
                if edge["kind"] == "dev":
                    next_role = "test"
                elif role == "product" and (edge["kind"] == "build" or proc_macro):
                    next_role = "build"
                pending.append((dest, next_role))
    return assigned


def is_text(path):
    name = PurePosixPath(path).name
    return bool(TEXT.match(name)) and not name.endswith((".js", ".rs", ".ts", ".map", ".css", ".py"))


def read_archive(path, prefix, wanted, native_files=(), native_hashes=None):
    # Never extract paths or follow archive links. Only read selected small
    # regular members from a previously hash-verified tarball.
    selected = {}
    with tarfile.open(path, "r|gz", bufsize=256 << 10) as archive:
        for member in archive:
            if not member.isfile():
                continue
            if prefix is None:
                # DefinitelyTyped archives use e.g. "node v22.20/" instead of
                # "package/". Identity is checked again against package.json.
                prefix = member.name.partition("/")[0]
            require(prefix and prefix not in (".", "..") and member.name.startswith(prefix + "/"),
                    "unexpected package root in archive")
            name = member.name[len(prefix) + 1:]
            if name in native_files:
                digest = hashlib.sha256()
                stream = archive.extractfile(member)
                for block in iter(lambda: stream.read(1 << 20), b""):
                    digest.update(block)
                native_hashes[name] = {"bytes": member.size, "sha256": digest.hexdigest()}
                continue
            if not wanted(name):
                continue
            require(not name.startswith("/") and ".." not in PurePosixPath(name).parts and
                    0 < member.size <= 4 << 20 and name not in selected, "invalid package member")
            selected[name] = archive.extractfile(member).read()
    return selected


def load_crate(inv, row, manifest):
    package = row["name"] + "-" + row["version"]
    source = manifest.parent
    archive = source.parents[2] / "cache" / source.parent.name / (package + ".crate")
    require(archive.is_file(), "missing Cargo cache archive for " + package)
    digest, = file_hash(archive)
    require(digest == row["integrity"], "Cargo checksum mismatch for " + package)
    row.update(sha256=digest, verification="locked-crate")
    native = inv.sdk["files"] if row["name"] == inv.sdk["wrapper"] else ()
    files = read_archive(archive, package, lambda name: is_text(name)
                         or name in (".cargo_vcs_info.json", "Cargo.toml")
                         or (row["name"] == "r-efi" and name == "AUTHORS"), native, inv.native)
    require(files["Cargo.toml"] == manifest.read_bytes(), "unpacked manifest mismatch for " + package)
    del files["Cargo.toml"]
    if ".cargo_vcs_info.json" in files:
        vcs = json.loads(files.pop(".cargo_vcs_info.json"))
        if vcs.get("git", {}).get("sha1"):
            row["git_commit"] = vcs["git"]["sha1"]
    for name, data in files.items():
        inv.attach(row, name, data, "locked-crate")


def inherit(inv, row, source, basis, only=None):
    for entry in source["texts"]:
        if only is None or entry["file"] == only:
            inv.attach(row, entry["file"], inv.texts[entry["sha256"]], basis, via=source["id"])


def cargo(inv, target):
    rows = {}
    for app, workspace, start in WORKSPACES:
        path = workspace / "Cargo.lock"
        lock = cargo_lock(path)
        graph = metadata(workspace)
        expected = {(p["name"], p["version"]) for p in graph["packages"]}
        require(expected == set(lock), "metadata differs from " + rel(path))
        all_roles = cargo_roles(graph, app, start)
        host_roles = cargo_roles(metadata(workspace, target), app, start)
        inv.locks[rel(path)] = {"sha256": sha(path.read_bytes()), "entries": len(lock),
                                "external": sum(bool(c) for c in lock.values())}
        for package in graph["packages"]:
            name, version = package["name"], package["version"]
            key, manifest = (name, version), Path(package["manifest_path"])
            checksum = lock[key]
            if not checksum:
                require(package["source"] is None and ROOT in manifest.parents, "unexpected path dependency")
                inv.local[rel(manifest)] = {"name": name, "version": version, "sha256": sha(manifest.read_bytes())}
                continue
            if key not in rows:
                row = info("cargo", name, version, package["license"],
                           f"https://static.crates.io/crates/{name}/{name}-{version}.crate")
                row.update(integrity=checksum, locks=[])
                load_crate(inv, row, manifest)
                rows[key] = row
            row = rows[key]
            require(row["sha256"] == checksum and row["license"] == package["license"],
                    "different registry identity across workspaces")
            row["locks"].append(rel(path))
            for field, roles in (("roles", host_roles), ("all_platform_roles", all_roles)):
                row[field] = sorted(set(row[field]) | roles.get(package["id"], set()))
    for (name, version), row in rows.items():
        sibling = {"tauri-plugin": "tauri-build", "libappindicator-sys": "libappindicator"}.get(name)
        if sibling and not row["texts"]:
            peer = rows[(sibling, version)]
            require(peer["git_commit"] == row["git_commit"], "crate sibling revision mismatch")
            inherit(inv, row, peer, "same-vcs-commit")
        if name in ("winapi-i686-pc-windows-gnu", "winapi-x86_64-pc-windows-gnu") and not row["texts"]:
            inherit(inv, row, rows[("winapi", "0.3.9")], "winapi-parent")
            row["notes"].append("Archive lacks VCS metadata. The crate build script refers to the winapi-rs license.")
        if name == "libfuzzer-sys":
            inherit(inv, row, rows[("wasi", "0.11.1+wasi-snapshot-preview1")],
                    "additional-license-reference", "LICENSE-Apache-2.0_WITH_LLVM-exception")
        inv.add(row)


def webview2(inv, target):
    sdk = inv.sdk
    wrapper_id = "cargo:" + sdk["wrapper"] + "@" + sdk["wrapper_version"]
    wrapper = next((r for r in inv.rows if r["id"] == wrapper_id), None)
    require(wrapper and inv.native == sdk["files"], "WebView2 files differ from verified Microsoft SDK")
    arch = target.split("-")[0]
    machine = {"x86_64": "x64", "arm64ec": "x64", "aarch64": "arm64", "i686": "x86"}.get(arch)
    windows = "-windows-" in target
    require(not windows or machine, "no recorded WebView2 binary for this Windows target")
    static = target.endswith("-msvc")
    for key, data in inv.native.items():
        cpu, filename = key.split("/")
        kind = "build" if filename.endswith(".dll.lib") else "product"
        selected = windows and cpu == machine and (filename == "WebView2LoaderStatic.lib") == static
        url = public_source(sdk["archive"], {"api.nuget.org"})
        row = info("native", sdk["package"] + "/" + key, sdk["version"],
                   "LicenseRef-Microsoft-WebView2-SDK", url)
        row.update(**data, verification="crate-member-matches-nuget-digest", bundled_by=wrapper_id,
                   roles=["desktop:" + kind] if selected else [], all_platform_roles=["desktop:" + kind],
                   locks=wrapper["locks"], archive_subpath="build/native/" + key, package_path=key,
                   archive_sha256=sdk["archive_sha256"])
        for name, digest in sdk["texts"].items():
            inv.attach(row, name, inv.bodies[digest], "verified-nuget-archive", url=url)
        if filename.endswith(".dll"):
            row["notes"].append("Supply the matching loader DLL with the non-MSVC application. The browser runtime is separate.")
        inv.add(row)


def npm_member(name):
    return name in ("package.json", "formatstack.js") or is_text(name)


def npm_texts(inv, row, data, basis):
    if "package.json" not in data:
        return
    manifest = data["package.json"]
    package = json.loads(manifest)
    require((package["name"], package["version"]) == (row["name"], row["version"]),
            "npm package identity mismatch for " + row["id"])
    row["manifest_sha256"] = sha(manifest)
    for name, body in data.items():
        if name == "package.json" or not npm_member(name):
            continue
        if name == "formatstack.js":
            # stackback's V8 attribution precedes its JS implementation.
            body = body.split(b"\n\n", 1)[0]
            require(all(line.startswith(b"//") for line in body.splitlines()), "unexpected stackback header")
            name += " (copyright header)"
        inv.attach(row, name, body, basis)


def npm_archive(row, cache):
    algorithm, value = row["integrity"].split("-", 1)
    require(algorithm == "sha512", "unsupported npm integrity format")
    expected = base64.b64decode(value, validate=True).hex()
    require(len(expected) == 128, "invalid npm integrity length")
    path = cache / "_cacache/content-v2/sha512" / expected[:2] / expected[2:4] / expected[4:]
    if not path.is_file():
        return None
    digest, digest512 = file_hash(path, "sha256", "sha512")
    require(digest512 == expected, "npm cache integrity mismatch for " + row["id"])
    row.update(sha256=digest, verification="locked-npm-archive")
    return read_archive(path, None, lambda name: npm_member(name)
                        or name.startswith("node_modules/") and name.endswith("/package.json"))


def npm_peer(name):
    for prefix, peer in [("@esbuild/", "esbuild"), ("@rollup/rollup-", "rollup"),
                         ("@tailwindcss/oxide-", "@tailwindcss/oxide"),
                         ("@tauri-apps/cli-", "@tauri-apps/cli"), ("lightningcss-", "lightningcss")]:
        if name.startswith(prefix):
            return "node_modules/" + peer
    return None


def npm(inv, modules, cache):
    path = DESKTOP / "package-lock.json"
    lock = json.loads(path.read_bytes())
    require(lock["lockfileVersion"] == 3, "expected npm lockfileVersion 3")
    entries = lock["packages"]
    inv.locks[rel(path)] = {"sha256": sha(path.read_bytes()), "entries": len(entries), "external": len(entries) - 1}
    inv.local["apps/desktop/package.json"] = {"name": lock["name"], "version": lock["version"],
                                             "sha256": sha((DESKTOP / "package.json").read_bytes())}
    # An inBundle entry has no individual SRI. Use the verified parent tarball,
    # including the exact path in that tarball, rather than guessing its URL.
    rows, bundles = {}, {}
    for key, entry in sorted(entries.items()):
        if not key:
            continue
        require(key.startswith("node_modules/") and ".." not in PurePosixPath(key).parts,
                "non-registry npm package path")
        name = key.rsplit("node_modules/", 1)[-1]
        owner = key.rsplit("/node_modules/", 1)[0] if entry.get("inBundle") else None
        item = entries[owner] if owner else entry
        source = public_source(item["resolved"], {"registry.npmjs.org"})
        row = info("npm", name, entry["version"], entry.get("license"), source)
        row.update(locks=[rel(path)], package_path=key, integrity=item["integrity"],
                   optional=entry.get("optional", False), dev=entry.get("dev", False))
        if "/node_modules/" in key:
            row["id"] += "#" + key
        roles = ["desktop:build-test"] if row["dev"] else ["desktop:product"]
        if name in GENERATORS:
            roles.append("desktop:generated")
        row["roles"] = row["all_platform_roles"] = roles
        install = modules / key[len("node_modules/"):]
        installed = install / "package.json"
        row["installed"] = installed.is_file()
        if owner:
            prefix = key[len(owner) + 1:] + "/"
            row["bundled_by"] = owner
            row["archive_subpath"] = prefix
            data = {n[len(prefix):]: b for n, b in bundles.get(owner, {}).items() if n.startswith(prefix)}
            if data:
                row.update(sha256=rows[owner]["sha256"], verification="inside-locked-npm-archive")
        else:
            data = npm_archive(row, cache) or {}
            nested = {n: b for n, b in data.items() if n.startswith("node_modules/")}
            if nested:
                bundles[key] = nested
                data = {n: b for n, b in data.items() if n not in nested}
        if "package.json" in data:
            npm_texts(inv, row, data, "locked-npm-archive")
            if installed.is_file():
                require(sha(installed.read_bytes()) == row["manifest_sha256"],
                        "installed manifest differs from the npm cache for " + row["id"])
        elif installed.is_file():
            # Explicitly distinguish an installed copy from a verified tarball.
            row.update(verification="installed-manifest-only")
            files = {f.name: f.read_bytes() for f in install.iterdir()
                     if npm_member(f.name) and f.is_file() and not f.is_symlink()}
            npm_texts(inv, row, files, "installed-package")
            row["notes"].append("Archive unavailable. Installation identity checked without revalidating SRI.")
        else:
            row["notes"].append("Package not present in npm cache or installation.")
        rows[key] = row
    for row in rows.values():
        peer_key = npm_peer(row["name"])
        if row["name"] == "@tauri-apps/plugin-dialog" and row["texts"]:
            # The JS artifact carries only an SPDX declaration. Its matching
            # Rust plugin includes that same declaration and both full texts.
            peer = next(t for t in inv.rows if t["id"] == "cargo:tauri-plugin-dialog@" + row["version"])
            require(any(x["sha256"] == y["sha256"] for x in row["texts"] for y in peer["texts"]),
                    "Tauri dialog license declaration differs across ecosystems")
            for filename in ("LICENSE_MIT", "LICENSE_APACHE-2.0"):
                inherit(inv, row, peer, "matching-plugin-release", filename)
        if not row["texts"] and peer_key:
            peer = rows[peer_key]
            require(peer["version"] == row["version"] and peer["license"] == row["license"],
                    "inconsistent npm platform release for " + row["id"])
            inherit(inv, row, peer, "platform-package-release")
            row["notes"].append("License from the same-version parent release, not verified against a platform-specific text.")
        inv.add(row)


def assets(inv, toolchain):
    # The project license is supplied separately. First-party paths are
    # inventoried, not relabelled as third-party code.
    inv.local["LICENSE"] = {"sha256": sha((ROOT / "LICENSE").read_bytes())}
    for ext in ("svg", "ico", "png", "icns"):
        path = DESKTOP / ("src-tauri/icons/icon." + ext)
        inv.local[rel(path)] = {"sha256": sha(path.read_bytes()), "name": "Sophy application icon",
                                "source": "project" if ext == "svg" else "apps/desktop/src-tauri/icons/icon.svg"}
    data = ROOT / "crates/trace/assets/NotoSans-Regular.ttf"
    license_file = data.with_name("NotoSans-OFL.txt")
    row = info("asset", "Noto Sans Regular", "Debian fonts-noto-core 20201225-2", "OFL-1.1",
               "https://packages.debian.org/bookworm/fonts-noto-core")
    digest = sha(data.read_bytes())
    require(digest == "89c3c497f618fdaa0b2d1e98fef93582f28c71debd2c4a8cdf41f190ced2909d", "Noto asset changed")
    row.update(sha256=digest, roles=["cli:product", "desktop:product"], verification="project-file",
               package_path=rel(data))
    inv.attach(row, rel(license_file), license_file.read_bytes(), "project-file")
    inv.add(row)
    kit = ROOT / "specs/ui-kit.sha256"
    require(sha(kit.read_bytes()) == "26033195149b321d4a9d592de0d7051e624dcf50473175918a09d2ccf88cb9ac",
            "UI handoff manifest changed")
    inv.locks[rel(kit)] = {"sha256":sha(kit.read_bytes())}
    for name in kit.read_text().splitlines():
        checksum, item = name.split("  ", 1)
        if item.startswith("ui/"):
            path = DESKTOP / "src" / item
        elif item == "NOTICES.md":
            path = DESKTOP / "src/ui/NOTICES.md"
        else:
            continue
        require(sha(path.read_bytes()) == checksum, "UI handoff differs: " + item)
        if path.suffix == ".ttf":
            license_file = path.with_name("OFL.txt")
            row = info("asset", "Inter " + ("Regular" if "400" in item else "Bold"),
                       "Sophy UI Kit", "OFL-1.1", rel(kit))
            row.update(sha256=checksum, roles=["desktop:product"], verification="project-file",
                       package_path=rel(path),locks=[rel(kit)])
            inv.attach(row, rel(license_file),license_file.read_bytes(),"project-file")
            inv.add(row)
        else:
            inv.local[rel(path)] = {"sha256":checksum,"name":"Sophy UI Kit","source":rel(kit)}
    sources = DESKTOP / "shadcn-sources.tsv"
    inv.locks[rel(sources)] = {"sha256": sha(sources.read_bytes())}
    license_file = DESKTOP / "SHADCN-LICENSE.md"
    components = set()
    with sources.open(encoding="utf-8", newline="") as stream:
        for item in csv.DictReader(stream, delimiter="\t"):
            source = (DESKTOP / item["source"]).resolve()
            require(source.parent == DESKTOP / "src/components/ui", "unexpected shadcn component path")
            components.add(source)
            digest = sha(source.read_bytes())
            require(digest == item["source_sha256"], "shadcn component changed: " + item["component"])
            row = info("asset", "shadcn/ui " + item["component"], "new-york-v4", item["license"],
                       public_source(item["registry"], {"ui.shadcn.com"}))
            row.update(sha256=digest, verification="project-file", package_path=rel(source),
                       registry_sha256=item["registry_sha256"], retrieved_utc=item["retrieved_utc"],
                       roles=["desktop:product"], locks=[rel(sources)])
            inv.attach(row, rel(license_file), license_file.read_bytes(), "project-file")
            inv.add(row)
    require(components == set((DESKTOP / "src/components/ui").glob("*.tsx")), "shadcn manifest incomplete")
    stdlib = Path(run(["rustc", "--print", "sysroot"])) / "share/doc/rust/COPYRIGHT-library.html"
    row = info("rust", "Rust standard library", toolchain["release"], "MIT OR Apache-2.0 with file-specific exceptions",
               "https://github.com/rust-lang/rust/tree/" + toolchain["commit-hash"] + "/library")
    row.update(roles=["cli:product", "desktop:product"])
    if stdlib.is_file():
        body = stdlib.read_bytes()
        row.update(sha256=sha(body), verification="toolchain-notice")
        inv.attach(row, stdlib.name, body, "rust-toolchain")
    inv.add(row)


def checksum_index(root):
    files = sorted(path for path in root.rglob("*") if path.is_file() and path != root / "SHA256SUMS")
    content = "".join(f"{file_hash(path)[0]}  {path.relative_to(root).as_posix()}\n" for path in files)
    (root / "SHA256SUMS").write_bytes(content.encode())


def notices(inv, path, target):
    lines = ["Sophy 0.0.1  |  Third-party notices", "", "Target  " + target,
             "Products  " + ", ".join(sorted(inv.products)), "",
             "Keep this file and the licenses directory together.",
             "Entries cover normal dependencies and identified generated assets.",
             "Each original text is stored once, under its SHA-256 digest.",
             "License expressions come from package metadata. See the cited files for terms.",
             "Package URLs identify source archives. No system browser runtime is included.", ""]
    if inv.issues:
        lines.insert(0, "INCOMPLETE INVENTORY  |  See summary.json before packaging\n")
    for row in inv.rows:
        if not row["selected"]:
            continue
        lines.extend([row["id"], "    Declared license  " + str(row["license"]),
                      "    Source  " + row["source"]])
        if row.get("archive_subpath"):
            lines.append("    Archive member  " + row["archive_subpath"])
        if row["sha256"]:
            lines.append("    SHA-256  " + row["sha256"] + "  (" + row["verification"] + ")")
        for item in row["texts"]:
            text_path = item["path"].removeprefix("package/")
            lines.append("    " + item["file"] + "  " + text_path + "  (" + item["basis"] + ")")
            if item.get("url") and item["url"] != row["source"]:
                lines.append("    Text source  " + item["url"])
            if item.get("via"):
                lines.append("    Text supplied by  " + item["via"])
        lines.extend("    " + note for note in row["notes"])
        lines.append("")
    path.write_bytes("\n".join(lines).encode())


def report(inv, out, target, toolchain):
    inv.rows.sort(key=lambda row: row["id"])
    require(len({r["id"] for r in inv.rows}) == len(inv.rows), "duplicate report identifier")
    selected = [r for r in inv.rows if r["selected"]]
    product_hashes = {t["sha256"] for r in selected for t in r["texts"]}
    package = out / "package"
    (package / "licenses").mkdir(parents=True)
    (out / "review/licenses").mkdir(parents=True)
    location = {}
    for row in inv.rows:
        for item in row["texts"]:
            digest = item["sha256"]
            if digest not in location:
                directory = "package" if digest in product_hashes else "review"
                ending = ".html" if item["file"].endswith(".html") else ".txt"
                location[digest] = f"{directory}/licenses/{digest}{ending}"
                (out / location[digest]).write_bytes(inv.texts[digest])
            item["path"] = location[digest]
    notices(inv, package / "THIRD-PARTY-NOTICES.txt", target)
    save(out / "inventory.json", {"schema": 1, "target": target, "products": sorted(inv.products),
                                   "locks": inv.locks, "project_files": inv.local, "dependencies": inv.rows})
    with (out / "inventory.tsv").open("w", encoding="utf-8", newline="") as stream:
        fields = ("id", "ecosystem", "name", "version", "license", "roles", "all_platform_roles", "selected",
                  "source", "verification", "sha256", "integrity", "locks", "text_paths")
        writer = csv.DictWriter(stream, fields, delimiter="\t", lineterminator="\n", extrasaction="ignore")
        writer.writeheader()
        for row in inv.rows:
            writer.writerow({**row, "roles": ",".join(row["roles"]),
                             "all_platform_roles": ",".join(row["all_platform_roles"]),
                             "locks": ",".join(row.get("locks", [])),
                             "text_paths": ",".join(t["path"] for t in row["texts"])})
    absent = [r["id"] for r in inv.rows if r["verification"] in
              ("unavailable", "installed-manifest-only", "previously-verified-archive")]
    review = [r["id"] for r in inv.rows if any(t["basis"] in
              ("SPDX-reference", "winapi-parent", "platform-package-release") for t in r["texts"])]
    summary = {"status": "FAIL" if inv.issues else "PASS", "issues": inv.issues, "target": target,
               "products": sorted(inv.products), "rustc": toolchain["release"],
               "driver_sha256": sha(Path(__file__).read_bytes()), "metadata_sha256": sha(SOURCES.read_bytes()),
               "locks": inv.locks, "entries": len(inv.rows), "selected": len(selected),
               "ecosystems": collections.Counter(r["ecosystem"] for r in inv.rows),
               "included": collections.Counter(r["ecosystem"] for r in selected),
               "roles": collections.Counter(role for row in inv.rows for role in row["roles"]),
               "verification": collections.Counter(r["verification"] for r in inv.rows),
               "archives_not_checked_this_run": absent, "supplemental_review": review,
               "license_texts": len(location), "packaged_texts": len(product_hashes),
               "notice_sha256": file_hash(package / "THIRD-PARTY-NOTICES.txt")[0]}
    save(out / "summary.json", summary)
    checksum_index(out)
    return summary


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True, help="New report directory in this project")
    parser.add_argument("--product", choices=("all", "cli", "desktop"), default="all")
    parser.add_argument("--target", help="Cargo target triple, defaults to rustc host")
    parser.add_argument("--node-modules", type=Path, default=DESKTOP / "node_modules",
                        help="Optional unpacked npm packages, checked against locked tarball manifests")
    parser.add_argument("--npm-cache", type=Path, default=Path.home() / ".npm",
                        help="npm cache root containing _cacache")
    args = parser.parse_args()
    out = args.out.resolve()
    require(ROOT in out.parents and not out.exists() and ".sophy" not in out.parts,
            "choose a fresh report directory under this project")
    toolchain = dict(line.split(": ", 1) for line in run(["rustc", "-vV"]).splitlines() if ": " in line)
    target = args.target or toolchain["host"]
    require(re.fullmatch("[a-z0-9_][a-z0-9_.-]*", target) and
            target in run(["rustc", "--print", "target-list"]).splitlines(), "unknown Rust target")
    inv = Inventory(args.product)
    cargo(inv, target)
    webview2(inv, target)
    npm(inv, args.node_modules.resolve(), args.npm_cache.resolve())
    assets(inv, toolchain)
    require(all(sha((ROOT / path).read_bytes()) == lock["sha256"] for path, lock in inv.locks.items()),
            "a lock file changed during inventory")
    out.mkdir(parents=True, mode=0o700)
    summary = report(inv, out, target, toolchain)
    print(json.dumps({k: summary[k] for k in ("status", "target", "entries", "selected",
                                            "included", "packaged_texts", "issues")}))
    return int(bool(summary["issues"]))


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except Invalid as err:
        sys.exit(str(err))
    except Exception as err:
        sys.exit(f"Offline dependency inventory failed ({type(err).__name__})")
