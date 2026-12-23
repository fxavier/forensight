#!/usr/bin/env python3
"""Gera bases com verdade conhecida. A verdade vem sempre do SQLite oficial, aberto sobre CÓPIAS."""
import sqlite3, struct, hashlib, os, shutil, sys, random, json, tempfile
OUT = sys.argv[1]; shutil.rmtree(OUT, ignore_errors=True); os.makedirs(OUT)
R = random.Random(20261223)
ABSENT = object()

def enc(v):
    if v is ABSENT: return 'a'
    if v is None: return 'n'
    if isinstance(v, int): return f'i:{v}'
    if isinstance(v, float): return 'r:%016x' % struct.unpack('>Q', struct.pack('>d', v))[0]
    t, b = ('t', v.encode()) if isinstance(v, str) else ('b', bytes(v))
    return f'{t}#{hashlib.sha256(b).hexdigest()}' if len(b) > 64 else f'{t}:{b.hex()}'

def dump(path):
    """{tabela: (tem_rowid, {rowid|n: (valores)})}; None se o SQLite recusar a base."""
    try:
        d = sqlite3.connect(path)
        out = {}
        for n, sql in d.execute("select name,coalesce(sql,'') from sqlite_schema where type='table'").fetchall():
            if sql.upper().startswith('CREATE VIRTUAL'): continue
            info = d.execute(f'pragma table_xinfo("{n}")').fetchall()
            virt = {i for i, c in enumerate(info) if c[6] == 2}
            strict_wr = any(r[1] == n and r[4] for r in d.execute('pragma table_list'))
            q = f'select * from "{n}"' if strict_wr else f'select _rowid_,* from "{n}"'
            rows = {}
            for k, r in enumerate(d.execute(q)):
                rid, vals = (None, r) if strict_wr else (r[0], r[1:])
                vals = [ABSENT if i in virt else v for i, v in enumerate(vals)]
                rows[k if strict_wr else rid] = tuple(map(enc, vals))
            out[n] = (not strict_wr, rows)
        d.close(); return out
    except sqlite3.DatabaseError as e:
        return None

def copy(src, dst, wal=True):
    shutil.copy(src, dst)
    if wal and os.path.exists(src + '-wal'): shutil.copy(src + '-wal', dst + '-wal')

def expect(db):
    """Linhas canónicas esperadas (sem recuperados)."""
    haswal = os.path.exists(db + '-wal') and os.path.getsize(db + '-wal') > 32
    with tempfile.TemporaryDirectory() as t:
        copy(db, f'{t}/a'); live = dump(f'{t}/a')
        copy(db, f'{t}/b', False); base = (dump(f'{t}/b') or {}) if haswal else None
    out = []
    line = lambda o, t, rid, v: out.append('|'.join([o, t, '' if rid is None else str(rid), *v]))
    for t, (rid, rows) in live.items():
        if base is None or t not in base:
            for k, v in rows.items(): line('L' if base is None else 'W', t, k if rid else None, v)
            continue
        old = base[t][1]
        if rid:
            for k, v in rows.items():
                line('W' if k not in old else 'L' if old[k] == v else 'M', t, k, v)
            for k, v in old.items():
                if rows.get(k) != v: line('S', t, k, v)
        else:
            a, b = set(rows.values()), set(old.values())
            for v in a: line('L' if v in b else 'W', t, None, v)
            for v in b - a: line('S', t, None, v)
    for t, (rid, rows) in (base or {}).items():
        if t not in live:
            for k, v in rows.items(): line('S', t, k if rid else None, v)
    return sorted(out)

def save(name, src, patch=None, fix=None):
    d = f'{OUT}/{name}'; os.makedirs(d)
    copy(src, f'{d}/evidence.db')
    if patch: patch(d)
    lines = expect(f'{d}/evidence.db')
    if fix: lines = sorted(map(fix, lines))
    open(f'{d}/expected.txt', 'w').write('\n'.join(lines) + '\n')

WORDS = 'olá maputo beira nampula tete mensagem chamada contacto 你好 😀 ação evidência relatório praia'.split()
def txt(n): return ' '.join(R.choice(WORDS) for _ in range(n))
def val():
    return R.choice([None, 0, 1, -1, R.randrange(-2**63, 2**63), R.randrange(-40000, 40000), R.random() * 1e6, 3.0, txt(R.randrange(0, 12)), R.randbytes(R.randrange(0, 40)), ''])

