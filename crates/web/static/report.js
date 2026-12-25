import { api, button, cameraName, el, fill, heading, hub, nothing, say, shift } from "./base.js";
import { bars, columns, figure, hours, pairs } from "./charts.js";
import { choose } from "./forms.js";

const share = (r) => (r.percent == null ? "沒有資料" : `${r.percent}%`);
const base = (r) => `${r.part.toLocaleString()}／${r.whole.toLocaleString()} 筆`;

export function open(main) {
  let gone = false,
    asked = 0;
  const today = hub.today;
  const first = el("input", { type: "date", "aria-label": "開始日期", value: shift(today, -6), onchange: load });
  const last = el("input", { type: "date", "aria-label": "結束日期", value: today, onchange: load });
  const site = choose("地點", [[null, "全部地點"], ...hub.sites.map((s) => [s.id, s.body.name])], null, { onchange: load });
  const csv = el("a", { class: "button", download: true }, "下載 CSV");
  const body = el("div", { class: "report-body" });
  const quick = [
    ["今天", 0],
    ["近 7 天", 6],
    ["近 30 天", 29],
  ].map(([text, days]) =>
    button(text, () => {
      last.value = today;
      first.value = shift(today, -days);
      load();
    }),
  );
  main.append(
    heading(
      "報表",
      null,
      el("div", { class: "tabs" }, quick),
      first,
      "到",
      last,
      site.node,
      csv,
      button("列印", () => print()),
    ),
    body,
  );

  async function load() {
    const mine = ++asked;
    const query = new URLSearchParams({ first: first.value, last: last.value });
    if (site.read()) query.set("site", site.read());
    csv.href = `/api/report.csv?${query}`;
    try {
      const [report, crossings, tasks] = await Promise.all([api(`/api/report?${query}`), api(`/api/crossings?${query}`), api("/api/docs/tasks")]);
      if (!gone && mine === asked) draw(report, crossings, tasks);
    } catch (error) {
      say(error.message);
    }
  }

  function draw(r, crossings, tasks) {
    const alarms = r.total
      ? [
          el(
            "dl",
            { class: "figures" },
            figure("警報", r.total.toLocaleString(), r.statuses.map((s) => `${s.name} ${s.count}`).join("　")),
            figure("已處理", share(r.handled), base(r.handled)),
            figure("誤報", share(r.false_rate), `${base(r.false_rate)}，只算已判定的`),
            figure("AI 與人判斷相同", share(r.ai_agree), base(r.ai_agree)),
            figure("處理時間", r.median_minutes == null ? "沒有資料" : `${r.median_minutes} 分鐘`, "中位數，從收到算起"),
          ),
          el(
            "section",
            { class: "panel" },
            el("h3", {}, "每天的警報數"),
            columns(r.days.map((d) => ({ label: d.date.slice(5).replace("-", "/"), title: d.date, count: d.count }))),
          ),
          el(
            "section",
            { class: "panel" },
            el("h3", {}, "哪一種最多"),
            bars(
              r.kinds.map((k) => ({
                ...k,
                more: k.false_rate.percent == null ? "尚無判定" : `${k.false_rate.percent}%　${k.false_rate.part}／${k.false_rate.whole}`,
              })),
              ["類型", "筆數", "誤報"],
            ),
          ),
          el("section", { class: "panel" }, el("h3", {}, "什麼時候、在哪裡"), hours(r.channels, "攝影機")),
        ]
      : [nothing("這段時間沒有警報")];
    fill(body, alarms, flows(crossings, tasks));
  }

  /** 人流、車流：每個計數任務一張圖。一天看每小時，多天看每天。 */
  function flows(rows, tasks) {
    const oneDay = first.value === last.value;
    return [...new Set(rows.map((r) => r.task))].map((id) => {
      const mine = rows.filter((r) => r.task === id);
      const keys = [];
      if (oneDay) for (let h = 0; h < 24; h++) keys.push([`${h}`, `${h}:00`, (r) => r.hour === h]);
      else
        for (let d = first.value; d <= last.value; d = shift(d, 1)) {
          const date = d;
          keys.push([date.slice(5).replace("-", "/"), date, (r) => r.date === date]);
        }
      const items = keys.map(([label, title, fits]) => {
        const some = mine.filter(fits);
        return { label, title, a: some.reduce((n, r) => n + r.to_right, 0), b: some.reduce((n, r) => n + r.to_left, 0) };
      });
      const total = (key) => items.reduce((n, i) => n + i[key], 0).toLocaleString();
      return el(
        "section",
        { class: "panel" },
        el("h3", {}, `${tasks.find((t) => t.id === id)?.body.name ?? "已刪除的任務"}（${cameraName(mine[0].camera)}）`),
        el("p", { class: "muted" }, `往右側 ${total("a")}　往左側 ${total("b")}`),
        pairs(items, ["往右側", "往左側"]),
      );
    });
  }

  load();
  return () => (gone = true);
}
