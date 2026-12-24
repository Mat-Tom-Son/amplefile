// The file drawer: each section of amplefile.com is a folder with its own tab. The folders pin under the menu bar and
// stack as the page scrolls, and their tabs line up in one row. Imported by manila.mjs and build.mjs.

const sum = (list) => Number(list.reduce((a, b) => a + b, 0).toFixed(2));

// Each file: its id (the link to it), tab, em (how wide the tab's name is, in ems of the tab's font, with room for the
// dot), base (its color; or front and back), copy, and view. The first has no dot: the file manager needs no Worker.
export function drawerMarkup(files) {
  const ems = files.map((f) => f.em);
  const folders = files.map((f, i) => {
    const color = f.base ? `--base:${f.base}` : `--front:${f.front};--back:${f.back}`;
    const where = i === 0 ? " is-first" : i === files.length - 1 ? " is-last" : "";
    return `<section class="file c${i % 3}${where}" id="${f.id}"${f.note ? " data-note" : ""} style="--i:${i};--n:${ems[i]};--e:${sum(ems.slice(0, i))};${color}">`
      + `<a class="file-tab" href="#${f.id}"><span class="file-lb">${i ? '<i class="file-dot" aria-hidden="true"></i>' : ""}<span class="file-tx">${f.tab}</span></span></a>`
      + `<div class="file-front"><div class="copy">${f.copy}</div>${f.view}</div></section>`;
  }).join("\n");
  return `<div class="drawer" style="--count:${files.length};--ems:${sum(ems)}">\n${folders}\n<div class="drawer-hold" aria-hidden="true"></div>\n</div>`;
}

