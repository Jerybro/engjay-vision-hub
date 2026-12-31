import { api, attempt, button, can, dialog, el, every, fill, go, heading, hub, nothing, say, when } from "./base.js";
import * as forms from "./forms.js";
import { orderForm } from "./orders.js";

const STATUS = [
  ["open", "未處理"],
  ["confirmed", "屬實"],
  ["false_alarm", "誤報"],
  ["ignored", "不關注"],
];
const CHOICES = [
  ["confirmed", "屬實", "1"],
  ["false_alarm", "誤報", "2"],
  ["ignored", "不關注", "3"],
];
const SEVERITY = [
  ["high", "緊急"],
  ["medium", "注意"],
  ["low", "一般"],
];
const statusName = (code) => STATUS.find(([c]) => c === code)?.[1] ?? code;

export const mark = (x) => el("i", { class: `severity ${x.severity}`, title: x.severity_name });
export const eventRow = (x) =>
  el(
    "div",
    { class: "row" },
    mark(x),
    el("span", { class: "kind" }, x.kind_name),
    el("span", { class: `status ${x.status}` }, x.status_name),
    el("span", { class: "where" }, x.channel_name),
    el("time", {}, when(x.happened_at)),
  );

export const picture = (x) =>
  x.has_image
    ? el(
        "div",
        { class: "picture" },
        el("img", { src: `/api/events/${x.id}/image`, alt: `${x.channel_name}的警報畫面` }),
        x.areas.map((a) =>
          el("i", { class: "box", style: { left: `${a.x * 100}%`, top: `${a.y * 100}%`, width: `${a.w * 100}%`, height: `${a.h * 100}%` } }),
        ),
      )
    : el("p", { class: "no-picture" }, x.image_note || "沒有影像");

