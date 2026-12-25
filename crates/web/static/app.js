import { api, el, fill, setZone } from "./base.js";
import * as events from "./events.js";
import * as report from "./report.js";
import * as system from "./system.js";

const pages = { events, report, system };
const main = document.querySelector("main");
let leave = () => {};

/** 每一頁的 open(main, 參數) 回傳離開時要做的事。 */
function route() {
  const [name, query] = location.hash.slice(1).split("?");
  const page = pages[name] ? name : "events";
  for (const link of document.querySelectorAll("nav a")) {
    if (link.hash === `#${page}`) link.setAttribute("aria-current", "page");
    else link.removeAttribute("aria-current");
  }
  leave();
  main.className = page;
  fill(main);
  leave = pages[page].open(main, new URLSearchParams(query));
}

try {
  setZone((await api("/api/system")).zone);
  addEventListener("hashchange", route);
  route();
} catch (error) {
  fill(main, el("p", { class: "wrong" }, error.message));
}
