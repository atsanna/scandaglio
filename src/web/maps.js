// Scheda Mappe: MapLibre con lo stile e le tile del nostro server, ricerca dei
// luoghi in /mappe/cerca, elenco dei risultati a sinistra come nei motori noti.
const box = document.getElementById("map"), T = JSON.parse(box.dataset.t);
const panel = document.getElementById("mp"), form = document.getElementById("mf"), input = document.getElementById("q");
const abs = u => location.origin + u;
let map = null, markers = [];
const esc = s => String(s).replace(/[&<>"]/g, c => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
const kind = k => T.kinds[(k || "")[0]] || "";
const num = n => n.toLocaleString(T.lang);

const narrow = () => matchMedia("(max-width: 600px)").matches;
const reopen = () => { if (markers.length) panel.hidden = false; };
input.addEventListener("focus", reopen);
input.addEventListener("click", reopen);

function clear() { markers.forEach(m => m.remove()); markers = []; }

function popup(p) {
  const pop = p.population > 0 ? `<br>${esc(T.pop)}: ${num(p.population)}` : "";
  return `<b>${esc(p.name)}</b><br><span class="mk">${esc(kind(p.kind))} · ${esc(p.country)}</span>${pop}<br><a href="/search?q=${encodeURIComponent(p.name)}">${esc(T.web)}</a>`;
}

function zoomFor(p) {
  const k = p.kind || "";
  if (k.startsWith("X")) return 18;
  if (k.startsWith("A")) return k === "A.PCLI" ? 5 : 8;
  if (k.startsWith("P")) return p.population > 1e6 ? 10 : p.population > 1e5 ? 12 : 13;
  if (k.startsWith("H") || k.startsWith("T")) return 12;
  return 15;
}

function show(list) {
  clear();
  if (!list.length) { panel.innerHTML = `<p class="none">${esc(T.none)}</p>`; panel.hidden = false; return; }
  panel.innerHTML = list.map((p, i) => `<button type="button" data-i="${i}"><b>${esc(p.name)}</b><span>${esc(kind(p.kind))} · ${esc(p.country)}${p.population > 0 ? " · " + num(p.population) : ""}</span></button>`).join("");
  panel.hidden = false;
  list.forEach((p, i) => {
    const m = new maplibregl.Marker({ color: i ? "#7a8aa0" : "#d33" }).setLngLat([p.lon, p.lat])
      .setPopup(new maplibregl.Popup({ offset: 24 }).setHTML(popup(p))).addTo(map);
    markers.push(m);
  });
  panel.querySelectorAll("button").forEach(b => b.onclick = () => { go(list[b.dataset.i], +b.dataset.i); if (narrow()) panel.hidden = true; });
  go(list[0], 0);
}

function go(p, i) {
  map.flyTo({ center: [p.lon, p.lat], zoom: zoomFor(p), essential: true });
  markers.forEach((m, j) => { if (j !== i && m.getPopup().isOpen()) m.togglePopup(); });
  if (!markers[i].getPopup().isOpen()) markers[i].togglePopup();
}

async function find(q) {
  q = q.trim();
  const url = new URL(location.href);
  url.searchParams.set("q", q);
  history.replaceState(null, "", url.pathname + url.search + location.hash);
  if (!q) { clear(); panel.hidden = true; return; }
  const r = await fetch("/mappe/cerca?q=" + encodeURIComponent(q));
  show(r.ok ? await r.json() : []);
}

// Pulsante 3D: edifici in rilievo e mappa inclinata, o di nuovo piatta.
function threeD() {
  const div = document.createElement("div");
  div.className = "maplibregl-ctrl maplibregl-ctrl-group";
  div.innerHTML = `<button type="button" class="b3d" title="${esc(T.b3d)}" aria-pressed="false">3D</button>`;
  const b = div.firstChild;
  b.onclick = () => {
    const on = b.getAttribute("aria-pressed") !== "true";
    b.setAttribute("aria-pressed", on);
    map.setLayoutProperty("buildings-3d", "visibility", on ? "visible" : "none");
    map.setLayoutProperty("buildings", "visibility", on ? "none" : "visible");
    map.easeTo({ pitch: on ? 60 : 0, zoom: on ? Math.max(map.getZoom(), 16) : map.getZoom(), bearing: on ? map.getBearing() : 0 });
  };
  return { onAdd: () => div, onRemove: () => div.remove() };
}

// Pulsante Satellite: immagini WorldCover sotto strade ed etichette.
function satellite() {
  const div = document.createElement("div");
  div.className = "maplibregl-ctrl maplibregl-ctrl-group";
  div.innerHTML = `<button type="button" class="bsat" title="${esc(T.sat)}" aria-pressed="false">${esc(T.sat)}</button>`;
  const b = div.firstChild;
  b.onclick = () => {
    const on = b.getAttribute("aria-pressed") !== "true";
    b.setAttribute("aria-pressed", on);
    map.setLayoutProperty("satellite", "visibility", on ? "visible" : "none");
  };
  return { onAdd: () => div, onRemove: () => div.remove() };
}

async function start() {
  if (!window.maplibregl) return;
  const style = await (await fetch("/mappe/stile.json")).json();
  style.glyphs = abs(style.glyphs);
  style.sources.osm.tiles = style.sources.osm.tiles.map(abs);
  // Confini: il riquadro dei pacchetti scaricati, con un po' di margine.
  const b = (style.metadata || {})["scandaglio:bounds"];
  const pad = b ? Math.max(b[2] - b[0], b[3] - b[1]) * 0.15 : 0;
  const opts = { container: box, style, hash: "m", attributionControl: { compact: true } };
  if (b) {
    opts.maxBounds = [[b[0] - pad, b[1] - pad], [b[2] + pad, b[3] + pad]];
    if (!location.hash.includes("m=")) opts.bounds = [[b[0], b[1]], [b[2], b[3]]];
  } else { opts.center = [12.5, 42.2]; opts.zoom = 5; }
  try {
    map = new maplibregl.Map(opts);
  } catch (e) {
    box.innerHTML = `<p class="mapmissing">${esc(T.webgl)}</p>`;
    return;
  }
  map.addControl(new maplibregl.NavigationControl(), "bottom-right");
  map.addControl(new maplibregl.GeolocateControl({ positionOptions: { enableHighAccuracy: false } }), "bottom-right");
  map.addControl(new maplibregl.ScaleControl(), "bottom-left");
  map.addControl(threeD(), "bottom-right");
  if (style.sources.sat) {
    style.sources.sat.tiles = style.sources.sat.tiles.map(abs);
    map.addControl(satellite(), "bottom-right");
  }
  form.addEventListener("submit", e => { e.preventDefault(); find(input.value); });
  if (input.value.trim()) map.once("load", () => find(input.value));
}
start();
