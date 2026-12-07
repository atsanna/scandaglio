#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Antonio Sanna
"""Ortofoto AGEA (voli 2022-2024, CC BY 4.0) in un MBTiles di tile WebP.

Legge la copia nazionale di MindEarth su source.coop (Zarr v3 a blocchi, in
Web Mercator, livello 0 = zoom 18): prende il livello dello zoom massimo per il
riquadro chiesto, taglia le tile da 256 px e salta quelle vuote (mare, fuori
copertura); gli zoom più bassi si fanno rimpicciolendo le tile già fatte, senza
scaricare altro. Gira bene su una macchina con molti processori.

Uso, una regione alla volta nello stesso archivio di lavoro (i blocchi già fatti si saltano):
     ortofoto.py LAVORO.mbtiles LON_MIN LAT_MIN LON_MAX LAT_MAX --delta REGIONE.mbtiles [--zmax 17] [--zmin 0] [--processi 24]
  poi, dove gira il server, si unisce il delta, si verifica e si pota il satellite:
     ortofoto.py orto-IT.mbtiles --unisci REGIONE.mbtiles --pota sat-IT.mbtiles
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


def cut_job(job):
    """Un blocco, con nuovi tentativi se la rete si interrompe (source.coop a volte va in timeout)."""
    for attempt in range(6):
        try:
            return job, cut(job)
        except Exception as e:
            if attempt == 5:
                raise
            print(f"  blocco {job[2]},{job[3]}: {type(e).__name__}, riprovo fra {10 * (attempt + 1)} s", flush=True)
            time.sleep(10 * (attempt + 1))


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


def open_db(path):
    db = sqlite3.connect(path)
    db.execute("PRAGMA journal_mode=WAL")
    db.execute("CREATE TABLE IF NOT EXISTS metadata (name TEXT PRIMARY KEY, value TEXT)")
    db.execute("CREATE TABLE IF NOT EXISTS tiles (zoom_level INTEGER, tile_column INTEGER, tile_row INTEGER, tile_data BLOB, PRIMARY KEY (zoom_level, tile_column, tile_row))")
    return db


def bounds_of(db):
    v = dict(db.execute("SELECT name, value FROM metadata")).get("bounds")
    return [float(x) for x in v.split(",")] if v else None


def write_meta(db, zmin, zmax, bbox):
    """Metadati dell'archivio; il riquadro è l'unione con quello che c'era già."""
    old = bounds_of(db)
    if old:
        bbox = [min(old[0], bbox[0]), min(old[1], bbox[1]), max(old[2], bbox[2]), max(old[3], bbox[3])]
    for k, v in [("name", "Ortofoto AGEA"), ("type", "overlay"), ("version", "1.3"), ("format", "webp"),
                 ("minzoom", str(zmin)), ("maxzoom", str(zmax)), ("bounds", ",".join(f"{x:g}" for x in bbox)), ("attribution", ATTRIBUTION)]:
        db.execute("INSERT OR REPLACE INTO metadata VALUES (?,?)", (k, v))
    db.commit()


