import { ago, api, attempt, button, can, dialog, el, every, fill, heading, nothing, remove, save, say, sure } from "./base.js";
import * as forms from "./forms.js";
import { labelName } from "./templates.js";

const percent = (v) => (v == null ? "沒有資料" : `${Math.round(v * 1000) / 10}%`);

export function open(main) {
  let gone = false;
  const status = el("section", { class: "panel" }),
    list = el("div", { class: "model-list" }),
    training = el("section", { class: "panel" });
  main.append(
    heading(
      "模型",
      "上傳 ONNX 偵測模型，在自己的資料集上量準不準，再決定用哪一個。",
      can("manager") && button("訓練新模型", train),
      can("admin") && button("上傳模型", upload, { class: "main" }),
    ),
    status,
    list,
    training,
  );

  async function load() {
    try {
      const [models, system, work] = await Promise.all([api("/api/docs/models"), api("/api/system"), can("manager") ? api("/api/training") : null]);
      if (gone) return;
      const eyes = system.eyes;
      fill(
        status,
        el(
          "p",
          { class: eyes.state === "ready" ? "good" : "warn" },
          {
            ready: `偵測中，用 ${eyes.device}`,
            broken: `使用中的模型不能用：${eyes.problem}`,
            none: eyes.runtime ? "還沒有選使用中的模型" : "還沒裝 ONNX Runtime（HUB_ONNXRUNTIME），不能偵測物件；做法見 README",
          }[eyes.state],
        ),
        system.ai.model && el("p", { class: "muted" }, `看圖模型：${system.ai.model}${system.ai.meaning ? "，可以用意思找畫面" : ""}`),
      );
      fill(list, models.reverse().map(card), !models.length && nothing("還沒有模型"));
      drawTraining(work);
    } catch (error) {
      say(error.message);
    }
  }

  function card(m) {
    const score = m.body.score?.result;
    const use = button("改用這個", () => attempt(() => save("models", m, { ...m.body, active: true }), "已切換，幾秒內生效", use).then(load), {
      class: "main",
    });
    return el(
      "article",
      { class: `panel model${m.body.active ? " active" : ""}` },
      el(
        "header",
        {},
        el("h3", {}, m.body.name, m.body.active && el("span", { class: "tag" }, "使用中")),
        el(
          "div",
          { class: "tools" },
          can("manager") && button("量準確度", () => measure(m)),
          can("admin") &&
            !m.body.active && [
              use,
              button(
                "刪除",
                () =>
                  sure(`刪除模型「${m.body.name}」？`, "刪除", async () => {
                    await remove("models", m.id);
                    load();
                  }),
                { class: "quiet" },
              ),
            ],
          can("admin") && m.body.active && button("停用", () => attempt(() => save("models", m, { ...m.body, active: false }), "已停用").then(load)),
        ),
      ),
      m.body.note && el("p", {}, m.body.note),
      el(
        "p",
        { class: "muted" },
        `${m.body.classes.length} 個類別：${m.body.classes.slice(0, 10).map(labelName).join("、")}${m.body.classes.length > 10 ? "等" : ""}　${ago(m.at)}`,
      ),
      score &&
        el(
          "details",
          {},
          el("summary", {}, `平均準確度 ${percent(score.mean_average)}（資料集「${m.body.score.dataset}」${score.images} 張）`),
          !score.validation_only && el("p", { class: "warn" }, "影像太少，連訓練可能用過的也算進去，分數會偏高"),
          el(
            "table",
            {},
            el(
              "thead",
              {},
              el(
                "tr",
                {},
                ["類別", "實際數量", "找到的有幾成對", "該找到的找到幾成", "平均準確度"].map((t, i) => el("th", { class: i ? "number" : "" }, t)),
              ),
            ),
            el(
              "tbody",
              {},
              score.classes.map((c) =>
                el(
                  "tr",
                  {},
                  el("td", {}, labelName(c.name)),
                  [c.truth, percent(c.precision), percent(c.recall), percent(c.average)].map((v) => el("td", { class: "number" }, String(v))),
                ),
              ),
            ),
          ),
        ),
    );
  }

  async function pickSet(title, text, action, more, work) {
    const sets = await api("/api/docs/datasets").catch((error) => say(error.message));
    if (!sets) return;
    if (!sets.length) return say("還沒有資料集");
    const which = forms.choose(
      "資料集",
      sets.map((s) => [s.id, s.body.name]),
    );
    const start = button(
      action,
      async () => {
        if (await attempt(() => work(which.read()), null, start)) {
          close();
          load();
        }
      },
      { class: "main" },
    );
    const close = dialog(title, el("div", {}, el("p", { class: "muted" }, text), more?.node, which.node), { actions: [start] });
  }
  const measure = (m) =>
    pickSet(`量「${m.body.name}」的準確度`, "用審核通過的影像比對。影像多時要等一下。", "開始量", null, async (dataset) => {
      say("計算中");
      await api(`/api/models/${m.id}/measure`, { dataset });
      say("量好了");
    });
  function train() {
    const name = forms.text("新模型的名稱", "", { maxlength: 60 });
    pickSet("訓練新模型", "用審核通過的影像，交給設定好的訓練程式。完成後會出現在清單，不會自動換上。", "開始訓練", name, (dataset) =>
      api("/api/training", { dataset, name: name.read() }),
    );
  }

  function drawTraining(work) {
    training.hidden = !work || (!work.state.running && !work.state.log.length && work.ready && !work.state.problem);
    if (!work) return;
    const s = work.state;
    fill(
      training,
      el("h3", {}, "訓練"),
      !work.ready
        ? el("p", { class: "muted" }, "還沒設定訓練程式（HUB_TRAINER）。也可以把資料集匯出，在別台電腦訓練好再上傳 ONNX。")
        : el("p", { class: s.problem ? "warn" : "" }, s.running ? "訓練中" : (s.problem ?? (s.model ? "訓練完成，已加入清單" : ""))),
      s.log.length > 0 && el("pre", {}, s.log.slice(-30).join("\n")),
    );
  }

  function upload() {
    const file = el("input", { type: "file", accept: ".onnx", "aria-label": "模型檔" });
    const name = forms.text("名稱", "", { maxlength: 60, placeholder: "例如：工安 v3" });
    const note = forms.text("說明", "", { maxlength: 500, hint: "用什麼資料訓練、授權條款" });
    const classes = forms.text("類別", "", { type: "area", rows: 6, hint: "一行一個，順序要和訓練時一樣" });
    const send = button(
      "上傳並檢查",
      () =>
        attempt(
          async () => {
            if (!file.files[0]) throw new Error("請選模型檔");
            say("上傳後會先試跑一次");
            const got = await api(
              `/api/models?${new URLSearchParams({ name: name.read(), note: note.read(), classes: classes.read() })}`,
              file.files[0],
            );
            say(`可以用，跑在${got.device}`);
            close();
            load();
          },
          null,
          send,
        ),
      { class: "main" },
    );
    const close = dialog(
      "上傳模型",
      el("div", {}, el("p", { class: "muted" }, "收 YOLO 格式的 ONNX 偵測模型。"), file, name.node, note.node, classes.node),
      { actions: [send] },
    );
  }

  load();
  const stop = every(5000, load);
  return () => {
    gone = true;
    stop();
  };
}
