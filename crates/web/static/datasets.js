import { api, attempt, button, can, dialog, el, fill, heading, hub, nothing, say, sure } from "./base.js";
import * as forms from "./forms.js";
import { boxEditor } from "./shapes.js";
import { labelName } from "./templates.js";

const STATES = [
  ["", "全部"],
  ["new", "還沒標"],
  ["labeled", "待審核"],
  ["approved", "已通過"],
  ["rejected", "被退回"],
];
const stateName = (code) => STATES.find(([c]) => c === code)?.[1] ?? code;
// 依類別順序固定配色；超過就共用最後一個灰色，框上本來就有寫名稱
const COLORS = ["#1f9d55", "#2563eb", "#d97706", "#c026d3", "#0891b2", "#dc2626", "#64748b"];

const setForm = (doc, done) =>
  forms.editor({
    title: doc ? "修改資料集" : "新增資料集",
    kind: "datasets",
    doc,
    done,
    question: "刪除這個資料集？要先清空影像才能刪。",
    build: (b = {}) => {
      const name = forms.text("名稱", b.name, { maxlength: 40 });
      const everywhere = !hub.user.sites.length;
      const site = forms.choose(
        "屬於哪個地點",
        [...(everywhere ? [[null, "不分地點，只有看得到全部地點的人能用"]] : []), ...hub.sites.map((s) => [s.id, s.body.name])],
        b.site ?? null,
        { hint: "裡面是現場影像，只有看得到這個地點的人能用" },
      );
      const classes = forms.text("類別", (b.classes ?? []).join("\n"), {
        type: "area",
        rows: 6,
        hint: "一行一個，順序會用在訓練。之後只能往下加，不能刪或改名",
      });
      return {
        node: el("div", {}, name.node, site.node, classes.node),
        read: () => ({
          name: name.read(),
          site: site.read(),
          classes: classes
            .read()
            .split(/[\n,，]/)
            .map((c) => c.trim())
            .filter(Boolean),
        }),
      };
    },
  });

