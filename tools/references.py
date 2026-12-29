"""Fetch pinned upstream source and release assets. No private inputs."""
import concurrent.futures as cf, json, csv, hashlib, subprocess as sp, pathlib, sys
P=pathlib.Path
root=P("references")
root.mkdir(exist_ok=True)
def download(url,path):
    if path.is_file(): return
    tmp=path.with_suffix(path.suffix+".part")
    sp.run(["curl","--retry","3","--max-time","240","-fsSL",url,"-o",tmp],check=True)
    tmp.replace(path)
def fetch(r):
    repo,rev,name=r["repo"],r["commit"],r["id"]
    path=root/name
    def git(*args):
        return sp.check_output(["git","-C",path,*args],text=True).strip()
    if not (path/".git").exists(): sp.run(["git","init","-q",path],check=True)
    if not (path/"src").exists() and not (path/"core").exists():
        git("fetch","--depth=1","https://github.com/"+repo+".git",rev)
        git("checkout","-q","--detach",rev)
    if git("rev-parse","HEAD")!=rev: raise ValueError(name)
    return name+" "+rev
def release(r):
    if r["id"]=="delphy": return "source only"
    tag="v"+r["version"]
    p=root/(tag+".json")
    download(r["release"].replace("github.com","api.github.com/repos").replace("/tag/","/tags/"),p)
    for asset in json.loads(p.read_text())["assets"]:
        name=asset["name"]
        if name.endswith(".tgz") or name.startswith("BEAST."+r["id"].split("-")[-1]+".package"):
            file=root/name
            download(asset["browser_download_url"],file)
            h="sha256:"+hashlib.sha256(file.read_bytes()).hexdigest()
            if asset.get("digest") and asset["digest"]!=h: raise ValueError(name)
            return name+" "+h
    raise ValueError(r["id"])
if __name__=="__main__":
    jobs=list(csv.DictReader(open("specs/references.tsv"),delimiter="\t"))
    failed=False
    with cf.ThreadPoolExecutor(6) as pool:
        for task in cf.as_completed([pool.submit(f,j) for j in jobs for f in (release,fetch)]):
            try:print(task.result(),flush=True)
            except Exception as e:print(e,flush=True);failed=True
    sys.exit(failed)
