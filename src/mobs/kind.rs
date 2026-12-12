//! 怪物的种类和每种的数值（spec 第 6 节的表）。加一种新怪物，先在这里加种类和数值，
//! 再到 mob.rs 写它怎么走、怎么打，到 model/ 写它的样子。

use serde::{Deserialize, Serialize};

/// 怪物的种类。联机时原样发给别人（变体的顺序不能改，只能往后加）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MobKind {
    /// 泥巴人：近战，贴身打人。
    Mudling,
    /// 火药桶：走到身边点燃引信，1.5 秒后爆炸。
    Keg,
    /// 紫蘑菇（M9h）：远程，离玩家 8–14 格，每 3 秒吐一个孢子球（M9i 以前是 2 秒）。
    Mushroom,
}

/// 一种怪物的数值：碰撞盒的宽和高、生命值、追击速度（格/秒）。
pub(super) struct Stats {
    pub(super) width: f32,
    pub(super) height: f32,
    pub(super) health: u32,
    pub(super) chase_speed: f32,
}

/// 泥巴人：0.7 × 1.6 的碰撞盒，20 点血（4 剑），追击 3 格/秒（比玩家走路的 4.3 慢，跑得掉）。
const MUDLING: Stats = Stats {
    width: 0.7,
    height: 1.6,
    health: 20,
    chase_speed: 3.0,
};
/// 火药桶：0.8 × 1.2 的碰撞盒，10 点血（2 剑），追击 2.5 格/秒。
const KEG: Stats = Stats {
    width: 0.8,
    height: 1.2,
    health: 10,
    chase_speed: 2.5,
};
/// 紫蘑菇：0.8 × 1.4 的碰撞盒，12 点血（3 剑，或者 2 支拉满的箭），走近和后退都是 2 格/秒。
const MUSHROOM: Stats = Stats {
    width: 0.8,
    height: 1.4,
    health: 12,
    chase_speed: 2.0,
};

/// 每种怪物的数值（spec 第 6 节的表）。
pub(super) fn stats(kind: MobKind) -> &'static Stats {
    match kind {
        MobKind::Mudling => &MUDLING,
        MobKind::Keg => &KEG,
        MobKind::Mushroom => &MUSHROOM,
    }
}