export function open(main, params) {
  let items = [],
    next = null,
    chosen = Number(params.get("id")) || null,
    asked = 0,
    pages = 1;
  let grid = localStorage.getItem("events") === "grid";
  const picked = new Set();
  const search = el("input", {
    type: "search",
    maxlength: 200,
    value: params.get("q") ?? "",
    "aria-label": "搜尋警報",
    placeholder: "用一句話找，例如：昨天晚上碼頭沒戴安全帽，還沒處理的",
  });
  const pick = (name, options, code) => {
    const wanted = params.get(code);
    const one = options.find(([v]) => String(v) === wanted)?.[0] ?? null;
    return forms.choose(name, [[null, `全部${name}`], ...options], one, { onchange: () => load() });
  };
  const filters = {
    status: pick("狀態", STATUS, "status"),
    severity: pick("程度", SEVERITY, "severity"),
    camera: pick(
      "攝影機",
      hub.cameras.map((c) => [c.id, c.body.name]),
      "camera",
    ),
  };
  const understood = el("p", { class: "understood", "aria-live": "polite" });
  const rows = el("div", { class: "rows", role: "listbox", "aria-label": "警報清單", tabindex: 0 });
  const more = button("載入更早的", loadMore, { class: "more", hidden: true });
  const batch = el("div", { class: "batch", hidden: true });
  const list = el("div", { class: "list" }, batch, rows, more);
  const detail = el("section", { class: "detail", "aria-label": "警報內容" });
  const split = el("div", { class: "split" }, list, detail);
  const view = button(grid ? "看清單" : "看圖片", () => {
    grid = !grid;
    localStorage.setItem("events", grid ? "grid" : "list");
    view.textContent = grid ? "看清單" : "看圖片";
    draw();
  });
  main.append(
    el(
      "header",
      { class: "filter" },
      el(
        "form",
        {
          class: "search",
          onsubmit: (e) => {
            e.preventDefault();
            load();
          },
        },
        search,
        el("button", { class: "main" }, "搜尋"),
      ),
      el(
        "div",
        { class: "tools" },
        Object.values(filters).map((f) => f.node),
        view,
      ),
      understood,
    ),
    split,
  );

  function address(before) {
    const query = new URLSearchParams({ q: search.value });
    for (const [key, f] of Object.entries(filters)) if (f.read() != null) query.set(key, f.read());
    if (before) query.set("before", before);
    return `/api/events?${query}`;
  }

  async function load(quiet = false) {
    const mine = ++asked;
    let got;
    try {
      got = await api(address());
    } catch (error) {
      if (!quiet) say(error.message);
      return;
    }
    if (mine !== asked) return; // 已經有更新的查詢，這個結果不要了
    const print = (all) => all.map((x) => `${x.id}${x.status}${x.verdict}`).join();
    if (quiet && print(got.items) === print(items)) return;
    ({ items, next } = got);
    pages = 1;
    if (!quiet) picked.clear();
    const rules = got.understood.length ? `理解為　${got.understood.join("　／　")}` : "";
    fill(understood, el("b", {}, `${got.total.toLocaleString()} 筆`), rules);
    draw();
    const asked_for = !quiet && params.has("id") ? chosen : null; // 從別頁點過來看某一筆
    params.delete("id");
    if (asked_for) choose(asked_for);
    else if (!items.length) empty();
    else if (!quiet || !chosen) choose(items[0].id);
  }

  async function loadMore() {
    const mine = asked;
    await attempt(
      async () => {
        const got = await api(address(next));
        if (mine !== asked) return;
        items = items.concat(got.items);
        next = got.next;
        pages += 1;
        draw();
      },
      null,
      more,
    );
  }

  function draw() {
    split.classList.toggle("grid", grid);
    fill(
      rows,
      items.map((x) => {
        const row = eventRow(x);
        Object.assign(row, { id: `row-${x.id}`, onclick: () => choose(x.id) });
        row.setAttribute("role", "option");
        row.setAttribute("aria-selected", x.id === chosen);
        {
          row.append(
            el("input", {
              type: "checkbox",
              "aria-label": "選取",
              checked: picked.has(x.id),
              onclick: (e) => {
                e.stopPropagation();
                e.target.checked ? picked.add(x.id) : picked.delete(x.id);
                drawBatch();
              },
            }),
          );
        }
        if (grid)
          row.prepend(
            x.has_image ? el("img", { src: `/api/events/${x.id}/image`, loading: "lazy", alt: "" }) : el("div", { class: "no-thumb" }, "沒有影像"),
          );
        return row;
      }),
    );
    more.hidden = !next;
    drawBatch();
  }

  function drawBatch() {
    batch.hidden = !picked.size;
    // 選到的都還沒處理，才能一起處理
    const open = can("operator") && items.filter((x) => picked.has(x.id)).every((x) => x.status === "open");
    const act = (status) =>
      attempt(async () => {
        const got = await api("/api/events/handle", { ids: [...picked], status });
        say(`已處理 ${got.done} 筆${got.skipped ? `，${got.skipped} 筆別人先處理了` : ""}`);
        picked.clear();
        await load();
      });
    fill(
      batch,
      el("b", {}, `已選 ${picked.size} 筆`),
      open && CHOICES.map(([code, name]) => button(name, () => act(code))),
      el("a", { class: "button", href: `/api/events/pack.zip?ids=${[...picked].join()}`, download: true }, "下載（含影像）"),
      button("全選這頁", () => {
        items.slice(0, 100).forEach((x) => picked.add(x.id));
        draw();
      }),
      button(
        "取消",
        () => {
          picked.clear();
          draw();
        },
        { class: "quiet" },
      ),
    );
  }

  function empty() {
    chosen = null;
    const first = !search.value && Object.values(filters).every((f) => f.read() == null);
    fill(
      detail,
      nothing(
        first ? "還沒有收到任何警報" : "沒有符合的警報",
        el("p", {}, first ? "到「AI 任務」設定要看什麼，或到「系統與帳號」登記裝置" : "換個說法，或把篩選改回全部"),
      ),
    );
  }

  async function choose(id) {
    chosen = id;
    for (const row of rows.children) row.setAttribute("aria-selected", row.id === `row-${id}`);
    rows.setAttribute("aria-activedescendant", `row-${id}`);
    document.getElementById(`row-${id}`)?.scrollIntoView({ block: "nearest" });
    try {
      const got = await api(`/api/events/${id}`);
      if (chosen === id) show(got);
    } catch (error) {
      say(error.message);
    }
  }

  function show(x) {
    const note = el("input", { id: "note", maxlength: 1000, placeholder: "備註，可以不填", "aria-label": "備註" });
    const act = (code) => handle(x, code, note);
    fill(
      detail,
      heading(
        x.kind_name,
        `${x.channel_name}　${when(x.happened_at, true)}　${x.device}`,
        mark(x),
        x.severity_name,
        el("span", { class: `status ${x.status}` }, x.status_name),
      ),
      picture(x),
      x.detail && el("p", { class: "why" }, x.detail),
      el(
        "div",
        { class: "opinion" },
        el("b", {}, `AI 複核：${x.verdict_name}`),
        x.verdict_reason && el("span", {}, x.verdict_reason),
        x.caption && el("span", {}, `畫面：${x.caption}`),
      ),
      can("operator") &&
        el(
          "div",
          { class: "handle" },
          note,
          CHOICES.map(([code, name, key]) =>
            button(name, () => act(code), { "data-code": code, disabled: x.status === code, title: `快速鍵 ${key}` }),
          ),
          x.status !== "open" && button("改回未處理", () => act("open"), { class: "quiet" }),
        ),
      el(
        "div",
        { class: "tools" },
        x.camera && button("看當時的錄影", () => go("playback", { camera: x.camera, at: x.happened_at })),
        can("operator") &&
          button("開工單", () => orderForm(null, { event: x.id, title: `${x.channel_name}：${x.kind_name}` }, () => say("工單已建立"))),
        can("operator") && x.has_image && button("加入資料集", () => addSample(x)),
      ),
      x.actions.length > 0 &&
        el(
          "ol",
          { class: "history" },
          x.actions.map((a) =>
            el(
              "li",
              {},
              el("time", {}, when(a.at)),
              ` ${a.who}：${statusName(a.old_status)} 改為 ${statusName(a.new_status)}${a.note ? `（${a.note}）` : ""}`,
            ),
          ),
        ),
    );
  }

  async function addSample(x) {
    const sets = await api("/api/docs/datasets").catch((error) => say(error.message));
    if (!sets) return;
    if (!sets.length) return say("還沒有資料集，請先到「資料集」新增");
    const which = forms.choose(
      "放到哪個資料集",
      sets.map((s) => [s.id, s.body.name]),
    );
    const add = button(
      "加入",
      async () => {
        const ok = await attempt(
          async () => {
            const got = await api(`/api/datasets/${which.read()}/samples/take`, { event: x.id });
            say(got.new ? "已加入，等待標註" : "這張已經在資料集裡");
          },
          null,
          add,
        );
        if (ok) close();
      },
      { class: "main" },
    );
    const close = dialog("加入資料集", which.node, { actions: [add] });
  }

  async function handle(x, code, note) {
    try {
      const got = await api(`/api/events/${x.id}/handle`, { expected: x.status, status: code, note: note.value });
      const at = items.findIndex((y) => y.id === x.id);
      if (at >= 0) items[at] = { ...items[at], status: got.status, status_name: got.status_name };
      picked.delete(x.id);
      draw();
      const following = items.slice(at + 1).find((y) => y.status === "open");
      if (code !== "open" && following && chosen === x.id)
        choose(following.id); // 接著看下一筆未處理的
      else if (chosen === x.id) show(got);
    } catch (error) {
      say(error.message);
      if (error.code === "changed") choose(x.id);
    }
  }

  function keys(event) {
    if (event.target.matches("input, textarea, select") || event.ctrlKey || event.altKey || event.metaKey || document.querySelector("dialog")) return;
    const at = items.findIndex((x) => x.id === chosen);
    const step = { ArrowDown: 1, j: 1, ArrowUp: -1, k: -1 }[event.key];
    const choice = CHOICES.find(([, , key]) => key === event.key);
    if (step && items[at + step]) {
      event.preventDefault();
      choose(items[at + step].id);
    } else if (choice) {
      detail.querySelector(`[data-code="${choice[0]}"]`)?.click();
    }
  }

  // 只在看著最新一頁時自動更新，往下捲著看舊的就不打擾
  const refresh = () => pages === 1 && list.scrollTop < 10 && !picked.size && load(true);
  addEventListener("keydown", keys);
  addEventListener("alarm", refresh);
  const stop = every(10_000, refresh);
  load();
  return () => {
    asked += 1;
    stop();
    removeEventListener("keydown", keys);
    removeEventListener("alarm", refresh);
  };
}
