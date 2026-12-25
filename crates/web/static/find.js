import { api, attempt, button, cameraName, dialog, el, epoch, fill, go, heading, hub, link, nothing, say, shift, when } from "./base.js";
import { choose } from "./forms.js";

const HINTS = ["昨天下午倉庫有堆高機", "今天早上大門有人搬箱子", "晚上碼頭停著的貨車"];
const QUESTIONS = ["今天哪裡最需要注意？", "最近七天沒戴安全帽集中在哪個時段？", "昨天晚上有沒有人進倉庫？"];

export function open(main) {
  let gone = false;
  const search = el("input", { type: "search", maxlength: 500, placeholder: "描述你要找的畫面，例如：昨天下午倉庫有堆高機", "aria-label": "找影片" });
  const which = choose("攝影機", [[null, "全部攝影機"], ...hub.cameras.map((c) => [c.id, c.body.name])], null);
  const understood = el("p", { class: "understood" });
  const results = el("div", { class: "cards" });
  const suggest = (texts, input, run) =>
    el(
      "div",
      { class: "chips" },
      texts.map((t) =>
        button(t, () => {
          input.value = t;
          run();
        }),
      ),
    );
  const run = el("button", { class: "main" }, "搜尋");

  const question = el("textarea", {
    rows: 2,
    maxlength: 500,
    placeholder: "問一個問題，例如：最近七天沒戴安全帽集中在哪個時段？",
    "aria-label": "問題",
  });
  const answer = el("div", { class: "answer", "aria-live": "polite" });
  const send = button("問", () => talk("/api/ask", { question: question.value }, send), { class: "main" });
  const today = hub.today;
  const spans = [
    ["今天的摘要", today, today],
    ["昨天的摘要", shift(today, -1), shift(today, -1)],
    ["近七天的摘要", shift(today, -6), today],
  ];

  main.append(
    heading("找影片、問答", "找影片靠每隔幾秒的畫面描述；問答只根據查得到的警報和畫面回答，並附上出處。"),
    !hub.ai && el("p", { class: "warn" }, "還沒設定看圖模型，所以沒有新的畫面描述，也不能問答。設定方法見 README 的 HUB_VLM_URL。"),
    el(
      "div",
      { class: "find-grid" },
      el(
        "section",
        { class: "panel" },
        el("h3", {}, "找影片"),
        el(
          "form",
          {
            class: "search",
            onsubmit: (e) => {
              e.preventDefault();
              look();
            },
          },
          search,
          run,
        ),
        which.node,
        suggest(HINTS, search, look),
        understood,
        results,
      ),
      el(
        "section",
        { class: "panel" },
        el("h3", {}, "問答與摘要"),
        question,
        el(
          "div",
          { class: "tools" },
          send,
          spans.map(([name, a, b]) => {
            const make = button(name, () => talk("/api/digest", { from: epoch(a), to: epoch(shift(b, 1)) }, make));
            return make;
          }),
        ),
        suggest(QUESTIONS, question, () => send.click()),
        answer,
      ),
    ),
  );

  async function look() {
    await attempt(
      async () => {
        const query = new URLSearchParams({ q: search.value });
        if (which.read()) query.set("camera", which.read());
        const got = await api(`/api/scenes?${query}`);
        if (gone) return;
        fill(understood, el("b", {}, `${got.items.length} 個畫面`), got.understood.length ? `理解為　${got.understood.join("　／　")}` : "");
        fill(
          results,
          got.items.map((s) =>
            el(
              "figure",
              { class: "card" },
              el("img", { src: `/api/scenes/${s.id}/image`, loading: "lazy", alt: s.caption, onclick: () => show(s) }),
              el(
                "figcaption",
                {},
                el("b", {}, s.camera_name),
                el("time", {}, when(s.at)),
                s.match_percent != null && el("span", { class: "muted" }, `相似 ${s.match_percent}%`),
                el("p", {}, s.caption),
                button("看錄影", () => go("playback", { camera: s.camera, at: s.at })),
              ),
            ),
          ),
          !got.items.length && nothing("沒有找到", el("p", {}, "攝影機要先開「描述畫面」，才有東西可以找"), link("places", {}, "去設定攝影機")),
        );
      },
      null,
      run,
    );
  }

  const show = (s) =>
    dialog(
      `${s.camera_name}　${when(s.at, true)}`,
      el("div", {}, el("img", { class: "full", src: `/api/scenes/${s.id}/image`, alt: s.caption }), el("p", {}, s.caption)),
      { wide: true },
    );

  async function talk(path, body, trigger) {
    if (path === "/api/ask" && !body.question.trim()) return say("請先輸入問題");
    fill(answer, el("p", { class: "muted" }, "整理中，通常要幾秒到幾十秒"));
    const ok = await attempt(
      async () => {
        const got = await api(path, body);
        if (!gone) draw(got);
      },
      null,
      trigger,
    );
    if (!ok) fill(answer);
  }

  function draw(got) {
    const key = (s) => `${s.kind === "event" ? "E" : "S"}${s.id}`;
    const open_ = (s) => (s.kind === "event" ? go("events", { id: s.id }) : show({ ...s, camera_name: cameraName(s.camera), caption: s.text }));
    const pieces = got.text.split(/(\[[ES]\d+\])/).map((part) => {
      const source = got.sources.find((s) => `[${key(s)}]` === part);
      return source ? button(key(source), () => open_(source), { class: "cite", title: source.text }) : part;
    });
    fill(
      answer,
      got.warning && el("p", { class: "warn" }, got.warning),
      got.understood.length > 0 && el("p", { class: "understood" }, `理解為　${got.understood.join("　／　")}`),
      el("div", { class: "answer-text" }, pieces),
      got.sources.length > 0 &&
        el(
          "details",
          {},
          el("summary", {}, `出處 ${got.sources.length} 筆`),
          el(
            "ul",
            {},
            got.sources.map((s) =>
              el(
                "li",
                {},
                button(key(s), () => open_(s), { class: "cite" }),
                ` ${when(s.at)}　${s.text}`,
              ),
            ),
          ),
        ),
    );
  }

  look();
  return () => (gone = true);
}
