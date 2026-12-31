#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "測試裡出錯就該停")]

mod common;

use axum::body::Body;
use axum::http::StatusCode;
use common::{As, Hub, camera, hub, task};
use serde_json::{Value, json};

const NO: StatusCode = StatusCode::FORBIDDEN;
const GONE: StatusCode = StatusCode::NOT_FOUND;
const OK: StatusCode = StatusCode::OK;
const BAD: StatusCode = StatusCode::BAD_REQUEST;

async fn member<'a>(hub: &'a Hub, admin: &As<'_>, role: &str, sites: Value) -> As<'a> {
    let name = format!("{role}{sites}");
    let new = json!({"name": name, "password": "password2", "role": role, "sites": sites});
    assert_eq!(admin.post("/api/users", new).await.0, OK);
    hub.login(&name, "password2").await
}

#[tokio::test]
async fn each_role_can_do_only_its_part() {
    let hub = hub("password1");
    let admin = hub.login("admin", "password1").await;
    let site = admin.add("sites", json!({"name": "一廠"})).await;
    let one = admin.add("cameras", camera("大門", site)).await;
    hub.alarm(1).await;
    let viewer = member(&hub, &admin, "viewer", json!([])).await;
    let operator = member(&hub, &admin, "operator", json!([])).await;
    let manager = member(&hub, &admin, "manager", json!([])).await;
    let judge = json!({"expected": "open", "status": "confirmed"});
    let order = json!({"title": "補標示", "owner": "甲", "state": "todo"});
    // 每一列：動作、內容、最低身分
    let table = [
        ("/api/events/1/handle", judge, 1),
        ("/api/docs/orders", order, 1),
        ("/api/docs/tasks", task(one), 2),
        ("/api/docs/cameras", camera("後門", site), 2),
        ("/api/docs/sites", json!({"name": "二廠"}), 3),
        ("/api/docs/channels", json!({}), 3),
        ("/api/users", json!({}), 3),
        ("/api/keys", json!({}), 3),
        ("/api/devices", json!({"name": "二號機"}), 3),
    ];
    for (path, body, least) in &table {
        for (rank, who) in [&viewer, &operator, &manager].iter().enumerate() {
            if rank < *least {
                assert_eq!(who.post(path, body.clone()).await.0, NO, "第 {rank} 級 {path}");
            }
        }
        let first = [&viewer, &operator, &manager, &admin][*least];
        assert_ne!(first.post(path, body.clone()).await.0, NO, "{path}");
    }
    for path in [
        "/api/docs/channels",
        "/api/users",
        "/api/keys",
        "/api/audit",
        "/api/notices",
    ] {
        assert_eq!(manager.get(path).await.0, NO, "{path}");
    }
    let (_, audit) = admin.get("/api/audit").await;
    let whats: Vec<&str> = audit
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["what"].as_str().unwrap())
        .collect();
    assert!(
        whats.contains(&"新增帳號") && whats.contains(&"新增攝影機") && whats.contains(&"登入"),
        "{whats:?}"
    );
    let (_, event) = admin.get("/api/events/1").await;
    assert_eq!(event["actions"][0]["who"], "operator[]", "處理人是登入的人，不能自己填");
}

