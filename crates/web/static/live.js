// 即時影像：全部攝影機共用一條連線，畫在 canvas 上。

import { el } from "./base.js";

const screens = new Map(); // 攝影機編號 → 要畫的 canvas
const drawing = new Set();
let current = "",
  run = 0,
  stop;

function refresh() {
  const ids = document.hidden ? "" : [...screens.keys()].sort((a, b) => a - b).join(",");
  if (ids === current) return;
  current = ids;
  stop?.abort();
  run += 1;
  if (ids) keepWatching(ids, run);
}
document.addEventListener("visibilitychange", refresh);

async function keepWatching(ids, mine) {
  while (mine === run) {
    stop = new AbortController();
    try {
      const reply = await fetch(`/api/live?cameras=${ids}`, { signal: stop.signal });
      if (reply.status === 401) return void (location.href = "/login");
      if (reply.ok) await read(reply.body.getReader(), mine);
    } catch {
      // 斷線或換了要看的攝影機；下面會重接或結束
    }
    if (mine === run) {
      for (const id of screens.keys()) mark(id, false);
      await new Promise((r) => setTimeout(r, 1500));
    }
  }
}

/** 一段：編號 4 位元組、長度 4 位元組、JPEG。 */
async function read(reader, mine) {
  let parts = [],
    have = 0,
    need = 8,
    id = null;
  for (;;) {
    const { done, value } = await reader.read();
    if (done || mine !== run) return;
    parts.push(value);
    have += value.length;
    while (have >= need) {
      const whole = parts.length === 1 ? parts[0] : new Uint8Array(await new Blob(parts).arrayBuffer());
      const piece = whole.subarray(0, need);
      parts = [whole.subarray(need)];
      have -= need;
      if (id === null) {
        const view = new DataView(piece.buffer, piece.byteOffset, 8);
        [id, need] = [view.getUint32(0, true), view.getUint32(4, true)];
        if (need) continue;
        mark(id, false);
      } else {
        paint(id, piece);
      }
      [id, need] = [null, 8];
    }
  }
}

async function paint(id, jpeg) {
  if (drawing.has(id)) return; // 上一張還沒畫完就跳過
  drawing.add(id);
  try {
    const picture = await createImageBitmap(new Blob([jpeg], { type: "image/jpeg" }));
    for (const canvas of screens.get(id) ?? []) {
      if (canvas.width !== picture.width) [canvas.width, canvas.height] = [picture.width, picture.height];
      canvas.getContext("2d").drawImage(picture, 0, 0);
    }
    picture.close();
    mark(id, true);
  } catch {
    mark(id, false); // 這張壞了，等下一張
  } finally {
    drawing.delete(id);
  }
}

function mark(id, up) {
  for (const canvas of screens.get(id) ?? []) canvas.closest(".tile")?.classList.toggle("up", up);
}

/** 一格即時影像。close() 之後就不再收這台的影像。 */
export function tile(camera, props = {}, ...more) {
  const canvas = el("canvas", { width: 640, height: 360, "aria-label": `${camera.body.name}即時影像` });
  const message = !camera.body.active ? "攝影機已停用" : camera.body.url ? "等待影像" : "只收警報，沒有影像";
  const node = el(
    "div",
    { class: "tile", ...props },
    canvas,
    el("p", { class: "no-signal" }, message),
    el("div", { class: "tile-name" }, el("i", { class: "dot" }), camera.body.name),
    more,
  );
  if (camera.body.active && camera.body.url) {
    if (!screens.has(camera.id)) screens.set(camera.id, new Set());
    screens.get(camera.id).add(canvas);
    refresh();
  }
  const close = () => {
    const all = screens.get(camera.id);
    if (all?.delete(canvas) && !all.size) screens.delete(camera.id);
    refresh();
  };
  return { node, canvas, close };
}
