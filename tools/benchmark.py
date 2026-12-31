#!/usr/bin/env python3
"""Bounded, sequential benchmark with fixed JSON inputs and per-process RSS."""
import argparse, copy, hashlib, json, os, platform, re, shutil, signal, subprocess, tempfile, time
from pathlib import Path
ROOT=Path(__file__).resolve().parents[1]
OUT=ROOT/'results'
def dump(path,data):
    path.parent.mkdir(parents=True,exist_ok=True)
    path.write_bytes((json.dumps(data,ensure_ascii=True,indent=2)+'\n').encode('utf-8'))
def inputs():
    cases=[]
    def add(name,a,b,skip=False): cases.append(dict(name=name,left=a,right=b,skip_js=skip))
    add('small-config-edit',{'settings':{f'key{i}':i for i in range(30)}},{'settings':{f'key{i}':99 if i==5 else i for i in range(30)}})
    for n in (2000,20000):
        a=[f'entry-{i:08d}' for i in range(n)]
        add(f'identical-{n}',a,a)
        add(f'prepend-{n}',a,['new']+a)
        add(f'middle-insert-{n}',a,a[:n//2]+['new']+a[n//2:])
        add(f'rotate-{n}',a,a[-1:]+a[:-1],n>4000)
        add(f'reverse-{n}',a,a[::-1],n>4000)
        add(f'disjoint-{n}',a,[f'other-{i:08d}' for i in range(n)],n>4000)
        b=a.copy()
        for i in range(0,n,max(1,n//20)): b[i]='modified-'+b[i]
        add(f'sparse-edit-{n}',a,b,n>4000)
    for n in (100,2000):
        a=[dict(id=i,name=f'item-{i}',meta=dict(enabled=bool(i%2),score=i)) for i in range(n)]
        b=copy.deepcopy(a[-1:]+a[:-1]);b[n//2]['meta']['score']+=10
        add(f'keyed-rotate-edit-{n}',{'items':a},{'items':b})
    snapshot=ROOT/'tools/crates-snapshot.json'
    a=json.loads(snapshot.read_text(encoding='utf-8')); b=copy.deepcopy(a);b['crates']=b['crates'][-1:]+b['crates'][:-1]
    b['crates'][50]['description']='benchmark controlled metadata change'
    add('crates-metadata-rotate-edit-100',a,b)
    for name,unit in [('ascii','a line of text with stable context\n'),('unicode','你好 🦀 stable Unicode 文本\n')]:
        a=unit*5000;b=a[:len(a)//3]+'EDIT '+a[len(a)//3:]
        add(f'long-text-{name}',a,b)
    return cases
def darwin_cpu_brand():
    # CPU branding is optional, including on Darwin hosts without this sysctl.
    try:
        return subprocess.check_output(['sysctl','-n','machdep.cpu.brand_string'],text=True).strip() or None
    except (OSError, subprocess.CalledProcessError):
        return None

def rss_timer():
    if os.name == "nt":
        return []  # Launch the runner directly so a timeout can terminate it.
    # Minimal POSIX installations can have a shell time keyword but no binary.
    timer = shutil.which('/usr/bin/time')
    return [timer, '-l' if platform.system() == 'Darwin' else '-v'] if timer else []

def peak_rss_mib(timer, stderr):
    if not timer:
        return None
    darwin = timer[-1] == '-l'
    pattern = (r'(\d+)\s+maximum resident set size' if darwin
               else r'Maximum resident set size \(kbytes\):\s*(\d+)')
    match = re.search(pattern, stderr)
    return int(match[1]) / (1024 ** 2 if darwin else 1024) if match else None

def kill_timed_out_runner(process):
    if os.name == 'nt':
        process.kill()
    else:
        os.killpg(process.pid, signal.SIGKILL)

def run(cmd):
    timecmd=rss_timer()
    start=time.monotonic()
    p=subprocess.Popen(timecmd+cmd,cwd=ROOT,text=True,stdout=subprocess.PIPE,stderr=subprocess.PIPE,start_new_session=True)
    try: out,err=p.communicate(timeout=60)
    except subprocess.TimeoutExpired:
        kill_timed_out_runner(p);out,err=p.communicate()
        return {'ok':False,'error':'60 second timeout'}
    if p.returncode: return {'ok':False,'error':err[-4000:],'stdout':out[-2000:]}
    lines=out.strip().splitlines()
    try:
        rows=json.loads(lines[-1]) if lines else None
    except json.JSONDecodeError:
        rows=None
    if not (isinstance(rows,list) and len(rows)==1 and isinstance(rows[0],dict)
            and type(rows[0].get('ok')) is bool):
        return {'ok':False,'error':'expected exactly one benchmark result with boolean ok'}
    result=rows[0]
    result['rss_mib']=peak_rss_mib(timecmd,err)
    result['process_seconds']=time.monotonic()-start
    return result
def main():
    cases=inputs(); results=[]; manifest={}
    # The top-level comparison and environment are published historical data.
    OUT.mkdir(parents=True, exist_ok=True)
    stamp=time.strftime('%Y%m%dT%H%M%SZ',time.gmtime())
    out=Path(tempfile.mkdtemp(prefix=f'native-benchmark-{stamp}-',dir=OUT))
    print(f'Benchmark output: {out}',flush=True)
    for c in cases:
        file=out/'fixtures'/(c['name']+'.json');dump(file,c)
        manifest[c['name']]=hashlib.sha256(file.read_bytes()).hexdigest()
        commands=[('palim',[str(ROOT/'target/release/examples/fixture_runner'),'benchmark',str(file)])]
        if c['skip_js']: results.append({'name':c['name'],'engine':'jsondiffpatch-js-0.7.6','skipped':'20k LCS matrix exceeds this experiment allocation budget; not a measured failure'})
        else: commands.append(('jsondiffpatch-js-0.7.6',['node','--max-old-space-size=768','tools/bench-js.mjs',str(file)]))
        for engine,cmd in commands:
            r=run(cmd);r.setdefault('name',c['name']);r.setdefault('engine',engine);results.append(r)
            print(c['name'],engine,'ok' if r['ok'] else r.get('error'),flush=True)
        dump(out/'comparison.json',results)
    environment={key:subprocess.check_output(cmd,text=True).strip() for key,cmd in [('rustc',['rustc','-Vv']),('node',['node','-v'])]}
    # The macOS brand sysctl does not exist on Linux. CPU branding is optional;
    # keep architecture separately rather than labelling it as a model name.
    environment['cpu']=None
    if platform.system()=='Darwin':
        environment['cpu']=darwin_cpu_brand()
    environment.update(platform=platform.platform(),machine=platform.machine(),date=time.strftime('%Y-%m-%d'),fixture_sha256=manifest,
        crates_snapshot_source='https://crates.io/api/v1/crates?page=1&per_page=100 (snapshot 2026-09-30)',
        crates_snapshot_sha256=hashlib.sha256((ROOT/'tools/crates-snapshot.json').read_bytes()).hexdigest())
    dump(out/'benchmark-environment.json',environment)
    if not all(r.get('ok',True) for r in results):
        raise SystemExit('a measured benchmark failed verification')
    print(json.dumps({'measured':sum('ok' in r for r in results),'skipped':sum('skipped' in r for r in results)}))
if __name__=='__main__':main()
