import { api, el, every, fill, hm, hub, link, nothing, say } from "./base.js";
import { columns, figure } from "./charts.js";
import { tile } from "./live.js";
import { eventRow } from "./events.js";

export function open(main) {
  let gone = false;
  const figures = el("dl", { class: "figures" });
  const trouble = el("div", { class: "troubles" });
  const chart = el("section", { class: "panel" });
  const latest = el("section", { class: "panel latest" });
  const cameras = hub.cameras.filter((c) => c.body.active && c.body.url).slice(0, 4);
  const tiles = cameras.map((c) => tile(c, { onclick: () => (location.hash = `#wall?camera=${c.id}`) }));
  const live = el(
    "section",
    { class: "panel" },
    el("h3", {}, "即時影像", link("wall", {}, "看全部")),
    tiles.length
      ? el(
          "div",
          { class: "screens w2" },
          tiles.map((t) => t.node),
        )
      : nothing("還沒有接影像的攝影機", link("places", {}, "去新增攝影機")),
  );
  main.append(figures, trouble, el("div", { class: "home-grid" }, live, latest, chart));

  async function load() {
    try {
      const { today } = await api("/api/me");
      const [pulse, health, orders, report, events, system] = await Promise.all([
        api("/api/pulse"),
        api("/api/cameras/health"),
        api("/api/docs/orders"),
        api(`/api/report?first=${today}&last=${today}`),
        api("/api/events"),
        api("/api/system"),
      ]);
      if (gone) return;
      const wanted = hub.cameras.filter((c) => c.body.active && c.body.url);
      const up = wanted.filter((c) => health[c.id]?.up);
      const waiting = orders.filter((o) => o.body.state === "todo" || o.body.state === "doing");
      const late = waiting.filter((o) => o.body.due && o.body.due < today);
      fill(
        figures,
        figure("未處理警報", pulse.open.toLocaleString(), pulse.urgent ? `其中緊急 ${pulse.urgent} 筆` : "沒有緊急的", {
          class: pulse.urgent ? "bad" : "",
        }),
        figure("今天的警報", report.total.toLocaleString(), report.handled.percent == null ? "還沒有" : `已處理 ${report.handled.percent}%`),
        figure("攝影機連線", `${up.length}／${wanted.length}`, up.length === wanted.length ? "全部正常" : `${wanted.length - up.length} 台沒有畫面`, {
          class: up.length < wanted.length ? "bad" : "",
        }),
        figure("進行中的工單", String(waiting.length), late.length ? `逾期 ${late.length} 張` : "沒有逾期", { class: late.length ? "bad" : "" }),
      );
      const down = wanted.filter((c) => health[c.id] && !health[c.id].up);
      fill(
        trouble,
        down.map((c) =>
          el("p", {}, el("b", {}, c.body.name), `從 ${hm(health[c.id].since)} 起沒有畫面${health[c.id].problem ? `：${health[c.id].problem}` : ""}`),
        ),
        Object.entries(system.problems).map(([part, text]) => el("p", {}, el("b", {}, part), text)),
      );
      const now = Number(hm(Date.now() / 1000).slice(0, 2));
      const hourly = Array.from({ length: 24 }, (_, h) => ({
        label: String(h),
        title: `${h}:00`,
        count: report.channels.reduce((sum, c) => sum + c.hours[h], 0),
      }));
      fill(
        chart,
        el("h3", {}, "今天每小時的警報", link("report", {}, "看報表")),
        report.total ? columns(hourly.slice(0, now + 1), { every: 3, height: 96 }) : nothing("今天還沒有警報"),
      );
      fill(
        latest,
        el("h3", {}, "最新警報", link("events", {}, "看全部")),
        events.items.length
          ? events.items.slice(0, 7).map((x) => el("a", { class: "plain", href: `#events?id=${x.id}` }, eventRow(x)))
          : nothing("還沒有收到警報"),
      );
    } catch (error) {
      say(error.message);
    }
  }
  load();
  addEventListener("alarm", load);
  const stop = every(10_000, load);
  return () => {
    gone = true;
    stop();
    removeEventListener("alarm", load);
    tiles.forEach((t) => t.close());
  };
}