def build(path, ps, encoding='UTF-8', av=0, n=400, wal=False, nb=25):
    d = sqlite3.connect(path, isolation_level=None)
    for p in (f'page_size={ps}', f"encoding='{encoding}'", f'auto_vacuum={av}'): d.execute('pragma ' + p)
    if wal: d.execute('pragma journal_mode=wal'); d.execute('pragma wal_autocheckpoint=0')
    d.execute('begin')
    d.execute('create table sms(_id integer primary key autoincrement, address text not null, date integer, body text, score real, read int default 0)')
    d.execute('create table "estranha, (tabela)"([col a], "b""b" blob, `c` /* com, vírgula */ varchar(10) check (c <> \')\'), -- fim\n x numeric)')
    d.execute('create table kv(v text, k2 int, k1 text, primary key(k1, k2)) without rowid')
    d.execute('create table g(a int, dobro int generated always as (a*2) virtual, triplo int as (a*3) stored, t text)')
    d.execute('create table big(id integer primary key, data blob, t text)')
    d.execute('create index i1 on sms(address, date)'); d.execute('create index i2 on big(t)')
    for i in range(n):
        d.execute('insert into sms(address,date,body,score,read) values(?,?,?,?,?)', (f'+2588{R.randrange(10**8):08}', 1700000000000 + i, txt(R.randrange(0, 30)), R.choice([1.0, 2.5, None, 1e300]), i % 2))
        d.execute('insert into "estranha, (tabela)" values(?,?,?,?)', (val(), val(), txt(1), val()))
        d.execute('insert into kv values(?,?,?)', (txt(R.randrange(0, 60)), i, f'k{i % 17}'))
        d.execute('insert into g(a,t) values(?,?)', (i, txt(2)))
    for i in range(nb):
        d.execute('insert or ignore into big values(?,?,?)', (R.choice([-1, 1]) * i * 10**R.randrange(0, 15), R.randbytes(R.randrange(0, 5 * ps)), txt(R.randrange(0, ps // 12))))
    d.execute('commit')
    return d

T = tempfile.mkdtemp()
for ps in (512, 1024, 4096, 8192, 65536):
    for e in ('UTF-8', 'UTF-16le', 'UTF-16be'):
        p = f'{T}/s{ps}{e}'; build(p, ps, e, av=R.randrange(3)).close(); save(f'live-{ps}-{e}', p)

p = f'{T}/alter'; d = build(p, 4096)
d.execute("alter table sms add column sub int default 7"); d.execute("insert into sms(address,sub) values('novo',9)")
nold = d.execute('select max(_id) from sms').fetchone()[0]; d.close()
# Linhas anteriores ao ALTER não têm a coluna gravada: o parser declara-a ausente em vez de inventar o default.
save('alter-add-column', p, fix=lambda l: l[:-3] + 'a' if l.startswith('L|sms|') and int(l.split('|')[2]) < nold else l)

p = f'{T}/fts'; d = build(p, 4096, n=50); d.execute('create virtual table busca using fts5(x)'); d.executemany('insert into busca values(?)', [(txt(5),) for _ in range(50)]); d.close(); save('fts5', p)
p = f'{T}/empty'; d = sqlite3.connect(p); d.execute('create table t(a)'); d.close(); save('empty-table', p)

for ps in (512, 4096, 65536):
    # Base com checkpoint, depois alterações só no WAL.
    p = f'{T}/w{ps}'; d = build(p, ps, wal=True); d.execute('pragma wal_checkpoint(truncate)')
    d.execute("update sms set body='EDITADA' where _id%7=0"); d.execute('delete from sms where _id%11=0'); d.execute("insert into sms(address,body) values('wal','só no wal')")
    d.execute("update kv set v='x' where k2%5=0"); d.execute('delete from kv where k2%13=0')
    d.execute('create table nova(a,b)'); d.execute("insert into nova values(1,'só wal')"); d.execute('drop table g')
    save(f'wal-{ps}', p)
    # Transação aberta com frames já escritos no WAL.
    d.execute('pragma cache_size=2'); d.execute('begin'); d.execute("insert into sms(address,body) select address||'X', body||'NAO CONFIRMADA' from sms"); 
    save(f'wal-uncommitted-{ps}', p); d.execute('rollback')
    # Corrupção a meio do WAL: o SQLite para no último commit válido.
    for i in range(20): d.execute("insert into sms(address,body) values(?,?)", (f'c{i}', txt(10)))
    def corrupt(dd, ps=ps):
        f = open(f'{dd}/evidence.db-wal', 'r+b'); n = (os.path.getsize(f.name) - 32) // (ps + 24); f.seek(32 + (n - 9) * (ps + 24) + 24 + 100); b = f.read(1); f.seek(-1, 1); f.write(bytes([b[0] ^ 0x40])); f.close()
    save(f'wal-corrupt-{ps}', p, corrupt)
    def salt(dd, ps=ps):
        f = open(f'{dd}/evidence.db-wal', 'r+b'); n = (os.path.getsize(f.name) - 32) // (ps + 24); f.seek(32 + (n // 2) * (ps + 24) + 8); f.write(b'\0\0\0\1'); f.close()
    save(f'wal-badsalt-{ps}', p, salt)
    # WAL reiniciado: frames novos por cima, cauda antiga ainda no ficheiro.
    d.execute('pragma wal_checkpoint(restart)'); d.execute("insert into sms(address,body) values('depois','do reinício')"); save(f'wal-stale-tail-{ps}', p)
    # Base vazia no disco, tudo no WAL.
    p = f'{T}/o{ps}'; d2 = build(p, ps, n=60, wal=True); save(f'wal-only-{ps}', p); d2.close(); d.close()

MARK = {'UTF-8': rb'M\d{6}- ', 'UTF-16le': rb'M\0(?:\d\0){6}-\0', 'UTF-16be': rb'\0M(?:\0\d){6}\0-'}
# Apagados em páginas da freelist. Texto único por linha para medir por conteúdo.
def freed(name, ps, how, encoding='UTF-8', noise=0):
    p = f'{T}/{name}'; d = sqlite3.connect(p, isolation_level=None); d.execute(f'pragma page_size={ps}'); d.execute(f"pragma encoding='{encoding}'"); d.execute('pragma secure_delete=off')
    d.execute('create table ruido(id integer primary key, x blob, t text)'); d.execute('begin')
    for i in range(noise): d.execute('insert into ruido(x) values(?)', (R.randbytes(1<<20),))
    d.execute('commit'); d.execute('delete from ruido')
    d.execute('create table msg(_id integer primary key, quem text, quando integer, corpo text)'); d.execute('create table outra(a integer primary key, b text)')
    d.execute('begin'); rows = {}
    for i in range(1, 6001):
        r = (i, f'+25884{R.randrange(10**7):07}', 1700000000 + i, f'M{i:06}- ' + txt(R.randrange(1, 14))); rows[i] = r; d.execute('insert into msg values(?,?,?,?)', r)
    d.executemany('insert into outra(b) values(?)', [(f'viva {i}',) for i in range(500)]); d.execute('commit')
    before = open(p, 'rb').read()
    dead = {'all': list(rows), 'range': [i for i in rows if 1000 <= i < 4000], 'drop': list(rows)}[how]
    d.execute({'all': 'delete from msg', 'range': 'delete from msg where _id>=1000 and _id<4000', 'drop': 'drop table msg'}[how]); d.close()
    save(name, p)
    after = open(p, 'rb').read(); pg = lambda b, n: b[(n - 1) * ps:n * ps]; u32 = lambda b, o: struct.unpack_from('>I', b, o)[0]
    free = set(); t = u32(after, 32)
    while t: free.add(t); tp = pg(after, t); free |= {u32(tp, 8 + 4 * i) for i in range(u32(tp, 4))}; t = u32(tp, 0)
    where = {}
    for n in range(1, len(before) // ps + 1):
        q = pg(before, n)
        if q[0] == 13 or n == 1:
            for m in __import__('re').finditer(MARK[encoding], q): where.setdefault(int(m[0].replace(b'\0', b'')[1:7]), n)
    json.dump({'deleted_in_freelist': {i: enc(rows[i][1]) + '|' + enc(rows[i][2]) + '|' + enc(rows[i][3]) for i in dead if where.get(i) in free},
               'deleted_elsewhere': {i: enc(rows[i][1]) + '|' + enc(rows[i][2]) + '|' + enc(rows[i][3]) for i in dead if where.get(i) not in free},
               'ever': ['|'.join(map(enc, r[1:])) for r in rows.values()]}, open(f'{OUT}/{name}/deleted.json', 'w'))
for ps in (1024, 4096):
    for how in ('all', 'range', 'drop'): freed(f'deleted-{how}-{ps}', ps, how)
for e in ('UTF-16le', 'UTF-16be'):
    for how in ('all', 'range'): freed(f'deleted-{how}-4096-{e}', 4096, how, e)
for e in MARK: freed(f'deleted-ruido-{e}', 4096, 'range', e, noise=48)
print(len(os.listdir(OUT)), 'fixtures')
