"""Obtain only the pinned Delphy tree ESS code for verification; no datasets."""
import concurrent.futures as cf
import hashlib,json,subprocess as sp
from pathlib import Path
REV="d070e71c2ebc85cc6260f6b28b3597bac9c03086"
TREE="a763cf0997d478ff8026e4a854d29833ada4a1dd"
REPO="broadinstitute/delphy-2026-paper-data"
def get(url):
    return sp.check_output(["curl","-fsSL","--retry","3",url])
def fetch(out):
    out.mkdir(parents=True, exist_ok=True)
    def subtree(sha):
        return json.loads(get(f"https://api.github.com/repos/{REPO}/git/trees/{sha}?recursive=1"))['tree']
    roots=json.loads(get(f"https://api.github.com/repos/{REPO}/git/trees/{REV}"))['tree']
    assert any(i["path"]=="tree_ess" and i["sha"]==TREE for i in roots)
    def one(x):
        p=x["path"]
        if not (p.startswith("src/") or p in ("Cargo.lock","Cargo.toml","LICENSE")) or x["type"]!="blob": return
        dest=out/p
        dest.parent.mkdir(parents=True,exist_ok=True)
        prefix="tree_ess/" if p!="LICENSE" else ""
        data=dest.read_bytes() if dest.exists() else get(f"https://raw.githubusercontent.com/{REPO}/{REV}/{prefix}{p}")
        if hashlib.sha1(f"blob {len(data)}\0".encode()+data).hexdigest()!=x["sha"]:
            raise RuntimeError(f"{p} digest mismatch")
        if not dest.exists():dest.write_bytes(data)
    with cf.ThreadPoolExecutor(6) as pool:
        list(pool.map(one,subtree(TREE)+[r for r in roots if r["path"]=="LICENSE"]))
    print("Delphy tree_ess source verified",REV,flush=True)
if __name__=='__main__':
    import sys
    folder=Path(sys.argv[1] if len(sys.argv)>1 else "references/delphy-tree-ess")
    folder.mkdir(parents=True, exist_ok=True)
    wrapper=folder/"Cargo.toml"
    layout='[workspace]\nmembers=["tree-ess"]\nresolver="3"\n'
    if not wrapper.exists():wrapper.write_text(layout)
    assert wrapper.read_text()==layout
    fetch(folder/"tree-ess")
    if not (folder/"Cargo.lock").exists():(folder/"Cargo.lock").write_bytes((folder/"tree-ess/Cargo.lock").read_bytes())
    sp.run(["cargo","build","--locked","--release","--bin","calc-tree-ess","-j","3"],cwd=folder,check=True)
