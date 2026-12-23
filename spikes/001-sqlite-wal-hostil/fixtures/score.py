import json,subprocess,sys,os,glob
R='./target/release/runner'
def rec(d): return [l.split('|') for l in subprocess.run([R,'dump',d],capture_output=True,text=True).stdout.splitlines() if l[0]=='R']
T=F=N=D=0
print('== C4 freelist')
for d in sorted(glob.glob('fixtures/out/deleted-*')):
    j=json.load(open(d+'/deleted.json')); ever=set(j['ever']); r=rec(d)
    got={'|'.join(x[4:]) for x in r}; want=set(j['deleted_in_freelist'].values()); other=set(j['deleted_elsewhere'].values())
    live={l for l in open(d+'/expected.txt')}
    false=[x for x in r if '|'.join(x[4:]) not in ever and not (x[1]=='ruido' and x[2] and x[3]=='i:'+x[2])]
    fl=sum(1 for l in live if l.startswith('L|msg|') and '|'.join(l.strip().split('|')[4:]) in want)
    N+=len(want);T+=len(want&got);F+=len(false);D+=len(r)
    print(f"{os.path.basename(d):22} freelist {len(want&got)}/{len(want)}  noutras páginas {len(other&got)}/{len(other)}  emitidos {len(r)} falsos {len(false)} vivos_indevidos {fl}", false[:1] and '|'.join(false[0])[:140])
print(f'TOTAL {T}/{N} = {100*T/N:.2f}%  falsos {F}/{D} = {100*F/D:.2f}%')
SF=SN=0
print('== falsos em bases sem apagados (conteúdo nunca existente)')
for d in sorted(glob.glob('fixtures/out/live-*')+glob.glob('fixtures/out/wal-only-*')):
    ever=set(tuple(l.strip().split('|')[3:]) for l in open(d+'/expected.txt')); r=rec(d)
    ok=lambda x: any(len(e)==len(x)-3 and all(a==b or b=='a' for a,b in zip(e,x[3:])) for e in ever)
    f=[x for x in r if not ok(x)]
    if r: print(f"{os.path.basename(d):22} emitidos {len(r)} falsos {len(f)}", f[:1] and '|'.join(f[0])[:170])
    SF+=len(f); SN+=len(r)
print(f'TOTAL sem apagados: emitidos {SN} falsos {SF}')
