// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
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
const reopen = () => { if (markers.length && input.value.trim()) panel.hidden = false; };
input.addEventListener("focus", reopen);
input.addEventListener("click", reopen);
// Svuotata la casella (a mano o con la crocetta), si tolgono anche risultati e segnaposti.
input.addEventListener("input", () => { if (!input.value.trim()) find(""); });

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

// Numero dell'ultima ricerca: una risposta arrivata dopo che la casella è
// cambiata (o è stata svuotata) non ridisegna risultati ormai vecchi.
let asked = 0;
async function find(q) {
  q = q.trim();
  const n = ++asked;
  const url = new URL(location.href);
  if (q) url.searchParams.set("q", q); else url.searchParams.delete("q");
  history.replaceState(null, "", url.pathname + url.search + location.hash);
  if (!q) { clear(); panel.hidden = true; panel.innerHTML = ""; return; }
  const r = await fetch("/mappe/cerca?q=" + encodeURIComponent(q));
  const list = r.ok ? await r.json() : [];
  if (n === asked) show(list);
}

// Inclinazione condivisa da Rilievo ed Edifici 3D: la mappa si inclina quando se
// ne accende uno e torna piatta quando sono spenti entrambi.
let relief = false, buildings3d = false, tilted = false, satOn = false;
function tilt(extra = {}) {
  const on = relief || buildings3d;
  // Si guarda lo stato voluto, non l'inclinazione del momento: passando da un
  // livello all'altro l'animazione di prima può essere ancora a metà.
  if (on === tilted) { map.easeTo({ pitch: on ? Math.max(map.getPitch(), T.tilt) : 0, ...extra }); return; }
  tilted = on;
  map.easeTo({ pitch: on ? T.tilt : 0, bearing: on ? map.getBearing() : 0, ...extra });
}

// Rilievo: il terreno in 3D (montagne e valli dai dati di quota), ombreggiato.
function reliefToggle() {
  const div = document.createElement("div");
  div.innerHTML = `<button type="button" aria-pressed="false">${esc(T.relief)}</button>`;
  const b = div.firstChild;
  b.onclick = () => {
    relief = b.getAttribute("aria-pressed") !== "true";
    b.setAttribute("aria-pressed", relief);
    map.setTerrain(relief ? { source: "dem", exaggeration: 1.3 } : null);
    map.setLayoutProperty("hillshade", "visibility", relief ? "visible" : "none");
    tilt();
  };
  return { onAdd: () => div, onRemove: () => div.remove() };
}

// Etichette: strade, confini e nomi disegnati sopra il satellite. Spente, col
// satellite resta la sola immagine (senza, la mappa senza strade né nomi).
// Punti di interesse, civici ed edifici 3D hanno i loro interruttori.
function labelsToggle() {
  const div = document.createElement("div");
  div.innerHTML = `<button type="button" aria-pressed="true">${esc(T.labels)}</button>`;
  const b = div.firstChild, own = new Set(["ortho", "sat-sea", "buildings-shadow", "pois", "housenumbers", "buildings-3d", "hillshade"]);
  b.onclick = () => {
    const on = b.getAttribute("aria-pressed") !== "true";
    b.setAttribute("aria-pressed", on);
    // Le etichette sono tutto ciò che sta sopra le immagini (satellite, ortofoto e mare scuro).
    const layers = map.getStyle().layers, from = Math.max(...["satellite", "ortho", "sat-sea"].map(id => layers.findIndex(l => l.id === id))) + 1;
    for (const l of layers.slice(from)) if (!own.has(l.id)) map.setLayoutProperty(l.id, "visibility", on ? "visible" : "none");
  };
  return { onAdd: () => div, onRemove: () => div.remove() };
}

