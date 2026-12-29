#!/usr/bin/env python3
"""Independent NEXUS summary comparator for TreeAnnotator differential tests.

Only reads one representative tree per input. Track descendants, branch length,
node attributes and edge attributes separately. Do not print taxon labels.
"""
import argparse
import hashlib
import heapq
import json
import math
import re
from pathlib import Path

LIMIT = 1e-10


def split(s, sep=","):
    start = 0
    depth = 0
    quote = ""
    i = 0
    while i < len(s):
        c = s[i]
        if quote:
            if c == "\\":
                i += 1
            elif c == quote:
                if i+1 < len(s) and s[i+1] == c:
                    i += 1
                else:
                    quote = ""
        elif c in "'\"":
            quote = c
        elif c in "{[(":
            depth += 1
        elif c in "}])":
            depth -= 1
            if depth < 0:
                raise ValueError("unbalanced delimiter")
        elif not depth and c == sep:
            yield s[start:i].strip()
            start = i+1
        i += 1
    if quote or depth:
        raise ValueError("unclosed quote or delimiter")
    if s[start:].strip():
        yield s[start:].strip()


def clean(s):
    if s.startswith(("'", '"')) and s[-1] == s[0]:
        return s[1:-1].replace(s[0]*2, s[0])
    return s


def value(s):
    if s.startswith("{") and s.endswith("}"):
        return [value(v) for v in split(s[1:-1])]
    if s.startswith(("'", '"')):
        return clean(s)
    try:
        v = float(s)
    except ValueError:
        return s
    if not math.isfinite(v):
        raise ValueError("nonfinite tree field")
    return v


def newick_tokens(s):
    i = 0
    while i < len(s):
        c = s[i]
        j = i
        i += 1
        if c.isspace():
            continue
        if c in "(),:;":
            yield c
            continue
        if c in "'\"":
            while i < len(s):
                i += 1
                if s[i-1] == c:
                    if i < len(s) and s[i] == c:
                        i += 1
                    else:
                        break
        elif c == "[":
            quote = ""
            depth = 1
            while i < len(s) and depth:
                ch = s[i]
                if quote:
                    if ch == quote:
                        quote = ""
                    elif ch == "\\":
                        i += 1
                elif ch in "'\"":
                    quote = ch
                elif ch == "[":
                    depth += 1
                elif ch == "]":
                    depth -= 1
                i += 1
            if depth:
                raise ValueError("unclosed tree annotation")
        else:
            while i < len(s) and s[i] not in "(),:;[" and not s[i].isspace():
                i += 1
        yield s[j:i]


def read(text, *, sampled_ancestors=False):
    translation = {}
    body = None
    for stmt in split(text, ";"):
        stmt = stmt.removeprefix("#NEXUS").strip()
        if re.match(r"(?i)^translate\s+", stmt):
            for item in split(stmt[9:]):
                key, name = item.split(None, 1)
                if key in translation:
                    raise ValueError("duplicate translation")
                translation[key] = clean(name.strip())
        elif re.match(r"(?i)^tree\s+", stmt):
            if body is not None:
                raise ValueError("multiple result trees")
            body = stmt.split("=", 1)[1]
        elif stmt.startswith("("):
            if body is not None:
                raise ValueError("multiple result trees")
            body = stmt
    if not body:
        raise ValueError("missing result tree")
    stack = []
    key = None
    nodes = {}
    label_set = set()
    edge = False
    for tok in newick_tokens(body):
        if tok == "(":
            stack.append([])
        elif tok == ",":
            edge = False
            key = None
        elif tok == ")":
            kids = stack.pop()
            if len(kids) < 2:
                raise ValueError("unary or incomplete clade")
            key = tuple(sorted(t for k in kids for t in k))
            nodes[key] = {"length": 0.0, "node": {}, "edge": {}}
            if sampled_ancestors:
                # Node.isDirectAncestor requires exact equality of parent
                # and leaf height. A tiny nonzero output edge must not pass
                # solely because it fits the ordinary numeric tolerance.
                ancestors = [k[0] for k in kids if len(k)==1 and nodes[k]["length"]==0.0]
                if len(ancestors)>1:
                    raise ValueError("ambiguous direct ancestor in representative tree")
                if ancestors:
                    nodes[key]["sampled_ancestor"]=ancestors[0]
            edge = False
            if stack:
                stack[-1].append(key)
        elif tok == ":":
            edge = True
        elif tok.startswith("["):
            if tok.startswith("[&") and key:
                attrs = nodes[key]["edge" if edge else "node"]
                for item in split(tok[2:-1]):
                    if "=" in item:
                        field, raw = item.split("=", 1)
                        field = field.strip()
                        if field in attrs:
                            raise ValueError("duplicate output annotation")
                        attrs[field] = value(raw.strip())
        elif edge:
            length = float(tok)
            if not math.isfinite(length):
                raise ValueError("nonfinite tree length")
            nodes[key]["length"] = length
        elif key is None:
            name = translation.get(tok, clean(tok))
            if name in label_set:
                raise ValueError("duplicate result leaf")
            label_set.add(name)
            key = (name,)
            nodes[key] = {"length": 0.0, "node": {}, "edge": {}}
            stack[-1].append(key)
        else:
            nodes[key]["internal_label"] = clean(tok)
    if stack or key is None or len(key) != len(label_set):
        raise ValueError("incomplete representative tree")
    return nodes


