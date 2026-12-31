import {
  api,
  attempt,
  button,
  can,
  camera,
  cameraName,
  day,
  dialog,
  el,
  epoch,
  fill,
  heading,
  hm,
  hub,
  link,
  nothing,
  remove,
  say,
  shift,
  sure,
  when,
} from "./base.js";
import { choose, text } from "./forms.js";

const DAY = 86_400;

export function open(main, params) {
  const usable = hub.cameras.filter((c) => c.body.url || c.body.record);
  if (!usable.length) return void main.append(heading("錄影回放"), nothing("還沒有接影像的攝影機", link("places", {}, "去新增攝影機")));
  let at = Number(params.get("at")) || null;
  let parts = [],
    playing = null,
    from = null,
    to = null,
    gone = false;
  const start = camera(Number(params.get("camera"))) ?? usable.find((c) => c.body.record) ?? usable[0];
  const which = choose(
    "攝影機",
    usable.map((c) => [c.id, c.body.name]),
    start.id,
    { onchange: () => load() },
  );
  const date = el("input", { type: "date", "aria-label": "日期", value: day(at ?? Date.now() / 1000), onchange: () => load() });
  const turn = (days) => {
    date.value = shift(date.value, days);
    load();
  };
  const video = el("video", { controls: true, playsinline: true, muted: true });
  const now = el("b", { class: "now" });
  const line = el("div", { class: "timeline", role: "slider", "aria-label": "一天的時間軸", "aria-valuemin": 0, "aria-valuemax": DAY, tabindex: 0 });
  const speed = choose(
    "速度",
    [
      [0.5, "0.5 倍"],
      [1, "1 倍"],
      [2, "2 倍"],
      [4, "4 倍"],
      [8, "8 倍"],
    ],
    1,
    { onchange: (v) => (video.playbackRate = v) },
  );
  const cut = el("div", { class: "tools" });
  const alarms = el("div", { class: "side-list" });
  const clips = el("section", { class: "panel" });
  main.append(
    heading(
      "錄影回放",
      null,
      which.node,
      button("前一天", () => turn(-1)),
      date,
      button("後一天", () => turn(1)),
    ),
    el(
      "div",
      { class: "player" },
      el(
        "div",
        {},
        video,
        line,
        el(
          "div",
          { class: "tools" },
          now,
          button("退 10 秒", () => jump(-10)),
          button("進 10 秒", () => jump(10)),
          speed.node,
          cut,
        ),
      ),
      el("aside", {}, el("h3", {}, "這天的警報"), alarms),
    ),
    clips,
  );

  const midnight = () => epoch(date.value);
  const position = () => (playing ? playing.start + video.currentTime : at);
  const jump = (seconds) => position() && seek(position() + seconds);

  let asked = 0;
  /** 這天的警報，一次 50 筆往前翻；最多列 500 筆，太多時講清楚。 */
  async function alarmsOf(id, day_) {
    const all = [];
    let got;
    do {
      const before = got ? `&before=${got.next}` : "";
      got = await api(`/api/events?camera=${id}&q=${encodeURIComponent(day_)}${before}`);
      all.push(...got.items);
    } while (got.next && all.length < 500);
    return { all, total: got.total };
  }

  async function load() {
    const mine = ++asked;
    const first = midnight(),
      id = which.read();
    try {
      const day_ = date.value.replaceAll("-", "/");
      const [recordings, events] = await Promise.all([api(`/api/recordings?camera=${id}&from=${first}&to=${first + DAY}`), alarmsOf(id, day_)]);
      if (gone || mine !== asked) return; // 已經換到別台或別天
      parts = recordings;
      const today = events.all.filter((x) => x.happened_at >= first && x.happened_at < first + DAY);
      const place = (t) => `${Math.min(100, Math.max(0, ((t - first) / DAY) * 100))}%`;
      fill(
        line,
        parts.map((p) => el("i", { style: { left: place(p.start), width: `calc(${((p.end - p.start) / DAY) * 100}% + 1px)` } })),
        today.map((x) => el("em", { class: x.severity, style: { left: place(x.happened_at) }, title: `${hm(x.happened_at, true)} ${x.kind_name}` })),
        el("b", { class: "cursor" }),
        Array.from({ length: 9 }, (_, i) => el("span", { style: { left: `${(i / 8) * 100}%` } }, `${i * 3}`)),
      );
      fill(
        alarms,
        today.map((x) =>
          el(
            "button",
            { type: "button", class: "side-row", onclick: () => seek(x.happened_at - 5) },
            el("time", {}, hm(x.happened_at, true)),
            x.kind_name,
          ),
        ),
        !today.length && nothing("這天沒有警報"),
        events.total > events.all.length && el("p", { class: "muted" }, `這天共 ${events.total} 筆，只列最近 ${events.all.length} 筆`),
      );
      const wanted = at && at >= first && at < first + DAY ? at - 5 : parts.at(-1)?.start;
      at = null;
      if (wanted) seek(wanted);
      else stopHere(camera(id)?.body.record ? "這天沒有錄影" : "這台攝影機沒有開錄影");
    } catch (error) {
      say(error.message);
    }
  }

  function stopHere(reason) {
    playing = null;
    video.removeAttribute("src");
    video.load();
    now.textContent = reason;
    mark();
  }

  /** 跳到某個時間；那時候沒有錄影就跳到下一段。 */
  function seek(t) {
    const p = parts.find((x) => x.end > t);
    if (!p) return void (playing ? say("後面沒有錄影了") : stopHere("這個時間沒有錄影"));
    const offset = Math.max(0, t - p.start);
    const ready = () => {
      video.currentTime = offset;
      video.playbackRate = speed.read();
      video.play().catch(() => {});
    };
    if (playing?.id === p.id) return ready();
    playing = p;
    video.src = `/api/recordings/${p.id}/video`;
    video.addEventListener("loadedmetadata", ready, { once: true });
  }

  function mark() {
    const t = position(),
      cursor = line.querySelector(".cursor");
    if (playing) now.textContent = when(t, true);
    if (cursor) {
      cursor.hidden = !playing;
      cursor.style.left = `${((t - midnight()) / DAY) * 100}%`;
    }
  }
  video.addEventListener("timeupdate", mark);
  video.addEventListener("ended", () => playing && seek(playing.end + 0.01));
  line.addEventListener("click", (e) => {
    const r = line.getBoundingClientRect();
    seek(midnight() + ((e.clientX - r.left) / r.width) * DAY);
  });
  line.addEventListener("keydown", (e) => {
    const step = { ArrowLeft: -60, ArrowRight: 60 }[e.key];
    if (step) {
      e.preventDefault();
      jump(step);
    }
  });

  function drawCut() {
    if (!can("operator")) return;
    const set = (put) => {
      if (!playing) return say("先播放錄影，再標起點和終點");
      put(Math.round(position()));
      drawCut();
    };
    fill(
      cut,
      button(from ? `起點 ${hm(from, true)}` : "標起點", () => set((t) => (from = t))),
      button(to ? `終點 ${hm(to, true)}` : "標終點", () => set((t) => (to = t))),
      from && to && button("剪成片段", () => (to > from ? saveClip() : say("終點要在起點之後")), { class: "main" }),
    );
  }
  function saveClip() {
    const id = which.read();
    const name = text("片段名稱", `${cameraName(id)} ${when(from)}`, { maxlength: 80 });
    const make = button(
      "儲存片段",
      async () => {
        if (!(await attempt(() => api("/api/clips", { name: name.read(), camera: id, from, to }), "片段已保存", make))) return;
        close();
        from = to = null;
        drawCut();
        drawClips();
      },
      { class: "main" },
    );
    const close = dialog("剪成片段", el("div", {}, name.node, el("p", { class: "muted" }, "片段會另外保存，不會被自動清掉。")), { actions: [make] });
  }

  async function drawClips() {
    const all = await api("/api/docs/clips").catch((error) => say(error.message));
    if (gone || !all) return;
    fill(
      clips,
      el("h3", {}, "保存的片段"),
      all.length
        ? el(
            "table",
            {},
            el(
              "tbody",
              {},
              all.reverse().map((c) =>
                el(
                  "tr",
                  {},
                  el("td", {}, c.body.name),
                  el("td", {}, cameraName(c.body.camera)),
                  el("td", {}, `${when(c.body.start)}，${c.body.end - c.body.start} 秒`),
                  el("td", {}, c.body.who),
                  el(
                    "td",
                    { class: "tools" },
                    button("播放", () =>
                      dialog(c.body.name, el("video", { controls: true, autoplay: true, src: `/api/clips/${c.id}/video` }), { wide: true }),
                    ),
                    el("a", { class: "button", href: `/api/clips/${c.id}/video?download`, download: true }, "下載"),
                    can("operator") &&
                      button(
                        "刪除",
                        () =>
                          sure(`刪除「${c.body.name}」？檔案也會刪掉。`, "刪除", async () => {
                            await remove("clips", c.id);
                            drawClips();
                          }),
                        { class: "quiet" },
                      ),
                  ),
                ),
              ),
            ),
          )
        : nothing("播放錄影時標起點和終點，就能剪一段保存起來"),
    );
  }

  drawCut();
  drawClips();
  load();
  return () => {
    gone = true;
    video.removeAttribute("src");
    video.load();
  };
}
