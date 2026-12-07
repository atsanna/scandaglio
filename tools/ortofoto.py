#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Antonio Sanna
"""AGEA orthophotos (2022-2024 flights, CC BY 4.0) into an MBTiles of WebP tiles.

Reads MindEarth's national copy on source.coop (chunked Zarr v3, in Web
Mercator, level 0 = zoom 18): takes the maximum-zoom level for the requested
bounding box, cuts 256 px tiles and skips empty ones (sea, outside coverage);
lower zooms are made by downscaling the tiles already made, without
downloading anything else. Runs well on a machine with many CPUs.

Usage, one region at a time into the same working archive (blocks already done are skipped):
     ortofoto.py WORK.mbtiles LON_MIN LAT_MIN LON_MAX LAT_MAX --delta REGION.mbtiles [--zmax 17] [--zmin 0] [--processi 24]
  then, where the server runs, merge the delta, verify it and prune the satellite layer:
     ortofoto.py orto-IT.mbtiles --unisci REGION.mbtiles --pota sat-IT.mbtiles
Packages: zarr>=3, obstore, numpy, pillow.
"""
import argparse, io, math, os, sqlite3, sys, time
from multiprocessing import Pool

import numpy as np
from PIL import Image

URL = "https://data.source.coop/mindearth/italy-aerial/italy-aerial.zarr"
ATTRIBUTION = "Ortofoto © AGEA – Agenzia per le Erogazioni in Agricoltura, voli 2022–2024, CC BY 4.0 (copia MindEarth, ritagliata)"
WORLD = 40075016.68557849
HALF = WORLD / 2
# Origin of the pyramid (Web Mercator coordinates of the top-left corner).
X0, Y0 = 732113.8597653955, 5959030.723179791
# Tiles per job: 32 columns x 16 rows (the columns are offset relative to the chunks).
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
    """Pyramid pixel where tile (0, 0) of zoom z starts (fractions included)."""
    t = WORLD / 2 ** z
    return (X0 + HALF) / t * 256, (HALF - Y0) / t * 256


def encode(rgba):
    a = rgba[3]
    img = Image.fromarray(np.moveaxis(rgba[:3] if a.min() == 255 else rgba, 0, -1))
    out = io.BytesIO()
    img.save(out, "WEBP", quality=QUALITY, method=4)
    return out.getvalue()


def cut(job):
    """A block of maximum-zoom tiles: reads the window and returns the non-empty tiles."""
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
    """One block, with retries if the network drops (source.coop sometimes times out)."""
    for attempt in range(6):
        try:
            return job, cut(job)
        except Exception as e:
            if attempt == 5:
                raise
            print(f"  block {job[2]},{job[3]}: {type(e).__name__}, retrying in {10 * (attempt + 1)} s", flush=True)
            time.sleep(10 * (attempt + 1))


def shrink(job):
    """A tile of zoom z-1 from its four children at zoom z."""
    (px, py), kids = job
    canvas = np.zeros((512, 512, 4), np.uint8)
    for (dx, dy), blob in kids:
        canvas[dy * 256:(dy + 1) * 256, dx * 256:(dx + 1) * 256] = np.asarray(Image.open(io.BytesIO(blob)).convert("RGBA"))
    small = np.asarray(Image.fromarray(canvas).resize((256, 256), Image.BILINEAR))
    return px, py, encode(np.moveaxis(small, -1, 0).copy())


def opaque(blob):
    """The WebP tile has no transparency (no alpha channel: it covers the whole square)."""
    if blob[12:16] == b"VP8X":
        return not blob[20] & 0x10
    return blob[12:16] in (b"VP8 ", b"VP8L") and not (blob[12:16] == b"VP8L" and blob[24] & 0x10)


