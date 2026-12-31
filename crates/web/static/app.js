import { api, attempt, button, can, dialog, el, every, fill, go, hub, reload, say, svg } from "./base.js";
import * as forms from "./forms.js";
import * as home from "./home.js";
import * as wall from "./wall.js";
import * as events from "./events.js";
import * as playback from "./playback.js";
import * as map from "./map.js";
import * as find from "./find.js";
import * as tasks from "./tasks.js";
import * as orders from "./orders.js";
import * as report from "./report.js";
import * as datasets from "./datasets.js";
import * as models from "./models.js";
import * as places from "./places.js";
import * as notices from "./notices.js";
import * as admin from "./admin.js";

// 名稱、頁面、最低身分、圖示的線條
const MENU = [
  [
    "監看",
    [
      ["home", "總覽", home, "viewer", "M4 11 12 4l8 7v9h-5v-6H9v6H4z"],
      ["wall", "即時影像", wall, "viewer", "M4 5h7v6H4zM13 5h7v6h-7zM4 13h7v6H4zM13 13h7v6h-7z"],
      ["events", "警報", events, "viewer", "M6 16V11a6 6 0 0 1 12 0v5l2 2H4zM10 21h4"],
      ["playback", "錄影回放", playback, "viewer", "M12 4a8 8 0 1 1-7.4 5M4 4v5h5M12 8v4l3 2"],
      ["map", "電子地圖", map, "viewer", "M4 6l5-2 6 2 5-2v14l-5 2-6-2-5 2zM9 4v14M15 6v14"],
    ],
  ],
  [
    "分析",
    [
      ["find", "找影片、問答", find, "viewer", "M10.5 4a6.5 6.5 0 1 1 0 13 6.5 6.5 0 0 1 0-13M15.5 15.5 20 20"],
      ["report", "報表", report, "viewer", "M4 20h16M7 17V11M12 17V5M17 17v-8"],
      ["orders", "工單", orders, "viewer", "M6 4h12v16H6zM9 9h6M9 13h6M9 17h3"],
    ],
  ],
  [
    "AI 設定",
    [
      ["tasks", "AI 任務", tasks, "viewer", "M4 8V4h4M16 4h4v4M20 16v4h-4M8 20H4v-4M9 12l2 2 4-4"],
      ["datasets", "資料集", datasets, "viewer", "M4 7c0-4 16-4 16 0v10c0 4-16 4-16 0zM4 7c0 4 16 4 16 0M4 12c0 4 16 4 16 0"],
      ["models", "模型", models, "viewer", "M12 3l8 4.5v9L12 21l-8-4.5v-9zM4 7.5l8 4.5 8-4.5M12 12v9"],
    ],
  ],
  [
    "管理",
    [
      ["places", "攝影機與地點", places, "viewer", "M3 8h12v9H3zM15 11l6-3v9l-6-3z"],
      ["notices", "通知", notices, "admin", "M4 6h16v12H4zM4 7l8 6 8-6"],
      [
        "admin",
        "系統與帳號",
        admin,
        "viewer",
        "M12 9a3 3 0 1 1 0 6 3 3 0 0 1 0-6M12 3v3M12 18v3M3 12h3M18 12h3M5.6 5.6l2.2 2.2M16.2 16.2l2.2 2.2M18.4 5.6l-2.2 2.2M7.8 16.2l-2.2 2.2",
      ],
    ],
  ],
];

const main = document.querySelector("main");
const nav = document.querySelector("nav");
const badge = el("b", { class: "badge", hidden: true });
let pages,
  leave = () => {};

const icon = (d) => svg("svg", { viewBox: "0 0 24 24", class: "icon", "aria-hidden": "true" }, svg("path", { d }));

function menu() {
  const groups = MENU.map(([title, items]) => [title, items.filter(([, , , role]) => can(role))]);
  pages = Object.fromEntries(groups.flatMap(([, items]) => items.map(([code, , page]) => [code, page])));
  fill(
    nav,
    el("h1", {}, "視覺平台"),
    groups.map(
      ([title, items]) =>
        items.length > 0 &&
        el(
          "div",
          { class: "menu" },
          el("h2", {}, title),
          items.map(([code, name, , , d]) => el("a", { href: `#${code}` }, icon(d), el("span", {}, name), code === "events" && badge)),
        ),
    ),
    el(
      "div",
      { class: "me" },
      button(hub.user.name, account, { title: "帳號設定" }),
      el("small", {}, hub.role_name),
      button(dark() ? "淺色" : "深色", switchTheme, { class: "theme" }),
    ),
  );
}

const dark = () => document.documentElement.dataset.theme === "dark";
function setTheme(name) {
  document.documentElement.dataset.theme = name;
  localStorage.setItem("theme", name);
}
function switchTheme(event) {
  setTheme(dark() ? "light" : "dark");
  event.target.textContent = dark() ? "淺色" : "深色";
}

function account() {
  if (hub.user.id <= 0) {
    return void dialog("還沒有帳號", el("p", {}, "目前只有這台電腦能用，所以不用登入。到「系統與帳號」新增第一個系統管理者後，就會改成要登入。"), {
      actions: [
        button(
          "去新增帳號",
          () => {
            document.querySelector("dialog").close();
            go("admin", { tab: "users" });
          },
          { class: "main" },
        ),
      ],
    });
  }
  const form = forms.group({
    old: forms.text("目前的密碼", "", { type: "password", autocomplete: "current-password" }),
    new: forms.text("新密碼", "", { type: "password", autocomplete: "new-password", hint: "至少 8 個字" }),
  });
  const change = button("改密碼", () => attempt(() => api("/api/me/password", form.read()), "密碼已更新", change), { class: "main" });
  const out = button("登出", () =>
    attempt(async () => {
      await api("/api/logout", {});
      location.href = "/login";
    }),
  );
  dialog(hub.user.name, form.node, { actions: [out, change] });
}

/** 每一頁的 open(main, 參數) 回傳離開時要做的事。 */
function route() {
  const [name, query] = location.hash.slice(1).split("?");
  const page = pages[name] ? name : "home";
  for (const a of nav.querySelectorAll("a")) {
    if (a.hash === `#${page}`) a.setAttribute("aria-current", "page");
    else a.removeAttribute("aria-current");
  }
  leave();
  for (const box of document.querySelectorAll("dialog[open]")) box.close(); // 上一頁的對話框不留到下一頁
  main.className = `at-${page}`; // 加字首，才不會和元件的樣式同名
  main.scrollTop = 0;
  fill(main);
  leave = pages[page].open(main, new URLSearchParams(query)) ?? (() => {});
}

let newest;
async function pulse() {
  let got;
  try {
    got = await api("/api/pulse");
  } catch {
    return; // 斷線時各頁自己會說
  }
  badge.textContent = got.open > 999 ? "999+" : got.open;
  badge.hidden = !got.open;
  badge.classList.toggle("urgent", got.urgent > 0);
  document.title = got.open ? `(${got.open}) 視覺平台` : "視覺平台";
  if (newest !== undefined && got.latest && got.latest.id > newest) {
    if (got.latest.severity === "high") say(`${got.latest.channel_name}：${got.latest.kind_name}`);
    dispatchEvent(new CustomEvent("alarm", { detail: got.latest }));
  }
  newest = got.latest?.id ?? 0;
}

setTheme(localStorage.getItem("theme") ?? "light");
try {
  await reload();
  menu();
  addEventListener("hashchange", route);
  route();
  pulse();
  every(4000, pulse);
} catch (error) {
  fill(main, el("p", { class: "wrong" }, error.message));
}