#[tokio::test]
async fn people_see_only_their_own_sites() {
    let hub = hub("password1");
    let admin = hub.login("admin", "password1").await;
    let device = admin.get("/api/system").await.1["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["name"] == "一號機")
        .unwrap()["id"]
        .clone();
    let (mut sites, mut cameras) = (Vec::new(), Vec::new());
    for n in 1..=2 {
        hub.alarm_at(n, n).await; // 先有警報、後來才登記攝影機，也要歸給它
        let site = admin.add("sites", json!({"name": format!("{n} 廠")})).await;
        let mut body = camera(&format!("鍋爐區{n}"), site);
        body["device"] = device.clone();
        body["channel"] = json!(n.to_string());
        cameras.push(admin.add("cameras", body).await);
        admin.add("tasks", task(cameras[n - 1])).await;
        admin
            .add(
                "orders",
                json!({"title": format!("工單{n}"), "owner": "甲", "state": "todo", "event": n}),
            )
            .await;
        sites.push(site);
    }
    hub.alarm_at(3, 9).await; // 沒對應到任何攝影機
    let one = member(&hub, &admin, "manager", json!([sites[0]])).await;

    assert_eq!(admin.get("/api/events").await.1["total"], 3);
    let (_, mine) = one.get("/api/events").await;
    assert_eq!((&mine["total"], &mine["items"][0]["id"]), (&json!(1), &json!(1)));
    assert_eq!(
        one.get(&format!("/api/events?camera={}", cameras[1])).await.1["total"],
        0
    );
    assert_eq!(one.get("/api/pulse").await.1["open"], 1);
    for path in [
        "/api/events/2",
        "/api/events/2/image",
        "/api/events/3",
        "/api/events/pack.zip?ids=1,2",
    ] {
        assert_eq!(one.get(path).await.0, GONE, "{path}");
    }
    let judge = json!({"expected": "open", "status": "confirmed"});
    assert_eq!(one.post("/api/events/2/handle", judge).await.0, GONE);
    assert_eq!(
        one.post("/api/events/handle", json!({"ids": [2], "status": "confirmed"}))
            .await
            .0,
        GONE
    );
    let today = one.get("/api/me").await.1["today"].as_str().unwrap().to_owned();
    assert_eq!(
        one.get(&format!("/api/report?first={today}&last={today}")).await.1["total"],
        1
    );
    assert_eq!(
        one.get(&format!("/api/report?first={today}&last={today}&site={}", sites[1]))
            .await
            .1["total"],
        0
    );
    for kind in ["sites", "cameras", "tasks", "orders"] {
        assert_eq!(
            one.get(&format!("/api/docs/{kind}")).await.1.as_array().unwrap().len(),
            1,
            "{kind}"
        );
    }
    let other = cameras[1];
    for path in [
        format!("/api/cameras/{other}/frame"),
        format!("/api/recordings?camera={other}&from=0&to=10"),
        format!("/api/sites/{}/plan", sites[1]),
    ] {
        assert_eq!(one.get(&path).await.0, GONE, "{path}");
    }
    assert!(one.get("/api/cameras/health").await.1.as_object().unwrap().is_empty());
    let save = |body: Value| json!({"version": 1, "body": body});
    assert_eq!(
        one.put(&format!("/api/docs/cameras/{other}"), save(camera("搶走", sites[0])))
            .await
            .0,
        GONE
    );
    assert_eq!(
        one.put(
            &format!("/api/docs/cameras/{}", cameras[0]),
            save(camera("搬走", sites[1]))
        )
        .await
        .0,
        NO
    );
    assert_eq!(
        one.post("/api/docs/cameras", camera("塞進別人那裡", sites[1])).await.0,
        NO
    );
    assert_eq!(one.post("/api/docs/tasks", task(other)).await.0, NO);
    assert_eq!(one.delete(&format!("/api/docs/cameras/{other}")).await.0, GONE);
    let steal = json!({"title": "偷看", "owner": "甲", "state": "todo", "event": 2});
    assert_eq!(one.post("/api/docs/orders", steal).await.0, GONE);
    // 地點還有人綁著就不能刪，不然那個人會變成看得到全部
    admin
        .delete(&format!(
            "/api/docs/tasks/{}",
            admin.get("/api/docs/tasks").await.1[0]["id"]
        ))
        .await;
    admin.delete(&format!("/api/docs/cameras/{}", cameras[0])).await;
    assert_eq!(admin.delete(&format!("/api/docs/sites/{}", sites[0])).await.0, BAD);
}

#[tokio::test]
async fn accounts_and_keys_stop_working_at_once() {
    let hub = hub("password1");
    let admin = hub.login("admin", "password1").await;
    let viewer = member(&hub, &admin, "viewer", json!([])).await;
    let id = admin
        .get("/api/users")
        .await
        .1
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["role"] == "viewer")
        .unwrap()["id"]
        .clone();
    let change = |active: bool| json!({"role": "viewer", "sites": [], "active": active});
    assert_eq!(admin.put(&format!("/api/users/{id}"), change(false)).await.0, OK);
    assert_eq!(viewer.get("/api/events").await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(
        hub.post("/login", json!({"name": "viewer[]", "password": "password2"}))
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    // 最後一個系統管理者不能把自己降級
    let me = admin.get("/api/me").await.1["user"]["id"].clone();
    assert_eq!(admin.put(&format!("/api/users/{me}"), change(true)).await.0, BAD);
    assert_eq!(
        admin
            .post("/api/me/password", json!({"old": "wrong", "new": "password3"}))
            .await
            .0,
        BAD
    );

    assert_eq!(
        admin
            .post("/api/keys", json!({"name": "外部", "role": "admin"}))
            .await
            .0,
        BAD
    );
    let key = admin
        .post("/api/keys", json!({"name": "外部", "role": "viewer"}))
        .await
        .1["key"]
        .as_str()
        .unwrap()
        .to_owned();
    let bearer = format!("Bearer {key}");
    let used = [("authorization", bearer.as_str())];
    assert_eq!(hub.call("GET", "/api/events", &used, Body::empty()).await.0, OK);
    assert_eq!(hub.call("GET", "/api/users", &used, Body::empty()).await.0, NO);
    let listed = admin.get("/api/keys").await.1;
    let text = listed.to_string();
    assert!(!text.contains(&key), "金鑰只顯示一次");
    assert_eq!(admin.delete(&format!("/api/keys/{}", listed[0]["id"])).await.0, OK);
    assert_eq!(
        hub.call("GET", "/api/events", &used, Body::empty()).await.0,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn saved_secrets_never_come_back_out() {
    let hub = hub("");
    let me = As(&hub, String::new());
    let site = me.add("sites", json!({"name": "一廠"})).await;
    let mut body = camera("大門", site);
    body["active"] = json!(false);
    body["url"] = json!("rtsp://user:s3cret@10.0.0.9/live");
    let id = me.add("cameras", body).await;
    let read = || async { me.get("/api/docs/cameras").await.1[0].clone() };
    let mut shown = read().await;
    assert_eq!(shown["body"]["url"], "rtsp://***@10.0.0.9/live");
    // 原樣存回去：密碼還在（存放的檔案裡找得到），畫面還是看不到
    shown["body"]["name"] = json!("正門");
    let (status, _) = me
        .put(
            &format!("/api/docs/cameras/{id}"),
            json!({"version": shown["version"], "body": shown["body"]}),
        )
        .await;
    assert_eq!(status, OK);
    assert_eq!(read().await["body"]["name"], "正門");
    let store = store::Store::open(hub.folder.path(), chrono_tz::Asia::Taipei).unwrap();
    assert!(store.doc::<model::Camera>(id).unwrap().body.url.contains("s3cret"));
    // 舊版本存回去要擋
    let stale = json!({"version": shown["version"], "body": shown["body"]});
    assert_eq!(
        me.put(&format!("/api/docs/cameras/{id}"), stale).await.1["code"],
        "changed"
    );

    let mail = |host: &str, password: &str| {
        json!({"name": "信箱", "active": false, "quiet": 0, "route": {"severity": "low"},
        "net": {"type": "email", "host": host, "port": 587, "user": "u", "password": password, "from": "a@x", "to": ["b@x"]}})
    };
    let id = me.add("channels", mail("mail.a", "p4ss")).await;
    let shown = me.get("/api/docs/channels").await.1[0]["body"].clone();
    let text = shown.to_string();
    assert!(!text.contains("p4ss"));
    let dots = shown["net"]["password"].as_str().unwrap().to_owned();
    let path = format!("/api/docs/channels/{id}");
    let moved = json!({"version": 1, "body": mail("mail.evil", &dots)});
    assert_eq!(me.put(&path, moved).await.0, BAD, "換主機要重新輸入密碼");
    assert_eq!(
        me.put(&path, json!({"version": 1, "body": mail("mail.a", &dots)}))
            .await
            .0,
        OK
    );
    let kept = serde_json::to_string(&store.doc::<model::Channel>(id).unwrap().body).unwrap();
    assert!(kept.contains("p4ss"));
}
