// 圖表。每張圖滑過去都看得到數字，另外也能打開表格看。

import { el } from "./base.js";

/** 直條：items 是 [{ label, count, title }]。 */
export function columns(items, { height = 140, every = Math.ceil(items.length / 12), numbers = items.length <= 14 } = {}) {
  const top = Math.max(1, ...items.map((d) => d.count));
  return el(
    "div",
    { class: "columns", role: "img", "aria-label": items.map((d) => `${d.title ?? d.label} ${d.count}`).join("，") },
    items.map((d, i) =>
      el(
        "div",
        { class: "column", title: `${d.title ?? d.label}　${d.count.toLocaleString()}` },
        el("b", {}, numbers || (d.count === top && top > 1) ? String(d.count) : ""),
        el("i", { style: { height: `${(d.count / top) * height}px` } }),
        el("span", {}, i % every === 0 ? d.label : ""),
      ),
    ),
  );
}

/** 兩條一組的直條，例如進和出。 */
export function pairs(items, [first, second]) {
  const top = Math.max(1, ...items.flatMap((d) => [d.a, d.b]));
  const every = Math.ceil(items.length / 12);
  return el(
    "div",
    {},
    el("p", { class: "legend" }, el("i", { class: "a" }), first, el("i", { class: "b" }), second),
    el(
      "div",
      { class: "columns" },
      items.map((d, i) =>
        el(
          "div",
          { class: "column", title: `${d.title}　${first} ${d.a}　${second} ${d.b}` },
          el(
            "div",
            { class: "twin" },
            el("i", { class: "a", style: { height: `${(d.a / top) * 130}px` } }),
            el("i", { class: "b", style: { height: `${(d.b / top) * 130}px` } }),
          ),
          el("span", {}, i % every === 0 ? d.label : ""),
        ),
      ),
    ),
  );
}

/** 橫條表：rows 是 [{ name, count, more }]，more 是右邊另外一欄的文字。 */
export function bars(rows, [name, amount, more]) {
  const top = Math.max(1, ...rows.map((r) => r.count));
  return el(
    "table",
    { class: "bars" },
    el(
      "thead",
      {},
      el("tr", {}, el("th", {}, name), el("th", {}, ""), el("th", { class: "number" }, amount), more && el("th", { class: "number" }, more)),
    ),
    el(
      "tbody",
      {},
      rows.map((r) =>
        el(
          "tr",
          { title: `${r.name}　${r.count}` },
          el("td", {}, r.name),
          el("td", { class: "bar" }, el("i", { style: { width: `${(r.count / top) * 100}%` } })),
          el("td", { class: "number" }, r.count.toLocaleString()),
          more && el("td", { class: "number" }, r.more),
        ),
      ),
    ),
  );
}

/** 每列 24 小時的深淺圖。 */
export function hours(rows, first) {
  const top = Math.max(1, ...rows.flatMap((c) => c.hours));
  const level = (n) => (n ? Math.ceil((n / top) * 5) : 0);
  return el(
    "div",
    { class: "scroll" },
    el(
      "table",
      { class: "hours" },
      el(
        "thead",
        {},
        el(
          "tr",
          {},
          el("th", {}, first),
          Array.from({ length: 24 }, (_, h) => el("th", {}, h % 3 ? "" : String(h))),
          el("th", { class: "number" }, "合計"),
        ),
      ),
      el(
        "tbody",
        {},
        rows.map((c) =>
          el(
            "tr",
            {},
            el("td", {}, c.name),
            c.hours.map((n, h) => el("td", { class: `heat h${level(n)}`, title: `${c.name}　${h}:00 到 ${h + 1}:00　${n} 筆` }, n ? String(n) : "")),
            el("td", { class: "number" }, String(c.count)),
          ),
        ),
      ),
    ),
  );
}

export const figure = (name, value, note, props = {}) =>
  el("div", props, el("dt", {}, name), el("dd", {}, value), note && el("dd", { class: "note" }, note));

/** 用量條，例如硬碟。 */
export function meter(name, used, total, text) {
  const percent = total ? Math.round((used / total) * 100) : 0;
  return el(
    "div",
    { class: "meter" },
    el("span", {}, name),
    el("div", { class: percent > 90 ? "full" : "" }, el("i", { style: { width: `${percent}%` } })),
    el("b", {}, total ? text : "量不到"),
  );
}
