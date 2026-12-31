// 共用的小工具。文字一律用 textContent 放進畫面，外面送來的內容不會變成程式。

export class ApiError extends Error {
  constructor(code, message, options) {
    super(message, options);
    this.code = code;
  }
}

/** 沒有 body 是查詢，有 body 是送出；檔案直接當 body。method 可以另外指定。 */
export async function api(path, body, method = body === undefined ? "GET" : "POST") {
  const options = { method };
  if (body instanceof Blob) options.body = body;
  else if (body !== undefined) Object.assign(options, { headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });
  let reply;
  try {
    reply = await fetch(path, options);
  } catch (cause) {
    throw new ApiError("offline", "連不上平台，請確認服務有在執行", { cause });
  }
  const data = await reply.json().catch(() => ({ code: "bad_reply", message: `伺服器回應異常（${reply.status}）` }));
  if (reply.ok) return data;
  if (data.code === "need_login") location.href = "/login";
  throw new ApiError(data.code, data.message);
}

const real = (children) => children.flat(Infinity).filter((c) => c != null && typeof c !== "boolean");

/** 換掉整塊內容；null 和 true／false 會略過。畫面一律用這個，不直接呼叫 replaceChildren。 */
export const fill = (node, ...children) => node.replaceChildren(...real(children));

function build(node, props, children) {
  for (const [key, value] of Object.entries(props)) {
    if (key.startsWith("on")) node.addEventListener(key.slice(2), value);
    else if (key === "style") Object.assign(node.style, value);
    else if (key.startsWith("aria-") && value != null)
      node.setAttribute(key, String(value)); // aria 的 false 也要寫出來
    else if (value === true) node.setAttribute(key, "");
    else if (value !== false && value != null) node.setAttribute(key, value);
  }
  node.append(...real(children));
  return node;
}

/** el("div", {class: "a", onclick: f}, "文字", 子元素)；null 和 false 會略過。 */
export const el = (tag, props = {}, ...children) => build(document.createElement(tag), props, children);
export const svg = (tag, props = {}, ...children) => build(document.createElementNS("http://www.w3.org/2000/svg", tag), props, children);

export const button = (text, onclick, props = {}) => el("button", { type: "button", onclick, ...props }, text);

// ---- 登入的人和常用清單 ----

/** user、kinds、ai、cameras、sites；開頁時載入，改了設定就 reload。 */
export const hub = { cameras: [], sites: [] };
const ROLES = ["viewer", "operator", "manager", "admin"];
export const can = (role) => ROLES.indexOf(hub.user.role) >= ROLES.indexOf(role);

export async function reload() {
  const [me, cameras, sites] = await Promise.all([api("/api/me"), api("/api/docs/cameras"), api("/api/docs/sites")]);
  Object.assign(hub, me, { cameras, sites });
}

export const camera = (id) => hub.cameras.find((c) => c.id === id);
export const cameraName = (id) => camera(id)?.body.name ?? "已刪除的攝影機";
export const siteName = (id) => hub.sites.find((s) => s.id === id)?.body.name ?? "沒有地點";

export const save = (kind, doc, body) =>
  doc ? api(`/api/docs/${kind}/${doc.id}`, { version: doc.version, body }, "PUT") : api(`/api/docs/${kind}`, body);
export const remove = (kind, id) => api(`/api/docs/${kind}/${id}`, undefined, "DELETE");

// ---- 時間；一律用平台設定的時區 ----

const clock = (options) => new Intl.DateTimeFormat("zh-TW", { hourCycle: "h23", timeZone: hub.zone, ...options });
const HM = { hour: "2-digit", minute: "2-digit" };

export const when = (seconds, withYear = false) =>
  clock({ ...(withYear && { year: "numeric" }), month: "2-digit", day: "2-digit", ...HM, second: "2-digit" }).format(seconds * 1000);
export const hm = (seconds, withSeconds = false) => clock(withSeconds ? { ...HM, second: "2-digit" } : HM).format(seconds * 1000);
export const day = (seconds) => new Intl.DateTimeFormat("sv-SE", { timeZone: hub.zone }).format(seconds * 1000);

