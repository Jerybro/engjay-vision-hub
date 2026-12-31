import { api, attempt, button, can, el, every, fill, go, heading, hm, hub, nothing, reload, say, size } from "./base.js";
import * as forms from "./forms.js";

const siteForm = (doc, done) =>
  forms.editor({
    title: doc ? "修改地點" : "新增地點",
    kind: "sites",
    doc,
    done,
    question: "刪除這個地點？",
    build: (b = {}) => {
      const form = forms.group({
        name: forms.text("名稱", b.name, { maxlength: 40 }),
        note: forms.text("備註", b.note, { type: "area", maxlength: 500 }),
      });
      return form;
    },
  });

function cameraForm(doc, devices, videos, done) {
  const result = el("div", { class: "test-view" });
  forms.editor({
    title: doc ? `修改「${doc.body.name}」` : "新增攝影機",
    kind: "cameras",
    doc,
    done,
    wide: true,
    question: "刪除這台攝影機？以前的警報會留著，但不再歸在它名下。",
    build: (b = {}) => {
      const how = !b.url && doc ? "none" : b.url?.startsWith("video:") ? "video" : "stream";
      const name = forms.text("名稱", b.name, { maxlength: 40 });
      const site = forms.choose(
        "地點",
        hub.sites.map((s) => [s.id, s.body.name]),
        b.site,
      );
      const source = forms.choose(
        "影像從哪裡來",
        [
          ["stream", "網路攝影機、錄影主機"],
          ["video", "上傳的影片，循環播放"],
          ["none", "不接影像，只收裝置警報"],
        ],
        how,
        { onchange: draw },
      );
      const url = forms.text("影像位址", how === "stream" ? b.url : "", {
        maxlength: 500,
        placeholder: "rtsp://帳號:密碼@位址:554/路徑",
        hint: "存好後密碼不會再顯示",
        autocomplete: "off",
      });
      const clips = videos.map((v) => [`video:${v.name}`, `${v.name}（${size(v.bytes)}）`]);
      const video = forms.choose("影片", clips.length ? clips : [[null, "還沒有上傳影片"]], b.url);
      const file = el("input", {
        type: "file",
        accept: ".mp4,.mkv,.mov,.avi",
        "aria-label": "上傳影片",
        onchange: () =>
          attempt(
            async () => {
              say("上傳中，檔案大時要等一下");
              const got = await api(`/api/videos/${encodeURIComponent(file.files[0].name)}`, file.files[0]);
              videos.push({ name: got.url.slice(6), bytes: file.files[0].size });
              clips.push([got.url, got.url.slice(6)]);
              if (clips[0][0] === null) clips.shift();
              fill(
                video.input,
                clips.map(([, t], i) => el("option", { value: i }, t)),
              );
              video.input.selectedIndex = clips.length - 1;
              say("影片已上傳");
            },
            null,
            file,
          ),
      });
      const address = () => ({ stream: url.read(), video: video.read() ?? "", none: "" })[source.read()];
      const test = button("測試連線", () =>
        attempt(
          async () => {
            fill(result, el("p", { class: "muted" }, "連線中，最多等十幾秒"));
            const got = await api("/api/cameras/test", { url: address(), camera: doc?.id }).catch((error) => {
              fill(result, el("p", { class: "warn" }, error.message));
              throw error;
            });
            fill(result, el("img", { src: got.image, alt: "攝影機畫面" }), el("p", { class: "good" }, "連線正常"));
          },
          null,
          test,
        ),
      );
      const sourceBox = el("div", {});
      function draw() {
        const kind = source.read();
        fill(sourceBox, kind === "stream" && [url.node, test], kind === "video" && [video.node, file, test], result);
        options.hidden = kind === "none";
      }
      const fps = forms.number("每秒張數", b.fps ?? 5, { min: 1, max: 15, hint: "即時畫面和偵測用；越高越吃電腦" });
      const record = forms.toggle("錄影", b.record ?? false, { hint: "RTSP 攝影機直接存原本的畫質；其他來源會重新壓縮" });
      const keep = forms.number("錄影保留", b.keep_days ?? 7, { min: 1, max: 365, unit: "天" });
      const describe = forms.number("描述畫面的間隔", b.describe ?? 0, {
        max: 86_400,
        unit: "秒",
        hint: "0 是不做；5 秒以上。做了才能用文字找影片，需要看圖模型",
      });
      const clear = forms.toggle("檢查畫面清不清楚", b.clear ?? !doc, { hint: "太暗、太糊或被擋住超過一分鐘就發警報；晚上會關燈的地方建議關掉" });
      const device = forms.choose("對應的裝置", [[null, "沒有"], ...devices.map((d) => [d.id, d.name])], b.device ?? null, {
        hint: "裝置送來的警報會歸到這台攝影機",
      });
      const channel = forms.text("裝置上的通道編號", b.channel, { maxlength: 60 });
      const active = forms.toggle("啟用", b.active ?? true);
      const options = el("div", {}, el("div", { class: "fields" }, fps.node, keep.node, describe.node), record.node, clear.node);
      draw();
      const node = el(
        "div",
        {},
        el("div", { class: "fields" }, name.node, site.node, source.node),
        sourceBox,
        options,
        el("div", { class: "fields" }, device.node, channel.node),
        active.node,
      );
      const read = () => ({
        name: name.read(),
        site: site.read(),
        url: address(),
        active: active.read(),
        fps: fps.read(),
        record: record.read(),
        keep_days: keep.read(),
        describe: describe.read(),
        clear: clear.read(),
        device: device.read(),
        channel: channel.read(),
        spot: b.spot ?? null,
      });
      return { node, read };
    },
  });
}

