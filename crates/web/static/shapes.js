// 在畫面上畫區域、線和框。座標都是 0–1，跟畫面大小無關。

import { el, fill, svg } from "./base.js";

const clamp = (v) => Math.min(1, Math.max(0, v));
const at = (event, box) => {
  const r = box.getBoundingClientRect();
  return { x: clamp((event.clientX - r.left) / r.width), y: clamp((event.clientY - r.top) / r.height) };
};
const layer = () => svg("svg", { viewBox: "0 0 1 1", preserveAspectRatio: "none", class: "shapes" });
const points = (zone) => zone.map((p) => `${p.x},${p.y}`).join(" ");
const place = (p) => ({ left: `${p.x * 100}%`, top: `${p.y * 100}%` });

function drag(event, box, move, end) {
  event.preventDefault();
  event.stopPropagation();
  const step = (e) => move(at(e, box));
  const stop = () => {
    removeEventListener("pointermove", step);
    removeEventListener("pointerup", stop);
    end?.();
  };
  addEventListener("pointermove", step);
  addEventListener("pointerup", stop);
}

/** 只顯示：框（可帶文字）。 */
export const boxes = (areas) =>
  areas.map((a) =>
    el("i", { class: "box", style: { ...place(a), width: `${a.w * 100}%`, height: `${a.h * 100}%` } }, a.label && el("span", {}, a.label)),
  );

/**
 * 畫區域或線。value 是 { zones, ignore, line }，直接改在裡面。
 * mode 是 zone、ignore、line 或空的（只看）。點一下加一點，點第一個點或按兩下收尾。
 */
export function zoneEditor(value, onchange = () => {}) {
  const lines = layer(),
    handles = el("div", { class: "handles" });
  const node = el("div", { class: "canvas-layer" }, lines, handles);
  let mode = "",
    draft = [];

  function draw() {
    const all = [...value.zones.map((z) => ["zone", z]), ...value.ignore.map((z) => ["ignore", z])];
    fill(
      lines,
      all.map(([kind, z]) => svg("polygon", { class: kind, points: points(z) })),
      draft.length > 0 && svg("polyline", { class: `draft ${mode}`, points: points(draft) }),
      value.line && svg("line", { class: "line", x1: value.line[0].x, y1: value.line[0].y, x2: value.line[1].x, y2: value.line[1].y }),
    );
    const knob = (p, props = {}) =>
      el("b", {
        class: "knob",
        style: place(p),
        onpointerdown: (e) =>
          drag(
            e,
            node,
            (to) => {
              Object.assign(p, to);
              draw();
            },
            onchange,
          ),
        ...props,
      });
    fill(
      handles,
      all.flatMap(([, z]) => z.map((p) => knob(p))),
      draft.map((p, i) =>
        knob(p, {
          class: i ? "knob" : "knob first",
          onpointerdown: (e) => {
            e.stopPropagation();
            if (!i) finish();
          },
        }),
      ),
      value.line && [knob(value.line[0], { title: "起點" }), knob(value.line[1], { title: "終點" }), ...sides(value.line)],
    );
  }

  /** 線的兩側標上左右，方向才不會設反。 */
  function sides([a, b]) {
    const long = Math.hypot(b.x - a.x, b.y - a.y) || 1;
    const middle = { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 };
    const off = { x: (-(b.y - a.y) / long) * 0.06, y: ((b.x - a.x) / long) * 0.06 };
    const label = (text, sign) =>
      el("em", { class: "side", style: place({ x: clamp(middle.x + off.x * sign), y: clamp(middle.y + off.y * sign) }) }, text);
    return [label("右", 1), label("左", -1)];
  }

  function finish() {
    if (draft.length >= 3) value[mode === "ignore" ? "ignore" : "zones"].push(draft);
    draft = [];
    draw();
    onchange();
  }

  node.addEventListener("pointerdown", (event) => {
    if (!mode) return;
    const p = at(event, node);
    if (mode === "line") {
      value.line = [p, { ...p }];
      drag(
        event,
        node,
        (to) => {
          Object.assign(value.line[1], to);
          draw();
        },
        onchange,
      );
    } else if (draft.length < 20) {
      draft.push(p);
    }
    draw();
  });
  node.addEventListener("dblclick", () => draft.length && finish());
  draw();
  return {
    node,
    draw,
    finish,
    setMode(next) {
      if (draft.length) finish();
      mode = next;
      node.dataset.mode = next;
    },
    clear() {
      Object.assign(value, { zones: [], ignore: [], line: null });
      draft = [];
      draw();
      onchange();
    },
  };
}

/** 標註用的框：空白處拖拉新增，點一下選取，拖右下角改大小。 */
export function boxEditor(items, { color, current, editable, onchange }) {
  const node = el("div", { class: "canvas-layer", "data-mode": editable ? "box" : "" });
  let chosen = -1;

  function draw() {
    fill(
      node,
      items.map((b, i) =>
        el(
          "div",
          {
            class: `label-box${i === chosen ? " chosen" : ""}`,
            style: { ...place(b), width: `${b.w * 100}%`, height: `${b.h * 100}%`, borderColor: color(b.class) },
            onpointerdown: (e) => editable && grab(e, i),
          },
          el("span", { style: { background: color(b.class) } }, b.class),
          i === chosen && el("b", { class: "knob corner", onpointerdown: (e) => resize(e, b) }),
        ),
      ),
    );
  }
  const changed = () => {
    draw();
    onchange();
  };

  function grab(event, i) {
    chosen = i;
    const b = items[i],
      from = at(event, node),
      start = { x: b.x, y: b.y };
    drag(
      event,
      node,
      (to) => {
        b.x = Math.min(1 - b.w, Math.max(0, start.x + to.x - from.x));
        b.y = Math.min(1 - b.h, Math.max(0, start.y + to.y - from.y));
        draw();
      },
      changed,
    );
    draw();
  }
  function resize(event, b) {
    drag(
      event,
      node,
      (to) => {
        b.w = Math.max(0.005, to.x - b.x);
        b.h = Math.max(0.005, to.y - b.y);
        draw();
      },
      changed,
    );
  }

  node.addEventListener("pointerdown", (event) => {
    if (!editable || event.target !== node) return;
    const from = at(event, node);
    const b = { class: current(), x: from.x, y: from.y, w: 0, h: 0 };
    items.push(b);
    chosen = items.length - 1;
    drag(
      event,
      node,
      (to) => {
        Object.assign(b, { x: Math.min(from.x, to.x), y: Math.min(from.y, to.y), w: Math.abs(to.x - from.x), h: Math.abs(to.y - from.y) });
        draw();
      },
      () => {
        if (b.w < 0.005 || b.h < 0.005) {
          items.pop();
          chosen = -1;
        } // 只是點一下，不算
        changed();
      },
    );
  });
  draw();
  return {
    node,
    draw,
    /** 選取的框改成這個類別。 */
    rename(name) {
      if (items[chosen]) {
        items[chosen].class = name;
        changed();
      }
    },
    erase() {
      if (items[chosen]) {
        items.splice(chosen, 1);
        chosen = -1;
        changed();
      }
    },
  };
}