def verify(path, zmin, zmax):
    """Checks that every zoom between zmin and zmax is present and that the pyramid is
    consistent: at zoom z there is one tile for each group of children at zoom z+1,
    not one more and not one less. Also counts the tiles with transparency (edges of
    the coverage, coast, gaps in the source). Returns False if something is off."""
    db = sqlite3.connect(f"file:{path}?mode=ro", uri=True)
    ok, below = True, None
    print("zoom check:", flush=True)
    for z in range(zmax, zmin - 1, -1):
        keys, partial = set(), 0
        for c, r, b in db.execute("SELECT tile_column, tile_row, tile_data FROM tiles WHERE zoom_level=?", (z,)):
            keys.add((c, (1 << z) - 1 - r))
            partial += not opaque(b)
        note = ""
        if not keys:
            ok, note = False, "  ← MISSING"
        elif below is not None:
            want = {(x // 2, y // 2) for x, y in below}
            missing, extra = len(want - keys), len(keys - want)
            if missing or extra:
                ok, note = False, f"  ← {missing} missing, {extra} extra compared with zoom {z + 1}"
        print(f"  zoom {z:2}: {len(keys):8} tiles, {partial:6} with transparency{note}", flush=True)
        below = keys
    print("check: " + ("zooms complete and consistent" if ok else "PROBLEMS, do not install the archive"), flush=True)
    return ok


def prune(ortho, sat):
    """Removes from the satellite layer (WorldCover) the tiles fully covered by an
    orthophoto tile of the same zoom: open sea, edges and uncovered areas remain."""
    o = sqlite3.connect(f"file:{ortho}?mode=ro", uri=True)
    db = sqlite3.connect(sat)
    zooms = [z for (z,) in db.execute("SELECT DISTINCT zoom_level FROM tiles")]
    gone = 0
    for z in zooms:
        full = [(c, r) for c, r, b in o.execute("SELECT tile_column, tile_row, tile_data FROM tiles WHERE zoom_level=?", (z,)) if opaque(b)]
        before = db.total_changes
        db.executemany("DELETE FROM tiles WHERE zoom_level=? AND tile_column=? AND tile_row=?", [(z, c, r) for c, r in full])
        gone += db.total_changes - before
        print(f"  zoom {z}: {db.total_changes - before} satellite tiles removed out of {len(full)} full orthophoto tiles", flush=True)
    db.commit()
    print("compacting the satellite archive…", flush=True)
    db.execute("VACUUM")
    db.close()
    print(f"satellite: {gone} tiles removed, {os.path.getsize(sat) / 1e9:.2f} GB", flush=True)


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
    """Archive metadata; the bounding box is the union with the existing one."""
    old = bounds_of(db)
    if old:
        bbox = [min(old[0], bbox[0]), min(old[1], bbox[1]), max(old[2], bbox[2]), max(old[3], bbox[3])]
    for k, v in [("name", "Ortofoto AGEA"), ("type", "overlay"), ("version", "1.3"), ("format", "webp"),
                 ("minzoom", str(zmin)), ("maxzoom", str(zmax)), ("bounds", ",".join(f"{x:g}" for x in bbox)), ("attribution", ATTRIBUTION)]:
        db.execute("INSERT OR REPLACE INTO metadata VALUES (?,?)", (k, v))
    db.commit()


def blocks_in(zmax, bbox, inside=False):
    """Blocks of the common grid (aligned to UNIT_W x UNIT_H tiles of the maximum
    zoom, the same for all regions) that touch the bounding box; with inside=True
    only those that fit entirely inside it."""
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
    """Redoes, from zoom zmax-1 down, only the parent tiles of the changed tiles."""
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
        print(f"zoom {z}: {len(rows)} tiles redone", flush=True)
        changed = parents


def merge(target, delta_path, zmin, zmax, sat):
    """Merges the tiles of a delta (one region) into the archive, verifies it and prunes the satellite layer."""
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
    print(f"merge: {n} tiles from the delta, archive {os.path.getsize(target) / 1e9:.2f} GB", flush=True)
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
    p.add_argument("--delta", metavar="DELTA.mbtiles", help="also write only the new or redone tiles here (to copy and merge elsewhere)")
    p.add_argument("--unisci", metavar="DELTA.mbtiles", help="merge a delta into the OUT archive, verify it and (with --pota) prune the satellite layer")
    p.add_argument("--pota", metavar="SAT.mbtiles", help="remove from this satellite archive the tiles covered by the orthophotos")
    a = p.parse_args()
    if a.unisci:
        return merge(a.out, a.unisci, a.zmin, a.zmax, a.pota)
    if len(a.bbox) != 4:
        p.error("the bounding box is required: LON_MIN LAT_MIN LON_MAX LAT_MAX")
    level = 18 - a.zmax
    db = open_db(a.out)
    # Blocks already done (working table, not read by the server). An archive
    # started before the common grid counts the whole blocks of its bounding box as done.
    db.execute("CREATE TABLE IF NOT EXISTS done (bx INTEGER, by INTEGER, PRIMARY KEY (bx, by))")
    if not db.execute("SELECT 1 FROM done LIMIT 1").fetchone() and bounds_of(db):
        db.executemany("INSERT OR IGNORE INTO done VALUES (?,?)", blocks_in(a.zmax, bounds_of(db), inside=True))
        db.commit()
    done = set(db.execute("SELECT bx, by FROM done"))
    todo = [b for b in blocks_in(a.zmax, a.bbox) if b not in done]
    jobs = [(a.zmax, level, bx * UNIT_W, by * UNIT_H, bx * UNIT_W + UNIT_W - 1, by * UNIT_H + UNIT_H - 1) for bx, by in todo]
    delta = None
    if a.delta:
        # A delta already started (resuming after an interruption) is kept: its
        # maximum-zoom tiles count among the changed ones, for the lower zooms.
        delta = open_db(a.delta)
    print(f"zoom {a.zmax}: {len(jobs)} blocks to do ({len(done)} already done)", flush=True)
    t0, n, size, changed = time.time(), 0, 0, set()
    if delta is not None:
        changed = {(c, (1 << a.zmax) - 1 - r) for c, r in delta.execute("SELECT tile_column, tile_row FROM tiles WHERE zoom_level=?", (a.zmax,))}
        if changed:
            print(f"resuming: {len(changed)} tiles already in the delta", flush=True)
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
                print(f"  {i}/{len(jobs)} blocks · {n} tiles · {size / 1e9:.2f} GB · {el:.0f} s (~{el / i * (len(jobs) - i):.0f} s left)", flush=True)
        db.commit()
        rebuild_parents(db, pool, changed, a.zmax, a.zmin, delta)
    write_meta(db, a.zmin, a.zmax, a.bbox)
    db.execute("PRAGMA journal_mode=DELETE")
    db.close()
    if delta is not None:
        write_meta(delta, a.zmin, a.zmax, a.bbox)
        delta.execute("PRAGMA journal_mode=DELETE")
        delta.close()
    print(f"done: {time.time() - t0:.0f} s, {os.path.getsize(a.out) / 1e9:.2f} GB", flush=True)
    if not verify(a.out, a.zmin, a.zmax):
        sys.exit(1)
    if a.pota:
        prune(a.delta or a.out, a.pota)


if __name__ == "__main__":
    main()