export const DRAWER_CSS = `
/* The file drawer. Each section is a folder with its own tab; they pin under the menu bar and stack, tabs in a row. */
.mn { --dwell:38svh; }
.mn > .drawer { --dt-h:48px; --wh:660; --hd:104px; --strip:calc(var(--mb-h) + var(--dt-h) + 10px); }
.mn-front-hero { padding-bottom:clamp(112px, 9.4cqi, 128px); }
/* The drawer lies over the hero's foot and the page's end, so its empty space lets clicks through to them. */
.drawer { position:relative; z-index:2; max-width:1320px; margin:-64px auto 0; display:flex; flex-direction:column; pointer-events:none; }
.drawer > .file { pointer-events:auto; }
/* Room for the last folder to rest before the whole stack leaves together. */
.drawer-hold { height:26svh; }
html.js .drawer + .mn-end { margin-top:calc(-1 * var(--dwell)); }

.file { --front:color-mix(in srgb, var(--base) 50%, #fffaf0); --back:color-mix(in srgb, var(--base) 78%, #f3e6cd);
  --room:min(100svh - var(--strip) - 14px, 940px);
  /* The widest window that still shows whole under the tabs, never so small its words can't be read. */
  --fit:min(100%, var(--shot-w), max(760px, (var(--room) - var(--hd) - 96px) * 1280 / var(--wh)));
  position:relative; min-height:var(--room); display:flex; flex-direction:column; padding-top:12px; background:var(--back); border-radius:var(--r);
  box-shadow:0 -10px 30px -6px rgba(22,32,43,.28); transition:box-shadow 320ms var(--ease); }
html.js .file { position:sticky; top:var(--pin, var(--strip)); margin-bottom:var(--dwell); }
.file.is-pinned { box-shadow:0 -10px 30px -6px rgba(22,32,43,0), 0 -1px 4px rgba(22,32,43,.2); }
.file.is-first { border-top-left-radius:0; }
.file-front { flex:1; display:flex; flex-direction:column; align-items:center; gap:24px; padding:26px clamp(20px, 4.4cqi, 64px) 30px; background:var(--front); border-radius:var(--r); box-shadow:inset 0 1px 0 var(--mn-hi); }

/* The tab: the page folder's own curve. A tab inside the row has it on both sides. A tab at an end of the row runs straight
   down the folder's own edge instead, so nothing hangs past the folder. Tabs that share a place share one shape, so the
   newer one covers the older one exactly. Each casts a soft edge on the tabs behind it, cut off where it joins its folder.
   Each tab is as wide as its name (--n, in ems) plus an equal share of what is left; --e is the width of the names before it.
   In a wide window the row stops short and leaves room at the right, where the note hangs from the menu bar. */
.mn .file-tab { --row:min(88%, 100% - 304px + (100cqi - 100%) / 2 + var(--desk)); --pad:calc((var(--row) - var(--ems) * 1em) / var(--count)); --slot:calc(var(--n) * 1em + var(--pad)); --l:calc(var(--e) * 1em + var(--i) * var(--pad) + 13px); --w:calc(var(--slot) - 26px);
  position:absolute; bottom:calc(100% - 1px); left:var(--l); width:var(--w); height:var(--dt-h); display:grid; place-items:center;
  background:var(--back); color:color-mix(in srgb, var(--mn-ink) 88%, var(--back)); font-size:18px; line-height:1; font-weight:600; letter-spacing:-.01em; text-decoration:none; white-space:nowrap;
  filter:drop-shadow(0 0 4px rgba(22,32,43,.26)); clip-path:inset(-14px -72px 0 -72px); transition:color 220ms var(--ease); }
.file-tab::before, .file-tab::after { content:""; position:absolute; top:0; width:52px; height:100%; background:inherit; clip-path:path("M0 0 C 17 0 24 5 32 20 L 39 34 C 43 42 47 48 52 48 L 0 48 Z"); }
.file-tab::after { left:calc(100% - 1px); }
.file-tab::before { right:calc(100% - 1px); transform:scaleX(-1); }
.mn .is-first > .file-tab { --l:0px; --w:calc(var(--slot) - 13px); border-top-left-radius:var(--r); }
.is-first > .file-tab::before { display:none; }
.mn .file-tab[aria-current] { color:var(--mn-ink); }
/* The label fills the part of its tab that shows, from the middle of one slope to the middle of the next, and centers there.
   The dot takes up room only on the folder in front, so the two center as a pair. */
.file-lb { position:absolute; z-index:1; inset:0 -26px; display:flex; align-items:center; justify-content:center; transition:right 320ms var(--ease), transform 220ms var(--ease); }
.is-first .file-lb { left:0; }
.file.is-under .file-lb { right:0; }
@media (hover: hover) { .file-tab:hover .file-lb { transform:translateY(-2px); } .mn .file-tab:hover { color:var(--mn-ink); } }
.mn .file-tab:focus-visible { outline:none; }
.file-tab:focus-visible .file-tx { outline:2px solid var(--mn-ink); outline-offset:5px; border-radius:4px; }

/* The dot is the Worker: one dot on the page, on the folder in front. */
.file-dot { flex:none; width:0; height:.72em; border-radius:50%; background:var(--mn-signal); visibility:hidden; transition:width 320ms var(--ease), margin 320ms var(--ease); }
.file-tab[aria-current] .file-dot { width:.72em; margin-right:.45em; }
.file-dot.has { visibility:visible; }
html.js .mn-mb .mk-d.away, html.js .mn-end-wm .wm-dot { visibility:hidden; animation:none; }
html.js .mn-end-wm .wm-dot.has { visibility:visible; }
.dot-fly { position:fixed; left:0; top:0; z-index:40; width:12px; height:12px; margin:-6px 0 0 -6px; border-radius:50%; background:var(--mn-signal, #1F63D6); pointer-events:none; visibility:hidden; }
.dot-fly.on { visibility:visible; }
@media (prefers-reduced-motion: no-preference) {
  .file-dot.land { animation:dot-land 420ms cubic-bezier(.3,1.6,.5,1); }
  .file-tab.dip .file-lb { animation:tab-dip 360ms var(--ease); }
}
@keyframes dot-land { 0% { transform:scale(1.45,.55) translateY(3px); } 45% { transform:scale(.86,1.16) translateY(-2px); } 100% { transform:none; } }
@keyframes tab-dip { 0% { transform:none; } 30% { transform:translateY(2.5px); } 100% { transform:none; } }

/* Words beside the heading, at the window's own width, so the window gets the height. */
.file .copy { width:max(var(--fit), min(100%, 1000px)); min-height:var(--hd); display:grid; grid-template-columns:minmax(0, 1fr) auto; column-gap:40px; align-content:start; text-align:left; }
.file .copy h2 { padding-top:2px; font-size:clamp(28px, 2.9cqi, 42px); }
@media (max-height: 780px) { .file .copy h2 { font-size:clamp(28px, 2.6cqi, 36px); } }
.file .copy p { grid-column:2; max-width:36em; font-size:16px; line-height:26px; color:color-mix(in srgb, var(--mn-ink) 82%, var(--front)); }
.file .copy h2 + p { grid-row:1; }
.file .copy .fine { margin-top:6px; font-size:14px; line-height:20px; }
.file .copy .fine .ln:last-of-type { display:inline; }
.file .copy .fine a { margin-left:4px; text-underline-offset:2px; }
/* The note hangs over this folder's right side, so its words stay on the left. */
.file[data-note] .copy { grid-template-columns:minmax(0, 1fr); row-gap:8px; }
.file[data-note] .copy p { grid-column:1; grid-row:auto; }
.file .shot { width:var(--fit); }

@container page (max-width: 1240px) { .mn .file-tab { font-size:17px; } }
@container page (max-width: 1140px) { .mn .file-tab { font-size:16px; } }
/* Every window is one size in one place, so the folders change around a window that holds still. */
@container page (min-width: 641px) {
  .file .shot { --ch:660 !important; }
  .file .shot .mw { height:calc(660 * var(--u)) !important; }
}
@container page (max-width: 1040px) {
  .file { --room:min(100svh - var(--strip) - 14px, 62cqi + 240px); --fit:min(100%, var(--shot-w), max(560px, (var(--room) - 236px) * 1280 / var(--wh))); }
  .file .copy { width:100%; }
  /* No corner here is free of words for the note. */
  .mn-note { display:none; }
  .file .copy, .file[data-note] .copy { grid-template-columns:minmax(0, 1fr); row-gap:8px; min-height:0; }
  .file .copy p, .file .copy h2 + p { grid-column:1; grid-row:auto; }
  .file .copy .fine { margin-top:0; }
  /* The note is away, so the row fills the folder from edge to edge. */
  .mn .file-tab { --row:100%; font-size:18px; }
  .mn .is-last > .file-tab { --w:calc(var(--slot) - 13px); border-top-right-radius:var(--r); }
  .is-last > .file-tab::after { display:none; }
  .file.is-last { border-top-right-radius:0; }
  .is-last .file-lb { right:0; }
}
@container page (max-width: 860px) { .mn .file-tab { font-size:15px; } }
@container page (max-width: 720px) { .mn .file-tab { font-size:12.5px; } }
@container page (max-width: 640px) {
  .mn-front-hero { padding-bottom:112px; }
  /* A folder is one screen tall, so its tab stays at the top until the next folder has it. The words keep to a few lines
     and the app view takes the height they leave: it is drawn that tall, as the app would be, not cut off. */
  .file { --room:max(100svh - var(--strip) - 10px, 350px); --fit:100%; --r:16px; height:var(--room); min-height:0; padding-top:10px; }
  .file-front { min-height:0; gap:14px; padding:18px 14px 14px; }
  .file .copy, .file[data-note] .copy { flex:none; row-gap:4px; padding-inline:4px; }
  .file .copy h2 { padding-top:0; font-size:clamp(20px, 6cqi, 27px); }
  .file .copy p { font-size:15px; line-height:21px; }
  .file .copy .fine { font-size:13px; line-height:18px; }
  .mn .file .shot { flex:1; min-height:0; max-width:440px; aspect-ratio:auto; }
  .mn .file .shot > .mw { height:calc(100% + var(--cy) * var(--u)) !important; }
  /* What a section is about stays in view: no suggestions, and no folder picture under a receipt or an offer. */
  .file .mw-sugs, .file .mw-rcpt ~ .mw-hd { display:none; }
  .file .p-chat .mw-pv { height:76px; }
  .file .p-chat .mw-pv .fi { font-size:64px; }
  /* A Chat taller than its panel shows its end, as the app scrolls it. */
  .file .mw-msgs { justify-content:flex-end; }
  .file .mw-msgs > * { flex-shrink:0; }
  .file .mw-msgs::after { content:""; flex:1 0 0; margin-top:-14px; }
  /* Three places across, left, middle, and right; the first is the widest, for the longest names. */
  .mn .file .file-tab { font-size:clamp(12px, 3.7cqi, 14px); letter-spacing:-.01em; }
  .mn .file.c0 > .file-tab { --l:0px; --w:calc(35% - 13px); border-radius:var(--r) 0 0 0; }
  .mn .file.c1 > .file-tab { --l:calc(35% + 13px); --w:calc(33% - 26px); border-radius:0; }
  .mn .file.c2 > .file-tab { --l:calc(68% + 13px); --w:calc(32% - 13px); border-radius:0 var(--r) 0 0; }
  .file.c0 > .file-tab::before, .file.c2 > .file-tab::after { display:none; }
  .file.c0 > .file-tab::after { display:block; }
  .mn .file.c0 { border-radius:0 var(--r) var(--r) var(--r); }
  .mn .file.c2 { border-radius:var(--r) 0 var(--r) var(--r); }
  .file.c0 .file-lb { left:0; } .file.c2 .file-lb { right:0; }
  .file.is-last:not(.is-under) .file-lb { right:-26px; }
  /* The third folder on has the place to the left, and its tab laps over this one's left edge. */
  .file.is-lapped:not(.c0) .file-lb { left:2px; }
}
`;

