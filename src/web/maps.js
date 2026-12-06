// Scheda Mappe: MapLibre con lo stile e le tile del nostro server, ricerca dei
// luoghi in /mappe/cerca, elenco dei risultati a sinistra come nei motori noti.
const box = document.getElementById("map"), T = JSON.parse(box.dataset.t);
const panel = document.getElementById("mp"), form = document.getElementById("mf"), input = document.getElementById("q");
const abs = u => location.origin + u;
let map = null, markers = [];
const esc = s => String(s).replace(/[&<>"]/g, c => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
// Tipo da mostrare: per i punti di interesse («S.fuel») la loro categoria tradotta.
const kind = k => {
  k = k || "";
  const g = k.startsWith("S.") && typeof POI_OF !== "undefined" ? (POI_OF.get(k.slice(2)) || [])[2] : null;
  return (g && T.poi[g]) || T.kinds[k[0]] || "";
};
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
  div.innerHTML = `<button type="button" class="bsat" title="${esc(T.b3d)}" aria-pressed="false">${esc(T.b3d)}</button>`;
  const b = div.firstChild;
  b.onclick = () => {
    const on = b.getAttribute("aria-pressed") !== "true";
    b.setAttribute("aria-pressed", on);
    map.setLayoutProperty("buildings-3d", "visibility", on ? "visible" : "none");
    map.setLayoutProperty("buildings", "visibility", on ? "none" : "visible");
    // Terreno in rilievo (se scaricato): gli edifici si appoggiano sopra.
    if (map.getSource("dem")) {
      map.setTerrain(on ? { source: "dem", exaggeration: 1.3 } : null);
      map.setLayoutProperty("hillshade", "visibility", on ? "visible" : "none");
    }
    // Senza terreno ha senso solo vicino agli edifici; col terreno lo zoom resta dov'è.
    const zoom = on && !map.getSource("dem") ? Math.max(map.getZoom(), 16) : map.getZoom();
    map.easeTo({ pitch: on ? T.tilt : 0, zoom, bearing: on ? map.getBearing() : 0 });
  };
  return { onAdd: () => div, onRemove: () => div.remove() };
}

// Pulsante Punti di interesse: icone di negozi, ristoranti, chiese… (dallo zoom 15).
function pointsOfInterest() {
  const div = document.createElement("div");
  div.className = "maplibregl-ctrl maplibregl-ctrl-group";
  div.innerHTML = `<button type="button" class="bsat" title="${esc(T.poit)}" aria-pressed="false">${esc(T.poib)}</button>`;
  const b = div.firstChild;
  b.onclick = () => {
    const on = b.getAttribute("aria-pressed") !== "true";
    b.setAttribute("aria-pressed", on);
    map.setLayoutProperty("pois", "visibility", on ? "visible" : "none");
    if (on && map.getZoom() < 15) map.easeTo({ zoom: 16 });
  };
  return { onAdd: () => div, onRemove: () => div.remove() };
}

// Pulsante Civici: numeri civici sugli edifici (dallo zoom 16).
function houseNumbers() {
  const div = document.createElement("div");
  div.className = "maplibregl-ctrl maplibregl-ctrl-group";
  div.innerHTML = `<button type="button" class="bsat" title="${esc(T.numt)}" aria-pressed="false">${esc(T.num)}</button>`;
  const b = div.firstChild;
  b.onclick = () => {
    const on = b.getAttribute("aria-pressed") !== "true";
    b.setAttribute("aria-pressed", on);
    map.setLayoutProperty("housenumbers", "visibility", on ? "visible" : "none");
    if (on && map.getZoom() < 16) map.easeTo({ zoom: 17 });
  };
  return { onAdd: () => div, onRemove: () => div.remove() };
}

// Icone dei punti di interesse, disegnate al volo per categoria (kind di OSM).
const POI = [
  [["restaurant", "fast_food", "food_court"], "🍴", "#d9822b", "food"], [["cafe", "ice_cream"], "☕", "#a0612e", "cafe"], [["bar", "pub", "biergarten", "nightclub"], "🍺", "#b8860b", "bar"],
  [["hotel", "hostel", "guest_house", "motel", "camp_site", "alpine_hut"], "🛏", "#3f6fb5", "hotel"], [["museum", "gallery", "arts_centre"], "🏛", "#7b5ea7", "museum"],
  [["theatre", "cinema"], "🎭", "#7b5ea7", "theatre"], [["attraction", "viewpoint", "artwork", "monument", "memorial", "castle", "ruins", "archaeological_site"], "📷", "#7b5ea7", "sight"],
  [["place_of_worship", "church", "cathedral", "chapel"], "⛪", "#6b6b6b", "worship"], [["school", "kindergarten", "university", "college"], "🎓", "#8a6d3b", "school"],
  [["library"], "📚", "#8a6d3b", "library"], [["hospital", "clinic", "doctors"], "🏥", "#c0392b", "hospital"], [["pharmacy"], "💊", "#27ae60", "pharmacy"], [["dentist", "veterinary"], "⚕", "#c0392b", "health"],
  [["supermarket", "convenience", "marketplace"], "🛒", "#2e86c1", "grocery"], [["clothes", "shoes", "shop", "department_store", "mall", "books", "bakery", "butcher", "florist", "hairdresser", "jewelry", "electronics", "hardware", "gift"], "🛍", "#2e86c1", "shop"],
  [["park", "garden", "playground", "nature_reserve", "forest"], "🌳", "#3c8d40", "park"], [["beach", "marina", "swimming_pool"], "🏖", "#1f8fb3", "beach"],
  [["station", "train_station", "halt", "subway_station", "tram_stop"], "🚉", "#34495e", "station"], [["bus_stop", "bus_station"], "🚌", "#34495e", "bus"], [["aerodrome", "airport", "ferry_terminal"], "✈", "#34495e", "transport"],
  [["parking", "parking_garage"], "🅿", "#2c6ec2", "parking"], [["fuel", "charging_station"], "⛽", "#555", "fuel"], [["bank", "atm", "bureau_de_change"], "🏦", "#555", "bank"],
  [["post_office"], "✉", "#c0392b", "post"], [["police", "fire_station"], "🚓", "#1a4f8b", "police"], [["townhall", "courthouse", "embassy", "community_centre"], "🏛", "#555", "townhall"],
  [["sports_centre", "stadium", "pitch", "fitness_centre", "golf_course"], "⚽", "#3c8d40", "sport"], [["peak", "volcano", "saddle"], "⛰", "#7a5c3a", "peak"],
];
const POI_OF = new Map(POI.flatMap(([kinds, e, c, g]) => kinds.map(k => [k, [e, c, g]])));
function poiIcon(id) {
  const known = POI_OF.get(id.slice(4));
  const s = 2, c = document.createElement("canvas");
  // Categoria sconosciuta (ma col nome): un pallino, ancorato in basso come gli spilli.
  if (!known) {
    const d = 8 * s;
    c.width = d; c.height = d;
    const g = c.getContext("2d");
    g.beginPath(); g.arc(d / 2, d / 2, d / 2 - s, 0, Math.PI * 2);
    g.fillStyle = "#9b8f80"; g.fill(); g.lineWidth = s; g.strokeStyle = "#fff"; g.stroke();
    return { width: d, height: d, data: g.getImageData(0, 0, d, d).data };
  }
  // Spillo: cerchio bianco bordato del colore della categoria, icona dentro, asta
  // sottile fino al punto; nel 3D resta dritto sopra gli edifici.
  const [emoji, color] = known, w = 24 * s, h = 34 * s, r = 11 * s;
  c.width = w; c.height = h;
  const g = c.getContext("2d");
  g.strokeStyle = color; g.lineWidth = 2 * s;
  g.beginPath(); g.moveTo(w / 2, 2 * r); g.lineTo(w / 2, h - 2 * s); g.stroke();
  g.beginPath(); g.arc(w / 2, h - 2 * s, 1.6 * s, 0, Math.PI * 2); g.fillStyle = color; g.fill();
  g.beginPath(); g.arc(w / 2, r + s, r, 0, Math.PI * 2);
  g.fillStyle = "#fff"; g.fill(); g.stroke();
  g.font = `${12 * s}px sans-serif`; g.textAlign = "center"; g.textBaseline = "middle";
  g.fillStyle = color; g.fillText(emoji, w / 2, r + 2 * s);
  return { width: w, height: h, data: g.getImageData(0, 0, w, h).data };
}

// Riquadro di un punto di interesse: nome, tipo, ricerca sul web.
function poiPopup(e) {
  const f = e.features[0], p = f.properties;
  const name = p["name:" + T.lang] || p.name;
  if (!name) return;
  const group = (POI_OF.get(p.kind) || [])[2];
  const kind = (group && T.poi[group]) || String(p.kind || "").replace(/_/g, " ");
  const [lon, lat] = f.geometry.coordinates;
  const pop = new maplibregl.Popup({ offset: 14 }).setLngLat([lon, lat])
    .setHTML(`<b>${esc(name)}</b><br><span class="mk">${esc(kind)}</span><br><a href="/search?q=${encodeURIComponent(name)}">${esc(T.web)}</a>`)
    .addTo(map);
  // La ricerca sul web porta anche il comune («Pantheon Roma»), se si trova.
  fetch(`/mappe/vicino?lat=${lat}&lon=${lon}`).then(r => r.ok ? r.json() : {}).then(v => {
    const a = pop.getElement() && pop.getElement().querySelector("a");
    if (a && v.town && !name.toLowerCase().includes(v.town.toLowerCase())) a.href = "/search?q=" + encodeURIComponent(name + " " + v.town);
  }).catch(() => {});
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
    // Con un archivio che parte da uno zoom alto (conversione non finita) ci si avvicina.
    const min = (map.getSource("sat") || {}).minzoom || 0;
    if (on && map.getZoom() < min) map.easeTo({ zoom: min });
  };
  return { onAdd: () => div, onRemove: () => div.remove() };
}

