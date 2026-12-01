// Cowpoke web UI: plain JS, no build step. Talks to the REST API under /api.
"use strict";

const $app = document.getElementById("app");
const S = { me: null, services: [], es: null, page: null, timers: [] };
const ROLE_RANK = { viewer: 0, operator: 1, admin: 2 };
const can = (role) => S.me && ROLE_RANK[S.me.role] >= ROLE_RANK[role];

const KINDS = {
  modbus: { label: "Modbus TCP", server: "A simulated device: registers and coils other software reads and writes.", client: "Poll a real Modbus TCP device or gateway." },
  opcua: { label: "OPC UA", server: "An OPC UA server with your tags as variables.", client: "Read and write a real OPC UA server's nodes." },
  api: { label: "API request", server: "Mock an HTTP API with canned routes, and serve tags as JSON.", client: "Call an HTTP endpoint on a timer and read values from the JSON." },
  iolink: { label: "IO-Link", server: "A simulated IO-Link master (ifm IoT Core JSON).", client: "Read sensors through a real ifm IoT Core master." },
  mqtt: { label: "MQTT", server: "A built-in broker that publishes every tag on change and takes writes on /set.", client: "Subscribe to a broker's topics and publish writes." },
  s7: { label: "Siemens S7", server: "A simulated S7 PLC answering variable reads and writes (PUT/GET).", client: "Read and write an S7-300/400/1200/1500 by DB, M, I and Q address." },
  monitor: { label: "Traffic monitor", client: "Watch a mirror port (or replay a capture): who talks to which device, plus writes, program changes, run/stop and errors.", server: null },
  eip: { label: "EtherNet/IP", server: "A simulated Logix controller answering tag reads and writes.", client: "Read and write tags on an Allen-Bradley ControlLogix or CompactLogix." },
};

// ---------------------------------------------------------------- helpers

function esc(s) {
  return String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
}

async function api(method, path, body, type) {
  const opts = { method, headers: {} };
  if (body !== undefined) {
    if (type === "yaml") { opts.headers["Content-Type"] = "text/yaml"; opts.body = body; }
    else { opts.headers["Content-Type"] = "application/json"; opts.body = JSON.stringify(body); }
  }
  const r = await fetch(path, opts);
  if (r.status === 401 && path !== "/api/login" && path !== "/api/me") { S.me = null; route(); throw new Error("signed out"); }
  const ct = r.headers.get("content-type") || "";
  const data = r.status === 204 ? null : ct.includes("json") ? await r.json() : await r.text();
  if (!r.ok) throw new Error((data && data.error) || `HTTP ${r.status}`);
  return data;
}

function fmtValue(v) {
  if (v === null || v === undefined) return "—";
  if (typeof v === "number") return Number.isInteger(v) ? String(v) : String(Math.round(v * 1e6) / 1e6);
  return String(v);
}

function ago(ts) {
  if (!ts) return "";
  const s = Math.max(0, (Date.now() - new Date(ts).getTime()) / 1000);
  if (s < 2) return "now";
  if (s < 60) return `${Math.round(s)} s ago`;
  if (s < 3600) return `${Math.round(s / 60)} min ago`;
  return new Date(ts).toLocaleString();
}

function status(st) {
  const s = st || { state: "stopped", detail: "" };
  return `<span class="st-${esc(s.state)}"><span class="dot"></span>${esc(s.state)}</span>`;
}

function flash(el, text, kind = "err") {
  // Good news ("Saved.") goes to a toast; errors and warnings stay next to what they're about.
  if (text && kind === "ok") { el.innerHTML = ""; toast(text); return; }
  el.innerHTML = text ? `<div class="msg ${kind}">${esc(text)}</div>` : "";
}

/// A short note in the corner that goes away on its own.
function toast(text, kind = "ok") {
  let box = document.getElementById("toasts");
  if (!box) { box = document.createElement("div"); box.id = "toasts"; box.className = "toasts"; box.setAttribute("role", "status"); document.body.appendChild(box); }
  const t = document.createElement("div");
  t.className = `toast ${kind}`;
  t.textContent = text;
  box.appendChild(t);
  setTimeout(() => { t.classList.add("out"); setTimeout(() => t.remove(), 300); }, 3200);
}

// In-app replacement for window.confirm(): the browser's own box ignores the theme and font.
// The first word names the action on the button and the title; destructive ones draw it red.
const ASK_VERBS = ["Delete", "Remove", "Replace", "Make"];
const ASK_DANGER = new Set(["Delete", "Remove", "Replace"]);

/// Ask a yes/no question in a themed dialog. Resolves true on OK, false on Cancel, Escape or a click outside.
function askConfirm(message) {
  return new Promise((resolve) => {
    const first = (message.match(/^[A-Z][a-z]+/) || [""])[0];
    const verb = ASK_VERBS.includes(first) ? first : null;
    const label = verb && verb !== "Make" ? verb : "OK";
    const back = document.createElement("div");
    back.className = "ask-back";
    back.innerHTML = `<form class="ask" role="alertdialog" aria-modal="true" aria-labelledby="ask-t" aria-describedby="ask-m">
      <h3 id="ask-t">${esc(label === "OK" ? "Confirm" : label)}</h3>
      <p id="ask-m">${esc(message)}</p>
      <div class="row"><button type="button" data-no>Cancel</button><button type="submit" class="${verb && ASK_DANGER.has(verb) ? "danger" : "primary"}">${esc(label)}</button></div>
    </form>`;
    const before = document.activeElement;
    const done = (ok) => {
      document.removeEventListener("keydown", onKey, true);
      back.remove();
      if (before && before.focus) before.focus();
      resolve(ok);
    };
    const onKey = (e) => { if (e.key === "Escape") { e.preventDefault(); done(false); } };
    document.addEventListener("keydown", onKey, true);
    back.onclick = (e) => { if (e.target === back) done(false); };
    back.querySelector("[data-no]").onclick = () => done(false);
    back.querySelector("form").onsubmit = (e) => { e.preventDefault(); done(true); };
    document.body.appendChild(back);
    back.querySelector("[type=submit]").focus();
  });
}

function clearPage() {
  S.timers.forEach(clearInterval);
  S.timers = [];
  S.page = null;
}

// ---------------------------------------------------------------- shell

function shell(current, inner) {
  const links = [["#/", "Dashboard", "dashboard"], ["#/boards", "Boards", "boards"], ["#/services", "Services", "services"], ["#/alarms", "Alarms", "alarms"], ["#/insights", "Insights", "insights"], ["#/agents", "Agents", "agents"]];
  if (can("admin")) links.push(["#/users", "Users", "users"]);
  links.push(["#/settings", "Settings", "settings"]);
  $app.innerHTML = `
    <header class="top">
      <a class="brand" href="#/"><span class="word">COWPOKE</span><span class="by">by Ohmstead</span></a>
      <nav>${links.map(([h, l, k]) => `<a href="${h}" class="${k === current ? "current" : ""}">${l}</a>`).join("")}</nav>
      <div class="who"><a id="insight-pill" class="alarm-pill" href="#/insights" hidden></a><a id="alarm-pill" class="alarm-pill" href="#/alarms/active" hidden></a><span class="name">${esc(S.me.username)} · ${esc(S.me.role)}</span>
        <button class="small" id="logout">Sign out</button></div>
    </header>
    <main>${inner}</main>`;
  document.getElementById("logout").onclick = async () => { await api("POST", "/api/logout").catch(() => {}); S.me = null; route(); };
}

// ---------------------------------------------------------------- live events

// Every tag value the UI has seen, with the last ten minutes of numeric points for sparklines.
const LIVE = new Map();
const FEED = [];
const RATE = [];
const SPARK_MS = 10 * 60 * 1000;
const liveKey = (s, t) => `${s}\u0000${t}`;

