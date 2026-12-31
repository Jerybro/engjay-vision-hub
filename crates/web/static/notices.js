import { api, attempt, button, el, every, fill, heading, hub, nothing, say, when } from "./base.js";
import * as forms from "./forms.js";

const NETS = [
  ["chat", "Teams、Slack、Google Chat"],
  ["line", "LINE 官方帳號"],
  ["email", "電子郵件"],
  ["webhook", "自己的系統（Webhook）"],
];
const SEVERITY = [
  ["low", "全部"],
  ["medium", "注意以上"],
  ["high", "只有緊急"],
];
const STATE = { waiting: "等待送出", sent: "已送出", skipped: "略過", failed: "失敗" };

function net(value = {}) {
  const url = () => ({ url: forms.text("網址", value.url, { placeholder: "https://", maxlength: 500 }) });
  const forType = {
    chat: url,
    webhook: url,
    line: () => ({
      token: forms.text("頻道存取權杖", value.token, { autocomplete: "off", hint: "LINE Developers 的 Messaging API 權杖" }),
      to: forms.text("傳給誰", value.to, { hint: "使用者或群組的 ID" }),
    }),
    email: () => ({
      host: forms.text("郵件主機", value.host, { placeholder: "smtp.example.com" }),
      port: forms.number("連接埠", value.port ?? 587, { min: 1, max: 65_535 }),
      user: forms.text("帳號", value.user, { autocomplete: "off" }),
      password: forms.text("密碼", value.password, { type: "password", autocomplete: "new-password" }),
      from: forms.text("寄件人", value.from),
      to: forms.text("收件人", (value.to ?? []).join(", "), { hint: "多個用逗號分開" }),
    }),
  };
  const box = el("div", {});
  let form;
  const type = forms.choose("送到哪裡", NETS, value.type ?? "chat", { onchange: draw });
  function draw() {
    form = forms.group(forType[type.read()]());
    fill(box, form.node);
  }
  draw();
  const read = () => {
    const got = { type: type.read(), ...form.read() };
    if (got.type === "email") got.to = got.to.split(/[,，;\s]+/).filter(Boolean);
    return got;
  };
  return { node: el("div", {}, type.node, box), read };
}

const channelForm = (doc, done) =>
  forms.editor({
    title: doc ? "修改通知" : "新增通知",
    kind: "channels",
    doc,
    done,
    wide: true,
    question: "刪除這個通知？",
    build: (b = { route: {} }) => {
      const name = forms.text("名稱", b.name, { maxlength: 40, placeholder: "例如：值班群組" });
      const to = net(b.net);
      const severity = forms.choose("程度", SEVERITY, b.route.severity ?? "medium");
      const sites = forms.many(
        "哪些地點",
        hub.sites.map((s) => [s.id, s.body.name]),
        b.route.sites,
        { hint: "都沒選就是全部" },
      );
      const kinds = forms.many(
        "哪些類型",
        hub.kinds.slice(0, 40).map((k) => [k, k]),
        b.route.kinds,
        { hint: "都沒選就是全部", allowNew: "自己取名的類型，按 Enter 加入" },
      );
      const schedule = forms.schedule(b.route.schedule);
      const after = forms.toggle("等 AI 複核完再送", b.route.after_ai, { hint: "AI 不同意的就不送；最多等 2 分鐘，等不到照送" });
      const quiet = forms.number("同一台、同一種警報多久內只送一次", b.quiet ?? 300, { max: 86_400, unit: "秒" });
      const active = forms.toggle("啟用", b.active ?? true);
      return {
        node: el(
          "div",
          {},
          name.node,
          to.node,
          el("div", { class: "fields" }, severity.node, quiet.node),
          sites.node,
          kinds.node,
          schedule.node,
          after.node,
          active.node,
        ),
        read: () => ({
          name: name.read(),
          active: active.read(),
          net: to.read(),
          quiet: quiet.read(),
          route: { severity: severity.read(), sites: sites.read(), kinds: kinds.read(), schedule: schedule.read(), after_ai: after.read() },
        }),
      };
    },
  });

export function open(main) {
  let gone = false;
  const list = el("div", {}),
    log = el("section", { class: "panel" });
  main.append(
    heading(
      "通知",
      "哪些警報要通知誰。",
      button("新增通知", () => channelForm(null, load), { class: "main" }),
    ),
    list,
    log,
  );

  async function load() {
    try {
      const [channels, notices] = await Promise.all([api("/api/docs/channels"), api("/api/notices")]);
      if (gone) return;
      const nameOf = (id) => channels.find((c) => c.id === id)?.body.name ?? "已刪除";
      fill(
        list,
        channels.map((c) => {
          const b = c.body,
            r = b.route;
          const test = button("送測試", () => attempt(() => api(`/api/channels/${c.id}/test`, {}), "已送出，請到對方那邊確認有收到", test));
          const rules = [
            SEVERITY.find(([v]) => v === r.severity)[1],
            r.sites.length ? `${r.sites.length} 個地點` : "全部地點",
            r.kinds.length ? r.kinds.join("、") : "全部類型",
            r.schedule.length ? "依時段" : "全天",
            r.after_ai && "等 AI 複核",
          ];
          return el(
            "article",
            { class: `task${b.active ? "" : " idle"}` },
            el("i", { class: `dot ${b.active ? "good" : "idle"}` }),
            el(
              "div",
              {},
              el("h3", {}, b.name),
              el("p", {}, NETS.find(([v]) => v === b.net.type)[1]),
              el("small", {}, rules.filter(Boolean).join("　")),
            ),
            el(
              "div",
              { class: "tools" },
              test,
              button("修改", () => channelForm(c, load)),
            ),
          );
        }),
        !channels.length && nothing("還沒有設定通知"),
      );
      fill(
        log,
        el("h3", {}, "最近的通知"),
        notices.length
          ? el(
              "table",
              {},
              el(
                "tbody",
                {},
                notices.map((n) =>
                  el(
                    "tr",
                    {},
                    el("td", {}, when(n.at)),
                    el("td", {}, nameOf(n.channel)),
                    el("td", {}, el("a", { href: `#events?id=${n.event}` }, `警報 ${n.event}`)),
                    el("td", {}, el("i", { class: `dot ${{ sent: "good", failed: "bad" }[n.state] ?? "idle"}` }), STATE[n.state] ?? n.state),
                    el("td", { class: "muted" }, n.note),
                  ),
                ),
              ),
            )
          : nothing("還沒有送過"),
      );
    } catch (error) {
      say(error.message);
    }
  }
  load();
  const stop = every(5000, load);
  return () => {
    gone = true;
    stop();
  };
}