// Selettore dei livelli in basso a sinistra, come nelle mappe più note: un
// riquadro grande con l'anteprima del satellite (o della mappa, se il satellite è
// acceso) e un pannello di livelli con icona. Ogni voce comanda l'interruttore
// vero, che resta fuori dalla pagina.
const ICONS = {
  relief: '<svg viewBox="0 0 32 32"><path d="M2 26 11 10l6 9 4-5 9 12z" fill="#8a9a6b"/><path d="M11 10l3 5-3 2-2-3z" fill="#fff"/></svg>',
  poi: '<svg viewBox="0 0 32 32"><path d="M16 3c-5 0-9 4-9 9 0 7 9 17 9 17s9-10 9-17c0-5-4-9-9-9z" fill="#d9822b"/><circle cx="16" cy="12" r="3.5" fill="#fff"/></svg>',
  num: '<svg viewBox="0 0 32 32"><rect x="4" y="7" width="24" height="18" rx="3" fill="#e9e4dc" stroke="#8c8277"/><text x="16" y="21" font-size="11" font-weight="700" text-anchor="middle" fill="#1f1a15" font-family="sans-serif">12</text></svg>',
  labels: '<svg viewBox="0 0 32 32"><path d="M4 6h13l11 11-11 11L4 15z" fill="#4a7fd4"/><circle cx="10" cy="12" r="2.4" fill="#fff"/></svg>',
  b3d: '<svg viewBox="0 0 32 32"><path d="M16 4 28 10v13l-12 6-12-6V10z" fill="#ddd6cc" stroke="#7a6f62"/><path d="M16 16 28 10M16 16 4 10M16 16v13" stroke="#7a6f62" fill="none"/></svg>',
};
function layerPicker(style) {
  const box = document.createElement("div");
  box.className = "maplibregl-ctrl layerpick";
  const items = [["poi", T.poib, pointsOfInterest()], ["num", T.num, houseNumbers()], ["b3d", T.b3d, threeD()]];
  if (style.sources.dem) items.unshift(["relief", T.relief, reliefToggle()]);
  const imagery = style.sources.sat || style.sources.orto;
  if (imagery) items.push(["labels", T.labels, labelsToggle()]);
  let html = "";
  if (imagery) html += `<button type="button" class="lp-sat" aria-pressed="false"><span>${esc(T.sat)}</span></button>`;
  html += `<div class="lp-items">${items.map(([k, label]) => `<button type="button" data-k="${k}" aria-pressed="false"><i>${ICONS[k]}</i><span>${esc(label)}</span></button>`).join("")}</div>`;
  box.innerHTML = html;
  box.querySelector('[data-k="labels"]')?.setAttribute("aria-pressed", "true");
  // Un clic arrivato mentre la mappa carica ancora lo stile aspetta che sia pronta:
  // cambiare i livelli prima darebbe errore e lascerebbe il pulsante «acceso» a vuoto.
  const ready = f => map.isStyleLoaded() ? f() : map.once("idle", f);
  for (const [k, , ctl] of items) {
    const real = ctl.onAdd().firstChild, item = box.querySelector(`[data-k="${k}"]`);
    item.onclick = () => ready(() => { real.click(); item.setAttribute("aria-pressed", real.getAttribute("aria-pressed")); });
  }
  const sat = box.querySelector(".lp-sat");
  if (sat) {
    const real = satellite().onAdd().firstChild;
    // Anteprima: la tile al centro della mappa, l'ortofoto sopra e il satellite sotto
    // (dove l'ortofoto manca, o dove il satellite è stato tolto perché coperto),
    // ognuna allo zoom più vicino fra quelli che ha.
    const tileUrl = kind => {
      const src = map.getSource(kind);
      if (!src) return null;
      const z = Math.max(src.minzoom || 0, Math.min(src.maxzoom || 14, Math.round(map.getZoom())));
      const c = map.getCenter(), n = 2 ** z, x = Math.floor((c.lng + 180) / 360 * n);
      const r = c.lat * Math.PI / 180, y = Math.floor((1 - Math.log(Math.tan(r) + 1 / Math.cos(r)) / Math.PI) / 2 * n);
      // Stesso indirizzo dello stile, con la versione dell'archivio.
      return `url(${src.tiles[0].replace("{z}", z).replace("{x}", x).replace("{y}", y)})`;
    };
    const thumb = () => {
      const on = real.getAttribute("aria-pressed") === "true";
      sat.style.backgroundImage = on ? "" : ["orto", "sat"].map(tileUrl).filter(Boolean).join(", ");
      sat.classList.toggle("lp-map", on);
      sat.querySelector("span").textContent = on ? T.map : T.sat;
    };
    sat.onclick = () => {
      // Al tocco (niente passaggio del mouse) il primo tocco apre il pannello.
      if (!box.classList.contains("open") && matchMedia("(hover: none)").matches) { box.classList.add("open"); return; }
      ready(() => {
        real.click();
        sat.setAttribute("aria-pressed", real.getAttribute("aria-pressed"));
        thumb();
      });
    };
    map.on("moveend", thumb);
    map.once("load", thumb);
  }
  // Il pannello si apre passando sopra l'anteprima e si richiude uscendo, come
  // nelle mappe più note; col tocco si chiude toccando la mappa.
  let closing;
  box.onmouseenter = () => { clearTimeout(closing); box.classList.add("open"); };
  box.onmouseleave = () => { closing = setTimeout(() => box.classList.remove("open"), 300); };
  map.on("click", () => box.classList.remove("open"));
  return { onAdd: () => box, onRemove: () => box.remove() };
}

