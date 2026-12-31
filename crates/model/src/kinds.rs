//! 警報類型的中文名與常見說法。加新類型只要在 KINDS 加一筆。
//!
//! 代碼是裝置送來的演算法代碼；沒登記的代碼照原樣顯示，不會擋掉。

use crate::Severity;

pub struct Kind {
    pub code: &'static str,
    pub name: &'static str,
    /// 搜尋時的其他說法
    pub words: &'static [&'static str],
    /// AI 複核時要確認的事
    pub question: &'static str,
}

const fn kind(code: &'static str, name: &'static str, words: &'static [&'static str], question: &'static str) -> Kind {
    Kind {
        code,
        name,
        words,
        question,
    }
}

/// 系統自己發的：攝影機沒有畫面
pub const CAMERA_OFFLINE: &str = "CameraOffline";

/// 系統自己發的：攝影機畫面看不清楚
pub const CAMERA_UNCLEAR: &str = "CameraUnclear";

/// 一收到就當緊急的類型
const URGENT: [&str; 7] = [
    "FireDetection",
    "FumesAlarmBegin",
    "FallOverAlarm",
    "FallDetectionAlarm",
    "FightDetectionAlarm",
    "GasLeakDetection",
    CAMERA_OFFLINE,
];

#[rustfmt::skip]
pub const KINDS: &[Kind] = &[
    kind("SafetyHelmetAlarm", "未戴安全帽", &["沒戴安全帽", "安全帽", "工地帽"], "畫面中是否有人沒有戴安全帽"),
    kind("SafetyHelmetDetectionAlarm", "未戴安全帽", &["沒戴安全帽", "安全帽", "工地帽"], "畫面中是否有人沒有戴安全帽"),
    kind("ReflectiveClothesDetectionAlarm", "未穿反光衣", &["沒穿反光衣", "反光衣", "反光背心"], "畫面中是否有人沒有穿反光衣"),
    kind("WorkClothesAlarm", "未穿工作服", &["沒穿工作服", "工作服", "制服"], "畫面中是否有人沒有穿工作服"),
    kind("NoMaskAlarm", "未戴口罩", &["沒戴口罩", "口罩"], "畫面中是否有人沒有戴口罩"),
    kind("MaskDetectionAlarm", "未戴口罩", &["沒戴口罩", "口罩"], "畫面中是否有人沒有戴口罩"),
    kind("NoSafetyBeltDetection", "未繫安全帶", &["沒繫安全帶", "安全帶"], "畫面中是否有人在高處卻沒有繫安全帶"),
    kind("FireDetection", "明火", &["失火", "火災", "起火", "著火", "火焰", "煙火"], "畫面中是否有明火"),
    kind("FumesAlarmBegin", "煙霧", &["冒煙", "煙火"], "畫面中是否有不正常的煙霧"),
    kind("SmokingAlarm", "抽菸", &["吸菸", "吸煙", "抽煙"], "畫面中是否有人在抽菸"),
    kind("SmokeDetectionAlarm", "抽菸", &["吸菸", "吸煙", "抽煙"], "畫面中是否有人在抽菸"),
    kind("TelephoningAlarm", "打電話", &["講電話", "通話"], "畫面中是否有人在打電話"),
    kind("PlayMobilePhoneDetection", "玩手機", &["滑手機", "看手機", "手機"], "畫面中是否有人在看手機"),
    kind("FallOverAlarm", "跌倒", &["倒地", "摔倒"], "畫面中是否有人跌倒或倒在地上"),
    kind("FallDetectionAlarm", "跌倒", &["倒地", "摔倒"], "畫面中是否有人跌倒或倒在地上"),
    kind("FightDetectionAlarm", "打架", &["鬥毆", "衝突"], "畫面中是否有人打架"),
    kind("EnterArea", "進入區域", &["闖入", "入侵"], "框起來的地方是否有人或車進入"),
    kind("LeaveArea", "離開區域", &[], "畫面中是否有人或車正在離開區域"),
    kind("FieldDetectorObjectsInside", "區域入侵", &["闖入", "入侵"], "框起來的地方是否有人或車"),
    kind("LineDetectorCrossed", "越線", &["越界", "跨線"], "畫面中是否有人或車越過警戒線"),
    kind("ClimbingDetectionAlarm", "攀高", &["攀爬", "爬高"], "畫面中是否有人在攀爬"),
    kind("OffDutyDetectionAlarm", "離崗", &["不在崗位", "沒人值班"], "崗位上是否沒有人"),
    kind("SleepingDetectionAlarm", "睡崗", &["睡覺", "打瞌睡"], "畫面中是否有人在睡覺"),
    kind("LongStayDetection", "逗留", &["徘徊", "停留太久"], "畫面中是否有人逗留"),
    kind("CrowdDensityCriticalAlarm", "人數超限", &["人太多", "擁擠"], "畫面中的人是否明顯過多"),
    kind("ObjectIsRecognized", "人臉", &[], "畫面中是否有清楚的人臉"),
    kind("LiquidLeakDetection", "漏水", &["積水", "滲水"], "畫面中是否有漏水或積水"),
    kind("OilLeakDetection", "漏油", &["油漬", "洩漏"], "畫面中是否有漏油"),
    kind("GasLeakDetection", "漏氣", &["氣體外洩", "洩漏"], "畫面中是否有氣體外洩的跡象"),
    kind("ChannelBlockageDetection", "逃生通道堵塞", &["通道堵塞", "通道被擋", "堵塞"], "逃生通道是否被東西擋住"),
    kind("DisorderStackingDetection", "物料亂堆", &["亂堆", "堆放"], "畫面中的物料是否亂堆"),
    kind("ForkliftDetection", "堆高機", &["叉車"], "畫面中是否有堆高機"),
    kind("ForkliftOverspeedDetection", "堆高機超速", &["叉車超速"], "畫面中是否有堆高機在行駛"),
    kind("MovementDetection", "老鼠", &["鼠患"], "畫面中是否有老鼠"),
    kind(CAMERA_OFFLINE, "攝影機斷線", &["斷線", "離線", "沒畫面"], "畫面是否中斷"),
    kind(CAMERA_UNCLEAR, "攝影機畫面不清楚", &["模糊", "太暗", "鏡頭髒", "被擋住"], "畫面是否太暗、模糊或被擋住"),
    kind("DogDetection", "犬隻", &["狗"], "畫面中是否有狗"),
];

pub fn find(code: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|k| k.code == code)
}

pub fn name(code: &str) -> &str {
    find(code).map_or(code, |k| k.name)
}

pub fn severity(code: &str) -> Severity {
    if URGENT.contains(&code) {
        Severity::High
    } else {
        Severity::Medium
    }
}

pub fn question(code: &str) -> String {
    find(code).map_or_else(|| format!("畫面是否符合「{code}」這個警報"), |k| k.question.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_is_registered_once_and_complete() {
        for k in KINDS {
            assert_eq!(
                KINDS.iter().filter(|x| x.code == k.code).count(),
                1,
                "{} 登記了兩次",
                k.code
            );
            assert!(!k.name.is_empty() && !k.question.is_empty(), "{} 沒填完", k.code);
        }
        assert_eq!(name("SomethingNew"), "SomethingNew");
    }
}
