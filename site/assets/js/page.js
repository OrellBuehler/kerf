/* Everything on the page below the hero. Each block looks for its own section and leaves the
   static page alone when something it needs is missing. */
(function () {
  "use strict";
  var calm = matchMedia("(prefers-reduced-motion: reduce)").matches;

  /* The bar turns solid once the footage is behind it, and the amber field parts as it scrolls. */
  var nav = document.querySelector("[data-nav]"), kerf = document.querySelector("[data-kerf]"), queued = false;
  function onScroll() {
    queued = false;
    nav.classList.toggle("solid", scrollY > 40);
    if (!kerf || calm) return;
    var r = kerf.getBoundingClientRect(), run = r.height - innerHeight;
    if (r.bottom < 0 || r.top > innerHeight) return;
    var done = Math.max(0, Math.min(1, -r.top / run));
    var q = Math.max(0, Math.min(1, (done - 0.12) / 0.14)), p = Math.max(0, Math.min(1, (done - 0.3) / 0.45));
    kerf.style.setProperty("--q", q);
    kerf.style.setProperty("--p", p * p * (3 - 2 * p));
  }
  function ask() { if (!queued) { queued = true; requestAnimationFrame(onScroll); } }
  addEventListener("scroll", ask, { passive: true });
  addEventListener("resize", ask);
  onScroll();

  var wipe = document.querySelector("[data-wipe]");
  if (wipe) wipe.querySelector("input").addEventListener("input", function () {
    wipe.style.setProperty("--w", this.value + "%");
  });

  /* The transcript: a cut line is skipped when the narration plays. */
  var words = document.querySelector("[data-words]");
  if (words) (function () {
    var D = JSON.parse(document.getElementById("words-data").textContent);
    var says = [].slice.call(words.querySelectorAll(".say"));
    var canvas = words.querySelector("canvas"), out = words.querySelector("output"), btn = words.querySelector("[data-w-play]");
    var audio = null, raf = 0;
    says.forEach(function (b) { b._s = +b.dataset.start; b._e = +b.dataset.end; });
    // A line owns the pause after it, so cutting one closes that too.
    says.forEach(function (b, i) { b._to = says[i + 1] ? says[i + 1]._s : D.duration; });
    function isCut(b) { return b.getAttribute("aria-pressed") === "true"; }
    function left() { return says.reduce(function (n, b) { return n + (isCut(b) ? 0 : b._to - b._s); }, 0); }
    function draw() {
      var w = canvas.clientWidth, h = canvas.clientHeight, dpr = Math.min(devicePixelRatio || 1, 2), g = canvas.getContext("2d");
      canvas.width = w * dpr;
      canvas.height = h * dpr;
      g.scale(dpr, dpr);
      var k = w / D.duration, x = 0, now = audio ? audio.currentTime : -1;
      says.forEach(function (b) {
        if (isCut(b)) return;
        for (var px = 0; px < (b._to - b._s) * k - 2; px += 4) {
          var at = b._s + px / k, v = D.peaks[Math.floor((at / D.duration) * D.peaks.length)] || 0;
          var bar = Math.max(2, (v / 100) * h);
          g.fillStyle = audio && !audio.paused && at <= now ? "#c07c10" : "#0b0e12";
          g.fillRect(x + px, (h - bar) / 2, 2.5, bar);
        }
        x += (b._to - b._s) * k;
      });
      out.value = left().toFixed(1) + " s";
    }
    function stop() {
      cancelAnimationFrame(raf);
      if (audio) { audio.pause(); audio.currentTime = 0; }
      btn.textContent = "Play it";
      says.forEach(function (b) { b.classList.remove("now"); });
      draw();
    }
    function follow() {
      var at = audio.currentTime, live = says.filter(function (b) { return at >= b._s && at < b._to; })[0];
      if (live && isCut(live)) {
        var next = says.slice(says.indexOf(live)).filter(function (b) { return !isCut(b); })[0];
        if (!next) return stop();
        audio.currentTime = next._s;
        live = next;
      }
      says.forEach(function (b) { b.classList.toggle("now", b === live && at < b._e); });
      if (audio.ended) return stop();
      draw();
      raf = requestAnimationFrame(follow);
    }
    says.forEach(function (b) {
      b.addEventListener("click", function () {
        b.setAttribute("aria-pressed", !isCut(b));
        draw();
      });
    });
    btn.hidden = false;
    btn.addEventListener("click", function () {
      if (audio && !audio.paused) return stop();
      if (!left()) return;
      audio = audio || new Audio(words.dataset.audio);
      audio.play().then(function () { btn.textContent = "Stop"; follow(); }, stop);
    });
    addEventListener("resize", draw);
    draw();
  })();

  /* One small video, drawn into each delivery shape while it is on screen. */
  var frames = document.querySelector("[data-frames]");
  if (frames && !calm && !(navigator.connection && navigator.connection.saveData)) (function () {
    var v = null, on = false, canvases = [].slice.call(frames.querySelectorAll("canvas"));
    function paint() {
      if (!on) return;
      if (v.readyState >= 2) canvases.forEach(function (c) {
        var w = Math.round(c.clientWidth * Math.min(devicePixelRatio || 1, 1.5)), h = Math.round((w * c.clientHeight) / c.clientWidth);
        if (c.width !== w || c.height !== h) { c.width = w; c.height = h; }
        var k = Math.max(w / v.videoWidth, h / v.videoHeight), dw = v.videoWidth * k, dh = v.videoHeight * k;
        c.getContext("2d").drawImage(v, (w - dw) / 2, (h - dh) / 2, dw, dh);
      });
      requestAnimationFrame(paint);
    }
    new IntersectionObserver(function (e) {
      var now = e[0].isIntersecting;
      if (now === on) return;
      on = now;
      if (on && !v) {
        v = document.createElement("video");
        v.muted = v.loop = v.playsInline = true;
        v.src = frames.dataset.src;
      }
      if (on) { v.play().catch(function () {}); paint(); } else if (v) v.pause();
    }, { rootMargin: "100px" }).observe(frames);
  })();

  /* Tabs, per the ARIA pattern. Without this script every panel is open. */
  document.querySelectorAll("[data-tabs]").forEach(function (box) {
    var tabs = [].slice.call(box.querySelectorAll("[role=tab]"));
    function pick(tab, focus) {
      tabs.forEach(function (x) {
        var me = x === tab;
        x.setAttribute("aria-selected", me);
        x.tabIndex = me ? 0 : -1;
        document.getElementById(x.getAttribute("aria-controls")).hidden = !me;
      });
      if (focus) tab.focus();
    }
    tabs.forEach(function (x, i) {
      x.addEventListener("click", function () { pick(x); });
      x.addEventListener("keydown", function (e) {
        var d = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
        if (d) { e.preventDefault(); pick(tabs[(i + d + tabs.length) % tabs.length], true); }
      });
    });
    pick(tabs[0]);
    if (navigator.clipboard) box.querySelectorAll("pre").forEach(function (pre) {
      var b = document.createElement("button");
      b.type = "button";
      b.className = "copy";
      b.textContent = "Copy";
      b.addEventListener("click", function () {
        navigator.clipboard.writeText(pre.textContent).then(function () {
          b.textContent = "Copied";
          setTimeout(function () { b.textContent = "Copy"; }, 1600);
        });
      });
      pre.before(b);
    });
  });

  var wall = document.querySelector("[data-wall]"), more = document.querySelector("[data-wall-more]");
  if (wall && more) {
    wall.classList.add("shut");
    more.hidden = false;
    more.addEventListener("click", function () { wall.classList.remove("shut"); more.hidden = true; });
  }
})();
