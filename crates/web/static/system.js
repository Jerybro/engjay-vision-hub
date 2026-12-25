import { ago, api, el, fill, say, when } from "./base.js";

export function open(main) {
  let gone = false;

  async function load() {
    try {
      const got = await api("/api/system");
      if (!gone) draw(got);
    } catch (error) {
      say(error.message);
    }
  }

  function ai(x) {
    if (!x.model) {
      return el("p", {}, "沒有啟用。接上看圖模型後，每筆警報會自動附上 AI 的看法；設定方式見 README。");
    }
    const retry = async () => {
      say(`重新排入 ${(await api("/api/verify/retry", {})).count} 筆`);
      load();
    };
    return el("div", {}, el("p", {}, `模型 ${x.model}，等待複核 ${x.waiting} 筆，失敗 ${x.failed} 筆`),
      x.problem && el("p", { class: "wrong" }, x.problem),
      x.failed > 0 && el("button", { type: "button", onclick: () => retry().catch((e) => say(e.message)) }, "失敗的重做"));
  }

  function draw(x) {
    fill(main,
      el("section", {}, el("h2", {}, "裝置"), x.devices.length ? el("table", {},
        el("thead", {}, el("tr", {}, ["名稱", "最後收到", "警報", "看不懂的"].map((t, i) => el("th", { class: i > 1 && "number" }, t)))),
        el("tbody", {}, x.devices.map((d) => el("tr", {}, el("td", {}, d.name), el("td", {}, ago(d.last_seen)),
          el("td", { class: "number" }, d.events.toLocaleString()), el("td", { class: "number" }, String(d.pending))))))
        : el("p", {}, "還沒有登記裝置。在這台電腦執行 ", el("code", {}, "hub device 名稱"), "，再把印出的網址填進裝置的「上報平台」。")),
      el("section", {}, el("h2", {}, "AI 複核"), ai(x.ai)),
      el("section", {}, el("h2", {}, "看不懂的上報"), x.pending.length
        ? x.pending.map((p) => el("details", {}, el("summary", {}, `${when(p.at)}　${p.device}　${p.reasons.join("；")}`), el("pre", {}, p.raw)))
        : el("p", {}, "沒有")));
  }

  const timer = setInterval(() => !document.hidden && !main.querySelector("details[open]") && load(), 10_000);
  load();
  return () => {
    gone = true;
    clearInterval(timer);
  };
}