/** 「2026-12-25」或「2026-12-25T08:00」在平台時區是第幾秒。 */
export function epoch(text) {
  const target = Date.parse(`${text.length === 10 ? `${text}T00:00` : text}Z`) / 1000;
  const shown = (at) =>
    Date.parse(
      `${new Intl.DateTimeFormat("sv-SE", { dateStyle: "short", timeStyle: "medium", timeZone: hub.zone }).format(at * 1000).replace(" ", "T")}Z`,
    ) / 1000;
  const first = target - (shown(target) - target);
  return first - (shown(first) - target);
}

export function shift(date, days) {
  const at = new Date(`${date}T00:00:00Z`);
  at.setUTCDate(at.getUTCDate() + days);
  return at.toISOString().slice(0, 10);
}

export function ago(seconds) {
  if (seconds == null) return "還沒有";
  const minutes = Math.floor((Date.now() / 1000 - seconds) / 60);
  if (minutes < 1) return "剛剛";
  if (minutes < 60) return `${minutes} 分鐘前`;
  return minutes < 2880 ? `${Math.floor(minutes / 60)} 小時前` : `${Math.floor(minutes / 1440)} 天前`;
}

export function size(bytes) {
  const units = ["B", "KB", "MB", "GB", "TB"];
  const at = bytes > 0 ? Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), 4) : 0;
  return `${(bytes / 1024 ** at).toFixed(at > 2 ? 1 : 0)} ${units[at]}`;
}

// ---- 提示與對話框 ----

const tip = document.getElementById("tip");
let tipTimer;
export function say(text) {
  tip.textContent = text;
  tip.hidden = false;
  clearTimeout(tipTimer);
  tipTimer = setTimeout(() => (tip.hidden = true), 4500);
}

/** 做一件事，失敗就說原因；做的時候按鈕不能再按。回傳有沒有成功。 */
export async function attempt(work, done, trigger) {
  if (trigger) trigger.disabled = true;
  try {
    await work();
    if (done) say(done);
    return true;
  } catch (error) {
    say(error.message);
    return false;
  } finally {
    if (trigger) trigger.disabled = false;
  }
}

/** 開對話框；content 是節點。按 Esc 或「關閉」就收起來。回傳收起來的函式。 */
export function dialog(title, content, { actions = [], wide = false, onclose } = {}) {
  const close = () => box.close();
  const box = el(
    "dialog",
    { class: wide ? "wide" : "", "aria-label": title },
    el("header", {}, el("h2", {}, title), button("關閉", close, { class: "quiet" })),
    el("div", { class: "dialog-body" }, content),
    actions.length > 0 && el("footer", {}, actions),
  );
  box.addEventListener("close", () => {
    box.remove();
    onclose?.();
  });
  document.body.append(box);
  box.showModal();
  return close;
}

/** 刪除之類不能復原的事，先問一次。 */
export function sure(question, yes, work) {
  const go = button(yes, async () => (await attempt(work, null, go)) && close(), { class: "danger" });
  const close = dialog("請確認", el("p", {}, question), { actions: [go] });
}

/** 一頁最上面：標題、說明、右邊的按鈕。 */
export const heading = (title, note, ...actions) =>
  el("header", { class: "page-head" }, el("div", {}, el("h2", {}, title), note && el("p", {}, note)), el("div", { class: "tools" }, actions));

export const nothing = (text, ...more) => el("div", { class: "nothing" }, el("p", {}, text), more);

/** 每隔一段時間做一次；分頁沒在看就停。回傳停下來的函式。 */
export function every(ms, work) {
  const timer = setInterval(() => document.hidden || work(), ms);
  return () => clearInterval(timer);
}

export const go = (page, params = {}) => (location.hash = `#${page}?${new URLSearchParams(params)}`);
export const link = (page, params, ...text) => el("a", { href: `#${page}?${new URLSearchParams(params)}` }, text);

export function download(blob, name) {
  const url = URL.createObjectURL(blob);
  el("a", { href: url, download: name }).click();
  setTimeout(() => URL.revokeObjectURL(url), 10_000);
}
