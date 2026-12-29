import tempfile,subprocess,json,pexpect,sys,pathlib
exe=sys.argv[1] if len(sys.argv)>1 else "target/debug/sophy"
fixture="tests/fixtures/inputs/"
with tempfile.TemporaryDirectory(dir=".") as d:
 for act,paths in [('analyse',['stats4.log']),('annotate',['part1.trees','part2.trees'])]:
    f=d+'/'+act+'.json'
    p=pexpect.spawn(exe,['tui','--action',act,'--save-config',f]+[fixture+x for x in paths],dimensions=(40,120),timeout=5)
    p.expect(b'Sophy')
    p.send(b'ccb\r')
    p.expect(b'clade' if act=='annotate' else b'median')
    p.send(b'e')
    p.expect(b'config')
    p.send(b'q')
    p.expect(pexpect.EOF)
    p.close()
    assert p.exitstatus==0
    cfg=json.load(open(f))
    assert cfg['compat']=='beast2' and cfg['burnin']=={'percent':0},cfg
    data=json.loads(subprocess.check_output([exe,act,'--config',f]))
    if act=='analyse':assert data[0]['median']==3 and data[0]['hpd95']==[1,3]
    else:assert any(a['clade']==['A','B'] and a['ca']==3.2 for a in data)
    print(act,'PTY replay OK')
