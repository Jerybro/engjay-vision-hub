import { api, attempt, button, el, fill, hub, say } from "./base.js";
import * as forms from "./forms.js";
import { tile } from "./live.js";
import { boxes, zoneEditor } from "./shapes.js";
import { labelName } from "./templates.js";

const SEVERITY = [
  ["high", "緊急"],
  ["medium", "注意"],
  ["low", "一般"],
];
const CHECKS = [
  ["count", "數量"],
  ["absent", "沒有人或物"],
  ["stay", "停留太久"],
  ["cross", "越線"],
  ["pair", "搭配（有或沒有另一種東西）"],
];
const COMPARE = [
  ["at_least", "至少"],
  ["at_most", "最多"],
];
const KINDS = [
  ["yes_no", "是或否"],
  ["number", "數字"],
  ["text", "文字"],
  ["choice", "選項"],
];
const section = (title, ...content) => el("section", { class: "form-part" }, el("h3", {}, title), content);

/** 一個看圖步驟：問題、要回答的欄位、什麼答案算成立。 */
function stepForm(step, order, camera, drop) {
  const question = forms.text("問題", step.question, {
    type: "area",
    maxlength: 1000,
    placeholder: "例如：有沒有人倒在地上爬不起來？彎腰、蹲下不算。",
  });
  const wait = forms.number("成立後等幾秒再看下一步", step.wait ?? 0, { max: 600 });
  const box = el("div", { class: "keys" }),
    rule = el("div", {}),
    result = el("p", { class: "muted" });
  const rows = [];
  let pass = step.pass,
    passForm;

  function keyRow(key) {
    let was = key.name;
    /** 成立條件記的是欄位名稱，改名要跟著改。 */
    const rename = () => {
      const next = name.value.trim() || was;
      name.value = next;
      if (passForm) pass = passForm.read();
      if (was && pass.key === was) pass = { ...pass, key: next };
      [was, passForm] = [next, null];
      drawRule();
    };
    const name = el("input", { value: key.name, maxlength: 30, placeholder: "欄位名稱", "aria-label": "欄位名稱", onchange: rename });
    const kind = forms.choose("答案格式", KINDS, key.kind.type, {
      onchange: () => {
        options.hidden = kind.read() !== "choice";
        drawRule();
      },
    });
    const options = el("input", {
      value: (key.kind.options ?? []).join("、"),
      placeholder: "選項，用、分開",
      "aria-label": "選項",
      hidden: key.kind.type !== "choice",
      onchange: drawRule,
    });
    const row = {
      node: el(
        "div",
        { class: "key-row" },
        name,
        kind.node,
        options,
        button(
          "移除",
          () => {
            if (passForm?.read().key === was) say("成立條件用的就是這個欄位，請重新選「什麼情況算成立」");
            rows.splice(rows.indexOf(row), 1);
            draw();
          },
          { class: "quiet" },
        ),
      ),
      read: () => ({
        name: name.value.trim(),
        kind:
          kind.read() === "choice"
            ? {
                type: "choice",
                options: options.value
                  .split(/[、,，]/)
                  .map((o) => o.trim())
                  .filter(Boolean),
              }
            : { type: kind.read() },
      }),
    };
    return row;
  }

  /** 成立條件跟著欄位的格式變。 */
  function drawRule() {
    if (passForm) pass = passForm.read();
    const keys = rows.map((r) => r.read()).filter((k) => k.name);
    const chosen = keys.find((k) => k.name === pass.key);
    const which = forms.choose("什麼情況算成立", [[null, "一律繼續"], ...keys.map((k) => [k.name, `看「${k.name}」`])], chosen?.name ?? null, {
      onchange: () => {
        pass = { type: "", key: which.read() };
        passForm = null;
        drawRule();
      },
    });
    let more = { read: () => ({ type: "always" }) };
    if (chosen?.kind.type === "yes_no") {
      const yes = forms.choose(
        "答案是",
        [
          [true, "是"],
          [false, "否"],
        ],
        pass.yes ?? true,
      );
      more = { node: yes.node, read: () => ({ type: "is", key: chosen.name, yes: yes.read() }) };
    } else if (chosen?.kind.type === "number") {
      const compare = forms.choose("比較", COMPARE, pass.compare ?? "at_least"),
        value = forms.number("數值", pass.value ?? 0, { min: -1e9, step: "any" });
      more = { node: [compare.node, value.node], read: () => ({ type: "number", key: chosen.name, compare: compare.read(), value: value.read() }) };
    } else if (chosen) {
      const text =
        chosen.kind.type === "choice"
          ? forms.choose(
              "等於",
              chosen.kind.options.map((o) => [o, o]),
              pass.text,
            )
          : forms.text("等於", pass.text);
      more = { node: text.node, read: () => ({ type: "equals", key: chosen.name, text: text.read() ?? "" }) };
    }
    passForm = more;
    fill(rule, el("div", { class: "fields" }, which.node, more.node ?? null));
  }
  function draw() {
    fill(
      box,
      rows.map((r) => r.node),
      button("加一個欄位", () => {
        rows.push(keyRow({ name: "", kind: { type: "yes_no" } }));
        draw();
      }),
    );
    drawRule();
  }
  rows.push(...step.keys.map(keyRow));
  draw();
  const read = () => ({ question: question.read(), keys: rows.map((r) => r.read()), pass: passForm.read(), wait: wait.read() });
  const test = button(
    "用現在的畫面試問一次",
    () =>
      attempt(
        async () => {
          fill(result, "等模型回答");
          const got = await api("/api/steps/test", { camera: camera(), step: read() }).catch((error) => {
            fill(result);
            throw error;
          });
          fill(
            result,
            el("b", {}, got.passes ? "成立" : "不成立"),
            `　${
              Object.entries(got.answers)
                .map(([k, v]) => `${k}：${v === true ? "是" : v === false ? "否" : v}`)
                .join("、") || "模型說看不出來"
            }`,
          );
        },
        null,
        test,
      ),
    { disabled: !hub.ai },
  );
  const node = el(
    "div",
    { class: "step" },
    el("header", {}, el("b", {}, `第 ${order} 步`), button("移除這一步", drop, { class: "quiet" })),
    question.node,
    el("span", { class: "label" }, "要模型回答的欄位"),
    box,
    rule,
    wait.node,
    el("div", { class: "tools" }, test),
    result,
  );
  return { node, read };
}

