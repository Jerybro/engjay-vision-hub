import { api, el, fill, say } from "./base.js";

const share = (r) => (r.percent == null ? "沒有資料" : `${r.percent}%`);
const base = (r) => `${r.part.toLocaleString()}／${r.whole.toLocaleString()} 筆`;

function shift(date, days) {
  const at = new Date(`${date}T00:00:00Z`);
  at.setUTCDate(at.getUTCDate() + days);
  return at.toISOString().slice(0, 10);
}

export function open(main) {
  let gone = false;
  const first = el("input", { type: "date", "aria-label": "開始日期" });
  const last = el("input", { type: "date", "aria-label": "結束日期" });
  const save = el("a", { class: "button", download: true }, "下載 CSV");
  const body = el("div", { class: "report-body" });
  const quick = [["今天", 0], ["近 7 天", 6], ["近 30 天", 29]].map(([text, days]) =>
    el("button", { type: "button", onclick: () => { last.value = today; first.value = shift(today, -days); load(); } }, text));
  let today;
  main.append(el("header", { class: "range" }, el("div", { class: "tabs" }, quick), first, "到", last,
    save, el("button", { type: "button", onclick: () => print() }, "列印")), body);
  first.onchange = last.onchange = () => load();

  async function load() {
    const query = new URLSearchParams({ first: first.value, last: last.value });
    save.href = `/api/report.csv?${query}`;
    try {
      const got = await api(`/api/report?${query}`);
      if (!gone) draw(got);
    } catch (error) {
      say(error.message);
    }
  }

  function draw(r) {
    if (!r.total) return fill(body, el("p", { class: "nothing" }, "這段時間沒有警報"));
    const figure = (name, value, note) => el("div", {}, el("dt", {}, name), el("dd", {}, value), el("dd", { class: "note" }, note));
    fill(body,
      el("dl", { class: "figures" },
        figure("警報", r.total.toLocaleString(), r.statuses.map((s) => `${s.name} ${s.count}`).join("　")),
        figure("已處理", share(r.handled), base(r.handled)),
        figure("誤報", share(r.false_rate), `${base(r.false_rate)}，只算已判定的`),
        figure("AI 與人判斷相同", share(r.ai_agree), base(r.ai_agree)),
        figure("處理時間", r.median_minutes == null ? "沒有資料" : `${r.median_minutes} 分鐘`, "中位數，從收到算起")),
      el("section", {}, el("h2", {}, "每天的警報數"), days(r.days)),
      el("section", {}, el("h2", {}, "哪一種最多"), kinds(r.kinds)),
      el("section", {}, el("h2", {}, "什麼時候、在哪裡"), hours(r.channels)));
  }

  function days(items) {
    const top = Math.max(...items.map((d) => d.count));
    const every = Math.ceil(items.length / 10);
    return el("div", { class: "days", role: "img", "aria-label": items.map((d) => `${d.date} ${d.count} 筆`).join("，") },
      items.map((d, i) => el("div", { class: "day", title: `${d.date}　${d.count} 筆` },
        el("b", {}, items.length <= 14 || d.count === top ? String(d.count) : ""),
        el("i", { style: { height: `${(d.count / top) * 140}px` } }),
        el("span", {}, i % every === 0 ? d.date.slice(5).replace("-", "/") : ""))));
  }

  function kinds(items) {
    return el("table", { class: "kinds" },
      el("thead", {}, el("tr", {}, el("th", {}, "類型"), el("th", {}, ""), el("th", { class: "number" }, "筆數"), el("th", { class: "number" }, "誤報"))),
      el("tbody", {}, items.map((k) => el("tr", { title: `${k.name}　${k.count} 筆` }, el("td", {}, k.name),
        el("td", { class: "bar" }, el("i", { style: { width: `${(k.count / items[0].count) * 100}%` } })),
        el("td", { class: "number" }, String(k.count)),
        el("td", { class: "number" }, k.false_rate.percent == null ? "尚無判定" : `${k.false_rate.percent}%　${k.false_rate.part}／${k.false_rate.whole}`)))));
  }

  function hours(items) {
    const top = Math.max(...items.flatMap((c) => c.hours));
    const level = (n) => (n ? Math.ceil((n / top) * 5) : 0);
    return el("div", { class: "scroll" }, el("table", { class: "hours" },
      el("thead", {}, el("tr", {}, el("th", {}, "攝影機"), Array.from({ length: 24 }, (_, h) => el("th", {}, h % 3 ? "" : String(h))), el("th", { class: "number" }, "合計"))),
      el("tbody", {}, items.map((c) => el("tr", {}, el("td", {}, c.name),
        c.hours.map((n, h) => el("td", { class: `heat h${level(n)}`, title: `${c.name}　${h}:00 到 ${h + 1}:00　${n} 筆` }, n ? String(n) : "")),
        el("td", { class: "number" }, String(c.count)))))));
  }

  (async () => {
    try {
      ({ today } = await api("/api/system"));
      last.value = today;
      first.value = shift(today, -6);
      if (!gone) await load();
    } catch (error) {
      say(error.message);
    }
  })();
  return () => (gone = true);
}