def canonicalize(attrs):
    attrs = dict(attrs)
    # Hash-map iteration order is not a property of a category distribution.
    for field in list(attrs):
        if not field.endswith(".set"):
            continue
        name = field[:-4]
        prob = field + ".prob"
        if len(attrs[field]) != len(attrs[prob]):
            raise ValueError("category count mismatch")
        paired = sorted(zip(attrs[field], attrs[prob]), key=lambda p: str(p[0]))
        attrs[field] = [p[0] for p in paired]
        attrs[prob] = [p[1] for p in paired]
        if isinstance(attrs.get(name), str):
            attrs[name] = "+".join(sorted(attrs[name].split("+")))
    # Recover contour components, with rotation and orientation normalized.
    for field in list(attrs):
        match = re.fullmatch(r"(.*)(_\d+%HPD)_modality", field)
        if match is None:
            continue
        trait, suffix = match.groups()
        pieces = []
        for i in range(1, 1+int(attrs[field])):
            x, y = [attrs.pop(f"{trait}{a}{suffix}_{i}") for a in (1, 2)]
            if len(x) != len(y) or not x:
                raise ValueError("invalid bivariate contour")
            path = list(zip(x, y))
            while len(path) > 1 and path[0] == path[-1]:
                path.pop()
            def canonical(points):
                pivot = min(points)
                return min(points[j:]+points[:j] for j,p in enumerate(points) if p == pivot)
            pieces.append(min(canonical(path), canonical(path[::-1])))
        attrs[trait+suffix] = sorted(pieces)
    return attrs


def compare(reference, candidate, *, limit=LIMIT, verbose=False, sampled_ancestors=False):
    ref = Path(reference).read_bytes()
    test = Path(candidate).read_bytes()
    a = read(ref.decode("utf-8-sig"),sampled_ancestors=sampled_ancestors)
    b = read(test.decode("utf-8-sig"),sampled_ancestors=sampled_ancestors)
    result = {
        "reference_sha256": hashlib.sha256(ref).hexdigest(),
        "candidate_sha256": hashlib.sha256(test).hexdigest(),
        "reference_nodes": len(a), "candidate_nodes": len(b),
        "reference_tips": sum(len(k) == 1 for k in a),
        "candidate_tips": sum(len(k) == 1 for k in b),
        "check_sampled_ancestors": sampled_ancestors,
        "reference_ancestors": sum("sampled_ancestor" in node for node in a.values()),
        "candidate_ancestors": sum("sampled_ancestor" in node for node in b.values()),
        "numeric_fields": 0, "exact_fields": 0,
        "missing_clades": len(a.keys()-b.keys()), "extra_clades": len(b.keys()-a.keys()),
        "max_abs": 0.0, "max_scaled": 0.0, "mismatches": 0, "first": [],
    }

    def fail(key, path, kind, x=None, y=None):
        result["mismatches"] += 1
        if len(result["first"]) < 10:
            token = hashlib.sha256(json.dumps(key).encode()).hexdigest()[:16]
            rec = {"clade_sha256_prefix": token, "size": len(key), "field": path, "kind": kind}
            if verbose:
                rec.update(expected=str(x)[:128], actual=str(y)[:128])
            result["first"].append(rec)

    def check(k, path, x, y):
        if isinstance(x, dict) and isinstance(y, dict):
            for name in sorted(x.keys()|y.keys()):
                if name not in x or name not in y:
                    fail(k, path+"."+name, "missing" if name not in y else "extra",x.get(name),y.get(name))
                else:
                    check(k, path+"."+name, x[name], y[name])
        elif isinstance(x, (list, tuple)) and isinstance(y, (list, tuple)):
            if len(x) != len(y):
                fail(k, path, "length", len(x), len(y))
            for i,(u,v) in enumerate(zip(x,y)):
                check(k, f"{path}[{i}]", u, v)
        elif isinstance(x, (float,int)) and isinstance(y, (float,int)):
            result["numeric_fields"] += 1
            delta = abs(x-y)
            scale = delta/max(1.0, abs(x))
            result["max_abs"] = max(result["max_abs"], delta)
            result["max_scaled"] = max(result["max_scaled"], scale)
            if not math.isfinite(scale) or scale > limit:
                fail(k, path, "numeric", x, y)
        else:
            result["exact_fields"] += 1
            if x != y:
                fail(k, path, "value", x, y)

    for kind, left, right in (("missing",a,b), ("extra",b,a)):
        count = result[kind+"_clades"]
        if count:
            examples = heapq.nsmallest(10-len(result["first"]),
                (k for k in left if k not in right), key=lambda k:(len(k), k))
            for key in examples:
                fail(key, "tree",kind+"-clade")
            result["mismatches"] += count-len(examples)
    for key in sorted(a.keys()&b.keys()):
        for entry in (a[key],b[key]):
            for kind in ("node","edge"):
                entry[kind]=canonicalize(entry[kind])
        check(key, "tree", a[key], b[key])
    result["status"]="PASS" if not result["mismatches"] else "FAIL"
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reference")
    parser.add_argument("candidate")
    parser.add_argument("--verbose", action="store_true",help="include mismatch values, use synthetic data only")
    parser.add_argument("--fixture", action="store_true", help="use the stricter 1e-12 fixture tolerance")
    parser.add_argument("--sampled-ancestors", action="store_true", help="match direct ancestor identities as in FX")
    args = parser.parse_args()
    report=compare(args.reference,args.candidate,limit=1e-12 if args.fixture else LIMIT,verbose=args.verbose,
                   sampled_ancestors=args.sampled_ancestors)
    print(json.dumps(report,ensure_ascii=False))
    raise SystemExit(0 if report["status"]=="PASS" else 1)