function liveSet(service, tag, value, quality, ts) {
  const k = liveKey(service, tag);
  const cur = LIVE.get(k) || { pts: [] };
  const changed = cur.value !== undefined && JSON.stringify(cur.value) !== JSON.stringify(value);
  const t = ts ? new Date(ts).getTime() : Date.now();
  const n = typeof value === "number" ? value : typeof value === "boolean" ? +value : null;
  if (n !== null && quality === "good") {
    cur.pts.push([t, n]);
    while (cur.pts.length && cur.pts[0][0] < t - SPARK_MS) cur.pts.shift();
    if (cur.pts.length > 900) cur.pts.splice(0, cur.pts.length - 900);
  }
  Object.assign(cur, { value, quality, ts, changedAt: changed ? Date.now() : cur.changedAt || 0 });
  LIVE.set(k, cur);
  return changed;
}

function connectEvents() {
  if (S.es) return;
  S.es = new EventSource("/api/events");
  S.es.addEventListener("tag", (e) => {
    const d = JSON.parse(e.data);
    const changed = liveSet(d.service, d.tag, d.value, d.quality, d.ts);
    RATE.push(Date.now());
    if (changed) {
      FEED.unshift({ service: d.service, tag: d.tag, value: d.value, quality: d.quality, ts: d.ts });
      if (FEED.length > 60) FEED.length = 60;
    }
    if (S.page && S.page.onTag) S.page.onTag(d);
  });
  S.es.addEventListener("status", (e) => {
    S.statuses = JSON.parse(e.data);
    if (S.page && S.page.onStatus) S.page.onStatus(S.statuses);
  });
  S.es.onerror = () => { if (!S.me) { S.es.close(); S.es = null; } };
}

function updatesPerSecond() {
  const now = Date.now();
  while (RATE.length && RATE[0] < now - 10000) RATE.shift();
  return RATE.length / 10;
}

/// A small line chart of recent points, drawn in the theme's colors.
function spark(canvas, pts, color) {
  const css = getComputedStyle(document.documentElement);
  const dpr = window.devicePixelRatio || 1;
  const W = canvas.clientWidth, H = canvas.clientHeight;
  if (!W || !H) return;
  if (canvas.width !== W * dpr) { canvas.width = W * dpr; canvas.height = H * dpr; }
  const g = canvas.getContext("2d");
  g.setTransform(dpr, 0, 0, dpr, 0, 0);
  g.clearRect(0, 0, W, H);
  if (pts.length < 2) {
    g.strokeStyle = css.getPropertyValue("--rule");
    g.beginPath(); g.moveTo(0, H - 1.5); g.lineTo(W, H - 1.5); g.stroke();
    return;
  }
  // Fit the window to the data: at least a minute, at most ten.
  const now = Date.now();
  const span = Math.min(SPARK_MS, Math.max(60000, now - pts[0][0]));
  const from = now - span;
  let lo = Infinity, hi = -Infinity;
  for (const [, v] of pts) { lo = Math.min(lo, v); hi = Math.max(hi, v); }
  if (hi === lo) { hi += 1; lo -= 1; }
  const x = (t) => ((Math.max(t, from) - from) / span) * (W - 6) + 2;
  const y = (v) => H - 3 - ((v - lo) / (hi - lo)) * (H - 6);
  const stroke = css.getPropertyValue(color || "--teal");
  g.beginPath();
  pts.forEach(([t, v], i) => (i ? g.lineTo(x(t), y(v)) : g.moveTo(x(t), y(v))));
  g.lineTo(x(now), y(pts[pts.length - 1][1]));
  g.lineWidth = 1.4;
  g.strokeStyle = stroke;
  g.stroke();
  g.lineTo(x(now), H); g.lineTo(x(pts[0][0]), H); g.closePath();
  g.globalAlpha = 0.12; g.fillStyle = stroke; g.fill(); g.globalAlpha = 1;
  g.fillStyle = stroke;
  g.beginPath(); g.arc(x(now), y(pts[pts.length - 1][1]), 2.2, 0, 7); g.fill();
}

function valueHtml(v, units) {
  return `${esc(fmtValue(v))}${units ? `<span class="u">${esc(units)}</span>` : ""}`;
}

// ---------------------------------------------------------------- login

function loginPage() {
  clearPage();
  if (S.es) { S.es.close(); S.es = null; }
  $app.innerHTML = `
    <form class="panel login" id="f">
      <div class="word">COWPOKE</div>
      <div class="hatch"></div>
      <label>Username <input name="u" autocomplete="username" required autofocus></label>
      <label>Password <input name="p" type="password" autocomplete="current-password" required></label>
      <div id="m"></div>
      <button class="primary" type="submit">Sign in</button>
    </form>`;
  const f = document.getElementById("f");
  f.onsubmit = async (ev) => {
    ev.preventDefault();
    try {
      const r = await api("POST", "/api/login", { username: f.u.value, password: f.p.value });
      S.me = r.user;
      route();
    } catch (e) { flash(document.getElementById("m"), e.message); }
  };
}

// ---------------------------------------------------------------- dashboard

const SHORT = { modbus: "Modbus", opcua: "OPC UA", api: "API", iolink: "IO-Link", mqtt: "MQTT", eip: "EtherNet/IP", s7: "S7", monitor: "Monitor" };
const STATE_COLOR = { running: "--teal", degraded: "--brass", starting: "--brass", error: "--alert", stopped: "--muted" };