def blocks_in(zmax, bbox, inside=False):
    """Blocchi della griglia comune (allineata a UNIT_W x UNIT_H tile dello zoom
    massimo, uguale per tutte le regioni) che toccano il riquadro; con inside=True
    solo quelli che ci stanno per intero."""
    x0, y0, x1, y1 = tile_range(zmax, *bbox)
    out = []
    for by in range(y0 // UNIT_H, y1 // UNIT_H + 1):
        for bx in range(x0 // UNIT_W, x1 // UNIT_W + 1):
            bx0, by0 = bx * UNIT_W, by * UNIT_H
            bx1, by1 = bx0 + UNIT_W - 1, by0 + UNIT_H - 1
            if inside and (bx0 < x0 or by0 < y0 or bx1 > x1 or by1 > y1):
                continue
            out.append((bx, by))
    return out


def rebuild_parents(db, pool, changed, zmax, zmin, delta):
    """Rifà, dallo zoom zmax-1 in giù, solo le tile madri delle tile cambiate."""
    for z in range(zmax - 1, zmin - 1, -1):
        parents = {(x // 2, y // 2) for x, y in changed}
        jobs = []
        for px, py in parents:
            kids = []
            for dx in (0, 1):
                for dy in (0, 1):
                    cx, cy = px * 2 + dx, py * 2 + dy
                    r = db.execute("SELECT tile_data FROM tiles WHERE zoom_level=? AND tile_column=? AND tile_row=?",
                                   (z + 1, cx, (1 << (z + 1)) - 1 - cy)).fetchone()
                    if r:
                        kids.append(((dx, dy), r[0]))
            if kids:
                jobs.append(((px, py), kids))
        rows = [(z, x, (1 << z) - 1 - y, b) for x, y, b in pool.imap_unordered(shrink, jobs, chunksize=32)]
        db.executemany("INSERT OR REPLACE INTO tiles VALUES (?,?,?,?)", rows)
        db.commit()
        if delta is not None:
            delta.executemany("INSERT OR REPLACE INTO tiles VALUES (?,?,?,?)", rows)
            delta.commit()
        print(f"zoom {z}: {len(rows)} tile rifatte", flush=True)
        changed = parents


def merge(target, delta_path, zmin, zmax, sat):
    """Unisce all'archivio le tile di un delta (una regione), lo verifica e pota il satellite."""
    d = sqlite3.connect(f"file:{delta_path}?mode=ro", uri=True)
    db = open_db(target)
    n = 0
    for row in d.execute("SELECT zoom_level, tile_column, tile_row, tile_data FROM tiles"):
        db.execute("INSERT OR REPLACE INTO tiles VALUES (?,?,?,?)", row)
        n += 1
        if n % 50000 == 0:
            db.commit()
    db.commit()
    write_meta(db, zmin, zmax, bounds_of(d))
    db.execute("PRAGMA journal_mode=DELETE")
    db.close()
    print(f"unione: {n} tile dal delta, archivio {os.path.getsize(target) / 1e9:.2f} GB", flush=True)
    if not verify(target, zmin, zmax):
        sys.exit(1)
    if sat:
        prune(delta_path, sat)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("out")
    p.add_argument("bbox", nargs="*", type=float)
    p.add_argument("--zmax", type=int, default=17)
    p.add_argument("--zmin", type=int, default=0)
    p.add_argument("--processi", type=int, default=24)
    p.add_argument("--delta", metavar="DELTA.mbtiles", help="scrive qui anche le sole tile nuove o rifatte (da copiare e unire altrove)")
    p.add_argument("--unisci", metavar="DELTA.mbtiles", help="unisce un delta all'archivio OUT, lo verifica e (con --pota) pota il satellite")
    p.add_argument("--pota", metavar="SAT.mbtiles", help="toglie da questo archivio satellitare le tile coperte dalle ortofoto")
    a = p.parse_args()
    if a.unisci:
        return merge(a.out, a.unisci, a.zmin, a.zmax, a.pota)
    if len(a.bbox) != 4:
        p.error("serve il riquadro: LON_MIN LAT_MIN LON_MAX LAT_MAX")
    level = 18 - a.zmax
    db = open_db(a.out)
    # Blocchi già fatti (tabella di lavoro, non letta dal server). Un archivio
    # cominciato prima della griglia comune conta come fatti i blocchi interi del suo riquadro.
    db.execute("CREATE TABLE IF NOT EXISTS done (bx INTEGER, by INTEGER, PRIMARY KEY (bx, by))")
    if not db.execute("SELECT 1 FROM done LIMIT 1").fetchone() and bounds_of(db):
        db.executemany("INSERT OR IGNORE INTO done VALUES (?,?)", blocks_in(a.zmax, bounds_of(db), inside=True))
        db.commit()
    done = set(db.execute("SELECT bx, by FROM done"))
    todo = [b for b in blocks_in(a.zmax, a.bbox) if b not in done]
    jobs = [(a.zmax, level, bx * UNIT_W, by * UNIT_H, bx * UNIT_W + UNIT_W - 1, by * UNIT_H + UNIT_H - 1) for bx, by in todo]
    delta = None
    if a.delta:
        # Un delta già cominciato (ripresa dopo un'interruzione) si tiene: le sue
        # tile dello zoom massimo contano fra quelle cambiate, per gli zoom bassi.
        delta = open_db(a.delta)
    print(f"zoom {a.zmax}: {len(jobs)} blocchi da fare ({len(done)} già fatti)", flush=True)
    t0, n, size, changed = time.time(), 0, 0, set()
    if delta is not None:
        changed = {(c, (1 << a.zmax) - 1 - r) for c, r in delta.execute("SELECT tile_column, tile_row FROM tiles WHERE zoom_level=?", (a.zmax,))}
        if changed:
            print(f"ripresa: {len(changed)} tile già nel delta", flush=True)
    with Pool(a.processi) as pool:
        for i, (job, tiles) in enumerate(pool.imap_unordered(cut_job, jobs), 1):
            rows = [(a.zmax, x, (1 << a.zmax) - 1 - y, b) for x, y, b in tiles]
            db.executemany("INSERT OR REPLACE INTO tiles VALUES (?,?,?,?)", rows)
            db.execute("INSERT OR IGNORE INTO done VALUES (?,?)", (job[2] // UNIT_W, job[3] // UNIT_H))
            if delta is not None:
                delta.executemany("INSERT OR REPLACE INTO tiles VALUES (?,?,?,?)", rows)
            changed.update((x, y) for x, y, _ in tiles)
            n += len(tiles); size += sum(len(b) for _, _, b in tiles)
            if i % 20 == 0 or i == len(jobs):
                db.commit()
                if delta is not None:
                    delta.commit()
                el = time.time() - t0
                print(f"  {i}/{len(jobs)} blocchi · {n} tile · {size / 1e9:.2f} GB · {el:.0f} s (restano ~{el / i * (len(jobs) - i):.0f} s)", flush=True)
        db.commit()
        rebuild_parents(db, pool, changed, a.zmax, a.zmin, delta)
    write_meta(db, a.zmin, a.zmax, a.bbox)
    db.execute("PRAGMA journal_mode=DELETE")
    db.close()
    if delta is not None:
        write_meta(delta, a.zmin, a.zmax, a.bbox)
        delta.execute("PRAGMA journal_mode=DELETE")
        delta.close()
    print(f"fatto: {time.time() - t0:.0f} s, {os.path.getsize(a.out) / 1e9:.2f} GB", flush=True)
    if not verify(a.out, a.zmin, a.zmax):
        sys.exit(1)
    if a.pota:
        prune(a.delta or a.out, a.pota)


if __name__ == "__main__":
    main()
