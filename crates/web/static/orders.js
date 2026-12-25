import { api, attempt, button, can, dialog, el, fill, go, heading, hub, nothing, save, say, siteName, when } from "./base.js";
import * as forms from "./forms.js";

const STATES = [
  ["todo", "待處理"],
  ["doing", "處理中"],
  ["done", "已完成"],
  ["checked", "已確認"],
];

/** 開新工單，或修改內容。preset 可以帶警報編號。 */
export function orderForm(doc, preset, done) {
  forms.editor({
    title: doc ? "修改工單" : "新工單",
    kind: "orders",
    doc,
    done,
    build: (body = {}) => {
      const now = { ...preset, ...body };
      const base = { event: now.event ?? null, notes: [] };
      const form = forms.group({
        title: forms.text("要做什麼", now.title, { maxlength: 100 }),
        owner: forms.text("負責人", now.owner ?? hub.user.name, { maxlength: 40 }),
        due: forms.text("期限", now.due, { type: "date" }),
        state: forms.choose("進度", STATES, now.state ?? "todo"),
        ...(base.event == null && { site: forms.choose("地點", [[null, "不指定"], ...hub.sites.map((s) => [s.id, s.body.name])], now.site ?? null) }),
      });
      return { node: form.node, read: () => ({ ...base, ...form.read(), due: form.read().due || null }) };
    },
  });
}

export function open(main, params) {
  let all = [],
    gone = false;
  const owner = el("input", { type: "search", placeholder: "負責人或標題", "aria-label": "篩選", oninput: draw });
  const board = el("div", { class: "board" });
  main.append(
    heading(
      "工單",
      "把警報交給人改善，追到確認為止。拖拉卡片可以換進度。",
      owner,
      can("operator") && button("新工單", () => orderForm(null, {}, load), { class: "main" }),
    ),
    board,
  );

  async function load() {
    const got = await api("/api/docs/orders").catch((error) => say(error.message));
    if (gone || !got) return;
    all = got;
    draw();
    const wanted = all.find((o) => o.id === Number(params.get("id")));
    params.delete("id");
    if (wanted) show(wanted);
  }

  async function move(order, state) {
    if (order.body.state === state) return;
    await attempt(() => save("orders", order, { ...order.body, state }));
    load();
  }

  function draw() {
    const words = owner.value.trim().toLowerCase();
    const shown = all.filter((o) => `${o.body.owner} ${o.body.title}`.toLowerCase().includes(words));
    fill(
      board,
      STATES.map(([code, name]) => {
        const mine = shown.filter((o) => o.body.state === code).sort((a, b) => (a.body.due ?? "9").localeCompare(b.body.due ?? "9"));
        return el(
          "section",
          {
            class: "column-list",
            ondragover: (e) => e.preventDefault(),
            ondrop: (e) => {
              e.preventDefault();
              const order = all.find((o) => o.id === Number(e.dataTransfer.getData("text/plain")));
              if (order) move(order, code);
            },
          },
          el("h3", {}, name, el("small", {}, String(mine.length))),
          mine.map((o) => {
            const late = o.body.due && o.body.due < hub.today && (code === "todo" || code === "doing");
            return el(
              "article",
              {
                class: "order",
                draggable: can("operator") ? "true" : "false",
                tabindex: 0,
                onclick: () => show(o),
                onkeydown: (e) => e.key === "Enter" && show(o),
                ondragstart: (e) => e.dataTransfer.setData("text/plain", String(o.id)),
              },
              el("b", {}, o.body.title),
              el(
                "p",
                {},
                o.body.owner,
                o.body.due && el("span", { class: late ? "late" : "" }, `${late ? "逾期 " : "期限 "}${o.body.due.slice(5).replace("-", "/")}`),
              ),
              (o.body.site || o.body.notes.length > 0) &&
                el(
                  "small",
                  {},
                  [o.body.site && siteName(o.body.site), o.body.notes.length && `${o.body.notes.length} 則留言`].filter(Boolean).join("　"),
                ),
            );
          }),
          !mine.length && el("p", { class: "muted" }, "沒有工單"),
        );
      }),
    );
  }

  function show(o) {
    const text = el("textarea", { rows: 2, maxlength: 1000, placeholder: "寫下處理情形", "aria-label": "留言" });
    const send = button(
      "送出留言",
      async () => {
        if (!text.value.trim()) return say("請先寫內容");
        if (await attempt(() => api(`/api/orders/${o.id}/notes`, { text: text.value }), "已留言", send)) {
          close();
          load();
        }
      },
      { class: "main" },
    );
    const body = el(
      "div",
      {},
      el("p", {}, `負責人 ${o.body.owner}${o.body.due ? `　期限 ${o.body.due}` : ""}${o.body.site ? `　${siteName(o.body.site)}` : ""}`),
      can("operator") &&
        el(
          "div",
          { class: "chips" },
          STATES.map(([code, name]) =>
            button(
              name,
              () => {
                close();
                move(o, code);
              },
              { "aria-pressed": o.body.state === code },
            ),
          ),
        ),
      o.body.event &&
        button("看原本的警報", () => {
          close();
          go("events", { id: o.body.event });
        }),
      el(
        "ol",
        { class: "history" },
        o.body.notes.map((n) => el("li", {}, el("time", {}, when(n.at)), ` ${n.who}：${n.text}`)),
      ),
      !o.body.notes.length && nothing("還沒有留言"),
      can("operator") && text,
    );
    const close = dialog(o.body.title, body, {
      actions: can("operator")
        ? [
            button("修改", () => {
              close();
              orderForm(o, {}, load);
            }),
            send,
          ]
        : [],
    });
  }

  load();
  return () => (gone = true);
}