async function dashboardPage() {
  clearPage();
  shell("dashboard", `
    <div class="dash-head">
      <div><h1>Dashboard</h1><p class="sub" id="clock">Live from every service.</p></div>
      <span class="spacer"></span>
      <input id="q" class="filter" placeholder="Filter services or tags" aria-label="Filter services or tags">
      <div class="seg" role="group" aria-label="Show">
        <button data-f="all" class="on">All</button><button data-f="problems">Problems</button><button data-f="server">Servers</button><button data-f="client">Clients</button>
      </div>
    </div>
    <div class="kpis" id="kpis"></div>
    <div id="attn"></div>
    <div class="dash">
      <section><div class="cards" id="cards"><div class="panel pad muted">Loading…</div></div></section>
      <aside class="panel feed"><div class="feed-h"><b>Activity</b><span class="pulse" id="pulse"></span></div><ol id="feed"></ol></aside>
    </div>`);

  let services = [];
  let agents = [];
  let tagsBy = {};
  let filter = "all", q = "";
  const m = document.getElementById("attn");

  const load = async () => {
    services = await api("GET", "/api/services");
    agents = await api("GET", "/api/agents").catch(() => []);
    const lists = await Promise.all(services.map((s) => api("GET", `/api/services/${s.id}/tags`).catch(() => [])));
    tagsBy = {};
    services.forEach((s, i) => {
      tagsBy[s.id] = lists[i];
      for (const t of lists[i]) if (!LIVE.has(liveKey(s.id, t.name)) && t.value !== null) liveSet(s.id, t.name, t.value, t.quality, t.ts);
    });
    build();
  };

  const visible = (s) => {
    const st = (S.statuses && S.statuses[s.id]) || s.status;
    if (filter === "problems" && !["error", "degraded"].includes(st.state)) return false;
    if ((filter === "server" || filter === "client") && s.mode !== filter) return false;
    if (!q) return true;
    const hay = [s.name, s.id, SHORT[s.kind], s.mode, ...(tagsBy[s.id] || []).map((t) => t.name)].join(" ").toLowerCase();
    return hay.includes(q);
  };

  // Up to four tags per card: historized and numeric ones first.
  const pick = (id) => [...(tagsBy[id] || [])]
    .sort((a, b) => (b.historized - a.historized) || ((b.datatype !== "string") - (a.datatype !== "string")))
    .slice(0, 4);

  const build = () => {
    const shown = services.filter(visible);
    const cards = document.getElementById("cards");
    if (!services.length) {
      cards.innerHTML = `<div class="panel pad empty"><b>No services yet.</b><p class="muted">A service is a Modbus, OPC UA, API or IO-Link client or server.</p>${can("admin") ? `<a class="btn" href="#/new">Create the first one</a>` : ""}</div>`;
      return render();
    }
    cards.innerHTML = shown.length ? shown.map((s) => {
      const tags = pick(s.id);
      return `<a class="card" href="#/s/${esc(s.id)}" data-id="${esc(s.id)}">
        <div class="card-h"><span class="dot"></span><b class="nm">${esc(s.name)}</b><span class="spacer"></span>
          <span class="badge">${esc(SHORT[s.kind] || s.kind)} · ${s.mode === "server" ? "server" : "client"}</span></div>
        <div class="detail card-d"></div>
        ${s.agent ? `<div class="via">via agent <span class="mono">${esc(s.agent)}</span></div>` : ""}
        <div class="vals">${tags.length ? tags.map((t) => `
          <div class="vrow" data-tag="${esc(t.name)}">
            <span class="vn mono">${esc(t.name)}</span>
            <canvas class="sp" aria-hidden="true"></canvas>
            <span class="vv mono"></span>
          </div>`).join("") : `<div class="muted small">No tags</div>`}</div>
        <div class="card-f"><span>${s.tag_count} tag${s.tag_count === 1 ? "" : "s"}</span><span class="upd"></span></div>
      </a>`;
    }).join("") : `<div class="panel pad muted">Nothing matches.</div>`;
    render();
  };

  const render = () => {
    const st = (s) => (S.statuses && S.statuses[s.id]) || s.status;
    // KPIs
    const running = services.filter((s) => st(s).state === "running").length;
    const errors = services.filter((s) => st(s).state === "error");
    const degraded = services.filter((s) => st(s).state === "degraded");
    let total = 0, good = 0;
    for (const s of services) for (const t of tagsBy[s.id] || []) {
      total++;
      if (LIVE.get(liveKey(s.id, t.name))?.quality === "good") good++;
    }
    const ups = updatesPerSecond();
    const rate = ups >= 10 ? ups.toFixed(0) : ups.toFixed(1);
    document.getElementById("kpis").innerHTML = `
      <div class="kpi"><span class="k">Services running</span><span class="n">${running}<small>/${services.length}</small></span>
        <span class="bar"><i style="width:${services.length ? (running / services.length) * 100 : 0}%"></i></span></div>
      <div class="kpi ${errors.length ? "bad" : degraded.length ? "warn" : ""}"><span class="k">Problems</span>
        <span class="n">${errors.length + degraded.length}</span>
        <span class="s">${errors.length ? `${errors.length} failing` : ""}${errors.length && degraded.length ? " · " : ""}${degraded.length ? `${degraded.length} degraded` : ""}${!errors.length && !degraded.length ? "all clear" : ""}</span></div>
      <div class="kpi"><span class="k">Tags good</span><span class="n">${good}<small>/${total}</small></span>
        <span class="bar"><i style="width:${total ? (good / total) * 100 : 0}%"></i></span></div>
      <div class="kpi"><span class="k">Updates / s</span><span class="n">${rate}</span><span class="s">last 10 s</span></div>
      ${insightTile()}
      ${agents.length ? `<a class="kpi kpi-link ${agents.some((a) => !a.online) ? "warn" : ""}" href="#/agents"><span class="k">Agents online</span>
        <span class="n">${agents.filter((a) => a.online).length}<small>/${agents.length}</small></span>
        <span class="s">${agents.some((a) => !a.online) ? `${agents.filter((a) => !a.online).map((a) => esc(a.name)).join(", ")} offline` : "all connected"}</span></a>` : ""}`;

    // Problems first, in words.
    const problems = [...errors, ...degraded];
    m.innerHTML = problems.length ? `<div class="attn">${problems.map((s) => `
      <a href="#/s/${esc(s.id)}" class="attn-row st-${esc(st(s).state)}"><span class="dot"></span><b>${esc(s.name)}</b>
      <span class="detail">${esc(st(s).detail)}</span></a>`).join("")}</div>` : "";

    // Cards
    const now = Date.now();
    document.querySelectorAll(".card[data-id]").forEach((card) => {
      const s = services.find((x) => x.id === card.dataset.id);
      if (!s) return;
      const state = st(s);
      card.className = `card st-${state.state}`;
      card.querySelector(".card-d").textContent = state.detail || state.state;
      let last = 0;
      card.querySelectorAll(".vrow").forEach((row) => {
        const t = (tagsBy[s.id] || []).find((x) => x.name === row.dataset.tag);
        const lv = LIVE.get(liveKey(s.id, row.dataset.tag));
        const vv = row.querySelector(".vv");
        vv.innerHTML = valueHtml(lv?.value, t?.units);
        vv.className = `vv mono q-${lv?.quality || ""} ${lv && now - lv.changedAt < 900 ? "chg" : ""}`;
        spark(row.querySelector("canvas"), lv?.pts || [], lv?.quality === "good" ? STATE_COLOR[state.state] || "--teal" : "--alert");
        if (lv?.ts) last = Math.max(last, new Date(lv.ts).getTime());
      });
      card.querySelector(".upd").textContent = last ? `updated ${ago(new Date(last).toISOString())}` : "";
    });

    // Activity feed
    const names = Object.fromEntries(services.map((s) => [s.id, s.name]));
    document.getElementById("feed").innerHTML = FEED.filter((f) => names[f.service] && visible(services.find((s) => s.id === f.service)))
      .slice(0, 18)
      .map((f) => `<li><time>${esc(new Date(f.ts).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" }))}</time>
        <span class="ft"><span class="muted">${esc(names[f.service])}</span> <span class="mono">${esc(f.tag)}</span></span>
        <span class="mono fv q-${esc(f.quality)}">${esc(fmtValue(f.value))}</span></li>`).join("") || `<li class="muted">Waiting for changes…</li>`;
    document.getElementById("pulse").classList.toggle("on", RATE.length && now - RATE[RATE.length - 1] < 1500);
    document.getElementById("clock").textContent = `Live from every service · ${new Date().toLocaleTimeString()}`;
  };

  document.getElementById("q").oninput = (e) => { q = e.target.value.trim().toLowerCase(); build(); };
  document.querySelectorAll(".seg [data-f]").forEach((b) => (b.onclick = () => {
    filter = b.dataset.f;
    document.querySelectorAll(".seg [data-f]").forEach((x) => x.classList.toggle("on", x === b));
    build();
  }));
  S.page = { redraw: render, onStatus: () => {
    // A service added or removed elsewhere: reload the list.
    const ids = Object.keys(S.statuses || {}).sort().join();
    if (ids !== services.map((s) => s.id).sort().join()) load(); else render();
  } };
  S.timers.push(setInterval(render, 1000));
  S.timers.push(setInterval(() => api("GET", "/api/agents").then((a) => { agents = a; }).catch(() => {}), 5000));
  load().catch((e) => flash(m, e.message));
}

// ---------------------------------------------------------------- services list

async function servicesPage() {
  clearPage();
  shell("services", `
    <div class="row"><div><h1>Services</h1><p class="sub">Each service is a client or a server for one protocol.</p></div>
      <span class="spacer"></span>${can("admin") ? `<a class="btn" href="#/new">New service</a>` : ""}</div>
    <div id="m"></div>
    <div class="panel scroll"><table>
      <thead><tr><th>Service</th><th>Protocol</th><th>Mode</th><th class="hide-sm">Runs on</th><th class="num">Tags</th><th>State</th><th class="hide-sm">Detail</th><th></th></tr></thead>
      <tbody id="rows"><tr><td colspan="8" class="muted">Loading…</td></tr></tbody></table></div>`);
  const draw = (list) => {
    S.services = list;
    const rows = document.getElementById("rows");
    if (!rows) return;
    if (!list.length) {
      rows.innerHTML = `<tr><td colspan="8" class="muted">No services yet.${can("admin") ? ` <a href="#/new">Create one</a>.` : ""}</td></tr>`;
      return;
    }
    rows.innerHTML = list.map((s) => `
      <tr class="link" data-id="${esc(s.id)}">
        <td><b>${esc(s.name)}</b><br><span class="tag">${esc(s.id)}</span></td>
        <td>${esc(KINDS[s.kind]?.label || s.kind)}</td>
        <td>${esc(s.mode)}</td>
        <td class="hide-sm">${s.agent ? `<span class="tag">${esc(s.agent)}</span>` : `<span class="muted">hub</span>`}</td>
        <td class="num">${s.tag_count}</td>
        <td class="st-${esc(s.status.state)}">${status(s.status)}</td>
        <td class="hide-sm st-${esc(s.status.state)}"><span class="detail">${esc(s.status.detail)}</span></td>
        <td>${can("operator") ? `<button class="small" data-act="${s.enabled ? "stop" : "start"}">${s.enabled ? "Stop" : "Start"}</button>` : ""}</td>
      </tr>`).join("");
    rows.querySelectorAll("tr.link").forEach((tr) => {
      tr.onclick = (e) => {
        const act = e.target.dataset.act;
        if (act) {
          e.stopPropagation();
          api("POST", `/api/services/${tr.dataset.id}/${act}`).then(load).catch((er) => flash(document.getElementById("m"), er.message));
        } else location.hash = `#/s/${tr.dataset.id}`;
      };
    });
  };
  const load = () => api("GET", "/api/services").then(draw).catch((e) => flash(document.getElementById("m"), e.message));
  S.page = { onStatus: () => load() };
  load();
}

