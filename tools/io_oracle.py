"""Independent checks for the compatibility suite and the local Delphy dialect.

Only numeric cells, numeric tree tokens and simple annotation syntax are
accepted. io_audit supplies one complete lexical tree statement at a time.
These validation routines are never called by the Rust application.
"""
import csv, re
from decimal import Decimal
from io import StringIO

def require(ok,message):
    if not ok:raise ValueError(message)

def read_log(data):
    rows=list(csv.reader(StringIO(data.decode("utf-8")),delimiter="\t"))
    rows=[row for row in rows if row and not row[0].startswith("#")]
    def clean(row):
        return row[:-1] if row[-1]=="" else row
    names=clean(rows[0])
    result=[]
    for row in rows[1:]:
        row=clean(row)
        require(len(row)==len(names),"wrong field count")
        result.append((int(row[0]),dict(zip(names[1:],map(Decimal,row[1:])))))
    return result

def read_trees(data):
    text=data.decode("utf-8")
    declarations=re.search(r'\bTranslate\s+(.+?);',text,flags=re.I|re.S)
    require(declarations is not None,"missing synthetic translation")
    mapping={}
    for entry in declarations[1].split(","):
        code,tip=entry.split()
        require(code not in mapping,"duplicate synthetic code")
        mapping[code]=tip.strip("'")
    rows=[]
    for match in re.finditer(r"^tree\s+STATE_([0-9]+)\s*(\[&[^\]]*\])?\s*=\s*(?:\[&R\]\s*)?([^;]+);",
                             text,flags=re.I|re.M):
        state,attrs,body=match.groups()
        clades={}
        tokens=re.findall(r'\[[^\]]*\]|[(),:]|[0-9.Ee+-]+',body)
        require(''.join(tokens)==re.sub(r'\s+','',body),"unsupported synthetic token")
        index=0
        def take(token):
            nonlocal index
            if index<len(tokens) and tokens[index]==token:
                index+=1
                return True
            return False
        def comments():
            nonlocal index
            out=[]
            while index<len(tokens) and tokens[index].startswith('['):
                out.append(tokens[index]);index+=1
            return tuple(out)
        def subtree():
            nonlocal index
            if take('('):
                taxa=subtree()
                while take(','):
                    child=subtree()
                    require(not child&taxa,"duplicate leaf")
                    taxa=taxa|child
                require(take(')'),"unclosed clade")
            else:
                taxa=frozenset([mapping[tokens[index]]]);index+=1
            node=comments();edge=();length=None
            if take(':'):
                edge=comments()
                length=Decimal(tokens[index]);index+=1
            require(taxa not in clades,"repeat clade")
            clades[taxa]=(node,edge,length)
            return taxa
        require(subtree()==set(mapping.values()),"different synthetic taxon set")
        require(index==len(tokens),"trailing synthetic data")
        rows.append((int(state),(attrs,clades)))
    require(len(rows)==text.count("tree STATE_"),"missed synthetic tree")
    return rows

def check_membership(case,original,reference,candidate,mapping,tree):
    decode=read_trees if tree else read_log
    output=decode(candidate)
    expected=decode(reference)
    sources=[decode(data) for data in original]
    require(len(expected)==len(output)>0,"different retained count")
    links=list(csv.DictReader(StringIO(mapping.decode()),delimiter="\t"))
    require(len(links)==len(output),"missing provenance")
    zip_rows=list(zip(links,expected,output))
    previous=None
    for n,(link,(t_ref,ref),(t,observed)) in enumerate(zip_rows):
        pair=(int(link['chain']),int(link['index']))
        require(previous is None or previous<pair,"unstable source order")
        previous=pair
        raw_state,src=sources[pair[0]-1][pair[1]]
        require(int(link['output'])==n and int(link['output_state'])==t and
                int(link['state'])==raw_state and link['reason']=='kept' and
                link['segment']=='1',f"invalid provenance at output {n}")
        require(t==t_ref,f"numbering mismatch at output {n}")
        if tree:
            # Topology, lengths and metadata by exact descendant sets.
            require(set(src[1])==set(observed[1]),f"tree {n} source labels")
            if '--strip' not in case.sophy: require(src==observed,f"tree {n} source metadata")
        else:
            marker='x' if 'x' in src else 'source_id'
            require(src[marker]==observed[marker],f"row {n} source marker")
        if case.expect!='translate-defect':
            require(observed==ref,f"value or clade mismatch at output {n}")
    if case.expect=='translate-defect':
        require(output!=expected,"reference no longer mislabels a shard")
    return {"retained":len(output),"first_state":output[0][0],"last_state":output[-1][0],
            "verified_source_links":len(links),"exact_descendant_sets":tree,
            "semantic_reference_match":expected==output}