export function open(main) {
  let gone = false,
    health = {},
    devices = [];
  const body = el("div", {});
  const add = () => editCamera(null);
  main.append(
    heading(
      "攝影機與地點",
      null,
      can("admin") && button("新增地點", () => siteForm(null, refresh)),
      can("manager") && button("新增攝影機", add, { class: "main" }),
    ),
    body,
  );

  async function editCamera(c) {
    if (!hub.sites.length) return say("請先新增地點");
    const videos = await api("/api/videos").catch((error) => say(error.message));
    if (videos)
      cameraForm(
        c,
        devices.filter((d) => d.name !== "平台 AI"),
        videos,
        refresh,
      );
  }

  async function refresh() {
    try {
      const [, now, system] = await Promise.all([reload(), api("/api/cameras/health"), api("/api/system")]);
      if (gone) return;
      [health, devices] = [now, system.devices];
      draw();
    } catch (error) {
      say(error.message);
    }
  }

  function state(c) {
    const h = health[c.id];
    if (!c.body.active) return ["idle", "已停用"];
    if (!c.body.url) return ["idle", "只收警報"];
    if (!h) return ["idle", "啟動中"];
    return h.up ? ["good", "正常"] : ["bad", `${hm(h.since)} 起沒有畫面${h.problem ? `：${h.problem}` : ""}`];
  }

  function draw() {
    fill(
      body,
      hub.sites.map((s) => {
        const mine = hub.cameras.filter((c) => c.body.site === s.id);
        return el(
          "section",
          { class: "panel" },
          el(
            "h3",
            {},
            s.body.name,
            el("small", {}, s.body.note),
            el(
              "span",
              { class: "tools" },
              button("看地圖", () => go("map", { site: s.id })),
              can("admin") && button("修改地點", () => siteForm(s, refresh)),
            ),
          ),
          mine.length
            ? el(
                "div",
                { class: "scroll" },
                el(
                  "table",
                  { class: "wide-table" },
                  el(
                    "thead",
                    {},
                    el(
                      "tr",
                      {},
                      ["攝影機", "狀態", "影像", "錄影", "描述畫面", ""].map((t) => el("th", {}, t)),
                    ),
                  ),
                  el(
                    "tbody",
                    {},
                    mine.map((c) => {
                      const [code, text] = state(c);
                      return el(
                        "tr",
                        {},
                        el("td", {}, el("b", {}, c.body.name)),
                        el("td", {}, el("i", { class: `dot ${code}` }), text),
                        el("td", { class: "address" }, c.body.url || "沒有"),
                        el("td", {}, c.body.record ? `保留 ${c.body.keep_days} 天` : "沒開"),
                        el("td", {}, c.body.describe ? `每 ${c.body.describe} 秒` : "沒開"),
                        el(
                          "td",
                          { class: "tools" },
                          c.body.url && button("即時", () => go("wall", { camera: c.id })),
                          can("manager") && button("修改", () => editCamera(c)),
                        ),
                      );
                    }),
                  ),
                ),
              )
            : nothing("這個地點還沒有攝影機"),
        );
      }),
      !hub.sites.length && nothing("還沒有地點", can("admin") && button("新增第一個地點", () => siteForm(null, refresh), { class: "main" })),
    );
  }

  draw();
  refresh();
  const stop = every(5000, () => document.querySelector("dialog") || refresh());
  return () => {
    gone = true;
    stop();
  };
}