// ---------------------------------------------------------------- new service

async function newPage() {
  clearPage();
  if (!can("admin")) return (location.hash = "#/");
  let kind = "modbus", mode = "server";
  const agents = await api("GET", "/api/agents").catch(() => []);
  shell("services", `
    <h1>New service</h1><p class="sub">Pick a protocol and a mode, then fill in the details.</p>
    <div class="pick">
      <div><h2>Protocol</h2><div class="grid2" id="kinds"></div></div>
      <div><h2>Mode</h2><div class="grid2 two" id="modes"></div></div>
    </div>
    <div id="builder"></div>`);
  let def = { id: "", name: "", kind, mode, enabled: true, settings: {}, tags: [] };
  const draw = () => {
    document.getElementById("kinds").innerHTML = Object.entries(KINDS).map(([k, v]) =>
      `<button class="choice ${k === kind ? "on" : ""}" data-k="${k}" aria-pressed="${k === kind}"><b>${esc(v.label)}</b><span>${esc(v[mode] || v.client)}</span></button>`).join("");
    // A kind without a server mode (the traffic monitor) only listens.
    document.getElementById("modes").innerHTML = ["server", "client"].map((m) =>
      `<button class="choice ${m === mode ? "on" : ""}" data-m="${m}" aria-pressed="${m === mode}" ${KINDS[kind][m] === null ? "disabled" : ""}><b>${m === "server" ? "Server" : "Client"}</b><span>${m === "server" ? "Cowpoke acts as the device." : "Cowpoke talks to a real device."}</span></button>`).join("");
    document.querySelectorAll("[data-k]").forEach((b) => (b.onclick = () => { kind = b.dataset.k; if (KINDS[kind][mode] === null) mode = "client"; restart(); }));
    document.querySelectorAll("[data-m]").forEach((b) => (b.onclick = () => { mode = b.dataset.m; restart(); }));
  };
  // Switching protocol or mode starts over, keeping the name and id.
  const restart = () => {
    def = { id: def.id, name: def.name, kind, mode, enabled: true, settings: {}, tags: [] };
    draw();
    serviceBuilder(document.getElementById("builder"), {
      def, agents, cancel: "#/services",
      onSaved: (s) => (location.hash = `#/s/${s.id}`),
    });
  };
  restart();
}

// ---------------------------------------------------------------- one service

async function servicePage(id, tab = "tags") {
  clearPage();
  let svc;
  try { svc = await api("GET", `/api/services/${encodeURIComponent(id)}`); }
  catch (e) { shell("services", `<div class="msg err">${esc(e.message)}</div>`); return; }
  const insights = await serviceInsights(id);
  const tabs = svc.kind === "monitor" ? [["traffic", "Traffic"], ["tags", "Counters"]] : [["tags", "Tags"]];
  if (svc.kind === "monitor" && tab === "tags" && !location.hash.endsWith("/tags")) tab = "traffic";
  if (can("admin")) tabs.push(["definition", "Settings"]);
  if (can("admin") && svc.kind === "opcua") tabs.push(["certs", "Certificates"]);
  const mount = svc.kind === "api" && svc.mode === "server" && !(svc.definition.settings || {}).port
    ? `<p class="detail">Routes: <a href="/x/${esc(svc.id)}/">${esc(location.origin)}/x/${esc(svc.id)}/</a></p>` : "";
  shell("services", `
    <div class="row"><div>
      <h1>${esc(svc.name)}</h1>
      <p class="sub"><span class="tag">${esc(svc.id)}</span> ${esc(KINDS[svc.kind]?.label || svc.kind)} ${esc(svc.mode)}${svc.agent ? ` · runs on agent <a href="#/agents" class="mono">${esc(svc.agent)}</a>` : ""}</p></div>
      <span class="spacer"></span>
      ${can("operator") ? `<button id="toggle">${svc.enabled ? "Stop" : "Start"}</button><button id="restart" ${svc.enabled ? "" : "disabled"}>Restart</button>` : ""}
      ${can("admin") ? `<button class="danger" id="del">Delete</button>` : ""}
    </div>
    <div class="panel pad" id="st"></div>${mount}${insightStrip(insights)}
    <div id="m"></div>
    <div class="tabs">${tabs.map(([k, l]) => `<button class="${k === tab ? "on" : ""}" data-tab="${k}">${l}</button>`).join("")}</div>
    <div id="body"></div>`);
  const drawStatus = (st) => {
    const el = document.getElementById("st");
    if (el) el.innerHTML = `<div class="st-${esc(st.state)}">${status(st)} <span class="detail">${esc(st.detail)}</span></div>`;
  };
  drawStatus(svc.status);
  const m = document.getElementById("m");
  document.querySelectorAll("[data-fix]").forEach((b) => (b.onclick = () => startApply(insights[+b.dataset.fix])));
  document.querySelectorAll("[data-tab]").forEach((b) => (b.onclick = () => (location.hash = `#/s/${id}/${b.dataset.tab}`)));
  if (can("operator")) {
    document.getElementById("toggle").onclick = () => api("POST", `/api/services/${id}/${svc.enabled ? "stop" : "start"}`).then(() => servicePage(id, tab)).catch((e) => flash(m, e.message));
    document.getElementById("restart").onclick = () => api("POST", `/api/services/${id}/restart`).then(() => servicePage(id, tab)).catch((e) => flash(m, e.message));
  }
  if (can("admin")) {
    document.getElementById("del").onclick = async () => {
      if (!(await askConfirm(`Delete ${svc.name}? Its definition is removed from cowpoke.yaml. History files stay on disk.`))) return;
      await api("DELETE", `/api/services/${id}`).catch((e) => flash(m, e.message));
      location.hash = "#/";
    };
  }
  const page = { onStatus: (all) => all[id] && drawStatus(all[id]) };
  S.page = page;
  const body = document.getElementById("body");
  if (tab === "tags") tagsTab(svc, body, page, m, insights);
  else if (tab === "definition") definitionTab(svc, body, m);
  else if (tab === "certs") certsTab(svc, body, m);
  else if (tab === "traffic") trafficTab(svc, body, m);
}

