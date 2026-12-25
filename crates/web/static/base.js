// 共用的小工具。文字一律用 textContent 放進畫面，裝置送來的內容不會變成程式。

export class ApiError extends Error {
  constructor(code, message, options) {
    super(message, options);
    this.code = code;
  }
}

/** 有 body 就是送出，沒有就是查詢。 */
export async function api(path, body) {
  const options = body && { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) };
  let reply;
  try {
    reply = await fetch(path, options);
  } catch (cause) {
    throw new ApiError("offline", "連不上警報中心，請確認服務有在執行", { cause });
  }
  const data = await reply.json().catch(() => ({ code: "bad_reply", message: `伺服器回應異常（${reply.status}）` }));
  if (reply.ok) return data;
  if (data.code === "need_login") location.href = "/login";
  throw new ApiError(data.code, data.message);
}

const real = (children) => children.flat().filter((c) => c != null && typeof c !== "boolean");

/** 換掉整塊內容；null 和 true／false 會略過。畫面一律用這個，不直接呼叫 replaceChildren。 */
export const fill = (node, ...children) => node.replaceChildren(...real(children));

/** el("div", {class: "a", onclick: f}, "文字", 子元素)；null 和 false 會略過。 */
export function el(tag, props = {}, ...children) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(props)) {
    if (key.startsWith("on")) node.addEventListener(key.slice(2), value);
    else if (key === "style") Object.assign(node.style, value);
    else if (value === true) node.setAttribute(key, "");
    else if (value !== false && value != null) node.setAttribute(key, value);
  }
  node.append(...real(children));
  return node;
}

let zone;
export const setZone = (name) => (zone = name);

export function when(seconds, withYear = false) {
  const parts = { month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23", timeZone: zone };
  return new Intl.DateTimeFormat("zh-TW", withYear ? { year: "numeric", ...parts } : parts).format(new Date(seconds * 1000));
}

export function ago(seconds) {
  if (seconds == null) return "還沒收到過";
  const minutes = Math.floor((Date.now() / 1000 - seconds) / 60);
  if (minutes < 1) return "剛剛";
  if (minutes < 60) return `${minutes} 分鐘前`;
  return minutes < 2880 ? `${Math.floor(minutes / 60)} 小時前` : `${Math.floor(minutes / 1440)} 天前`;
}

const tip = document.getElementById("tip");
let tipTimer;
export function say(text) {
  tip.textContent = text;
  tip.hidden = false;
  clearTimeout(tipTimer);
  tipTimer = setTimeout(() => (tip.hidden = true), 4000);
}
