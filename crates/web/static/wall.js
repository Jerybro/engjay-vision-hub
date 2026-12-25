import { api, button, camera, download, el, every, fill, go, heading, hub, link, nothing, say, siteName, when } from "./base.js";
import { choose } from "./forms.js";
import { tile } from "./live.js";
import { eventRow } from "./events.js";
import { boxes } from "./shapes.js";

const SIZES = [1, 4, 9, 16, 25];
const ROTATE = 15_000;

export function open(main, params) {
  let tiles = [],
    page = 0,
    rotate = () => {},
    big = null;
  let per = Number(localStorage.getItem("wall") ?? 9);
  let site = Number(params.get("site")) || null;
  const grid = el("div", { class: "screens" });
  const pager = el("span", { class: "pager" });
  const sizes = el("div", { class: "tabs", role: "group", "aria-label": "一次看幾台" });
  const sites = choose("地點", [[null, "全部地點"], ...hub.sites.map((s) => [s.id, s.body.name])], site, {
    onchange: (v) => {
      site = v;
      page = 0;
      draw();
    },
  });
  const turn = button(
    "輪播",
    () => {
      const on = turn.getAttribute("aria-pressed") !== "true";
      turn.setAttribute("aria-pressed", on);
      rotate();
      rotate = on ? every(ROTATE, () => move(1)) : () => {};
    },
    { "aria-pressed": false, title: "每 15 秒換下一組" },
  );
  const stage = el("div", { class: "stage" }, grid);
  const list = () => hub.cameras.filter((c) => c.body.active && c.body.url && (!site || c.body.site === site));
  main.append(
    heading(
      "即時影像",
      null,
      sites.node,
      sizes,
      pager,
      turn,
      button("全螢幕", () => stage.requestFullscreen().catch(() => say("這個瀏覽器不能全螢幕"))),
    ),
    stage,
  );

  function move(step) {
    const count = Math.max(1, Math.ceil(list().length / per));
    page = (page + step + count) % count;
    draw();
  }

  function draw() {
    tiles.forEach((t) => t.close());
    const all = list();
    const count = Math.ceil(all.length / per);
    fill(
      sizes,
      SIZES.map((n) =>
        button(
          String(n),
          () => {
            per = n;
            page = 0;
            localStorage.setItem("wall", n);
            draw();
          },
          { "aria-pressed": n === per },
        ),
      ),
    );
    fill(pager, count > 1 && [button("上一組", () => move(-1)), `${page + 1}／${count}`, button("下一組", () => move(1))]);
    tiles = all.slice(page * per, (page + 1) * per).map((c) => {
      const t = tile(c, {
        "data-id": c.id,
        tabindex: 0,
        role: "button",
        onclick: () => enlarge(c),
        onkeydown: (e) => e.key === "Enter" && enlarge(c),
      });
      return t;
    });
    grid.className = `screens w${Math.sqrt(per)}`;
    fill(
      grid,
      tiles.map((t) => t.node),
      !all.length && nothing("這裡還沒有接影像的攝影機", link("places", {}, "去新增攝影機")),
    );
  }

  /** 放大一台：旁邊看最近的警報，也能截圖、看模型找到什麼。 */
  function enlarge(c) {
    closeBig();
    const over = el("div", { class: "canvas-layer" });
    const t = tile(c, {}, over);
    const recent = el("div", { class: "side-list" });
    let looking = () => {};
    const see = button(
      "顯示偵測框",
      async () => {
        const on = see.getAttribute("aria-pressed") !== "true";
        see.setAttribute("aria-pressed", on);
        looking();
        fill(over);
        if (!on) return;
        const look = async () => {
          try {
            const found = await api(`/api/cameras/${c.id}/found`);
            if (see.getAttribute("aria-pressed") === "true")
              fill(over, boxes(found.map((f) => ({ ...f.area, label: `${f.label} ${Math.round(f.score * 100)}%` }))));
          } catch (error) {
            say(error.message);
            looking();
            see.setAttribute("aria-pressed", false);
          }
        };
        looking = every(700, look);
        look();
      },
      { "aria-pressed": false },
    );
    const node = el(
      "div",
      { class: "big" },
      t.node,
      el(
        "aside",
        {},
        el("h3", {}, c.body.name),
        el("p", { class: "muted" }, siteName(c.body.site)),
        el(
          "div",
          { class: "tools" },
          see,
          button("截圖", () =>
            t.canvas.toBlob((b) => download(b, `${c.body.name} ${when(Date.now() / 1000, true).replace(/[/:]/g, "-")}.jpg`), "image/jpeg", 0.92),
          ),
          button("看錄影", () => go("playback", { camera: c.id })),
          button("回到影像牆", closeBig),
        ),
        el("h3", {}, "這台最近的警報"),
        recent,
      ),
    );
    grid.hidden = true;
    stage.append(node);
    const load = async () => {
      try {
        const got = await api(`/api/events?camera=${c.id}`);
        fill(
          recent,
          got.items.slice(0, 12).map((x) => el("a", { class: "plain", href: `#events?id=${x.id}` }, eventRow(x))),
          !got.items.length && nothing("還沒有警報"),
        );
      } catch (error) {
        say(error.message);
      }
    };
    load();
    const stop = every(8000, load);
    big = () => {
      stop();
      looking();
      t.close();
      node.remove();
      grid.hidden = false;
    };
  }
  function closeBig() {
    big?.();
    big = null;
  }

  const flash = ({ detail }) => {
    const t = grid.querySelector(`[data-id="${detail.camera}"]`);
    t?.classList.add("alarm");
    setTimeout(() => t?.classList.remove("alarm"), 6000);
  };
  const keys = (e) => e.key === "Escape" && closeBig();
  addEventListener("alarm", flash);
  addEventListener("keydown", keys);
  draw();
  const wanted = camera(Number(params.get("camera")));
  if (wanted) enlarge(wanted);
  return () => {
    closeBig();
    rotate();
    tiles.forEach((t) => t.close());
    removeEventListener("alarm", flash);
    removeEventListener("keydown", keys);
  };
}
