#!/usr/bin/env python3
"""Ortofoto AGEA (voli 2022-2024, CC BY 4.0) in un MBTiles di tile WebP.

Legge la copia nazionale di MindEarth su source.coop (Zarr v3 a blocchi, in
Web Mercator, livello 0 = zoom 18): prende il livello dello zoom massimo per il
riquadro chiesto, taglia le tile da 256 px e salta quelle vuote (mare, fuori
copertura); gli zoom più bassi si fanno rimpicciolendo le tile già fatte, senza
scaricare altro. Gira bene su una macchina con molti processori (aiserver).

Uso: ortofoto.py USCITA.mbtiles LON_MIN LAT_MIN LON_MAX LAT_MAX [--zmax 17] [--zmin 0] [--processi 24]
     ortofoto.py USCITA.mbtiles ... --senza-scaricare --da 7   (solo i livelli dal 7 in giù)
     ortofoto.py USCITA.mbtiles ... --pota sat-IT.mbtiles      (poi toglie dal satellite le tile coperte)
Pacchetti: zarr>=3, obstore, numpy, pillow.
"""
import argparse, io, math, os, sqlite3, sys, time
from multiprocessing import Pool

import numpy as np
from PIL import Image

URL = "https://data.source.coop/mindearth/italy-aerial/italy-aerial.zarr"
ATTRIBUTION = "Ortofoto © AGEA – Agenzia per le Erogazioni in Agricoltura, voli 2022–2024, CC BY 4.0 (copia MindEarth, ritagliata)"
WORLD = 40075016.68557849
HALF = WORLD / 2
# Origine della piramide (coordinate Web Mercator dell'angolo in alto a sinistra).
X0, Y0 = 732113.8597653955, 5959030.723179791
# Tile per lavoro: 32 colonne x 16 righe (le colonne sono sfalsate rispetto ai blocchi).
UNIT_W, UNIT_H = 32, 16
QUALITY = 75

_arr = None


def array(level):
    global _arr
    if _arr is None:
        import obstore, zarr
        store = zarr.storage.ObjectStore(obstore.store.HTTPStore.from_url(URL), read_only=True)
        _arr = zarr.open_group(store, mode="r")[f"{level}/rgba"]
    return _arr


def tile_range(z, lon0, lat0, lon1, lat1):
    n = 2 ** z
    def tx(lon): return int((lon + 180) / 360 * n)
    def ty(lat):
        r = math.radians(lat)
        return int((1 - math.log(math.tan(r) + 1 / math.cos(r)) / math.pi) / 2 * n)
    return tx(lon0), ty(lat1), tx(lon1), ty(lat0)


def offset(z):
    """Pixel della piramide in cui comincia la tile (0, 0) dello zoom z (frazioni comprese)."""
    t = WORLD / 2 ** z
    return (X0 + HALF) / t * 256, (HALF - Y0) / t * 256


def encode(rgba):
    a = rgba[3]
    img = Image.fromarray(np.moveaxis(rgba[:3] if a.min() == 255 else rgba, 0, -1))
    out = io.BytesIO()
    img.save(out, "WEBP", quality=QUALITY, method=4)
    return out.getvalue()


def cut(job):
    """Un blocco di tile dello zoom massimo: legge la finestra e restituisce le tile piene."""
    z, level, x0t, y0t, x1t, y1t = job
    arr = array(level)
    ox, oy = offset(z)
    c0, r0 = round(x0t * 256 - ox), round(y0t * 256 - oy)
    c1, r1 = round((x1t + 1) * 256 - ox), round((y1t + 1) * 256 - oy)
    H, W = arr.shape[1], arr.shape[2]
    cc0, rr0, cc1, rr1 = max(c0, 0), max(r0, 0), min(c1, W), min(r1, H)
    if cc0 >= cc1 or rr0 >= rr1:
        return []
    win = np.zeros((4, r1 - r0, c1 - c0), np.uint8)
    alpha = arr[3, rr0:rr1, cc0:cc1]
    if not alpha.any():
        return []
    win[3, rr0 - r0:rr1 - r0, cc0 - c0:cc1 - c0] = alpha
    win[:3, rr0 - r0:rr1 - r0, cc0 - c0:cc1 - c0] = arr[0:3, rr0:rr1, cc0:cc1]
    tiles = []
    for ty in range(y0t, y1t + 1):
        for tx in range(x0t, x1t + 1):
            t = win[:, (ty - y0t) * 256:(ty - y0t + 1) * 256, (tx - x0t) * 256:(tx - x0t + 1) * 256]
            if t[3].any():
                tiles.append((tx, ty, encode(t)))
    return tiles


