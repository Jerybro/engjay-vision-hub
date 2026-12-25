import { api, attempt, button, can, el, every, fill, go, heading, hub, link, nothing, reload, save, say } from "./base.js";
import { choose } from "./forms.js";
import { tile } from "./live.js";

export function open(main, params) {
  if (!hub.sites.length) return void main.append(heading("電子地圖"), nothing("還沒有地點", link("places", {}, "去新增地點")));
  let site = Number(params.get("site")) || hub.sites[0].id;
  let moving = false,
    health = {},
    counts = {},
    preview = null,
    gone = false;
  const which = choose(
    "地點",
    hub.sites.map((s) => [s.id, s.body.name]),
    site,
    {
      onchange: (v) => {
        site = v;
        draw();
      },
    },
  );
  const plan = el("div", { class: "plan" });
  const aside = el("aside", {});
  const edit = button(
    "調整位置",
    () => {
      moving = !moving;
      edit.setAttribute("aria-pressed", moving);
      draw();
    },
    { "aria-pressed": false },
  );
  const file = el("input", {
    type: "file",
    accept: "image/png,image/jpeg",
    hidden: true,
    onchange: () =>
      file.files[0] &&
      attempt(async () => {
        await api(`/api/sites/${site}/plan/upload`, file.files[0]);
        await reload();
        draw();
      }, "平面圖已更新"),
  });
  main.append(
    heading(
      "電子地圖",
      "點攝影機看即時影像；有未處理的警報會變色。",
      which.node,
      can("manager") && edit,
      can("admin") && button("換平面圖", () => file.click()),
      file,
    ),
    el("div", { class: "map-grid" }, plan, aside),
  );

  function pin(c) {
    const spot = c.body.spot ?? { x: 0.5, y: 0.5 };
    const open_ = counts[c.id] ?? 0;
    const off = c.body.url && c.body.active && health[c.id] && !health[c.id].up;
    const node = button("", () => !moving && show(c), {
      class: `pin${open_ ? " alarm" : ""}${off ? " off" : ""}`,
      style: { left: `${spot.x * 100}%`, top: `${spot.y * 100}%` },
      title: off ? "沒有畫面" : open_ ? `未處理 ${open_} 筆` : "正常",
    });
    node.append(el("i"), el("span", {}, c.body.name, open_ ? el("b", {}, String(open_)) : null));
    node.addEventListener("pointerdown", (e) => {
      if (!moving) return;
      e.preventDefault();
      node.setPointerCapture(e.pointerId);
      const r = plan.getBoundingClientRect();
      const to = { ...spot };
      node.onpointermove = (m) => {
        to.x = Math.min(1, Math.max(0, (m.clientX - r.left) / r.width));
        to.y = Math.min(1, Math.max(0, (m.clientY - r.top) / r.height));
        Object.assign(node.style, { left: `${to.x * 100}%`, top: `${to.y * 100}%` });
      };
      node.onpointerup = async () => {
        node.onpointermove = node.onpointerup = null;
        await attempt(() => save("cameras", c, { ...c.body, spot: to }));
        await reload().catch((error) => say(error.message));
        draw();
      };
    });
    return node;
  }

  function draw() {
    const about = hub.sites.find((s) => s.id === site);
    const cameras = hub.cameras.filter((c) => c.body.site === site);
    plan.classList.toggle("moving", moving);
    fill(
      plan,
      about?.body.plan
        ? el("img", { src: `/api/sites/${site}/plan?${about.version}`, alt: `${about.body.name}平面圖`, draggable: "false" })
        : el("div", { class: "no-plan" }, can("admin") ? "還沒有平面圖，按「換平面圖」上傳" : "還沒有平面圖"),
      cameras.map(pin),
    );
    if (!preview)
      fill(
        aside,
        el("p", { class: "muted" }, moving ? "拖拉攝影機到正確位置，放開就會存" : cameras.length ? "點一台攝影機" : "這個地點還沒有攝影機"),
      );
  }

  function show(c) {
    preview?.close();
    preview = tile(c);
    fill(
      aside,
      el("h3", {}, c.body.name),
      preview.node,
      el(
        "div",
        { class: "tools" },
        button("放大", () => go("wall", { camera: c.id })),
        button("警報", () => go("events", { camera: c.id, status: "open" })),
        button("錄影", () => go("playback", { camera: c.id })),
      ),
    );
  }

  async function load() {
    if (moving) return;
    try {
      const [now, pulse] = await Promise.all([api("/api/cameras/health"), api("/api/pulse")]);
      if (gone) return;
      health = now;
      counts = pulse.by_camera;
      draw();
    } catch (error) {
      say(error.message);
    }
  }
  draw();
  load();
  addEventListener("alarm", load);
  const stop = every(15_000, load);
  return () => {
    gone = true;
    stop();
    preview?.close();
    removeEventListener("alarm", load);
  };
}