async function tagsTab(svc, body, page, m, insights = []) {
  const flagged = {};
  for (const i of insights) if (i.tag) (flagged[i.tag] ||= []).push(i.title);
  const tags = await api("GET", `/api/services/${svc.id}/tags`);
  const writable = (t) => can("operator") && (svc.mode === "server" || t.writable);
  body.innerHTML = `<div class="panel tabbody scroll"><table>
    <thead><tr><th>Tag</th><th>Type</th><th class="hide-sm">Last 10 min</th><th class="num">Value</th><th class="hide-sm">Updated</th><th>${can("operator") ? "Write" : ""}</th><th></th></tr></thead>
    <tbody>${tags.length ? tags.map((t) => `
      <tr data-tag="${esc(t.name)}">
        <td><span class="mono">${esc(t.name)}</span>${flagged[t.name] ? ` <a class="ins-mark" href="#/insights" title="${esc(flagged[t.name].join("\n"))}">insight</a>` : ""}${t.description ? `<br><span class="muted">${esc(t.description)}</span>` : ""}</td>
        <td><span class="tag">${esc(t.datatype)}</span></td>
        <td class="hide-sm"><canvas class="sp sp-row" aria-hidden="true"></canvas></td>
        <td class="num mono val q-${esc(t.quality || "")}">${esc(fmtValue(t.value))}${t.units ? ` <span class="muted">${esc(t.units)}</span>` : ""}</td>
        <td class="hide-sm muted ts" data-ts="${esc(t.ts || "")}">${esc(ago(t.ts))}</td>
        <td>${writable(t) ? `<form class="row w"><input class="mono" name="v" size="9" aria-label="New value for ${esc(t.name)}"><button class="small">Set</button></form>` : `<span class="muted">${can("operator") ? "read-only" : ""}</span>`}</td>
        <td>${t.historized ? `<button class="small" data-trend>Trend</button>` : ""}</td>
      </tr>`).join("") : `<tr><td colspan="6" class="muted">No tags. Add them in the definition.</td></tr>`}</tbody></table></div>
    <div id="trend"></div>`;
  const units = Object.fromEntries(tags.map((t) => [t.name, t.units || ""]));
  page.onTag = (e) => {
    if (e.service !== svc.id) return;
    const tr = body.querySelector(`tr[data-tag="${CSS.escape(e.tag)}"]`);
    if (!tr) return;
    const v = tr.querySelector(".val");
    const lv = LIVE.get(liveKey(svc.id, e.tag));
    const fresh = lv && Date.now() - lv.changedAt < 200;
    v.className = `num mono val q-${e.quality}${fresh ? " chg" : ""}`;
    v.innerHTML = `${esc(fmtValue(e.value))}${units[e.tag] ? ` <span class="muted">${esc(units[e.tag])}</span>` : ""}`;
    const ts = tr.querySelector(".ts");
    ts.dataset.ts = e.ts;
    ts.textContent = ago(e.ts);
  };
  const drawSparks = () => body.querySelectorAll("tr[data-tag]").forEach((tr) => {
    const lv = LIVE.get(liveKey(svc.id, tr.dataset.tag));
    const c = tr.querySelector("canvas.sp");
    if (c) spark(c, lv?.pts || [], lv && lv.quality !== "good" ? "--alert" : "--teal");
  });
  for (const t of tags) if (!LIVE.has(liveKey(svc.id, t.name)) && t.value !== null) liveSet(svc.id, t.name, t.value, t.quality, t.ts);
  drawSparks();
  page.redraw = drawSparks;
  S.timers.push(setInterval(() => {
    body.querySelectorAll(".ts").forEach((td) => (td.textContent = ago(td.dataset.ts)));
    drawSparks();
  }, 1000));
  body.querySelectorAll("form.w").forEach((f) => {
    f.onsubmit = async (ev) => {
      ev.preventDefault();
      const tag = f.closest("tr").dataset.tag;
      let v = f.v.value.trim();
      try { v = JSON.parse(v); } catch (e) { /* plain text */ }
      try { await api("PUT", `/api/services/${svc.id}/tags/${encodeURIComponent(tag)}`, { value: v }); f.v.value = ""; flash(m, ""); }
      catch (e) { flash(m, `${tag}: ${e.message}`); }
    };
  });
  body.querySelectorAll("[data-trend]").forEach((b) => (b.onclick = () => trend(svc, b.closest("tr").dataset.tag, page)));
}

async function trend(svc, tag, page) {
  const box = document.getElementById("trend");
  const ranges = [["15m", 15], ["1h", 60], ["24h", 1440], ["7d", 10080], ["30d", 43200]];
  let minutes = 60;
  box.innerHTML = `<div class="panel trend"><div class="row"><b class="mono">${esc(tag)}</b><span class="spacer"></span>
    ${ranges.map(([l, n]) => `<button class="small" data-min="${n}">${l}</button>`).join("")}</div>
    <canvas></canvas><div class="muted" id="tinfo"></div></div>`;
  const canvas = box.querySelector("canvas");
  let pts = [];
  const load = async () => {
    const to = new Date(), from = new Date(to - minutes * 60000);
    const r = await api("GET", `/api/services/${svc.id}/history/${encodeURIComponent(tag)}?from=${from.toISOString()}&to=${to.toISOString()}&points=600`);
    pts = r.points;
    box.querySelectorAll("[data-min]").forEach((b) => b.classList.toggle("primary", +b.dataset.min === minutes));
    document.getElementById("tinfo").textContent = pts.length ? `${pts.length} points` : "No history in this range yet.";
    draw(from.getTime(), to.getTime());
  };
  const draw = (from, to) => {
    const css = getComputedStyle(document.documentElement);
    const dpr = window.devicePixelRatio || 1;
    const W = canvas.clientWidth, H = canvas.clientHeight;
    canvas.width = W * dpr; canvas.height = H * dpr;
    const g = canvas.getContext("2d");
    g.scale(dpr, dpr);
    g.clearRect(0, 0, W, H);
    const padL = 56, padB = 22, padT = 8, padR = 8;
    const lo0 = Math.min(...pts.map((p) => p.min ?? p.v)), hi0 = Math.max(...pts.map((p) => p.max ?? p.v));
    const span = hi0 - lo0 || Math.abs(hi0) || 1;
    const lo = lo0 - span * 0.08, hi = hi0 + span * 0.08;
    const x = (t) => padL + ((t - from) / (to - from)) * (W - padL - padR);
    const y = (v) => padT + (1 - (v - lo) / (hi - lo)) * (H - padT - padB);
    g.font = `11px ${css.getPropertyValue("--font-code")}`;
    g.fillStyle = css.getPropertyValue("--muted");
    g.strokeStyle = css.getPropertyValue("--rule");
    g.lineWidth = 1;
    for (let i = 0; i <= 4; i++) {
      const v = lo + ((hi - lo) * i) / 4, yy = Math.round(y(v)) + 0.5;
      g.beginPath(); g.moveTo(padL, yy); g.lineTo(W - padR, yy); g.stroke();
      if (pts.length) g.fillText(fmtValue(Math.round(v * 1000) / 1000), 4, yy + 4);
    }
    for (let i = 0; i <= 4; i++) {
      const t = from + ((to - from) * i) / 4;
      const label = minutes > 1440 ? new Date(t).toLocaleDateString() : new Date(t).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
      g.fillText(label, Math.min(x(t), W - 60), H - 6);
    }
    if (!pts.length) return;
    if (pts[0].min !== undefined) {
      g.fillStyle = css.getPropertyValue("--teal");
      g.globalAlpha = 0.18;
      g.beginPath();
      pts.forEach((p, i) => (i ? g.lineTo(x(p.t), y(p.max)) : g.moveTo(x(p.t), y(p.max))));
      [...pts].reverse().forEach((p) => g.lineTo(x(p.t), y(p.min)));
      g.fill();
      g.globalAlpha = 1;
    }
    g.strokeStyle = css.getPropertyValue("--teal");
    g.lineWidth = 1.6;
    g.beginPath();
    pts.forEach((p, i) => (i ? g.lineTo(x(p.t), y(p.v)) : g.moveTo(x(p.t), y(p.v))));
    g.stroke();
  };
  box.querySelectorAll("[data-min]").forEach((b) => (b.onclick = () => { minutes = +b.dataset.min; load(); }));
  page.redraw = () => load();
  S.timers.push(setInterval(load, 10000));
  load();
  box.scrollIntoView({ behavior: "smooth", block: "nearest" });
}

// ---------------------------------------------------------------- insights on service pages

/** The Dashboard's Insights tile (panels.js keeps P.insights fresh). */
function insightTile() {
  const r = typeof P !== "undefined" && P.insights;
  if (!r || !r.generated) return "";
  const open = (r.insights || []).filter((i) => !i.dismissed);
  const checks = open.filter((i) => i.level === "warn").length;
  return `<a class="kpi kpi-link ${checks ? "warn" : ""}" href="#/insights"><span class="k">Insights</span>
    <span class="n">${open.length}</span><span class="s">${checks ? `${checks} to check` : open.length ? "suggestions" : "nothing to suggest"}</span></a>`;
}