/** 新增或修改任務。preset 是範本帶進來的內容。 */
export function taskForm(doc, preset, eyes, done) {
  const start = { active: true, schedule: [], cooldown: 60, blur: false, steps: [], ...preset, ...doc?.body };
  const e = start.entry.type === "objects" ? start.entry : null;
  const shapes = {
    zones: structuredClone(e?.zones ?? []),
    ignore: structuredClone(e?.ignore ?? []),
    line: e?.check.type === "cross" ? structuredClone([e.check.from, e.check.to]) : null,
  };

  forms.editor({
    title: doc ? `修改「${start.name}」` : "新增任務",
    kind: "tasks",
    doc,
    done,
    wide: true,
    question: "刪除任務？已經發出的警報會留著。",
    build: () => {
      let view,
        steps = [];
      const labels = (eyes.classes ?? ["person", "car", "truck", "motorcycle", "helmet", "vest"]).map((c) => [c, labelName(c)]);
      const camera = forms.choose(
        "攝影機",
        hub.cameras.map((c) => [c.id, c.body.name]),
        start.camera ?? hub.cameras[0].id,
        { onchange: show },
      );
      const name = forms.text("任務名稱", start.name, { maxlength: 60 });
      const kind = forms.text("警報類型", start.kind, { maxlength: 40, list: "kinds", hint: "可以選，也可以自己取名" });
      const severity = forms.choose("程度", SEVERITY, start.severity);
      const active = forms.toggle("啟用", start.active);
      const type = forms.choose(
        "怎麼開始",
        [
          ["objects", "偵測到人或物"],
          ["every", "固定時間看一次（要有看圖步驟）"],
        ],
        start.entry.type,
        { onchange: drawEntry },
      );

      const seconds = forms.number("間隔", start.entry.seconds ?? 30, { min: 5, max: 86_400, unit: "秒" });
      const targets = forms.many("要找的目標", labels, e?.labels ?? ["person"], { allowNew: "其他類別名稱，按 Enter 加入" });
      const confidence = forms.number("信心門檻", Math.round((e?.confidence ?? 0.4) * 100), {
        min: 5,
        max: 99,
        unit: "%",
        hint: "太多誤報就調高，漏抓就調低",
      });
      const minHeight = forms.number("目標最小高度", Math.round((e?.min_height ?? 0) * 100), {
        max: 100,
        unit: "畫面高度的 %",
        hint: "太遠、太小的不算",
      });
      const c = e?.check ?? { type: "count" };
      const check = forms.choose("什麼情況算", CHECKS, c.type, { onchange: drawCheck });
      const compare = forms.choose("比較", COMPARE, c.compare ?? "at_least"),
        countOf = forms.number("數量", c.count ?? 1, { max: 1000 });
      const stay = forms.number("停留", c.seconds ?? 60, { min: 1, max: 86_400, unit: "秒" });
      const direction = forms.choose(
        "方向",
        [
          ["any", "兩個方向"],
          ["to_right", "由左側到右側"],
          ["to_left", "由右側到左側"],
        ],
        c.direction ?? "any",
      );
      const every = forms.number("每幾次發一次警報", c.every ?? 0, { max: 100_000, hint: "0 是只計數，不發警報" });
      const other = forms.many("另一種東西", labels, c.other ?? [], { allowNew: "其他類別名稱，按 Enter 加入" });
      const present = forms.choose(
        "情況",
        [
          [false, "身上沒有"],
          [true, "身上或旁邊有"],
        ],
        c.present ?? false,
      );
      const hold = forms.number("要持續", e?.hold ?? 2, { max: 600, unit: "秒" });
      const share = forms.number("這段時間有多少畫面成立才算", e?.share ?? 80, { min: 1, max: 100, unit: "%", hint: "偶爾漏抓一兩張也不會中斷" });
      const extra = el("div", { class: "fields" }),
        entry = el("div", {}),
        stage = el("div", {}),
        stepBox = el("div", { class: "steps" });

      const draw = zoneEditor(shapes);
      const guesses = el("div", { class: "canvas-layer" });
      const modes = el("div", { class: "chips" });
      const setMode = (mode) => {
        draw.setMode(mode);
        drawModes(mode);
      };
      function drawModes(now) {
        const line = check.read() === "cross";
        const options = [["", "移動點"], ["zone", "畫偵測區域"], ["ignore", "畫排除區域"], line && ["line", "畫線"]].filter(Boolean);
        fill(
          modes,
          options.map(([mode, text]) => button(text, () => setMode(mode), { "aria-pressed": mode === now })),
          button("全部清掉", () => draw.clear(), { class: "quiet" }),
          see,
        );
      }
      const see = button(
        "看模型找到什麼",
        () =>
          attempt(
            async () => {
              const found = await api(`/api/cameras/${camera.read()}/found`);
              fill(guesses, boxes(found.map((f) => ({ ...f.area, label: `${labelName(f.label)} ${Math.round(f.score * 100)}%` }))));
              setTimeout(() => fill(guesses), 5000);
            },
            null,
            see,
          ),
        { disabled: eyes.state !== "ready" },
      );

      function show() {
        view?.close();
        view = tile(
          hub.cameras.find((x) => x.id === camera.read()),
          {},
          guesses,
          draw.node,
        );
        fill(stage, view.node);
      }
      function drawCheck() {
        const type_ = check.read();
        if (type_ !== "cross") shapes.line = null;
        else
          shapes.line ??= [
            { x: 0.1, y: 0.6 },
            { x: 0.9, y: 0.6 },
          ];
        draw.draw();
        setMode("");
        const shown = { count: [compare, countOf], absent: [], stay: [stay], cross: [direction, every], pair: [present, other] }[type_];
        fill(
          extra,
          shown.map((f) => f.node),
          !["cross", "stay"].includes(type_) && [hold.node, share.node],
        );
      }
      function drawEntry() {
        const find = type.read() === "objects";
        fill(
          entry,
          find
            ? [targets.node, el("div", { class: "fields" }, check.node), extra, el("div", { class: "fields" }, confidence.node, minHeight.node)]
            : seconds.node,
        );
        modes.hidden = draw.node.hidden = blur.node.hidden = !find;
        if (!find && !steps.length) addStep();
      }
      function addStep(
        step = { question: "", keys: [{ name: "符合", kind: { type: "yes_no" } }], pass: { type: "is", key: "符合", yes: true }, wait: 0 },
      ) {
        const form = stepForm(step, steps.length + 1, camera.read, () => {
          const kept = steps.filter((s) => s !== form).map((s) => s.read());
          steps = [];
          kept.forEach(addStep);
          drawSteps();
        });
        steps.push(form);
        drawSteps();
      }
      function drawSteps() {
        fill(
          stepBox,
          steps.map((s) => s.node),
          steps.length < 3 && button(steps.length ? "再加一步" : "加一個看圖步驟", () => addStep()),
        );
      }

      const schedule = forms.schedule(start.schedule);
      const cooldown = forms.number("兩次警報至少隔", start.cooldown, { min: 5, max: 86_400, unit: "秒" });
      const blur = forms.toggle("警報影像的頭部打馬賽克", start.blur, { hint: "用人形框估頭的位置，要由偵測模型找到的人才遮得到；錄影不會遮" });
      start.steps.forEach((s) => addStep(s));
      drawSteps();
      drawEntry();
      drawCheck();
      show();

      const node = el(
        "div",
        { class: "task-form" },
        el(
          "div",
          { class: "task-view" },
          stage,
          modes,
          el("p", { class: "muted" }, "沒畫區域就是看整個畫面。點一下加一點，按兩下完成；點可以拖拉。"),
        ),
        el(
          "div",
          {},
          section(
            "基本",
            el("div", { class: "fields" }, name.node, camera.node, kind.node, severity.node),
            active.node,
            el(
              "datalist",
              { id: "kinds" },
              hub.kinds.map((k) => el("option", { value: k })),
            ),
          ),
          section("觸發條件", el("div", { class: "fields" }, type.node), entry),
          section("請看圖模型再確認", el("p", { class: "muted" }, "可以不加。每一步都成立才會發警報，回答會附在警報上。"), stepBox),
          section("時段與警報", schedule.node, el("div", { class: "fields" }, cooldown.node), blur.node),
        ),
      );

      function readCheck() {
        const type_ = check.read();
        return {
          type: type_,
          ...{
            count: () => ({ compare: compare.read(), count: countOf.read() }),
            absent: () => ({}),
            stay: () => ({ seconds: stay.read() }),
            cross: () => ({ from: shapes.line[0], to: shapes.line[1], direction: direction.read(), every: every.read() }),
            pair: () => ({ other: other.read(), present: present.read() }),
          }[type_](),
        };
      }
      const read = () => {
        draw.finish();
        return {
          name: name.read(),
          camera: camera.read(),
          active: active.read(),
          kind: kind.read(),
          severity: severity.read(),
          entry:
            type.read() === "every"
              ? { type: "every", seconds: seconds.read() }
              : {
                  type: "objects",
                  labels: targets.read(),
                  confidence: confidence.read() / 100,
                  min_height: minHeight.read() / 100,
                  zones: shapes.zones,
                  ignore: shapes.ignore,
                  check: readCheck(),
                  hold: hold.read(),
                  share: share.read(),
                },
          steps: steps.map((s) => s.read()),
          schedule: schedule.read(),
          cooldown: cooldown.read(),
          blur: type.read() === "objects" && blur.read(),
        };
      };
      return { node, read, close: () => view?.close() };
    },
  });
}
