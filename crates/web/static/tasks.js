import { api, attempt, button, can, cameraName, dialog, el, fill, heading, hub, link, nothing, say, save, sure } from "./base.js";
import { choose, number, toggle } from "./forms.js";
import { labelName, templates } from "./templates.js";
import { taskForm } from "./task_form.js";

const SEVERITY = { high: "緊急", medium: "注意", low: "一般" };

/** 用一句話說明這個任務在看什麼。 */
function describe({ entry, steps, schedule }) {
  const names = (codes) => codes.map(labelName).join("、");
  const parts = [];
  if (entry.type === "every") {
    parts.push(`每 ${entry.seconds} 秒看一次畫面`);
  } else {
    const c = entry.check,
      what = names(entry.labels),
      where = entry.zones.length ? "區域內" : "畫面中";
    parts.push(
      {
        count: () => `${where}${what}${c.compare === "at_least" ? "至少" : "最多"} ${c.count} 個`,
        absent: () => `${where}沒有${what}`,
        stay: () => `同一個${what}在${where}停留 ${c.seconds} 秒`,
        cross: () => `${what}越線${c.every ? `，每 ${c.every} 次發一次` : "，只計數"}`,
        pair: () => `${what}${c.present ? "旁邊有" : "身上沒有"}${names(c.other)}`,
      }[c.type](),
    );
    if (entry.hold && c.type !== "cross" && c.type !== "stay") parts.push(`持續 ${entry.hold} 秒`);
  }
  if (steps.length) parts.push(`再請看圖模型確認：${steps.map((s) => s.question).join("；然後 ")}`);
  parts.push(schedule.length ? "依時段" : "全天");
  return parts.join("，");
}

