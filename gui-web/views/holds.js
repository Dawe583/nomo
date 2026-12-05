window.NOMO_VIEWS = window.NOMO_VIEWS || {};
window.NOMO_VIEWS.holds = function (root) {
  var F = window.NOMO_FIXTURES;
  var H = window.NOMO_HTML;
  var esc = H.esc;
  var tone = H.toneClass;
  var wrap = document.createElement("div");
  wrap.className = "section";

  var focus = false;   // focus mode: one pending hold at a time
  var byRisk = false;  // sort: R3 first, then blast radius descending
  var focusIdx = 0;    // position in focus mode
  var listSel = 0;     // selection highlight position in list mode
  var keyHandler = null;
  var ticker = null;

  function fmtAge(sec) {
    var m = Math.floor(sec / 60);
    var s = sec % 60;
    return (m < 10 ? "0" + m : m) + ":" + (s < 10 ? "0" + s : s);
  }

  function tick() {
    var now = Date.now();
    wrap.querySelectorAll("[data-age]").forEach(function (el) {
      var h = F.holds.find(function (x) { return x.id === el.getAttribute("data-age"); });
      if (!h || h._base == null) return;
      var sec = Math.floor((now - h._base) / 1000);
      el.textContent = fmtAge(sec) + " / SLA " + fmtAge(h.slaSec || 120);
      var meter = null;
      wrap.querySelectorAll("[data-sla]").forEach(function (el) {
        if (el.getAttribute("data-sla") === h.id) meter = el;
      });
      if (meter) {
        var pct = Math.min(100, Math.round(sec / (h.slaSec || 120) * 100));
        meter.style.width = pct + "%";
        meter.style.background = sec > (h.slaSec || 120) ? "var(--red)" : "var(--accent)";
      }
    });
  }

  function pendingList() {
    var p = F.holds.filter(function (h) { return h.status === "pending"; });
    if (!byRisk) return p;
    return p.slice().sort(function (a, b) {
      var ra = parseInt(String(a.cls).replace("R", ""), 10) || 0;
      var rb = parseInt(String(b.cls).replace("R", ""), 10) || 0;
      if (ra !== rb) return rb - ra;              // R3 first
      return (b.blast || 0) - (a.blast || 0);     // then blast desc
    });
  }

  function holdCard(h, selected) {
    if (h._base == null) h._base = Date.now() - ((h.ageSec || 0) * 1000);
    var style = "margin-bottom:16px";
    if (selected) style += ";outline:2px solid var(--accent);outline-offset:2px";
    var notify = (h.notify || ["cli"]).map(function (n) { return "<span class='key-badge'>" + esc(n) + "</span>"; }).join(" ");
    return "<div class='card hold-card' style='" + style + "'><b>" + esc(h.id) + "</b> " +
      "<span class='mono'>" + esc(h.tool) + " " + esc(h.target) + "</span> " +
      "<span class='badge-" + tone(h.cls) + "'>" + esc(h.cls) + "</span>" +
      "<p>" + esc(h.reason) + " Requested " + esc(h.requested) + ", blast radius " + esc(h.blast) + ".</p>" +
      "<p class='muted small'>plan: " + esc(h.plan || "none") + "</p>" +
      "<p class='muted small'>waiting <span class='mono' data-age='" + esc(h.id) + "'></span> " + notify + "</p>" +
      "<div class='meter'><span data-sla='" + esc(h.id) + "' style='width:0%'></span></div>" +
      "<div class='cta-row'><button class='btn-primary btn-small' data-a='approve' data-id='" + esc(h.id) + "'>Approve</button>" +
      "<button class='btn-ghost btn-small' data-a='refuse' data-id='" + esc(h.id) + "'>Refuse</button></div></div>";
  }

  function decide(id, action) {
    var h = F.holds.find(function (x) { return x.id === id; });
    if (!h || h.status !== "pending") return;
    h.status = action + "d";
    if (window.NOMO_TOAST) window.NOMO_TOAST(h.id + " " + h.status);
    paint();
  }

  function currentHold() {
    var p = pendingList();
    if (!p.length) return null;
    var i = focus ? focusIdx : listSel;
    if (i >= p.length) i = p.length - 1;
    if (i < 0) i = 0;
    return p[i];
  }

  function paint() {
    var pending = pendingList();
    var decided = F.holds.filter(function (h) { return h.status !== "pending"; });
    if (focusIdx >= pending.length) focusIdx = pending.length - 1;
    if (focusIdx < 0) focusIdx = 0;
    if (listSel >= pending.length) listSel = pending.length - 1;
    if (listSel < 0) listSel = 0;

    var html = "<h2>Holds</h2><p class='muted'>Version one holds block the agent until decided.</p>";
    html += "<div class='toolbar'>" +
      "<button class='btn-pearl btn-small' id='holds-focus'>Focus mode " + (focus ? "on" : "off") + "</button>" +
      "<button class='btn-pearl btn-small' id='holds-risk'>Sort by risk " + (byRisk ? "on" : "off") + "</button>" +
      "<span class='muted small'>j k move, a approve, d refuse</span></div>";

    if (pending.length === 0) {
      html += "<div class='card'>Queue is clear. New holds will appear here.</div>";
    } else if (focus) {
      html += "<p class='small muted'>Hold " + (focusIdx + 1) + " of " + pending.length + "</p>";
      html += "<div class='toolbar'>" +
        "<button class='btn-pearl btn-small' id='holds-prev'>Prev</button>" +
        "<button class='btn-pearl btn-small' id='holds-next'>Next</button></div>";
      html += holdCard(pending[focusIdx], true);
    } else {
      html += pending.map(function (h, idx) { return holdCard(h, idx === listSel); }).join("");
    }

    if (decided.length > 0) {
      html += "<h3>Decided</h3>" + decided.map(function (h) {
        return "<div class='card' style='margin-bottom:12px'><span class='mono'>" + esc(h.id) + "</span> " + esc(h.status) + "</div>";
      }).join("");
    }
    wrap.innerHTML = html;

    wrap.querySelectorAll("button[data-a]").forEach(function (b) {
      b.onclick = function () { decide(b.getAttribute("data-id"), b.getAttribute("data-a")); };
    });
    var fbtn = wrap.querySelector("#holds-focus");
    if (fbtn) fbtn.onclick = function () { focus = !focus; paint(); };
    var rbtn = wrap.querySelector("#holds-risk");
    if (rbtn) rbtn.onclick = function () { byRisk = !byRisk; paint(); };
    var prev = wrap.querySelector("#holds-prev");
    if (prev) prev.onclick = function () {
      var n = pendingList().length;
      focusIdx = (focusIdx - 1 + n) % n;
      paint();
    };
    var next = wrap.querySelector("#holds-next");
    if (next) next.onclick = function () {
      var n = pendingList().length;
      focusIdx = (focusIdx + 1) % n;
      paint();
    };
  }

  // Keyboard: register on render, always remove a previous listener first.
  if (window.NOMO_HOLDS_CLEANUP) window.NOMO_HOLDS_CLEANUP();
  keyHandler = function (e) {
    var pal = document.getElementById("palette");
    if (pal && !pal.hidden) return;
    var t = document.activeElement;
    if (t && (t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.tagName === "SELECT")) return;
    var k = e.key;
    if (k === "j" || k === "k") {
      var p = pendingList();
      if (!p.length) return;
      e.preventDefault();
      var n = p.length;
      if (focus) {
        focusIdx = k === "j" ? (focusIdx + 1) % n : (focusIdx - 1 + n) % n;
      } else {
        listSel = k === "j" ? (listSel + 1) % n : (listSel - 1 + n) % n;
      }
      paint();
    } else if (k === "a" || k === "d") {
      var h = currentHold();
      if (!h) return;
      e.preventDefault();
      decide(h.id, k === "a" ? "approve" : "refuse");
    }
  };
  document.addEventListener("keydown", keyHandler);
  window.NOMO_HOLDS_CLEANUP = function () {
    document.removeEventListener("keydown", keyHandler);
    if (ticker) clearInterval(ticker);
    ticker = null;
    keyHandler = null;
    window.NOMO_HOLDS_CLEANUP = null;
  };

  paint();
  root.appendChild(wrap);
  tick();
  var reduceMotion = window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  if (!reduceMotion) ticker = setInterval(function () {
    if (document.body.contains(wrap)) tick();
  }, 1000);
};