export function open(main, params) {
  let gone = false,
    sets = [],
    state = "";
  const chosen = Number(params.get("id")) || null;
  const body = el("div", {});
  main.append(body);

  async function load() {
    const got = await api("/api/docs/datasets").catch((error) => say(error.message));
    if (gone || !got) return;
    sets = got;
    const set = sets.find((s) => s.id === chosen);
    set ? showSet(set) : showAll();
  }

  async function showAll() {
    const counts = await Promise.all(
      sets.map((s) =>
        api(`/api/datasets/${s.id}/samples?after=999999999`).then(
          (r) => r.counts,
          () => ({}),
        ),
      ),
    );
    if (gone) return;
    fill(
      body,
      heading(
        "資料集",
        "收集現場畫面、標註、審核，再匯出去訓練自己的模型。",
        can("manager") && button("新增資料集", () => setForm(null, load), { class: "main" }),
      ),
      el(
        "div",
        { class: "set-list" },
        sets.map((s, i) => {
          const total = Object.values(counts[i]).reduce((a, b) => a + b, 0),
            ready = counts[i].approved ?? 0;
          return el(
            "a",
            { class: "set", href: `#datasets?id=${s.id}` },
            el("h3", {}, s.body.name),
            el("p", {}, `${total} 張影像，通過審核 ${ready} 張`),
            el("div", { class: "progress" }, el("i", { style: { width: `${total ? (ready / total) * 100 : 0}%` } })),
            el("small", {}, `${s.body.classes.length} 個類別：${s.body.classes.slice(0, 6).map(labelName).join("、")}`),
          );
        }),
      ),
      !sets.length && nothing("還沒有資料集"),
    );
  }

  function showSet(set) {
    let items = [],
      next = null;
    const filter = { onchange: () => page() };
    const only = forms.choose("類別", [["", "全部類別"], ...set.body.classes.map((c) => [c, labelName(c)])], "", filter);
    const clarity = forms.choose(
      "畫面",
      [
        [false, "全部"],
        [true, "只看不清楚的"],
      ],
      false,
      filter,
    );
    const tabs = el("div", { class: "tabs" }),
      grid = el("div", { class: "samples" });
    const more = button("載入更多", () => page(next), { class: "more", hidden: true });
    const files = el("input", { type: "file", accept: "image/png,image/jpeg", multiple: true, hidden: true, onchange: upload });
    const packed = el("input", {
      type: "file",
      accept: ".zip",
      hidden: true,
      onchange: async () => {
        say("匯入中，檔案大時要等一下");
        try {
          const got = await api(`/api/datasets/${set.id}/import`, packed.files[0]);
          say(
            [
              `匯入 ${got.added} 張，有框的等審核`,
              got.same && `${got.same} 張已經有了，沒有更動`,
              got.failed && `${got.failed} 張失敗（${got.problems[0]}）`,
            ]
              .filter(Boolean)
              .join("，"),
          );
        } catch (error) {
          say(error.message);
        }
        packed.value = "";
        page();
      },
    });
    fill(
      body,
      heading(
        set.body.name,
        `類別：${set.body.classes.map(labelName).join("、")}`,
        el("a", { class: "button", href: "#datasets" }, "全部資料集"),
        can("manager") && [
          button("修改", () => setForm(set, load)),
          button("上傳影像", () => files.click(), { class: "main" }),
          button("匯入標註", () => packed.click(), { title: "YOLO 或 COCO 格式，影像和標註放在同一個 zip" }),
          el("a", { class: "button", href: `/api/datasets/${set.id}/export.zip`, download: true }, "匯出"),
        ],
        files,
        packed,
      ),
      el("div", { class: "between" }, tabs, el("div", { class: "tools" }, only.node, clarity.node)),
      grid,
      more,
    );

    async function upload() {
      let added = 0,
        same = 0;
      const failed = [];
      const all = [...files.files];
      for (const [i, file] of all.entries()) {
        say(`上傳中 ${i + 1}／${all.length}`);
        try {
          (await api(`/api/datasets/${set.id}/samples/upload`, file)).new ? added++ : same++;
        } catch (error) {
          failed.push(`${file.name}：${error.message}`);
        }
      }
      say([`加入 ${added} 張`, same && `${same} 張重複略過`, failed.length && `${failed.length} 張失敗（${failed[0]}）`].filter(Boolean).join("，"));
      files.value = "";
      page();
    }

    async function page(after = 0) {
      const got = await api(
        `/api/datasets/${set.id}/samples?${new URLSearchParams({ state, after, class: only.read(), unclear: clarity.read() })}`,
      ).catch((error) => say(error.message));
      if (gone || !got) return;
      items = after ? items.concat(got.items) : got.items;
      next = got.next;
      const total = Object.values(got.counts).reduce((a, b) => a + b, 0);
      fill(
        tabs,
        STATES.map(([code, name]) =>
          button(
            `${name} ${code ? (got.counts[code] ?? 0) : total}`,
            () => {
              state = code;
              page();
            },
            { "aria-pressed": state === code },
          ),
        ),
      );
      fill(
        grid,
        items.map((s, i) =>
          el(
            "button",
            { type: "button", class: "sample", onclick: () => label(set, items, i, page) },
            el("img", { src: `/api/samples/${s.id}/image`, loading: "lazy", alt: "" }),
            el("span", { class: `state ${s.state}` }, stateName(s.state)),
            el("small", {}, `${s.boxes.length} 個框${s.quality ? `，${s.quality}` : ""}`),
          ),
        ),
        !items.length && nothing(total ? "沒有符合條件的影像" : "還沒有影像", el("p", {}, "可以上傳，也可以在警報內容按「加入資料集」")),
      );
      more.hidden = !next;
    }
    page();
  }

  /** 標註：左邊畫框，右邊選類別、送審或審核。 */
  function label(set, items, index, done) {
    const color = (name) => COLORS[Math.min(COLORS.length - 1, Math.max(0, set.body.classes.indexOf(name)))];
    let current = set.body.classes[0],
      editor;
    const stage = el("div", { class: "label-stage" }),
      side = el("aside", {});
    const close = dialog("標註", el("div", { class: "labeling" }, stage, side), {
      wide: true,
      onclose: () => {
        removeEventListener("keydown", keys);
        done();
      },
    });

    function show(i) {
      const s = items[i];
      if (!s) return close();
      index = i;
      const boxes = structuredClone(s.boxes);
      let dirty = false;
      const edit = can("operator");
      editor = boxEditor(boxes, {
        color,
        current: () => current,
        editable: edit,
        onchange: () => {
          dirty = true;
          draw();
        },
      });
      fill(
        stage,
        el("div", { class: "picture" }, el("img", { src: `/api/samples/${s.id}/image`, alt: "要標註的影像", draggable: "false" }), editor.node),
      );
      const send = async (state, note) => {
        const ok = await attempt(() => api(`/api/samples/${s.id}`, { expected: s.state, state, boxes }, "PUT"), note);
        if (!ok) return;
        Object.assign(s, { state, boxes: structuredClone(boxes) });
        show(index + 1);
      };
      function draw() {
        const review = can("manager") && s.state === "labeled" && !dirty;
        fill(
          side,
          el(
            "p",
            {},
            `第 ${index + 1}／${items.length} 張　`,
            el("span", { class: `state ${s.state}` }, stateName(s.state)),
            s.who && el("small", {}, `　${s.who}`),
          ),
          el("h3", {}, "類別"),
          el(
            "div",
            { class: "chips column" },
            set.body.classes.map((c, n) =>
              button([el("i", { style: { background: color(c) } }), labelName(c), n < 9 && el("small", {}, String(n + 1))], () => choose(c), {
                "aria-pressed": c === current,
              }),
            ),
          ),
          el("p", { class: "muted" }, `${boxes.length} 個框。拖拉畫框，點框可以改類別、移動或刪除。`),
          edit &&
            el(
              "div",
              { class: "tools" },
              button("刪除選取的框", () => editor.erase()),
              button("用目前模型先框", (e) =>
                attempt(
                  async () => {
                    const got = await api(`/api/samples/${s.id}/guess`, {});
                    boxes.push(...got.boxes);
                    dirty = true;
                    editor.draw();
                    draw();
                    say(`模型找到 ${got.boxes.length} 個，請檢查後再送審`);
                  },
                  null,
                  e.target,
                ),
              ),
            ),
          el(
            "div",
            { class: "tools" },
            button("上一張", () => index && show(index - 1)),
            button("跳過", () => show(index + 1)),
            edit &&
              button(s.state === "new" || dirty || s.state === "rejected" ? "送審" : "重新送審", () => send("labeled", "已送審"), { class: "main" }),
          ),
          review &&
            el(
              "div",
              { class: "review" },
              el("h3", {}, "審核"),
              el(
                "div",
                { class: "tools" },
                button("通過", () => send("approved", "已通過"), { class: "main" }),
                button("退回", () => send("rejected", "已退回")),
              ),
            ),
          can("manager") &&
            button(
              "從資料集移除",
              () =>
                sure("把這張影像移出資料集？", "移除", async () => {
                  await api(`/api/samples/${s.id}/remove`, undefined, "DELETE");
                  items.splice(index, 1);
                  show(index);
                }),
              { class: "quiet danger" },
            ),
        );
      }
      const choose = (c) => {
        current = c;
        editor.rename(c);
        draw();
      };
      show.choose = choose;
      draw();
    }
    function keys(event) {
      if (event.target.matches("input, textarea")) return;
      const c = set.body.classes[Number(event.key) - 1];
      if (c) show.choose(c);
      else if (event.key === "Delete" || event.key === "Backspace") editor.erase();
    }
    addEventListener("keydown", keys);
    show(index);
  }

  load();
  return () => (gone = true);
}