// Runs in the page, after the page's own script; build.mjs writes it there as text, so it can use nothing outside itself.
export function drawerScript() {
  const page = document.getElementById("top"), drawer = page.querySelector(".drawer");
  const files = [...drawer.querySelectorAll(".file")];
  const tabs = files.map((f) => f.querySelector(".file-tab"));
  const fronts = files.map((f) => f.querySelector(".file-front"));
  const reduce = matchMedia("(prefers-reduced-motion: reduce)").matches;
  const px = (el, name) => parseFloat(getComputedStyle(el)[name]) || 0;

  // ---------- Pins ----------
  // A folder pins with its tab under the menu bar. One taller than the screen pins once its bottom edge shows instead,
  // so everything on it can be read before the next one slides over.
  let pins = [], steps = [];
  function measure() {
    const probe = document.createElement("div");
    probe.style.cssText = "position:absolute;visibility:hidden;height:var(--strip)";
    drawer.append(probe);
    const strip = probe.offsetHeight;
    probe.remove();
    const vh = page.clientHeight;
    let y = 0;
    pins = []; steps = [];
    files.forEach((f) => {
      // With all the tabs in one row, a few pixels over still pins with the rest: only the folder's own margin runs off the screen.
      const h = f.offsetHeight, over = h + strip + 14 - vh, pin = over > (page.clientWidth > 1094 ? 24 : 0) ? vh - h - 14 : strip;
      f.style.setProperty("--pin", pin + "px");
      pins.push(pin); steps.push(y);
      y += h + px(f, "marginBottom");
    });
  }
  const goTo = (i) => {
    const top = drawer.getBoundingClientRect().top - page.getBoundingClientRect().top + page.scrollTop;
    // A tall folder opens at its heading, not at its foot.
    const at = Math.max(pins[i], parseFloat(getComputedStyle(page.querySelector(".mn-mb")).height) + 48);
    page.scrollTo({ top: top + steps[i] - at + 2, behavior: reduce ? "auto" : "smooth" });
  };
  tabs.forEach((t, i) => t.addEventListener("click", (e) => { e.preventDefault(); goTo(i); }));

  // ---------- The dot ----------
  // Home is the menu bar's folder mark; then the front folder's tab; then the i in the footer's wordmark.
  const fly = document.createElement("i");
  fly.className = "dot-fly"; fly.setAttribute("aria-hidden", "true");
  document.body.append(fly);
  const bar = page.querySelector(".mn-mb"), home = bar.querySelector(".mk-d");
  const foot = page.querySelector(".mn-end-wm .wm-dot");
  const spots = [home, ...files.slice(1).map((f) => f.querySelector(".file-dot")), foot];
  let at = 0, raf = 0;
  const middle = (el) => { const r = el.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2, d: r.width }; };
  const show = (i) => { home.classList.toggle("away", i !== 0); spots.forEach((s, k) => { if (k) s.classList.toggle("has", k === i); }); };
  function land(i) {
    cancelAnimationFrame(raf); raf = 0;
    fly.classList.remove("on");
    show(i);
  }
  function hop(i) {
    const from = raf ? middle(fly) : middle(spots[at]);
    at = i;
    cancelAnimationFrame(raf); raf = 0;
    // At the top of the page the menu bar is away and the wordmark has the dot, so there is nothing to fly to.
    if (reduce || !from.d || (i === 0 && !bar.classList.contains("is-shown"))) return land(i);
    show(-1);
    fly.classList.add("on");
    const t0 = performance.now(), far = Math.hypot(middle(spots[i]).x - from.x, middle(spots[i]).y - from.y);
    const ms = Math.min(820, 460 + far * 0.45);
    const step = (now) => {
      const t = Math.max(0, Math.min(1, (now - t0) / ms)), e = t < 0.5 ? 2 * t * t : 1 - (2 - 2 * t) ** 2 / 2;
      // The tab may still be moving, so aim at where it is now.
      const to = middle(spots[i]);
      const lift = Math.min(70, 16 + far * 0.16) * 4 * t * (1 - t);
      const d = from.d + (to.d - from.d) * e, stretch = 1 + 0.22 * Math.sin(Math.PI * t);
      fly.style.transform = `translate(${from.x + (to.x - from.x) * e}px, ${Math.max(7, from.y + (to.y - from.y) * e - lift)}px) scale(${d / 12 / Math.sqrt(stretch)}, ${d / 12 * Math.sqrt(stretch)})`;
      if (t < 1) { raf = requestAnimationFrame(step); return; }
      land(i);
      const tab = spots[i].closest && spots[i].closest(".file-tab");
      if (!tab) return;
      for (const [el, cls] of [[spots[i], "land"], [tab, "dip"]]) { el.classList.remove(cls); void el.getBoundingClientRect(); el.classList.add(cls); }
    };
    raf = requestAnimationFrame(step);
  }

  // ---------- Scroll ----------
  let front = -2;
  function update() {
    const top = page.getBoundingClientRect().top, vh = page.clientHeight;
    const tops = files.map((f) => f.getBoundingClientRect().top - top);
    let now = -1;
    tops.forEach((y, i) => {
      files[i].classList.toggle("is-pinned", y <= pins[i] + 1);
      // Under once the next tab is level with this one and laps over it, which on a phone comes well before that folder pins.
      files[i].classList.toggle("is-under", i < files.length - 1 && tops[i + 1] <= Math.max(y, pins[i + 1]) + 40);
      files[i].classList.toggle("is-lapped", i < files.length - 2 && tops[i + 2] <= Math.max(y, pins[i + 2]) + 40);
      // A folder with another right over it is out of reach of the keyboard; its tab is not.
      fronts[i].inert = i < files.length - 1 && tops[i + 1] <= Math.max(y, 0) + 60;
      if (y < vh * 0.5) now = i;
    });
    if (now !== front) {
      front = now;
      tabs.forEach((t, i) => { if (i === now) t.setAttribute("aria-current", "true"); else t.removeAttribute("aria-current"); });
    }
    const end = foot.getBoundingClientRect().bottom - top < vh - 24;
    const want = end ? spots.length - 1 : Math.max(0, now);
    if (want !== at) hop(want);
  }
  page.addEventListener("scroll", update, { passive: true });
  const again = () => { measure(); update(); };
  window.addEventListener("resize", again);
  if ("ResizeObserver" in window) { const ro = new ResizeObserver(again); fronts.forEach((f) => ro.observe(f)); }
  if (document.fonts && document.fonts.ready) document.fonts.ready.then(again);
  measure(); land(0); update();
  // Opening a link to one folder goes straight to it.
  const open = () => { const i = files.findIndex((f) => "#" + f.id === location.hash); if (i >= 0) goTo(i); };
  window.addEventListener("hashchange", open);
  open();
  // The fonts and the browser's own jump both land after that and move things, so settle once more unless the visitor has moved on.
  let moved = false;
  for (const kind of ["wheel", "touchstart", "keydown", "pointerdown"]) window.addEventListener(kind, () => { moved = true; }, { once: true, passive: true });
  const settle = () => { if (!moved) { again(); open(); } };
  window.addEventListener("load", () => (document.fonts ? document.fonts.ready.then(settle) : settle()));
}
