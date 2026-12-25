import { ago, api, attempt, button, can, dialog, el, fill, heading, hub, nothing, reload, say, siteName, size, sure, when } from "./base.js";
import { meter } from "./charts.js";
import * as forms from "./forms.js";

const ROLES = [
  ["viewer", "檢視者"],
  ["operator", "操作員"],
  ["manager", "場區管理者"],
  ["admin", "系統管理者"],
];
const ROLE_NOTE = "檢視者只能看；操作員能處理警報、工單、標註；場區管理者能改攝影機和任務；系統管理者什麼都能改";
const roleName = (code) => ROLES.find(([c]) => c === code)[1];
const table = (heads, rows) =>
  el(
    "div",
    { class: "scroll" },
    el(
      "table",
      { class: "wide-table" },
      el(
        "thead",
        {},
        el(
          "tr",
          {},
          heads.map((h) => el("th", {}, h)),
        ),
      ),
      el("tbody", {}, rows),
    ),
  );

export function open(main, params) {
  let gone = false;
  const tabs = [
    ["system", "系統狀態", system],
    ["devices", "裝置", devices],
  ];
  if (can("admin")) tabs.push(["users", "帳號", users], ["keys", "程式金鑰", keys], ["audit", "操作紀錄", audit]);
  let tab = tabs.some(([c]) => c === params.get("tab")) ? params.get("tab") : "system";
  const bar = el("div", { class: "tabs" }),
    body = el("div", {});
  main.append(heading("系統與帳號"), bar, body);

  function draw() {
    fill(
      bar,
      tabs.map(([code, name]) =>
        button(
          name,
          () => {
            tab = code;
            draw();
          },
          { "aria-pressed": code === tab },
        ),
      ),
    );
    fill(body);
    const mine = tab;
    const show = (...content) => !gone && mine === tab && fill(body, content);
    tabs
      .find(([c]) => c === tab)[2](show)
      .catch((error) => say(error.message));
  }

  async function system(show) {
    const s = await api("/api/system"),
      m = s.machine;
    const eyes = { ready: `正常，用 ${s.eyes.device}`, broken: s.eyes.problem, none: "沒有使用中的模型" }[s.eyes.state];
    const problems = Object.entries(s.problems);
    show(
      el(
        "section",
        { class: "panel" },
        el("h3", {}, "這台電腦"),
        meter("處理器", m.cpu_percent, 100, `${Math.round(m.cpu_percent)}%`),
        meter("記憶體", m.memory_used, m.memory_total, `${size(m.memory_used)}／${size(m.memory_total)}`),
        meter("硬碟", m.disk_total - m.disk_free, m.disk_total, `剩 ${size(m.disk_free)}`),
        el("p", { class: "muted" }, `錄影佔 ${size(m.recording_bytes)}；硬碟快滿時先刪最舊的錄影`),
      ),
      el(
        "section",
        { class: "panel" },
        el("h3", {}, "AI"),
        el(
          "dl",
          { class: "pairs" },
          el("dt", {}, "偵測模型"),
          el("dd", {}, eyes),
          el("dt", {}, "看圖模型"),
          el("dd", {}, s.ai.model ? `${s.ai.model}${s.ai.problem ? `：${s.ai.problem}` : ""}` : "還沒設定"),
          el("dt", {}, "等待複核"),
          el("dd", {}, `${s.ai.waiting} 筆`),
          el("dt", {}, "複核失敗"),
          el(
            "dd",
            {},
            `${s.ai.failed} 筆`,
            s.ai.failed > 0 &&
              can("operator") &&
              button("再試一次", async () => {
                await attempt(() => api("/api/verify/retry", {}), "已重新排隊");
                draw();
              }),
          ),
        ),
      ),
      el(
        "section",
        { class: "panel" },
        el("h3", {}, "目前的問題"),
        problems.length
          ? problems.map(([part, text]) => el("p", { class: "warn" }, el("b", {}, `${part}：`), text))
          : el("p", { class: "good" }, "沒有問題"),
      ),
    );
  }

  async function devices(show) {
    const s = await api("/api/system");
    const mine = s.devices.filter((d) => d.name !== "平台 AI");
    show(
      el(
        "section",
        { class: "panel" },
        el("h3", {}, "會主動送警報來的裝置", el("span", { class: "tools" }, can("admin") && button("登記裝置", addDevice, { class: "main" }))),
        mine.length
          ? table(
              ["裝置", "最近收到"],
              mine.map((d) => el("tr", {}, el("td", {}, d.name), el("td", {}, ago(d.last_seen)))),
            )
          : nothing("還沒有登記裝置"),
      ),
      s.pending.length > 0 &&
        el(
          "section",
          { class: "panel" },
          el("h3", {}, "看不懂的內容"),
          el("p", { class: "muted" }, "裝置送來但不符合格式的，原樣留著，不會當成警報。"),
          s.pending.map((p) => el("details", {}, el("summary", {}, `${when(p.received_at)}　${p.reasons.join("、")}`), el("pre", {}, p.raw))),
        ),
    );
  }
  function addDevice() {
    const name = forms.text("裝置名稱", "", { maxlength: 40 });
    const add = button(
      "登記",
      async () => {
        let path;
        if (!(await attempt(async () => ({ path } = await api("/api/devices", { name: name.read() })), null, add))) return;
        close();
        draw();
        once(
          "裝置已登記",
          "在裝置的「上報平台」填這個網址：",
          `${location.protocol}//${location.hostname === "localhost" ? "這台電腦的位址" : location.hostname}:${location.port || 80}${path}`,
        );
      },
      { class: "main" },
    );
    const close = dialog("登記裝置", name.node, { actions: [add] });
  }
  const once = (title, text, value) =>
    dialog(
      title,
      el("div", {}, el("p", {}, text), el("p", {}, el("code", { class: "secret" }, value)), el("p", { class: "warn" }, "只顯示這一次，請先存好。")),
      { actions: [button("複製", () => attempt(() => navigator.clipboard.writeText(value), "已複製"), { class: "main" })] },
    );

  async function users(show) {
    const all = await api("/api/users");
    show(
      el(
        "section",
        { class: "panel" },
        el(
          "h3",
          {},
          "帳號",
          el(
            "span",
            { class: "tools" },
            button("新增帳號", () => userForm(null), { class: "main" }),
          ),
        ),
        all.length
          ? table(
              ["帳號", "身分", "看得到的地點", "狀態", "最近使用", ""],
              all.map((u) =>
                el(
                  "tr",
                  {},
                  el("td", {}, el("b", {}, u.name)),
                  el("td", {}, roleName(u.role)),
                  el("td", {}, u.sites.length ? u.sites.map(siteName).join("、") : "全部"),
                  el("td", {}, u.active ? "啟用" : "停用"),
                  el("td", {}, ago(u.last_seen)),
                  el(
                    "td",
                    {},
                    button("修改", () => userForm(u)),
                  ),
                ),
              ),
            )
          : nothing("還沒有帳號，所以現在只有這台電腦能用。新增第一個系統管理者後，就要登入才能用。"),
      ),
    );
  }
  function userForm(u) {
    const name = forms.text("帳號", u?.name, { maxlength: 40, autocomplete: "off" });
    const password = forms.text(u ? "新密碼" : "密碼", "", {
      type: "password",
      autocomplete: "new-password",
      hint: u ? "空白就是不改" : "至少 8 個字",
    });
    const role = forms.choose("身分", ROLES, u?.role ?? (hub.user.id === 0 ? "admin" : "operator"), {
      hint: ROLE_NOTE,
      onchange: (r) => (sites.node.hidden = r === "admin"),
    });
    const sites = forms.many(
      "看得到的地點",
      hub.sites.map((s) => [s.id, s.body.name]),
      u?.sites,
      { hint: "都沒選就是全部" },
    );
    const active = forms.toggle("啟用", u?.active ?? true);
    sites.node.hidden = role.read() === "admin";
    const submit = button(
      "儲存",
      async () => {
        const body = { role: role.read(), sites: role.read() === "admin" ? [] : sites.read(), password: password.read() };
        const ok = await attempt(
          () => (u ? api(`/api/users/${u.id}`, { ...body, active: active.read() }, "PUT") : api("/api/users", { ...body, name: name.read() })),
          "已儲存",
          submit,
        );
        if (!ok) return;
        close();
        if (hub.user.id === 0) location.href = "/login";
        else draw();
      },
      { class: "main" },
    );
    const close = dialog(
      u ? `修改「${u.name}」` : "新增帳號",
      el("div", {}, !u && name.node, password.node, role.node, sites.node, u && active.node),
      { actions: [submit] },
    );
  }

  async function keys(show) {
    const all = await api("/api/keys");
    show(
      el(
        "section",
        { class: "panel" },
        el("h3", {}, "給其他程式用的金鑰", el("span", { class: "tools" }, button("新增金鑰", addKey, { class: "main" }))),
        el("p", { class: "muted" }, "其他程式在請求加上 Authorization: Bearer 金鑰，就能用同樣的 API。"),
        all.length
          ? table(
              ["名稱", "身分", "建立時間", "最近使用", ""],
              all.map((k) =>
                el(
                  "tr",
                  {},
                  el("td", {}, k.name),
                  el("td", {}, roleName(k.role)),
                  el("td", {}, when(k.created_at, true)),
                  el("td", {}, ago(k.last_used)),
                  el(
                    "td",
                    {},
                    button(
                      "刪除",
                      () =>
                        sure(`刪除「${k.name}」？用它的程式會馬上連不進來。`, "刪除", async () => {
                          await api(`/api/keys/${k.id}`, undefined, "DELETE");
                          draw();
                        }),
                      { class: "quiet" },
                    ),
                  ),
                ),
              ),
            )
          : nothing("還沒有金鑰"),
      ),
    );
  }
  function addKey() {
    const form = forms.group({ name: forms.text("給誰用", "", { maxlength: 40 }), role: forms.choose("身分", ROLES.slice(0, 3), "viewer") });
    const add = button(
      "建立",
      async () => {
        let key;
        if (!(await attempt(async () => ({ key } = await api("/api/keys", form.read())), null, add))) return;
        close();
        draw();
        once("金鑰已建立", "把它交給要連進來的程式：", key);
      },
      { class: "main" },
    );
    const close = dialog("新增金鑰", form.node, { actions: [add] });
  }

  async function audit(show) {
    let all = [];
    const rows = el("tbody", {});
    const more = button("載入更早的", page, { class: "more" });
    async function page() {
      const got = await api(`/api/audit${all.length ? `?before=${all.at(-1).id}` : ""}`);
      all = all.concat(got);
      fill(
        rows,
        all.map((a) => el("tr", {}, el("td", {}, when(a.at, true)), el("td", {}, a.who), el("td", {}, a.what), el("td", {}, a.target))),
      );
      more.hidden = got.length < 100;
    }
    await page();
    show(
      el(
        "section",
        { class: "panel" },
        el("h3", {}, "誰做了什麼"),
        all.length
          ? el(
              "table",
              { class: "wide-table" },
              el(
                "thead",
                {},
                el(
                  "tr",
                  {},
                  ["時間", "誰", "做了什麼", "對象"].map((t) => el("th", {}, t)),
                ),
              ),
              rows,
            )
          : nothing("還沒有紀錄"),
        more,
      ),
    );
  }

  reload().then(draw, (error) => say(error.message));
  return () => (gone = true);
}
