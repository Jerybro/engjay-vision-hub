import { api, el, fill, say, when } from "./base.js";

const TABS = [["", "全部"], ["open", "未處理"], ["confirmed", "屬實"], ["false_alarm", "誤報"], ["ignored", "不關注"]];
const CHOICES = [["confirmed", "屬實", "1"], ["false_alarm", "誤報", "2"], ["ignored", "不關注", "3"]];
const REFRESH = 10_000;

export function open(main, params) {
  let status = params.get("status") ?? "";
  let items = [], next = null, chosen = null, asked = 0, pages = 1;

  const search = el("input", { type: "search", maxlength: 200, value: params.get("q") ?? "", "aria-label": "搜尋警報",
    placeholder: "用一句話找，例如：昨天晚上碼頭沒戴安全帽，還沒處理的" });
  const understood = el("p", { class: "understood", "aria-live": "polite" });
  const tabs = el("div", { class: "tabs", role: "group", "aria-label": "狀態" }, TABS.map(([code, name]) =>
    el("button", { type: "button", "data-code": code, onclick: () => { status = code; load(); } }, name)));
  const rows = el("div", { class: "rows", role: "listbox", "aria-label": "警報清單", tabindex: 0 });
  const more = el("button", { type: "button", class: "more", hidden: true, onclick: loadMore }, "載入更早的");
  const list = el("div", { class: "list" }, rows, more);
  const detail = el("section", { class: "detail", "aria-label": "警報內容" });
  const form = el("form", { class: "search", onsubmit: (e) => { e.preventDefault(); load(); } }, search, el("button", { class: "main" }, "搜尋"));
  main.append(el("header", {}, form, understood, tabs), el("div", { class: "split" }, list, detail));

  const address = (before) => {
    const query = new URLSearchParams({ q: search.value });
    if (status) query.set("status", status);
    if (before) query.set("before", before);
    return `/api/events?${query}`;
  };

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
    const same = quiet && got.items.length === items.length && got.items.every((x, i) => x.id === items[i].id && x.status === items[i].status);
    if (same) return;
    ({ items, next } = got);
    pages = 1;
    for (const tab of tabs.children) tab.setAttribute("aria-pressed", tab.dataset.code === status);
    const rules = got.understood.length ? `理解為　${got.understood.join("　／　")}` : "";
    fill(understood, el("b", {}, `${got.total.toLocaleString()} 筆`), rules);
    history.replaceState(null, "", `#events?${new URLSearchParams({ q: search.value, status })}`);
    draw();
    if (!items.some((x) => x.id === chosen)) items.length ? choose(items[0].id) : empty();
  }

  async function loadMore() {
    const mine = asked;
    more.disabled = true;
    try {
      const got = await api(address(next));
      if (mine !== asked) return;
      items = items.concat(got.items);
      next = got.next;
      pages += 1;
      draw();
    } catch (error) {
      say(error.message);
    } finally {
      more.disabled = false;
    }
  }

  function draw() {
    fill(rows, items.map((x) => el("div", { class: "row", role: "option", id: `row-${x.id}`, "data-id": x.id,
      "aria-selected": x.id === chosen, onclick: () => choose(x.id) },
      el("span", { class: "kind" }, x.kind_name), el("span", { class: `status ${x.status}` }, x.status_name),
      el("span", { class: "where" }, x.channel_name),
      x.verdict !== "none" && el("span", { class: `ai ${x.verdict}` }, `AI ${x.verdict_name}`),
      el("time", {}, when(x.happened_at)))));
    more.hidden = !next;
  }

  function empty() {
    chosen = null;
    const first = !search.value && !status;
    fill(detail, el("div", { class: "nothing" }, el("p", {}, first ? "還沒有收到任何警報" : "沒有符合的警報"),
      first ? el("a", { href: "#system" }, "看看裝置有沒有接上") : el("p", {}, "換個說法，或把狀態切回「全部」")));
  }

  async function choose(id) {
    chosen = id;
    for (const row of rows.children) row.setAttribute("aria-selected", row.dataset.id === String(id));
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
    const who = el("input", { id: "who", maxlength: 40, value: localStorage.getItem("who") ?? "", autocomplete: "name" });
    const note = el("input", { id: "note", maxlength: 1000, placeholder: "可以不填" });
    const picture = x.has_image
      ? el("div", { class: "picture" }, el("img", { src: `/api/events/${x.id}/image`, alt: `${x.channel_name}的警報畫面` }),
        x.areas.map((a) => el("i", { style: { left: `${a.x * 100}%`, top: `${a.y * 100}%`, width: `${a.w * 100}%`, height: `${a.h * 100}%` } })))
      : el("p", { class: "no-picture" }, x.image_note);
    const act = (code) => handle(x, code, who, note);
    fill(detail,
      el("h2", {}, x.kind_name, el("span", { class: `status ${x.status}` }, x.status_name)),
      el("p", { class: "facts" }, `${x.channel_name}　${when(x.happened_at, true)}　${x.device}`),
      picture,
      el("div", { class: "opinion" }, el("b", {}, `AI 複核：${x.verdict_name}`), x.verdict_reason && el("span", {}, x.verdict_reason),
        x.caption && el("span", {}, `畫面：${x.caption}`)),
      el("div", { class: "handle" },
        el("label", { for: "who" }, "處理人"), who, el("label", { for: "note" }, "備註"), note,
        el("div", { class: "actions" }, CHOICES.map(([code, name, key]) =>
          el("button", { type: "button", "data-code": code, disabled: x.status === code, title: `快速鍵 ${key}`, onclick: () => act(code) }, name)),
          x.status !== "open" && el("button", { type: "button", class: "quiet", onclick: () => act("open") }, "改回未處理"))),
      x.actions.length > 0 && el("ol", { class: "history" }, x.actions.map((a) =>
        el("li", {}, el("time", {}, when(a.at)), ` ${a.who}：${name(a.old_status)} 改為 ${name(a.new_status)}${a.note ? `（${a.note}）` : ""}`))));
  }

  const name = (code) => TABS.find(([c]) => c === code)?.[1] ?? code;

  async function handle(x, code, who, note) {
    if (!who.value.trim()) {
      say("請先填處理人");
      who.focus();
      return;
    }
    localStorage.setItem("who", who.value.trim());
    try {
      const got = await api(`/api/events/${x.id}/handle`, { expected: x.status, status: code, who: who.value, note: note.value });
      const at = items.findIndex((y) => y.id === x.id);
      if (at >= 0) items[at] = { ...items[at], status: got.status, status_name: got.status_name };
      draw();
      const following = items.slice(at + 1).find((y) => y.status === "open");
      if (code !== "open" && following && chosen === x.id) choose(following.id); // 接著看下一筆未處理的
      else if (chosen === x.id) show(got);
    } catch (error) {
      say(error.message);
      if (error.code === "changed") choose(x.id);
    }
  }

  function keys(event) {
    if (event.target.matches("input, textarea") || event.ctrlKey || event.altKey || event.metaKey) return;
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

  addEventListener("keydown", keys);
  // 只在看著最新一頁時自動更新，往下捲著看舊的就不打擾
  const timer = setInterval(() => !document.hidden && pages === 1 && list.scrollTop < 10 && load(true), REFRESH);
  load();
  return () => {
    asked += 1;
    clearInterval(timer);
    removeEventListener("keydown", keys);
  };
}