const INSIGHT_LEVEL = { warn: ["Check", "pn-sev pn-sev-high"], suggest: ["Suggestion", "pn-sev pn-sev-medium"], info: ["Note", "pn-sev"] };

/** Open insights about one service (empty if none or on error). */
async function serviceInsights(id) {
  try {
    const r = await api("GET", "/api/insights");
    return (r.insights || []).filter((i) => i.service === id && !i.dismissed);
  } catch { return []; }
}

function insightStrip(list) {
  if (!list.length) return "";
  return `<div class="panel pad ins-strip"><div class="row"><b>${list.length} insight${list.length > 1 ? "s" : ""}</b><span class="spacer"></span><a href="#/insights">All insights</a></div>
    <ul>${list.map((i, k) => {
      const [lab, cls] = INSIGHT_LEVEL[i.level] || INSIGHT_LEVEL.info;
      return `<li><span class="${cls}">${lab}</span> <span>${esc(i.title)}.</span> <span class="muted">${esc(i.suggestion)}</span>
        ${i.fix && can("admin") ? `<button class="small" data-fix="${k}">Apply…</button>` : ""}</li>`;
    }).join("")}</ul></div>`;
}

/** Make an insight's change in a copy of a service definition. */
function applyFix(def, ins) {
  const d = JSON.parse(JSON.stringify(def));
  const f = ins.fix || {};
  if (f.setting) (d.settings ||= {})[f.setting] = f.value;
  if (f.history) {
    const t = (d.tags || []).find((x) => x.name === ins.tag);
    if (t) t.history = f.history;
  }
  return d;
}

/** Open the service's Settings with the insight's change filled in. */
function startApply(ins) {
  S.pendingFix = ins;
  const target = `#/s/${encodeURIComponent(ins.service)}/definition`;
  if (location.hash === target) route(); else location.hash = target;
}

async function definitionTab(svc, body, m) {
  const agents = await api("GET", "/api/agents").catch(() => []);
  // An insight's Apply lands here with its change already made in the form.
  let def = svc.definition, note = "";
  const fix = S.pendingFix;
  if (fix && fix.service === svc.id) {
    S.pendingFix = null;
    def = applyFix(def, fix);
    note = `<div class="msg ok"><b>Pre-filled from an insight:</b> ${esc(fix.suggestion)}\nReview the change in the form below, then save. Nothing has changed yet.</div>`;
  }
  body.innerHTML = `<div class="tabbody b-edit">${note}<p class="muted">Saving restarts the service with the new settings.</p><div id="builder"></div></div>`;
  serviceBuilder(document.getElementById("builder"), {
    def, editing: svc.id, agents,
    onSaved: (s) => { location.hash = `#/s/${s.id}`; },
  });
}

const ACTION_CLASS = { error: "st-error", write: "st-degraded", program: "st-error", control: "st-degraded", login: "st-degraded" };