def shrink(job):
    """Una tile dello zoom z-1 dalle quattro figlie dello zoom z."""
    (px, py), kids = job
    canvas = np.zeros((512, 512, 4), np.uint8)
    for (dx, dy), blob in kids:
        canvas[dy * 256:(dy + 1) * 256, dx * 256:(dx + 1) * 256] = np.asarray(Image.open(io.BytesIO(blob)).convert("RGBA"))
    small = np.asarray(Image.fromarray(canvas).resize((256, 256), Image.BILINEAR))
    return px, py, encode(np.moveaxis(small, -1, 0).copy())


def opaque(blob):
    """La tile WebP non ha trasparenze (niente canale alfa: copre tutto il riquadro)."""
    if blob[12:16] == b"VP8X":
        return not blob[20] & 0x10
    return blob[12:16] in (b"VP8 ", b"VP8L") and not (blob[12:16] == b"VP8L" and blob[24] & 0x10)


def verify(path, zmin, zmax):
    """Controlla che ogni zoom fra zmin e zmax ci sia e che la piramide sia coerente:
    allo zoom z c'è una tile per ogni gruppo di figlie dello zoom z+1, né una in più
    né una in meno. Conta anche le tile con trasparenze (bordi della copertura,
    costa, lacune della fonte). Restituisce False se qualcosa non torna."""
    db = sqlite3.connect(f"file:{path}?mode=ro", uri=True)
    ok, below = True, None
    print("verifica degli zoom:", flush=True)
    for z in range(zmax, zmin - 1, -1):
        keys, partial = set(), 0
        for c, r, b in db.execute("SELECT tile_column, tile_row, tile_data FROM tiles WHERE zoom_level=?", (z,)):
            keys.add((c, (1 << z) - 1 - r))
            partial += not opaque(b)
        note = ""
        if not keys:
            ok, note = False, "  ← MANCA"
        elif below is not None:
            want = {(x // 2, y // 2) for x, y in below}
            missing, extra = len(want - keys), len(keys - want)
            if missing or extra:
                ok, note = False, f"  ← {missing} mancanti, {extra} in più rispetto allo zoom {z + 1}"
        print(f"  zoom {z:2}: {len(keys):8} tile, {partial:6} con trasparenze{note}", flush=True)
        below = keys
    print("verifica: " + ("zoom completi e coerenti" if ok else "PROBLEMI, l'archivio non va installato"), flush=True)
    return ok


def prune(ortho, sat):
    """Toglie dal satellite (WorldCover) le tile coperte per intero da una tile di
    ortofoto dello stesso zoom: restano il mare aperto, i bordi e le zone non coperte."""
    o = sqlite3.connect(f"file:{ortho}?mode=ro", uri=True)
    db = sqlite3.connect(sat)
    zooms = [z for (z,) in db.execute("SELECT DISTINCT zoom_level FROM tiles")]
    gone = 0
    for z in zooms:
        full = [(c, r) for c, r, b in o.execute("SELECT tile_column, tile_row, tile_data FROM tiles WHERE zoom_level=?", (z,)) if opaque(b)]
        before = db.total_changes
        db.executemany("DELETE FROM tiles WHERE zoom_level=? AND tile_column=? AND tile_row=?", [(z, c, r) for c, r in full])
        gone += db.total_changes - before
        print(f"  zoom {z}: {db.total_changes - before} tile satellitari tolte su {len(full)} ortofoto piene", flush=True)
    db.commit()
    print("compatto l'archivio del satellite…", flush=True)
    db.execute("VACUUM")
    db.close()
    print(f"satellite: {gone} tile tolte, {os.path.getsize(sat) / 1e9:.2f} GB", flush=True)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("out")
    p.add_argument("bbox", nargs=4, type=float)
    p.add_argument("--zmax", type=int, default=17)
    p.add_argument("--zmin", type=int, default=0)
    p.add_argument("--processi", type=int, default=24)
    p.add_argument("--senza-scaricare", action="store_true", help="niente zoom massimo: rifà solo i livelli bassi dall'archivio")
    p.add_argument("--da", type=int, help="primo livello basso da rifare (di serie zmax-1)")
    p.add_argument("--pota", metavar="SAT.mbtiles", help="alla fine toglie da questo archivio satellitare le tile coperte dalle ortofoto")
    a = p.parse_args()
    level = 18 - a.zmax
    db = sqlite3.connect(a.out)
    db.execute("PRAGMA journal_mode=WAL")
    db.execute("CREATE TABLE IF NOT EXISTS metadata (name TEXT PRIMARY KEY, value TEXT)")
    db.execute("CREATE TABLE IF NOT EXISTS tiles (zoom_level INTEGER, tile_column INTEGER, tile_row INTEGER, tile_data BLOB, PRIMARY KEY (zoom_level, tile_column, tile_row))")
    x0, y0, x1, y1 = tile_range(a.zmax, *a.bbox)
    jobs = [(a.zmax, level, x, y, min(x + UNIT_W - 1, x1), min(y + UNIT_H - 1, y1))
            for y in range(y0, y1 + 1, UNIT_H) for x in range(x0, x1 + 1, UNIT_W)]
    # Ripresa: i blocchi con già delle tile si saltano.
    have = {(c, (1 << a.zmax) - 1 - r) for c, r in db.execute("SELECT tile_column, tile_row FROM tiles WHERE zoom_level=?", (a.zmax,))}
    jobs = [] if a.senza_scaricare else [j for j in jobs if not any((x, y) in have for x in range(j[2], j[4] + 1) for y in range(j[3], j[5] + 1))]
    print(f"zoom {a.zmax}: {len(jobs)} blocchi da fare", flush=True)
    t0, n, size = time.time(), 0, 0
    with Pool(a.processi) as pool:
        for i, tiles in enumerate(pool.imap_unordered(cut, jobs), 1):
            db.executemany("INSERT OR REPLACE INTO tiles VALUES (?,?,?,?)", [(a.zmax, x, (1 << a.zmax) - 1 - y, b) for x, y, b in tiles])
            n += len(tiles); size += sum(len(b) for _, _, b in tiles)
            if i % 20 == 0 or i == len(jobs):
                db.commit()
                el = time.time() - t0
                print(f"  {i}/{len(jobs)} blocchi · {n} tile · {size / 1e9:.2f} GB · {el:.0f} s (restano ~{el / i * (len(jobs) - i):.0f} s)", flush=True)
        for z in range(a.zmax - 1 if a.da is None else a.da, a.zmin - 1, -1):
            parents = {}
            for c, r, blob in db.execute("SELECT tile_column, tile_row, tile_data FROM tiles WHERE zoom_level=?", (z + 1,)):
                y = (1 << (z + 1)) - 1 - r
                parents.setdefault((c // 2, y // 2), []).append(((c % 2, y % 2), blob))
            db.execute("DELETE FROM tiles WHERE zoom_level=?", (z,))
            rows = [(z, x, (1 << z) - 1 - y, b) for x, y, b in pool.imap_unordered(shrink, parents.items(), chunksize=32)]
            db.executemany("INSERT INTO tiles VALUES (?,?,?,?)", rows)
            db.commit()
            print(f"zoom {z}: {len(rows)} tile", flush=True)
    lo0, la0, lo1, la1 = a.bbox
    for k, v in [("name", "Ortofoto AGEA"), ("type", "overlay"), ("version", "1.3"), ("format", "webp"),
                 ("minzoom", str(a.zmin)), ("maxzoom", str(a.zmax)), ("bounds", f"{lo0},{la0},{lo1},{la1}"), ("attribution", ATTRIBUTION)]:
        db.execute("INSERT OR REPLACE INTO metadata VALUES (?,?)", (k, v))
    db.commit()
    db.execute("PRAGMA journal_mode=DELETE")
    db.close()
    print(f"fatto: {time.time() - t0:.0f} s, {os.path.getsize(a.out) / 1e9:.2f} GB", flush=True)
    if not verify(a.out, a.zmin, a.zmax):
        sys.exit(1)
    if a.pota:
        prune(a.out, a.pota)


if __name__ == "__main__":
    main()
