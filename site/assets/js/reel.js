/* The hero's timeline: five shots, one music track, a playhead, and four requests an agent
   answers with a proposal. The rules are Kerf's own (a cut closes its gap, cuts snap to the
   nearest beat within half a beat, an agent's edit waits for Apply), the agent is scripted.
   A clip is {id, src, in, out, max}: a range of a source, in seconds. Clips sit end to end. */
(function () {
  "use strict";
  var hero = document.querySelector("[data-reel]");
  if (!hero) return;
  var DATA = JSON.parse(document.getElementById("reel-data").textContent);
  var MEDIA = hero.getAttribute("data-media");
  var FPS = 24;
  var BEAT = 60 / DATA.bpm;
  var STRIP_FPS = 2;
  var STRIP_CELLS = 12;
  var calm = matchMedia("(prefers-reduced-motion: reduce)").matches;
  var saving = !!(navigator.connection && navigator.connection.saveData);

  function $(name) { return hero.querySelector("[data-r-" + name + "]"); }
  var lanes = $("lanes"), clipLane = $("clips"), titleLane = $("titles"), wave = $("wave"), ruler = $("ruler");
  var blade = $("blade"), tc = $("tc"), ask = $("ask"), title = $("title"), h1 = $("slice");
  var idle = ask.querySelector(".ask-idle"), run = ask.querySelector(".ask-run"), log = $("log");

  var videos = {}, strips = {};
  hero.querySelectorAll("video").forEach(function (v) {
    videos[v.getAttribute("data-r-src")] = v;
  });

  var nextId = 1;
  var state = {
    tall: false,
    title: null,
    clips: DATA.clips.map(function (c) {
      return { id: nextId++, src: c.src, in: c.in, out: c.out, max: c.max };
    })
  };
  var past = [];
  var pending = null; // the state an agent proposes, with marks on what it touches
  var selected = 0;
  var t = 0;
  var playing = false;
  var current = null;
  var base = length(state); // the timeline keeps its first scale, so a shorter cut reads shorter

  function copy(s) { return JSON.parse(JSON.stringify(s)); }
  function view() { return pending || state; }
  function length(s) {
    return s.clips.reduce(function (sum, c) { return sum + (c.gone ? 0 : c.out - c.in); }, 0);
  }
  function layout(s) {
    var at = 0;
    return s.clips.map(function (c) {
      var item = { clip: c, start: at, end: at + c.out - c.in };
      at = item.end;
      return item;
    });
  }
  function span(s) { return s.clips.reduce(function (sum, c) { return sum + c.out - c.in; }, 0); }
  function itemAt(items, time) {
    for (var i = 0; i < items.length; i++) if (time < items[i].end - 1e-6) return i;
    return items.length - 1;
  }
  function titleSpan(s) {
    if (!s.title) return null;
    var it = layout(s).filter(function (x) { return x.clip.src === s.title.on && !x.clip.gone; })[0];
    return it && { start: it.start + 0.4, end: Math.min(it.start + 4.4, it.end) };
  }

  /* ---------- drawing ---------- */
  var gutter = 0, width = 0, pps = 1, els = {};

  function measure() {
    var cs = getComputedStyle(lanes);
    gutter = parseFloat(cs.paddingLeft);
    width = lanes.clientWidth - gutter - parseFloat(cs.paddingRight);
    pps = width / Math.max(base, span(view()));
    // On a phone the requests sit under the timeline, so the picture ends where the timeline starts.
    var tl = $("tl"), under = hero.offsetHeight - tl.offsetTop;
    hero.style.setProperty("--mon-h", tl.offsetTop + "px");
    hero.style.setProperty("--tl-h", under + "px");
    hero.style.setProperty("--ask-h", under - tl.offsetHeight + "px");
    hero.style.setProperty("--lanes-h", lanes.offsetHeight + "px");
  }

  function thumbs(canvas, clip, w) {
    var strip = strips[clip.src];
    var h = clipLane.clientHeight, dpr = Math.min(devicePixelRatio || 1, 2);
    canvas.width = Math.ceil(w * dpr);
    canvas.height = Math.ceil(h * dpr);
    canvas.style.width = w + "px";
    if (!strip || !strip.naturalWidth) return;
    var g = canvas.getContext("2d"), cell = (h * 16) / 9;
    var cw = strip.naturalWidth / STRIP_CELLS;
    for (var x = 0; x < w; x += cell) {
      var i = Math.min(STRIP_CELLS - 1, Math.floor(Math.min(clip.in + (x + cell / 2) / pps, clip.out - 0.1) * STRIP_FPS));
      g.drawImage(strip, i * cw, 0, cw, strip.naturalHeight, x * dpr, 0, cell * dpr, h * dpr);
    }
  }

  function draw() {
    measure();
    var v = view(), items = layout(v), seen = {};
    items.forEach(function (it) {
      var c = it.clip, el = els[c.id];
      if (!el) {
        el = els[c.id] = document.createElement("div");
        el.className = "clip";
        el.dataset.id = c.id;
        el.appendChild(document.createElement("canvas"));
        el.appendChild(document.createElement("span"));
        clipLane.appendChild(el);
      }
      seen[c.id] = true;
      var w = Math.max(2, (it.end - it.start) * pps - 2);
      el.style.left = it.start * pps + "px";
      el.style.width = w + "px";
      el.classList.toggle("sel", c.id === selected);
      el.classList.toggle("gone", !!c.gone);
      el.classList.toggle("moved", !!c.moved);
      el.lastChild.textContent = c.src + ".mp4";
      thumbs(el.firstChild, c, w);
    });
    Object.keys(els).forEach(function (id) {
      if (!seen[id]) { els[id].remove(); delete els[id]; }
    });
    clipLane.querySelectorAll(".was").forEach(function (el) { el.remove(); });
    (v.was || []).forEach(function (at) {
      var el = document.createElement("div");
      el.className = "was";
      el.style.left = at * pps - 1 + "px";
      clipLane.appendChild(el);
    });
    titleLane.textContent = "";
    var ts = titleSpan(v);
    if (ts) {
      var el = document.createElement("div");
      el.className = "tclip" + (v.title.fresh ? " new" : "");
      el.style.left = ts.start * pps + "px";
      el.style.width = (ts.end - ts.start) * pps + "px";
      el.textContent = "First light";
      titleLane.appendChild(el);
    }
    hero.classList.toggle("is-tall", v.tall);
    drawRuler();
    drawWave();
    $("undo").disabled = !past.length || !!pending;
    $("del").disabled = !selected || !!pending || state.clips.length < 2;
    $("split").disabled = !!pending;
    lanes.setAttribute("aria-valuemax", Math.round(span(v)));
    place();
  }

  function drawRuler() {
    var html = "", total = width / pps;
    for (var b = 0; b * BEAT < Math.min(total, DATA.score); b++)
      html += (b % 4 ? "<i" : "<b") + ' style="left:' + b * BEAT * pps + 'px"></' + (b % 4 ? "i>" : "b>");
    var step = width < 600 ? 10 : 5;
    for (var s = 0; s < total - 1; s += step)
      html += '<span style="left:' + s * pps + 'px">0:' + (s < 10 ? "0" : "") + s + "</span>";
    ruler.innerHTML = html;
  }

  function drawWave() {
    var w = Math.max(1, Math.min(length(view()), DATA.score) * pps), h = wave.parentNode.clientHeight;
    var dpr = Math.min(devicePixelRatio || 1, 2), g = wave.getContext("2d"), n = DATA.peaks.length;
    wave.width = w * dpr;
    wave.height = h * dpr;
    wave.style.width = w + "px";
    g.scale(dpr, dpr);
    g.fillStyle = "#173b31";
    g.fillRect(0, 0, w, h);
    g.fillStyle = "#6fd3aa";
    for (var x = 0; x < w; x += 3) {
      var p = DATA.peaks[Math.min(n - 1, Math.floor((x / pps / DATA.score) * n))] || 0;
      var ph = Math.max(1, Math.pow(p / 100, 0.7) * (h - 8));
      g.fillRect(x, (h - ph) / 2, 2, ph);
    }
  }

  function pad(n) { return (n < 10 ? "0" : "") + n; }
  function code(s) {
    var f = Math.max(0, Math.floor(s * FPS + 1e-6));
    return "00:" + pad(Math.floor(f / FPS / 60)) + ":" + pad(Math.floor(f / FPS) % 60) + ":" + pad(f % FPS);
  }

  function place() {
    var x = gutter + t * pps;
    blade.style.transform = "translateX(" + x + "px)";
    h1.style.setProperty("--hx", x - h1Left + "px");
    var text = code(t);
    if (tc.value !== text) {
      tc.value = text;
      lanes.setAttribute("aria-valuenow", t.toFixed(1));
      lanes.setAttribute("aria-valuetext", text);
    }
    var ts = titleSpan(view());
    title.classList.toggle("on", !!ts && t >= ts.start && t < ts.end);
  }

  /* ---------- playback ---------- */
  function show(src) {
    if (current === src) return;
    current = src;
    Object.keys(videos).forEach(function (k) {
      videos[k].classList.toggle("on", k === src);
      if (k !== src) videos[k].pause();
    });
  }
  function aim(v, time) {
    if (v.readyState < 1) {
      if (v.preload === "none") { v.preload = "auto"; v.load(); }
      v.onloadedmetadata = function () { sync(true); };
      return;
    }
    if (v.seeking) { v.dataset.want = time; return; }
    if (Math.abs(v.currentTime - time) > 0.02) v.currentTime = time;
  }
  Object.keys(videos).forEach(function (k) {
    videos[k].addEventListener("seeked", function () {
      var want = this.dataset.want;
      delete this.dataset.want;
      if (want !== undefined && k === current && !playing) aim(this, +want);
    });
  });

  /* Put the right frame of the right source on screen; `hard` seeks even for a small drift. */
  function sync(hard) {
    var items = layout(view()), i = itemAt(items, t), it = items[i], v = videos[it.clip.src];
    var want = it.clip.in + (t - it.start);
    show(it.clip.src);
    if (hard || Math.abs(v.currentTime - want) > 0.22) aim(v, want);
    if (playing && v.paused) {
      var p = v.play();
      if (p) p.catch(function () {});
    }
    var next = items[i + 1];
    if (next && next.clip.gone) next = items[i + 2];
    if (playing && next && it.end - t < 1 && next.clip.src !== it.clip.src) {
      var n = videos[next.clip.src];
      if (n.paused && !n.seeking) aim(n, next.clip.in);
    }
    return v;
  }

  var last = 0, raf = 0, onScreen = true;
  function tick(now) {
    raf = 0;
    if (!playing || !onScreen) return;
    var dt = Math.min(0.1, (now - last) / 1000);
    last = now;
    var v = sync(false);
    if (v.readyState >= 2 && !v.seeking) t += dt;
    var items = layout(view()), it = items[itemAt(items, t)];
    if (it.clip.gone) t = it.end;
    if (t >= span(view()) - 0.01) { t = 0; sync(true); song(true); }
    song(false);
    place();
    raf = requestAnimationFrame(tick);
  }
  function wake() {
    if (raf || !playing || !onScreen) return;
    last = performance.now();
    raf = requestAnimationFrame(tick);
  }
  function play(on) {
    playing = on;
    hero.classList.toggle("playing", on);
    $("play").setAttribute("aria-label", on ? "Pause" : "Play");
    if (on) { sync(true); wake(); }
    else if (current) videos[current].pause();
    song(true);
  }
  function seek(to) {
    var v = view();
    t = Math.max(0, Math.min(span(v) - 1 / FPS, to));
    var it = layout(v)[itemAt(layout(v), t)];
    if (playing && it.clip.gone) t = Math.min(it.end, span(v) - 1 / FPS);
    sync(true);
    song(true);
    place();
  }

  /* ---------- the music ---------- */
  var audio = null, loud = false;
  function song(hard) {
    if (!audio) return;
    if (!loud || !playing || !onScreen || t >= DATA.score) return audio.pause();
    if (hard || Math.abs(audio.currentTime - t) > 0.18) audio.currentTime = t;
    if (audio.paused) audio.play().catch(function () {});
  }
  $("sound").addEventListener("click", function () {
    loud = !loud;
    if (!audio) { audio = new Audio(MEDIA + "score.m4a"); audio.preload = "auto"; }
    this.setAttribute("aria-pressed", loud);
    $("soundlabel").textContent = loud ? "Sound on" : "Sound off";
    if (loud && !playing) play(true);
    song(true);
  });

  /* ---------- editing by hand ---------- */
  function commit(next) {
    past.push(copy(state));
    state = next;
    if (!state.clips.some(function (c) { return c.id === selected; })) selected = 0;
    t = Math.min(t, span(state) - 1 / FPS);
    draw();
    sync(true);
    offers();
  }
  function split() {
    if (pending) return;
    var next = copy(state), items = layout(next), i = itemAt(items, t), it = items[i];
    var at = it.clip.in + (t - it.start);
    if (at - it.clip.in < 0.1 || it.clip.out - at < 0.1) return;
    var right = copy(it.clip);
    right.id = nextId++;
    right.in = at;
    it.clip.out = at;
    next.clips.splice(i + 1, 0, right);
    selected = right.id;
    commit(next);
  }
  function removeSelected() {
    if (pending || !selected || state.clips.length < 2) return;
    var next = copy(state);
    next.clips = next.clips.filter(function (c) { return c.id !== selected; });
    selected = 0;
    commit(next);
  }
  function undo() {
    if (pending || !past.length) return;
    state = past.pop();
    selected = 0;
    t = Math.min(t, span(state) - 1 / FPS);
    draw();
    sync(true);
    offers();
  }

  $("play").addEventListener("click", function () { play(!playing); });
  $("split").addEventListener("click", split);
  $("del").addEventListener("click", removeSelected);
  $("undo").addEventListener("click", undo);

  var drag = null;
  lanes.addEventListener("pointerdown", function (e) {
    if (e.button) return;
    var el = e.target.closest(".clip");
    drag = { x: e.clientX, id: el ? +el.dataset.id : 0, moved: false, was: playing };
    lanes.setPointerCapture(e.pointerId);
  });
  function toTime(e) { return (e.clientX - lanes.getBoundingClientRect().left - gutter) / pps; }
  lanes.addEventListener("pointermove", function (e) {
    if (!drag) return;
    if (!drag.moved && Math.abs(e.clientX - drag.x) < 4) return;
    if (!drag.moved) { drag.moved = true; if (playing) play(false); hero.classList.add("dragging"); }
    seek(toTime(e));
  });
  function drop(e) {
    if (!drag) return;
    var d = drag;
    drag = null;
    hero.classList.remove("dragging");
    if (e.type === "pointerup" && !d.moved) {
      if (!pending) selected = d.id === selected ? 0 : d.id;
      draw();
      seek(toTime(e));
    }
    if (d.moved && d.was) play(true);
  }
  lanes.addEventListener("pointerup", drop);
  lanes.addEventListener("pointercancel", drop);
  lanes.addEventListener("keydown", function (e) {
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    var step = e.shiftKey ? 1 : 1 / FPS, k = e.key;
    if (k === "ArrowRight") seek(t + step);
    else if (k === "ArrowLeft") seek(t - step);
    else if (k === "Home") seek(0);
    else if (k === "End") seek(1e9);
    else if (k === " ") play(!playing);
    else if (k === "s" || k === "S") split();
    else if (k === "Delete" || k === "Backspace") removeSelected();
    else return;
    e.preventDefault();
  });

  /* ---------- the agent ---------- */
  function secs(n) { return n.toFixed(1) + " s"; }
  function count(n, one) { return n + " " + one + (n === 1 ? "" : "s"); }

  var JOBS = {
    beat: function (s) {
      var was = [], moved = 0, at = 0, before = 0;
      s.clips.forEach(function (c, i) {
        var len = c.out - c.in, end = at + len;
        var to = Math.min(Math.round(end / BEAT) * BEAT, at + c.max - c.in);
        before += len;
        if (Math.abs(to - end) > 0.02 && to - at > BEAT / 2) {
          c.out = c.in + (to - at);
          c.moved = true;
          moved++;
        } else to = end;
        if (i < s.clips.length - 1) was.push(before);
        at = to;
      });
      s.was = was;
      return {
        said: "Cut it to the beat",
        steps: [["get_music_structure", DATA.bpm + " beats a minute, 10 bars"], ["snap_to_beats", count(moved, "cut") + " moved onto the grid"], ["skim_timeline", "looked at the new cut"]],
        sum: count(moved, "clip") + " retrimmed to end on a beat.",
        at: Math.max(0, layout(s)[0].end - 1.6)
      };
    },
    storm: function (s) {
      var len = 0, from = 0;
      layout(s).forEach(function (it) {
        if (it.clip.src !== "storm") return;
        if (!len) from = it.start;
        it.clip.gone = true;
        len += it.end - it.start;
      });
      return {
        said: "Take out the storm",
        steps: [["search_footage", "“storm” is in storm.mp4, and in the cut"], ["ripple_delete", "removed it and closed the gap"], ["review_cut", "no warnings"]],
        sum: "1 shot out, " + secs(len) + " shorter.",
        at: Math.max(0, from - 1.4)
      };
    },
    title: function (s) {
      s.title = { on: "sunrise", fresh: true };
      return {
        said: "Title the sunrise",
        steps: [["list_shots", "the sunrise is the shot sunrise.mp4"], ["add_svg_overlay", "“First light”, fading up"], ["preview_timeline", "reads clearly over the horizon"]],
        sum: "1 title added, 4 seconds long.",
        at: titleSpan(s).start - 0.3
      };
    },
    tall: function (s) {
      s.tall = !s.tall;
      var n = count(s.clips.length, "clip");
      return s.tall
        ? { said: "Make it vertical", steps: [["set_delivery_format", "1080 × 1920"], ["smart_crop", n + " reframed"], ["platform_check", "fits Reels, Shorts and TikTok"]], sum: "New frame, " + n + " cropped to fit it.", at: t }
        : { said: "Make it wide again", steps: [["set_delivery_format", "1920 × 1080"], ["smart_crop", n + " reframed"]], sum: "Back to a wide frame.", at: t };
    }
  };

  function offers() {
    var has = function (src) { return state.clips.some(function (c) { return c.src === src; }); };
    var off = {
      storm: !has("storm") || state.clips.length < 2,
      title: !has("sunrise") || !!state.title,
      beat: !JOBS.beat(copy(state)).steps[1][1].indexOf("0 ")
    };
    idle.querySelectorAll("[data-r-do]").forEach(function (b) {
      var k = b.getAttribute("data-r-do");
      b.disabled = !!off[k];
      if (k === "tall") b.textContent = state.tall ? "Make it wide again" : "Make it vertical";
    });
  }

  function panel(which) {
    idle.hidden = which !== "idle";
    run.hidden = which === "idle";
    $("foot").hidden = which !== "ready";
    $("done").hidden = which !== "done";
  }

  function start(kind) {
    var next = copy(state), job = JOBS[kind](next);
    selected = 0;
    $("said").textContent = job.said;
    $("sum").textContent = "";
    log.textContent = "";
    panel("working");
    $("split").disabled = $("del").disabled = $("undo").disabled = true;
    var i = 0;
    (function step() {
      if (i < job.steps.length) {
        var li = document.createElement("li"), c = document.createElement("code"), s = document.createElement("span");
        c.textContent = job.steps[i][0];
        s.textContent = job.steps[i][1];
        li.append(c, s);
        log.append(li);
        i++;
        return void setTimeout(step, calm ? 150 : 620);
      }
      pending = next;
      $("sum").textContent = job.sum;
      panel("ready");
      draw();
      seek(job.at);
      if (!calm && !saving) play(true);
    })();
  }
  idle.addEventListener("click", function (e) {
    var b = e.target.closest("[data-r-do]");
    if (!b || !run.hidden) return;
    start(b.getAttribute("data-r-do"));
    run.querySelector("[data-r-said]").focus();
  });
  $("said").tabIndex = -1;

  $("apply").addEventListener("click", function () {
    var next = copy(pending), items = layout(pending), cut = 0;
    items.forEach(function (it) { if (it.clip.gone && it.start < t) cut += Math.min(t, it.end) - it.start; });
    pending = null;
    next.clips = next.clips.filter(function (c) { return !c.gone; });
    next.clips.forEach(function (c) { delete c.moved; });
    if (next.title) delete next.title.fresh;
    delete next.was;
    t -= cut;
    commit(next);
    $("sum").textContent = "Applied, as one revision you can undo.";
    panel("done");
    $("back").focus({ preventScroll: true });
  });
  function leave() {
    panel("idle");
    offers();
    var b = idle.querySelector("button:not(:disabled)");
    if (b) b.focus({ preventScroll: true });
  }
  $("discard").addEventListener("click", function () {
    pending = null;
    t = Math.min(t, span(state) - 1 / FPS);
    draw();
    sync(true);
    leave();
  });
  $("back").addEventListener("click", leave);
  $("undo2").addEventListener("click", function () { undo(); leave(); });

  /* ---------- start ---------- */
  $("tl").hidden = false;
  ask.hidden = false;
  blade.hidden = false;
  var twin = h1.firstElementChild.cloneNode(true);
  twin.className = "cut";
  twin.setAttribute("aria-hidden", "true");
  h1.append(twin);
  h1.classList.add("sliced");
  var h1Left = 0;
  function resize() {
    h1Left = h1.getBoundingClientRect().left - hero.getBoundingClientRect().left;
    draw();
  }
  resize();
  offers();
  addEventListener("resize", resize);
  new ResizeObserver(measure).observe($("ask"));
  if (document.fonts) document.fonts.ready.then(resize);

  DATA.clips.forEach(function (c) {
    var img = (strips[c.src] = new Image());
    img.onload = draw;
    img.src = MEDIA + c.src + "-strip.webp";
    var v = videos[c.src];
    if (v.dataset.poster) v.poster = v.dataset.poster;
  });

  new IntersectionObserver(function (entries) {
    onScreen = entries[0].isIntersecting;
    if (onScreen) wake();
    else if (current) videos[current].pause();
    song(true);
  }).observe(hero);

  show(state.clips[0].src);
  if (!calm && !saving) {
    play(true);
    addEventListener("load", function () {
      Object.keys(videos).forEach(function (k) {
        if (videos[k].preload === "none") { videos[k].preload = "auto"; videos[k].load(); }
      });
    });
  }
})();
