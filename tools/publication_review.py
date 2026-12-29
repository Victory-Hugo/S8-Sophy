#!/usr/bin/env python3
"""Create a review set of rendered vectors from local read-only Delphy logs."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess as sp
import tempfile
from xml.etree import ElementTree as ET

from ui_performance import prepare


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--cli',type=Path,default=Path('target/release/sophy'))
    p.add_argument('--out',type=Path,required=True)
    a=p.parse_args()
    a.out.mkdir(parents=True,exist_ok=False)
    with tempfile.TemporaryDirectory(dir="scratch") as tmp:
        files, names, inputs=prepare(Path(tmp),'raw',740)
        stats=dict(inputs=inputs,cli=digest(a.cli),plots={})
        for kind,n,chains,title in [
            ('density',3,7,'Posterior density'),
            ('histogram',1,7,'Skygrid population size'),
            ('violin',6,7,'Population size by interval'),
            ('box',3,7,'Posterior intervals'),
            ('correlation',6,1,'Posterior correlation'),
            ('trace',1,2,'MCMC traces'),
        ]:
            cols=['skygrid.logPopSize'+str(i+1) for i in range(n)]
            assert all(c in names for c in cols)
            pdf,svg,png=[a.out/(kind+'.'+ext) for ext in ('pdf','svg','png')]
            cmd=[a.cli,'trace','--panel',kind,'--burnin-samples','740','--title',title,
                 '--svg',svg,'--pdf',pdf,'--threads','1','--legend','right' if kind in ('density','trace','histogram') else 'none']
            if chains==7:cmd+=['--pool-marginals']
            if kind=='trace':cmd+=['--group-by','file']
            for c in cols: cmd+=['--column',c]
            run=sp.run(cmd+files[:chains],capture_output=True,timeout=90)
            assert run.returncode==0,kind+" failed"
            tree=ET.parse(svg).getroot()
            sides=[]
            for clip in tree.findall(".//{*}clipPath"):
                pane=clip.find('{*}rect')
                assert pane is not None
                assert float(pane.get('width')) == float(pane.get('height')) > 0
                sides.append(float(pane.get('width')))
            assert sides
            rotations=[float(r) for r in re.findall(r'rotate\(([-.\d]+)',svg.read_text())]
            assert all(r in (0,-90,90) for r in rotations)
            assert len(rotations)>1 if kind in ('violin','correlation') else len(rotations)==1
            assert 'tidy-axes' in svg.read_text()
            text=sp.check_output(['pdftotext',pdf,'-']).decode()
            assert title in text and all(k not in text for k in (str(Path.home()),tmp,'/home/','\\\\'))
            sp.run(['pdftoppm','-scale-to','1280','-singlefile','-png',pdf,png.with_suffix('')],check=True)
            stats['plots'][kind]=dict(parameters=n,chains=chains,viewBox=tree.attrib['viewBox'],square_sides_pt=sides,
                rotations=rotations,products={f.name:digest(f) for f in (pdf,svg,png)})
            print(kind,'PASS',flush=True)
        (a.out/'summary.json').write_text(json.dumps(stats,indent=2)+'\n')


if __name__=='__main__':
    main()
