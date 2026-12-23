import sys, importlib.util, os, shutil, sqlite3, tempfile
out = sys.argv[1]; sys.argv = ['gen', tempfile.mkdtemp() + '/x']
src = open('fixtures/gen.py').read().split("T = tempfile.mkdtemp()")[0]; exec(src)
shutil.rmtree(out, ignore_errors=True); T = tempfile.mkdtemp()
def keep(n, p): os.makedirs(f'{out}/{n}'); copy(p, f'{out}/{n}/evidence.db')
for ps in (512, 1024):
    for e in ('UTF-8', 'UTF-16le'):
        p = f'{T}/{ps}{e}'; d = build(p, ps, e, av=ps == 1024, n=8, nb=3); d.execute('delete from sms where _id%3=0'); d.execute('drop table big'); d.close(); keep(f'free-{ps}-{e}', p)
        p += 'w'; d = build(p, ps, e, n=6, nb=3, wal=True); d.execute('pragma wal_checkpoint(truncate)'); d.execute("update sms set body='x' where _id%2=0"); d.execute('delete from kv where k2<3'); keep(f'wal-{ps}-{e}', p); d.close()