async function trafficTab(svc, body, m) {
  const proto = { modbus: "Modbus", enip: "EtherNet/IP", s7: "S7", opcua: "OPC UA", mqtt: "MQTT" };
  const time = (t) => esc(new Date(t).toLocaleString([], { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit", second: "2-digit" }));
  const load = async () => {
    const r = await api("GET", `/api/services/${svc.id}/monitor`);
    const counts = (c) => Object.entries(c).map(([k, v]) => `${esc(k)} ${v}`).join(" · ");
    body.innerHTML = `<div class="panel pad tabbody">
      <h3>Events</h3>
      <p class="muted">Writes, program transfers, run/stop, logins, errors, and talkers first seen after the learning period. Repeats within a minute are counted, not listed.</p>
      <div class="scroll"><table><thead><tr><th>Time</th><th>Client</th><th>Device</th><th>Protocol</th><th>What</th></tr></thead><tbody>
      ${r.events.length ? r.events.slice(0, 200).map((e) => `<tr>
        <td class="detail">${time(e.ts)}</td><td class="mono">${esc(e.client)}</td><td class="mono">${esc(e.server)}</td>
        <td>${esc(proto[e.protocol] || e.protocol)}</td>
        <td><span class="${ACTION_CLASS[e.action] || ""}"><span class="dot"></span>${esc(e.action)}</span> ${esc(e.what)}${e.new_talker ? ` <span class="tag">new talker</span>` : ""}</td></tr>`).join("")
        : `<tr><td colspan="5" class="muted">No events yet.</td></tr>`}
      </tbody></table></div>
      ${(r.conflicts || []).length ? `<div class="msg err">${r.conflicts.map((c) => `Address ${esc(c.ip)} is used by ${c.macs.length} network cards: ${esc(c.macs.join(", "))}`).join("\n")}</div>` : ""}
      <h3>Talkers</h3>
      <div class="scroll"><table><thead><tr><th>Client</th><th>Device</th><th>Protocol</th><th>Seen</th><th>Requests</th><th>Response</th><th>Link</th><th>Last</th></tr></thead><tbody>
      ${r.talkers.length ? r.talkers.map((t) => `<tr>
        <td class="mono">${esc(t.client)}</td><td class="mono">${esc(t.server)}</td><td>${esc(proto[t.protocol] || t.protocol)}</td>
        <td class="detail">${time(t.first_seen)} → ${time(t.last_seen)}</td><td class="detail">${counts(t.counts)}</td>
        <td class="detail">${t.latency_p50_ms != null ? `${t.latency_p50_ms.toFixed(0)} / ${t.latency_p95_ms.toFixed(0)} ms` : "–"}${t.timeouts ? ` · ${t.timeouts} unanswered` : ""}</td>
        <td class="detail">${t.connections} conn · ${(t.bytes_up / 1e3 + t.bytes_down / 1e3).toFixed(0)} kB${t.retransmits ? ` · ${t.retransmits} resent` : ""}</td>
        <td class="detail">${esc(t.last)}</td></tr>`).join("")
        : `<tr><td colspan="8" class="muted">Nothing seen yet.</td></tr>`}
      </tbody></table></div></div>`;
  };
  load().catch((e) => flash(m, e.message));
  S.timers.push(setInterval(() => load().catch(() => {}), 3000));
}

async function certsTab(svc, body, m) {
  const load = async () => {
    const r = await api("GET", `/api/services/${svc.id}/certs`);
    body.innerHTML = `<div class="panel pad tabbody">
      <p class="muted">${svc.mode === "server" ? "Client certificates this server has seen." : "Server certificates this client has seen."}
        New ones arrive as rejected; trust one to let it connect. This service's own certificate thumbprint:
        <span class="mono">${esc(r.own_thumbprint || "not created yet (start the service once)")}</span></p>
      <div class="scroll"><table><thead><tr><th>Certificate</th><th>Thumbprint</th><th>State</th><th></th></tr></thead><tbody>
      ${r.certificates.length ? r.certificates.map((c) => `<tr data-f="${esc(c.file)}">
        <td>${esc(c.common_name || c.file)}</td><td class="mono detail">${esc(c.thumbprint)}</td>
        <td>${c.trusted ? `<span class="st-running"><span class="dot"></span>trusted</span>` : `<span class="st-degraded"><span class="dot"></span>rejected</span>`}</td>
        <td class="row">${c.trusted ? `<button class="small" data-a="reject">Reject</button>` : `<button class="small primary" data-a="trust">Trust</button>`}
          <button class="small danger" data-a="delete">Delete</button></td></tr>`).join("")
        : `<tr><td colspan="4" class="muted">None yet.</td></tr>`}
      </tbody></table></div></div>`;
    body.querySelectorAll("[data-a]").forEach((b) => (b.onclick = async () => {
      const f = b.closest("tr").dataset.f;
      try { await api("POST", `/api/services/${svc.id}/certs/${encodeURIComponent(f)}/${b.dataset.a}`); load(); }
      catch (e) { flash(m, e.message); }
    }));
  };
  load().catch((e) => flash(m, e.message));
}

// ---------------------------------------------------------------- agents

async function agentsPage() {
  clearPage();
  shell("agents", `
    <div class="row"><div><h1>Agents</h1>
      <p class="sub">An edge agent runs services on a plant network and dials out to this Cowpoke, so the plant needs no inbound firewall rules. A pool is a group of worker containers that share one token: Cowpoke spreads the pool's services over them and moves them when one stops.</p></div></div>
    <div id="m"></div>
    <div id="newtoken"></div>
    <div class="agents" id="list"><div class="panel pad muted">Loading…</div></div>
    ${can("admin") ? `
    <h2>Add an agent</h2>
    <form class="panel pad row" id="add">
      <label>Id <input name="id" class="mono" required pattern="[a-z0-9_\\-]{1,64}" placeholder="plant-1" title="a-z, 0-9, - and _"></label>
      <label>Name <input name="name" placeholder="Plant 1"></label>
      <label class="check"><input type="checkbox" name="pool"> Pool of workers</label>
      <button class="primary">Create agent</button>
    </form>` : ""}`);
  const m = document.getElementById("m");

  const showToken = (id, token, pool) => {
    const hub = location.origin;
    const cmd = pool
      ? `docker run -d --restart unless-stopped --network host \\\n  -v cowpoke-worker:/data \\\n  -e COWPOKE_HUB=${hub} \\\n  -e COWPOKE_AGENT_TOKEN=${token} \\\n  -e COWPOKE_NODE=worker-1 \\\n  cowpoke agent`
      : `docker run -d --name cowpoke-agent --restart unless-stopped --network host \\\n  -v cowpoke-agent:/data \\\n  -e COWPOKE_HUB=${hub} \\\n  -e COWPOKE_AGENT_TOKEN=${token} \\\n  cowpoke agent`;
    document.getElementById("newtoken").innerHTML = `
      <div class="panel pad token-box">
        <div class="row"><b>Token for <span class="mono">${esc(id)}</span></b><span class="spacer"></span><button class="small" id="hide">Done</button></div>
        <p class="warn-text">Copy it now. Cowpoke keeps only a hash, so it can't show this token again.</p>
        <div class="copyrow"><code id="tok">${esc(token)}</code><button class="small" data-copy="tok">Copy</button></div>
        <p class="muted">${pool ? "Start as many workers as you like with this token, each with its own <span class=\"mono\">COWPOKE_NODE</span> (or let it default to the container's hostname):" : "Start the agent on the plant network:"}</p>
        <div class="copyrow"><pre id="cmd">${esc(cmd)}</pre><button class="small" data-copy="cmd">Copy</button></div>
        <p class="muted">Then put <span class="mono">agent: ${esc(id)}</span> in each service that should run there.</p>
      </div>`;
    document.getElementById("hide").onclick = () => (document.getElementById("newtoken").innerHTML = "");
    document.querySelectorAll("[data-copy]").forEach((b) => (b.onclick = async () => {
      const el = document.getElementById(b.dataset.copy);
      try { await navigator.clipboard.writeText(el.textContent); b.textContent = "Copied"; }
      catch (e) { const r = document.createRange(); r.selectNodeContents(el); getSelection().removeAllRanges(); getSelection().addRange(r); b.textContent = "Press ⌘C"; }
    }));
  };

  const load = async () => {
    const agents = await api("GET", "/api/agents");
    const list = document.getElementById("list");
    if (!list) return;
    list.innerHTML = agents.length ? agents.map((a) => `
      <div class="panel agent ${a.online ? "on" : "off"}" data-id="${esc(a.id)}">
        <div class="agent-h">
          <span class="${a.online ? "st-running" : "st-degraded"}"><span class="dot"></span></span>
          <b>${esc(a.name)}</b><span class="tag">${esc(a.id)}</span>${a.pool ? `<span class="badge">pool</span>` : ""}<span class="spacer"></span>
          <span class="badge">${a.online ? "online" : "offline"}</span>
        </div>
        ${a.pool ? `<dl class="agent-d">
          <div><dt>Workers</dt><dd>${a.members.length}</dd></div>
          <div><dt>Services</dt><dd>${a.services ? `<a href="#/services">${a.services}</a>` : "0"}</dd></div>
          ${a.members.map((w) => `<div><dt class="mono">${esc(w.node)}</dt><dd>${w.services.length ? w.services.map((s) => `<span class="tag">${esc(s)}</span>`).join(" ") : `<span class="muted">idle</span>`}</dd></div>`).join("")}
        </dl>` : `<dl class="agent-d">
          <div><dt>Host</dt><dd class="mono">${esc(a.hostname || "—")}</dd></div>
          <div><dt>Version</dt><dd class="mono">${esc(a.version || "—")}</dd></div>
          <div><dt>${a.online ? "Connected" : "Last seen"}</dt><dd>${esc(a.online ? ago(a.connected_since) : a.last_seen ? ago(a.last_seen) : "never")}</dd></div>
          <div><dt>Services</dt><dd>${a.services ? `<a href="#/services">${a.services}</a>` : "0"}</dd></div>
        </dl>`}
        ${can("admin") ? `<div class="row agent-a">${a.pool ? `<button class="small" data-rebalance>Rebalance</button>` : ""}<button class="small" data-rotate>New token</button><button class="small danger" data-del>Delete</button></div>` : ""}
      </div>`).join("")
      : `<div class="panel pad empty"><b>No agents yet.</b><p class="muted">${can("admin") ? "Add one below, then start it on the plant network with the command Cowpoke gives you." : "An admin can add one."}</p></div>`;
    list.querySelectorAll("[data-rebalance]").forEach((b) => (b.onclick = async () => {
      const id = b.closest("[data-id]").dataset.id;
      try { const r = await api("POST", `/api/agents/${encodeURIComponent(id)}/rebalance`); flash(m, `${r.moved} service${r.moved === 1 ? "" : "s"} moved.`); load(); }
      catch (e) { flash(m, e.message); }
    }));
    list.querySelectorAll("[data-rotate]").forEach((b) => (b.onclick = async () => {
      const id = b.closest("[data-id]").dataset.id;
      if (!(await askConfirm(`Make a new token for ${id}? The agent disconnects until it's restarted with the new token.`))) return;
      try { const r = await api("POST", `/api/agents/${encodeURIComponent(id)}/token`); showToken(r.id, r.token, r.pool); load(); }
      catch (e) { flash(m, e.message); }
    }));
    list.querySelectorAll("[data-del]").forEach((b) => (b.onclick = async () => {
      const id = b.closest("[data-id]").dataset.id;
      if (!(await askConfirm(`Delete agent ${id}? It disconnects and its token stops working.`))) return;
      try { await api("DELETE", `/api/agents/${encodeURIComponent(id)}`); flash(m, ""); load(); }
      catch (e) { flash(m, e.message); }
    }));
  };

  const f = document.getElementById("add");
  if (f) f.onsubmit = async (ev) => {
    ev.preventDefault();
    try {
      const r = await api("POST", "/api/agents", { id: f.elements.namedItem("id").value.trim(), name: f.elements.namedItem("name").value.trim(), pool: f.elements.namedItem("pool").checked });
      f.reset();
      flash(m, "");
      showToken(r.id, r.token, r.pool);
      load();
    } catch (e) { flash(m, e.message); }
  };
  S.timers.push(setInterval(() => load().catch(() => {}), 3000));
  load().catch((e) => flash(m, e.message));
}

// ---------------------------------------------------------------- users

async function usersPage() {
  clearPage();
  if (!can("admin")) return (location.hash = "#/");
  shell("users", `<h1>Users</h1>
    <p class="sub">Viewers read everything. Operators also write tag values and start or stop services. Admins also edit services, users and certificates.</p>
    <div id="m"></div>
    <div class="panel scroll"><table><thead><tr><th>User</th><th>Role</th><th>New password</th><th></th></tr></thead><tbody id="rows"></tbody></table></div>
    <h2>Add a user</h2>
    <form class="panel pad row" id="add">
      <label>Username <input name="u" required></label>
      <label>Password <input name="p" type="password" minlength="8" required></label>
      <label>Role ${roleRadios("new", "viewer")}</label>
      <button class="primary">Add</button>
    </form>`);
  const m = document.getElementById("m");
  const load = async () => {
    const users = await api("GET", "/api/users");
    document.getElementById("rows").innerHTML = users.map((u) => `
      <tr data-u="${esc(u.username)}"><td class="mono">${esc(u.username)}</td>
      <td>${roleRadios(u.username, u.role)}</td>
      <td><input type="password" class="pw" minlength="8" placeholder="unchanged" aria-label="New password for ${esc(u.username)}"></td>
      <td class="row"><button class="small" data-save>Save</button><button class="small danger" data-del>Delete</button></td></tr>`).join("");
    document.querySelectorAll("tr[data-u]").forEach((tr) => {
      const u = tr.dataset.u;
      tr.querySelector("[data-save]").onclick = async () => {
        const role = tr.querySelector("input[type=radio]:checked").value;
        const pw = tr.querySelector(".pw").value;
        try { await api("PUT", `/api/users/${encodeURIComponent(u)}`, { role, password: pw || null }); flash(m, `Saved ${u}.`, "ok"); load(); }
        catch (e) { flash(m, e.message); }
      };
      tr.querySelector("[data-del]").onclick = async () => {
        if (!(await askConfirm(`Delete ${u}?`))) return;
        try { await api("DELETE", `/api/users/${encodeURIComponent(u)}`); load(); } catch (e) { flash(m, e.message); }
      };
    });
  };
  const f = document.getElementById("add");
  f.onsubmit = async (ev) => {
    ev.preventDefault();
    const role = f.querySelector("input[type=radio]:checked").value;
    try { await api("PUT", `/api/users/${encodeURIComponent(f.u.value)}`, { role, password: f.p.value }); f.reset(); flash(m, "User added.", "ok"); load(); }
    catch (e) { flash(m, e.message); }
  };
  load().catch((e) => flash(m, e.message));
}

// Radio buttons, not a native <select> (DESIGN.md: never the OS menu).
function roleRadios(name, current) {
  return `<span class="row">${["viewer", "operator", "admin"].map((r) =>
    `<label class="row" style="display:flex;gap:4px"><input type="radio" name="role-${esc(name)}" value="${r}" ${r === current ? "checked" : ""}>${r}</label>`).join("")}</span>`;
}

// ---------------------------------------------------------------- settings

async function settingsPage() {
  clearPage();
  shell("settings", `<h1>Settings</h1><div id="m"></div>
    <h2>Appearance</h2>
    <div class="panel pad" id="look"></div>
    <h2>Your password</h2>
    <form class="panel pad row" id="pw">
      <label>New password <input name="p" type="password" minlength="8" autocomplete="new-password" required></label>
      <button class="primary">Change</button>
    </form>
    ${can("admin") ? `
    <h2>Configuration</h2>
    <div class="panel pad">
      <p class="muted">Every service lives in <span class="mono">cowpoke.yaml</span>. Download it to back it up or move it to another Cowpoke; importing replaces all services.</p>
      <div class="row"><a class="btn" href="/api/config" download="cowpoke.yaml">Download cowpoke.yaml</a>
      <label class="btn">Import…<input type="file" id="imp" accept=".yaml,.yml" hidden></label></div>
    </div>` : ""}
    <h2>About</h2>
    <div class="panel pad" id="about"><p class="muted">Cowpoke by Ohmstead. Open source under the MIT License.</p></div>`);
  api("GET", "/api/about").then((a) => {
    const src = a.source
      ? `Source code: <a href="${esc(a.source)}">${esc(a.source)}</a>.`
      : can("admin") ? `Set <span class="mono">COWPOKE_SOURCE_URL</span> to link this copy's source code here.` : "";
    document.getElementById("about").innerHTML = `<p class="muted">Cowpoke ${esc(a.version)} by Ohmstead. Open source under the MIT License. ${src}</p>`;
  }).catch(() => {});
  drawAppearance(document.getElementById("look"));
  const m = document.getElementById("m");
  const f = document.getElementById("pw");
  f.onsubmit = async (ev) => {
    ev.preventDefault();
    try { await api("PUT", `/api/users/${encodeURIComponent(S.me.username)}`, { password: f.p.value }); f.reset(); flash(m, "Password changed.", "ok"); }
    catch (e) { flash(m, e.message); }
  };
  const imp = document.getElementById("imp");
  if (imp) imp.onchange = async () => {
    const file = imp.files[0];
    if (!file || !(await askConfirm(`Replace every service with the ones in ${file.name}?`))) return;
    try { await api("PUT", "/api/config", await file.text(), "yaml"); flash(m, "Imported.", "ok"); }
    catch (e) { flash(m, e.message); }
  };
}

/// Theme and font pickers (theme.js holds the lists). Radio rows, not a native <select>.
function drawAppearance(box) {
  const theme = currentTheme(), font = currentFont();
  const tui = THEMES[theme].tui;
  box.innerHTML = `
    <span class="pn-lbl">Theme</span>
    <div class="pick-list" role="radiogroup" aria-label="Theme">${Object.entries(THEMES).map(([k, t]) => `
      <button type="button" class="pick-opt ${k === theme ? "on" : ""}" role="radio" aria-checked="${k === theme}" data-theme-pick="${k}">
        <span>${k === theme ? "(•)" : "( )"} ${esc(t.label)}</span>
        <span class="swatch" aria-hidden="true">${t.sw.map((c) => `<i style="background:${c}"></i>`).join("")}</span>
      </button>`).join("")}
    </div>
    <span class="pn-lbl" style="margin-top:16px">Font</span>
    <div class="pick-list" role="radiogroup" aria-label="Font">${Object.entries(FONTS).map(([k, name]) => `
      <button type="button" class="pick-opt ${k === font ? "on" : ""}" role="radio" aria-checked="${k === font}" data-font-pick="${k}" style="font-family:'${name}',monospace">
        <span>${k === font ? "(•)" : "( )"} ${esc(name)}</span><span class="ex">PLC1:%IW4 → 0O 1lI</span>
      </button>`).join("")}
    </div>
    <p class="hint" style="margin:10px 0 0">${tui ? "The font is used everywhere in the terminal themes." : "The legacy themes use the font for code and values only."} Saved on this device.</p>`;
  box.querySelectorAll("[data-theme-pick]").forEach((b) => (b.onclick = () => {
    setTheme(b.dataset.themePick);
    drawAppearance(box);
    box.querySelector(`[data-theme-pick="${b.dataset.themePick}"]`).focus();
  }));
  box.querySelectorAll("[data-font-pick]").forEach((b) => (b.onclick = () => {
    setFont(b.dataset.fontPick);
    drawAppearance(box);
    box.querySelector(`[data-font-pick="${b.dataset.fontPick}"]`).focus();
  }));
}

// Charts draw in the theme's colors: redraw the page's charts when the theme changes (here or in another tab).
new MutationObserver(() => { if (S.page && S.page.redraw) S.page.redraw(); })
  .observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme", "style"] });

// ---------------------------------------------------------------- router

async function route() {
  if (!S.me) {
    try { S.me = await api("GET", "/api/me"); } catch (e) { S.me = null; }
  }
  if (!S.me) return loginPage();
  connectEvents();
  const parts = location.hash.replace(/^#\/?/, "").split("/").map(decodeURIComponent);
  if (parts[0] === "s" && parts[1]) return servicePage(parts[1], parts[2] || "tags");
  if (parts[0] === "new") return newPage();
  if (parts[0] === "users") return usersPage();
  if (parts[0] === "settings") return settingsPage();
  if (parts[0] === "services") return servicesPage();
  if (parts[0] === "agents") return agentsPage();
  if (typeof panelsRoute === "function" && panelsRoute(parts)) return;
  return dashboardPage();
}

window.addEventListener("hashchange", route);
route();