// Pulsante 3D: edifici in rilievo e mappa inclinata, o di nuovo piatta.
function threeD() {
  const div = document.createElement("div");
  div.className = "maplibregl-ctrl maplibregl-ctrl-group";
  div.innerHTML = `<button type="button" class="bsat" title="${esc(T.b3d)}" aria-pressed="false">${esc(T.b3d)}</button>`;
  const b = div.firstChild;
  b.onclick = () => {
    buildings3d = b.getAttribute("aria-pressed") !== "true";
    b.setAttribute("aria-pressed", buildings3d);
    map.setLayoutProperty("buildings-3d", "visibility", buildings3d ? "visible" : "none");
    map.setLayoutProperty("buildings-shadow", "visibility", buildings3d && T.shadow > 0 ? "visible" : "none");
    map.setLayoutProperty("buildings", "visibility", buildings3d || satOn ? "none" : "visible");
    // Gli edifici si vedono da vicino (dallo zoom 14): da lontano ci si avvicina.
    tilt(buildings3d && map.getZoom() < 15 ? { zoom: 16 } : {});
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

// Pulsante Satellite: immagini dall'alto (ortofoto AGEA dove ci sono, satellite
// WorldCover altrove) sotto strade ed etichette.
const SAT_SEA = "#0f2436";
let seaColors = [], hiddenBase = [];
function satellite() {
  const div = document.createElement("div");
  div.className = "maplibregl-ctrl maplibregl-ctrl-group";
  div.innerHTML = `<button type="button" class="bsat" title="${esc(T.sat)}" aria-pressed="false">${esc(T.sat)}</button>`;
  const b = div.firstChild;
  b.onclick = () => {
    const on = b.getAttribute("aria-pressed") !== "true";
    b.setAttribute("aria-pressed", on);
    for (const id of ["satellite", "ortho", "sat-sea"]) if (map.getLayer(id)) map.setLayoutProperty(id, "visibility", on ? "visible" : "none");
    // Sotto le immagini resta solo lo sfondo scuro: gli strati della mappa (terreno,
    // verde, acque, edifici in piano) si spengono, se no cambiando zoom, mentre
    // arrivano le immagini nuove, si intravede la mappa. Spegnendo tornano com'erano.
    satOn = on;
    if (on) {
      const layers = map.getStyle().layers, first = layers.findIndex(l => ["satellite", "ortho"].includes(l.id));
      hiddenBase = layers.slice(0, first).filter(l => l.id !== "background" && map.getLayoutProperty(l.id, "visibility") !== "none").map(l => l.id);
      for (const id of hiddenBase) map.setLayoutProperty(id, "visibility", "none");
    } else {
      for (const id of hiddenBase) if (!(id === "buildings" && buildings3d)) map.setLayoutProperty(id, "visibility", "visible");
      hiddenBase = [];
    }
    // Fuori dalle immagini (mare aperto) lo sfondo prende il colore del mare del satellite.
    if (on) seaColors = [map.getPaintProperty("background", "background-color"), map.getPaintProperty("water", "fill-color")];
    map.setPaintProperty("background", "background-color", on ? SAT_SEA : seaColors[0]);
    map.setPaintProperty("water", "fill-color", on ? SAT_SEA : seaColors[1]);
    // Con un archivio che parte da uno zoom alto (conversione non finita) ci si avvicina.
    const min = (map.getSource("sat") || map.getSource("orto") || {}).minzoom || 0;
    if (on && map.getZoom() < min) map.easeTo({ zoom: min });
  };
  return { onAdd: () => div, onRemove: () => div.remove() };
}

// Crediti come nelle mappe più note: una pillola piccola con «© OpenStreetMap» sempre in
// vista e gli altri dietro il pulsante (i). Il riquadro di MapLibre resta aperto (compact:
// false) e la parte nascosta la decide il CSS con la classe «ex»; un tocco sulla mappa o
// uno spostamento li richiude.
function credits() {
  const el = box.querySelector(".maplibregl-ctrl-attrib"), btn = el?.querySelector("summary");
  if (!btn) return;
  const set = on => { el.classList.toggle("ex", on); btn.setAttribute("aria-expanded", on); };
  set(false);
  btn.addEventListener("click", e => { e.preventDefault(); set(!el.classList.contains("ex")); });
  map.on("dragstart", () => set(false));
  map.on("click", () => set(false));
}

async function start() {
  if (!window.maplibregl) return;
  const style = await (await fetch("/mappe/stile.json")).json();
  style.glyphs = abs(style.glyphs);
  style.sources.osm.tiles = style.sources.osm.tiles.map(abs);
  for (const k of ["sat", "orto", "dem", "dem-hs"]) if (style.sources[k]) style.sources[k].tiles = style.sources[k].tiles.map(abs);
  // Confini: il riquadro dei pacchetti scaricati, con un po' di margine.
  const b = (style.metadata || {})["scandaglio:bounds"];
  const pad = b ? Math.max(b[2] - b[0], b[3] - b[1]) * 0.15 : 0;
  const opts = { container: box, style, hash: "m", attributionControl: { compact: false }, maxPitch: T.maxpitch };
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
  // In basso a destra, dall'alto: bussola, posizione, zoom; in fondo scala e crediti
  // sulla stessa riga. In basso i controlli si impilano dal fondo: si aggiungono al contrario.
  map.addControl(new maplibregl.ScaleControl(), "bottom-right");
  map.addControl(new maplibregl.NavigationControl({ showCompass: false }), "bottom-right");
  map.addControl(new maplibregl.GeolocateControl({ positionOptions: { enableHighAccuracy: false } }), "bottom-right");
  map.addControl(new maplibregl.NavigationControl({ showZoom: false }), "bottom-right");
  credits();
  map.addControl(layerPicker(style), "bottom-left");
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
