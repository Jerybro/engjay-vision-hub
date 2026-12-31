//! 帳號與權限。

use serde::Serialize;

choices! {
    /// 由小到大；排後面的能做前面全部的事。
    Role {
        Viewer = "viewer", "檢視者";
        Operator = "operator", "操作員";
        Manager = "manager", "場區管理者";
        Admin = "admin", "系統管理者";
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct User {
    pub id: i64,
    pub name: String,
    pub role: Role,
    /// 只能看這些地點；空的代表全部
    pub sites: Vec<i64>,
    pub active: bool,
    pub last_seen: Option<i64>,
}

impl User {
    pub fn sees(&self, site: Option<i64>) -> bool {
        self.sites.is_empty() || site.is_some_and(|s| self.sites.contains(&s))
    }

    /// 看得到全部地點。系統管理者一定要是這種，不然會管到自己看不見的東西。
    pub fn everywhere(&self) -> bool {
        self.sites.is_empty()
    }
}

/// 給其他程式用的金鑰；內容只在建立時顯示一次。
#[derive(Clone, Debug, Serialize)]
pub struct Key {
    pub id: i64,
    pub name: String,
    pub role: Role,
    pub created_at: i64,
    pub last_used: Option<i64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Audit {
    pub id: i64,
    pub at: i64,
    pub who: String,
    pub what: String,
    pub target: String,
}