async function start() {
  if (!window.maplibregl) return;
  const style = await (await fetch("/mappe/stile.json")).json();
  style.glyphs = abs(style.glyphs);
  style.sources.osm.tiles = style.sources.osm.tiles.map(abs);
  for (const k of ["sat", "dem", "dem-hs"]) if (style.sources[k]) style.sources[k].tiles = style.sources[k].tiles.map(abs);
  // Confini: il riquadro dei pacchetti scaricati, con un po' di margine.
  const b = (style.metadata || {})["scandaglio:bounds"];
  const pad = b ? Math.max(b[2] - b[0], b[3] - b[1]) * 0.15 : 0;
  const opts = { container: box, style, hash: "m", attributionControl: { compact: true }, maxPitch: T.maxpitch };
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
  // Interruttori dei livelli in una fila in alto a destra: punti di interesse,
  // civici, edifici 3D (e satellite, se ci sono le immagini).
  const bar = document.createElement("div");
  bar.className = "maplibregl-ctrl maplibregl-ctrl-group layerbar";
  const layers = [pointsOfInterest(), houseNumbers(), threeD()];
  if (style.sources.sat) layers.push(satellite());
  for (const c of layers) bar.appendChild(c.onAdd().firstChild);
  map.addControl({ onAdd: () => bar, onRemove: () => bar.remove() }, "top-right");
  map.on("styleimagemissing", e => { if (e.id.startsWith("poi-") && !map.hasImage(e.id)) map.addImage(e.id, poiIcon(e.id), { pixelRatio: 2 }); });
  map.on("click", "pois", poiPopup);
  // Al passaggio del mouse, il nome del punto in un fumetto leggero.
  const tip = new maplibregl.Popup({ closeButton: false, closeOnClick: false, offset: [0, -30], className: "poitip" });
  map.on("mousemove", "pois", e => {
    const p = e.features[0].properties, name = p["name:" + T.lang] || p.name;
    map.getCanvas().style.cursor = "pointer";
    if (!name) { tip.remove(); return; }
    tip.setLngLat(e.features[0].geometry.coordinates).setText(name).addTo(map);
  });
  map.on("mouseleave", "pois", () => { map.getCanvas().style.cursor = ""; tip.remove(); });
  form.addEventListener("submit", e => { e.preventDefault(); find(input.value); });
  if (input.value.trim()) map.once("load", () => find(input.value));
}
start();