export function open(main) {
  let all = [],
    eyes = {},
    gone = false;
  const draw = () => paint();
  const which = choose("攝影機", [[null, "全部攝影機"], ...hub.cameras.map((c) => [c.id, c.body.name])], null, { onchange: draw });
  const state = choose(
    "狀態",
    [
      [null, "全部"],
      [true, "啟用中"],
      [false, "已停用"],
    ],
    null,
    { onchange: draw },
  );
  const status = el("p", { class: "warn", hidden: true });
  const list = el("div", { class: "task-list" });
  main.append(
    heading(
      "AI 任務",
      "決定哪台攝影機、看什麼、什麼情況要發警報。",
      which.node,
      state.node,
      can("manager") && [button("這些全部啟用", () => flipAll(true)), button("這些全部停用", () => flipAll(false)), button("一起改內容", changeAll)],
      can("manager") && button("新增任務", pickTemplate, { class: "main" }),
    ),
    status,
    list,
  );

  async function load() {
    try {
      const [tasks, system] = await Promise.all([api("/api/docs/tasks"), api("/api/system")]);
      if (gone) return;
      all = tasks;
      eyes = system.eyes;
      const missing = [];
      if (eyes.state !== "ready")
        missing.push(eyes.state === "broken" ? `偵測模型不能用：${eyes.problem}` : "還沒有使用中的偵測模型，找物件的任務不會動作");
      if (!hub.ai) missing.push("還沒設定看圖模型，要看圖確認的任務不會動作");
      status.hidden = !missing.length;
      fill(status, missing.join("。"), eyes.state !== "ready" && el("span", {}, "　", link("models", {}, "去設定模型")));
      paint();
    } catch (error) {
      say(error.message);
    }
  }

  const edit = (doc, preset) => taskForm(doc, preset, eyes, load);

  const chosen = () =>
    all.filter((t) => (which.read() == null || t.body.camera === which.read()) && (state.read() == null || t.body.active === state.read()));

  /** 清單上看得到的任務一次開或關。 */
  function flipAll(active) {
    const some = chosen().filter((t) => t.body.active !== active);
    if (!some.length) return say(active ? "這些都已經啟用" : "這些都已經停用");
    const word = active ? "啟用" : "停用";
    sure(`${word}這 ${some.length} 個任務？`, word, async () => {
      for (const t of some) await save("tasks", t, { ...t.body, active });
      load();
    });
  }

  /** 清單上看得到的任務一起改；沒勾的項目維持各自原本的。 */
  function changeAll() {
    const some = chosen();
    if (!some.length) return say("清單上沒有任務");
    const [first] = some;
    const parts = [
      ["改嚴重程度", choose("嚴重程度", Object.entries(SEVERITY), first.body.severity), "severity"],
      ["改警報間隔", number("兩次警報至少隔", first.body.cooldown, { min: 5, max: 86_400, unit: "秒" }), "cooldown"],
      [
        "改時段",
        choose(
          "時段照哪個任務",
          some.map((t) => [t.body.schedule, `${t.body.name}（${t.body.schedule.length ? "依時段" : "全天"}）`]),
          first.body.schedule,
        ),
        "schedule",
      ],
    ].map(([name, field, key]) => {
      const on = toggle(name, false, { onchange: () => (field.node.hidden = !on.read()) });
      field.node.hidden = true;
      return { on, field, key };
    });
    const change = button(
      `修改這 ${some.length} 個任務`,
      async () => {
        const wanted = Object.fromEntries(parts.filter((p) => p.on.read()).map((p) => [p.key, p.field.read()]));
        if (!Object.keys(wanted).length) return say("請先選要改什麼");
        let done = 0;
        const ok = await attempt(
          async () => {
            for (const t of some) {
              await save("tasks", t, { ...t.body, ...wanted });
              done++;
            }
          },
          `已修改 ${some.length} 個任務`,
          change,
        );
        if (!ok && done) say(`前 ${done} 個改好了，後面的沒有改`);
        close();
        load();
      },
      { class: "main" },
    );
    const close = dialog(
      "一起改內容",
      el(
        "div",
        {},
        parts.map((p) => el("div", {}, p.on.node, p.field.node)),
      ),
      { actions: [change] },
    );
  }

  function paint() {
    const shown = chosen();
    fill(
      list,
      shown.map((t) => {
        const b = t.body;
        const flip = el("input", {
          type: "checkbox",
          role: "switch",
          "aria-label": `啟用${b.name}`,
          checked: b.active,
          disabled: !can("manager"),
          onchange: async () => {
            await attempt(() => save("tasks", t, { ...b, active: flip.checked }), flip.checked ? "已啟用" : "已停用");
            load();
          },
        });
        return el(
          "article",
          { class: `task${b.active ? "" : " idle"}` },
          el("label", { class: "switch" }, flip),
          el(
            "div",
            {},
            el("h3", {}, b.name, el("i", { class: `severity ${b.severity}`, title: SEVERITY[b.severity] })),
            el("p", {}, describe(b)),
            el("small", {}, `${cameraName(b.camera)}　警報類型：${b.kind}`),
          ),
          el(
            "div",
            { class: "tools" },
            el("a", { class: "button", href: `#events?camera=${b.camera}` }, "看警報"),
            can("manager") && button("複製", () => edit(null, { ...b, name: `${b.name}（複製）`, active: false })),
            can("manager") && button("修改", () => edit(t)),
          ),
        );
      }),
      !shown.length &&
        nothing(
          all.length ? "沒有符合的任務" : "還沒有任務",
          !all.length && can("manager") && button("從常見情境開始", pickTemplate, { class: "main" }),
        ),
    );
  }

  function pickTemplate() {
    if (!hub.cameras.length) return say("請先新增攝影機");
    const close = dialog(
      "要看什麼？",
      el(
        "div",
        {},
        templates.map((g) =>
          el(
            "section",
            { class: "templates" },
            el("h3", {}, g.title),
            el(
              "div",
              {},
              g.items.map((t) =>
                el(
                  "button",
                  {
                    type: "button",
                    onclick: () => {
                      close();
                      edit(null, structuredClone(t.task));
                    },
                  },
                  el("b", {}, t.name),
                  t.note && el("span", {}, t.note),
                  el("small", {}, `需要${t.needs.join("、")}`),
                ),
              ),
            ),
          ),
        ),
      ),
      { wide: true },
    );
  }

  load();
  return () => (gone = true);
}
