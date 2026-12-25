// 表單元件。每個元件回傳 { node, read }：node 放進畫面，read() 拿目前的值。

import { attempt, button, dialog, el, fill, remove, save, sure } from "./base.js";

let count = 0;
const wrap = (name, input, hint) => {
  input.id ||= `field-${++count}`;
  return el("div", { class: "field" }, el("label", { for: input.id }, name), input, hint && el("small", {}, hint));
};

export function text(name, value = "", { hint, type = "text", ...props } = {}) {
  const input = type === "area" ? el("textarea", { rows: 3, ...props }) : el("input", { type, ...props });
  input.value = value ?? "";
  return { node: wrap(name, input, hint), read: () => input.value.trim(), input };
}

export function number(name, value, { hint, min = 0, max, step = 1, unit } = {}) {
  const input = el("input", { type: "number", min, max, step, required: true });
  input.value = value;
  const node = wrap(unit ? `${name}（${unit}）` : name, input, hint);
  return { node, read: () => Number(input.value), input };
}

/** options：[[值, 文字], …]，值原樣傳回，不會變成字串。 */
export function choose(name, options, value, { hint, onchange } = {}) {
  // 清單還沒載入，或原本選的已經不在：留著原值，不能默默換成第一項
  if (value != null && !options.some(([v]) => v === value)) options = [...options, [value, "原本的設定（清單裡找不到）"]];
  const input = el(
    "select",
    {},
    options.map(([, label], i) => el("option", { value: i }, label)),
  );
  input.selectedIndex = Math.max(
    0,
    options.findIndex(([v]) => v === value),
  );
  const read = () => options[input.selectedIndex]?.[0];
  if (onchange) input.addEventListener("change", () => onchange(read()));
  return { node: wrap(name, input, hint), read, input };
}

export function toggle(name, value, { hint, onchange } = {}) {
  const input = el("input", { type: "checkbox", role: "switch" });
  input.checked = Boolean(value);
  if (onchange) input.addEventListener("change", () => onchange(input.checked));
  return { node: el("label", { class: "switch" }, input, el("span", {}, name, hint && el("small", {}, hint))), read: () => input.checked, input };
}

/** 可以選很多個；allowNew 時可以自己打字加。 */
export function many(name, options, values = [], { hint, allowNew } = {}) {
  const all = [...options];
  for (const v of values) if (!all.some(([o]) => o === v)) all.push([v, String(v)]);
  const chosen = new Set(values);
  const box = el("div", { class: "chips", role: "group", "aria-label": name });
  const typed =
    allowNew &&
    el("input", {
      placeholder: allowNew,
      maxlength: 60,
      onkeydown: (e) => {
        const value = typed.value.trim();
        if (e.key !== "Enter") return;
        e.preventDefault();
        if (!value) return;
        if (!all.some(([o]) => o === value)) all.push([value, value]);
        chosen.add(value);
        typed.value = "";
        draw();
      },
    });
  function draw() {
    fill(
      box,
      all.map(([value, label]) =>
        button(
          label,
          () => {
            chosen.delete(value) || chosen.add(value);
            draw();
          },
          { "aria-pressed": chosen.has(value) },
        ),
      ),
    );
  }
  draw();
  const read = () => {
    const extra = typed && typed.value.trim();
    return [...new Set([...chosen, ...(extra ? [extra] : [])])];
  };
  return { node: el("div", { class: "field" }, el("span", { class: "label" }, name), box, typed, hint && el("small", {}, hint)), read };
}

const DAYS = [
  [1, "一"],
  [2, "二"],
  [3, "三"],
  [4, "四"],
  [5, "五"],
  [6, "六"],
  [7, "日"],
];
const minutes = (clock) => clock.split(":").reduce((sum, part) => sum * 60 + Number(part), 0);
const clock = (m) => `${String(Math.floor(m / 60) % 24).padStart(2, "0")}:${String(m % 60).padStart(2, "0")}`;

/** 時段；一列都沒有就是全天。 */
export function schedule(value = []) {
  const rows = [];
  const box = el("div", { class: "slots" });
  const draw = () => fill(box, rows.length ? rows.map((r) => r.node) : el("small", {}, "目前是每天全天"));
  function add(slot) {
    const days = many("星期", DAYS, slot.days);
    const from = el("input", { type: "time", value: clock(slot.from), "aria-label": "開始" });
    const to = el("input", { type: "time", value: clock(slot.to), "aria-label": "結束" });
    const row = {
      node: el(
        "div",
        { class: "slot" },
        days.node,
        el(
          "div",
          { class: "span" },
          from,
          "到",
          to,
          button(
            "移除",
            () => {
              rows.splice(rows.indexOf(row), 1);
              draw();
            },
            { class: "quiet" },
          ),
        ),
      ),
      read: () => ({ days: days.read().sort(), from: minutes(from.value), to: minutes(to.value) || 1440 }),
    };
    rows.push(row);
    draw();
  }
  value.forEach(add);
  draw();
  const presets = el(
    "div",
    { class: "chips" },
    button("加上班時間", () => add({ days: [1, 2, 3, 4, 5], from: 480, to: 1080 })),
    button("加夜間", () => add({ days: [1, 2, 3, 4, 5, 6, 7], from: 1320, to: 360 })),
    button("加週末", () => add({ days: [6, 7], from: 0, to: 1440 })),
  );
  const node = el("div", { class: "field" }, el("span", { class: "label" }, "什麼時段"), box, presets, el("small", {}, "結束比開始早，就是跨到隔天"));
  return { node, read: () => rows.map((r) => r.read()) };
}

/** 新增或修改一筆設定的對話框。build 回傳 { node, read }；存好後呼叫 done。 */
export function editor({ title, kind, doc, build, done, removable = true, question, extra = [], wide }) {
  const form = build(doc?.body);
  const submit = button(
    "儲存",
    async () => {
      if (await attempt(() => save(kind, doc, form.read()), "已儲存", submit)) {
        close();
        done();
      }
    },
    { class: "main" },
  );
  const erase =
    doc &&
    removable &&
    button(
      "刪除",
      () =>
        sure(question ?? "刪除後不能復原，要刪除嗎？", "刪除", async () => {
          await remove(kind, doc.id);
          close();
          done();
        }),
      { class: "danger quiet" },
    );
  const close = dialog(title, form.node, { actions: [erase, ...extra, submit].filter(Boolean), wide, onclose: form.close });
  return close;
}

/** 很多欄位排在一起；read() 回傳 { 欄位名: 值 }。 */
export function group(fields, className = "fields") {
  const parts = Object.entries(fields);
  return {
    node: el(
      "div",
      { class: className },
      parts.map(([, f]) => f.node),
    ),
    read: () => Object.fromEntries(parts.map(([key, f]) => [key, f.read()])),
  };
}
