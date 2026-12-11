//! 怪物：泥巴人、火药桶和紫蘑菇怎么动、怎么打人、怎么爆炸、怎么吐孢子球；所有怪物怎么生成、消失。
//!
//! 每个物理步，每个怪物先决定"想往哪走"，再交给和玩家共用的身体（`Body`，见 body.rs）去走：
//! 重力、碰撞、跳跃、击退都和玩家一样。
//!
//! ## 追还是不追：两个距离
//!
//! 玩家活着、在行走、并且在 20 格以内时开始追；追的时候玩家要跑到 28 格以外才算跟丢。
//! （刷怪点出的怪从刷怪点的 `wake` 格开始追，`wake` + 8 格跟丢，见下面"刷怪点"。）
//! 如果开始和放弃用同一个距离（比如都是 20），玩家正好站在 20 格附近时，
//! 怪物会一步追、一步不追，来回抖。中间留 8 格的"缓冲"，状态就稳定了：
//!
//! ```text
//!  距离   0 ──────────── 20 ─────── 28 ──────→
//!  没在追   开始追      │  继续不追  │ 继续不追
//!  正在追   继续追      │  继续追    │ 跟丢了
//! ```
//!
//! ## 游荡
//!
//! 不追的时候每隔 3–6 秒（随机）做一次决定：一半概率站着不动，一半朝随机方向以 1.2 格/秒走。
//! 随机数来自 `Rng`（见 rng.rs）：怪物只在主线程上一个一个地更新，按顺序取数就行。
//!
//! ## 被挡住就跳
//!
//! 每一步走完，看水平方向有没有被方块挡住；被挡住了，下一步（着地时）就起跳。
//! 一格高的台阶跳得上去（起跳能跳 1.19 格，见 body.rs）；两格高的墙会一直跳，这可以接受。
//!
//! ## 贴身攻击
//!
//! 泥巴人的碰撞盒向四周扩大 0.3 格，和玩家的碰撞盒重叠就算贴身，打一下后冷却 1 秒。
//! 打中以后玩家怎么掉血、被往哪推，由 `Mobs` 交给 `Player::hurt`。
//!
//! ## 生成和消失（`Mobs`）
//!
//! 怎么出怪由地图定（`Monsters`，M12a）：到处乱出（可以没有）、刷怪点（可以有好几个）、复活时清多远。
//! 下面说的 10 个、3 : 1 : 1、16 格是 `hills`（原来的世界）的数。
//!
//! 怪物开着时每 2 秒试一次：不到 10 个，就在玩家周围水平 20–36 格的随机一列找生成点。
//! 那一列要有网格、最高的方块要是天然的地面（草、土、沙子、石头），不然这一次就不生成。
//! 离玩家水平超过 80 格、或者所在的区块卸载了（没有网格）的怪物直接移除。
//!
//! 玩家复活时，移除复活点 16 格以内的怪物，免得一复活就被围住。
//! "复活"是玩家在死亡画面上点击时发生的（`Player::request_respawn`），`Mobs` 不知道，
//! 所以每一步记下玩家是不是死着：上一步还死着、这一步活了，就是刚复活。
//! 这样不管以后复活从哪里触发，这里都不用改。
//!
//! ## 刷怪点（M12a）
//!
//! 地图上固定的一列。有活着的人在它水平 `wake` 格以内时醒着，醒着才计时；睡着了计时清零，
//! 所以醒来以后要再等满 `every` 秒才出第一个。到点了，再看三件事，都满足才出一个：
//! 它出的、还在的怪（`Mob::nest` 是它）不到 `max_alive` 个；那一列有网格；水平 4 格以内没有人。
//! 出在那一列最高的方块上面、这一格的中心（不管是不是天然的地面：刷怪点是地图特意放的）。
//!
//! 它出的怪从 `wake` 格开始追：不然离人 20 格以外的刷怪点出的怪只会在原地乱逛。
//! 别的（打人、被打死、离每个人都超过 80 格就移除）和到处乱出的怪一样。
//!
//! ## 火药桶的引信
//!
//! 火药桶不会贴身打人：它追到玩家身边（两个身体中心相距 3 格以内）就点燃引信、站住不动，
//! 烧 1.5 秒后爆炸（爆炸见 combat.rs）。烧的时候玩家跑到 7 格以外，引信就灭了（计时清零），
//! 接着追。点燃和熄灭用两个不同的距离，道理和追击的 20 / 28 一样：玩家正好站在 3 格附近时，
//! 不会一步点着、一步熄灭。被剑砍中不会熄灭引信；被砍死就进入倒下，倒下的分支不管引信，所以不会爆炸。
//!
//! 已经点着以后看不到玩家了（玩家死了、飞起来了）：照样烧完、爆炸；"跑到 7 格以外"只在看得到玩家时判断。
//!
//! ## 紫蘑菇：保持距离（M9h）
//!
//! 紫蘑菇不贴身打人，而是站在远处吐孢子球（见 spore.rs）。追的时候按和玩家的水平距离分三段：
//!
//! ```text
//!  距离   0 ──────── 8 ──────── 14 ── 16 ──── 20（开始追）
//!         往后退      │  站住不动   │ 走近 │ 走近
//!         └──────────── 16 格以内每 3 秒吐一个孢子球 ───┘
//! ```
//!
//! - 后退时朝着背离玩家的方向走，脸还朝着玩家（追的时候都面朝玩家），像倒着走；
//! - 8 和 14 中间留 6 格站住不动：要是只有一个距离（比如 11），玩家一动它就一步进一步退，来回抖；
//! - 吐的范围（16）比 14 大一点：走近的时候到了 16 格就开始吐，不用等走到 14 格；
//! - 看得见才吐（M10b）：从它两只眼睛中间往玩家身体的中心、往玩家的眼睛各连一条线，两条线都被
//!   实心方块（没加载的区块也算）挡着就不吐，躲到墙后面就安全了。孢子球走弧线，不看的话它会从墙
//!   上面飞过去打中人。眼睛对眼睛那一条线是两边共用的：你看得见它的眼睛，它就看得见你；
//!   只看身体中心的话，隔着一格高的小土坎你整个上半身露在外面它也不吐，像傻了一样。
//!
//! ## 好几个人（M11c）
//!
//! 联机时怪物只在主机上算，主机上有好几个人（`Target`：编号、脚在哪、活着没有、能不能被打）。
//! 上面说的"玩家"都换成"人"：
//!
//! - 每个怪物追离它最近的、能被打的那个人（水平距离），追、点引信、吐孢子球、贴身打都对着他；
//! - 生成：每 2 秒给每个人（按编号）试一次，他周围 80 格以内的怪物不到 10 个才生成；
//!   生成点离别的人也要至少 20 格，不然会生成在另一个人眼前。一个人玩时和以前完全一样
//!   （随机数取的次数、顺序都没变）；
//! - 消失：离每个人都超过 80 格才移除；谁复活了，清掉他复活点 16 格以内的；
//! - 打人不再直接改 `Player`：贴身打、孢子球、爆炸都报一个 `Event::Hurt { id, .. }`，
//!   调用方把打在自己身上的打在自己身上（`apply_hurts`），打别人的以后发给他（M11d）。
//!   同一步里的先后和以前一样，所以一个人玩时结果也一样。
//!
//! ## 按权重随机
//!
//! 生成时泥巴人、火药桶、紫蘑菇的权重由地图定（`Weights`），`hills` 是 3 : 1 : 1。
//! 把 0..1 的随机数按权重切成三段：3 : 1 : 1 时前 3/5 是泥巴人，接着 1/5 是火药桶，最后 1/5 是紫蘑菇。
//! 以后再加怪物，就是把这一段线切成更多段。
//!
//! ## 挨剑（`Mobs::swing`）
//!
//! 从眼睛沿视线射一条射线，和每个没在倒下的怪物的碰撞盒求交（见 combat.rs），
//! 取 `reach` 以内最近的那个：扣 5 点血（跳劈扣 8 点，M14b：往下落的时候挥的剑伤害 1.5 倍）、
//! 变红 0.3 秒、沿视线的水平方向击退。
//! 泥巴人 20 点血，4 下砍死。砍死的那一下算砍的人一个击杀，然后它向自己的左边倒下（0.5 秒转 90°，
//! 一直是红的），倒完就移除。倒下的时候不追、不打、不再受伤，射线也直接穿过它
//! （不挡住后面的活怪物；只对着它时这一下什么也不做，不挖它身后的方块）；
//! 但还受重力，致命一击的击退也照常衰减，所以会被推着倒下。
//!
//! ## 挨箭（`Mobs::arrow_hit`）
//!
//! 箭每个物理步扫过一条线段（见 arrows.rs），找打中了谁和剑一样：射线和每个没在倒下的怪物的
//! 碰撞盒求交，取 `reach` 以内最近的那个（`reach` 是这一步扫到的方块的距离，没碰到方块时是整段的长度，
//! 所以不会隔着方块射中怪物）。伤害和击退按拉弓的程度 d 算（见 combat.rs"拉弓"）：
//! 扣 round(6 × d) 点血、变红 0.3 秒，沿箭飞行方向的水平分量击退 5 × d、往上 3 × d。
//! 泥巴人 4 箭射死，火药桶 2 箭。射死的也算击杀，和剑一样开始倒下，被射死的火药桶也不爆炸。
//!
//! ## 爆炸
//!
//! 火药桶爆炸时，`Mobs::update` 等所有怪物都走完这一步，再按 `combat::blast` 伤害玩家
//! （走 `Player::hurt`，飞着、死了的玩家不受伤）和每个没在倒下、没爆炸的怪物：扣血、变红、被推开，
//! 被炸死的和被砍死的一样开始倒下，`update` 还会报一个 `Event::KilledByBlast`（调用方让它惨叫，M10c）。
//! 倒下的分支不管引信，所以被炸死的火药桶不会接着爆炸：不会连锁。
//! 击杀只算剑砍死的和箭射死的（`Event::Struck` 剩 0 点血，M11d：谁打的报在里面，
//! 击杀数由各自的电脑自己数）。爆炸处的橙黄色立方体也放在 `Mobs` 里，跟着物理步计时，过 0.25 秒消失；
//! 炸方块、屏幕闪白不归这里管，`update` 把爆炸中心交给调用方。
//!
//! ## 孢子球
//!
//! 紫蘑菇吐出的孢子球也放在 `Mobs` 里（怎么瞄、怎么飞见 spore.rs）。`update` 里孢子球先走、怪物后走：
//! 怪物这一步吐出来的孢子球从嘴边出发，下一步才开始飞。打中玩家时扣 3 点血，
//! 沿飞行方向的水平分量推开 4、往上 3（走 `Player::hurt`）；死了、飞着的玩家不是目标，孢子球直接穿过去。
//! 孢子球碰的是 `World::is_solid`，不是怪物走路用的 `is_solid_for_collision`：
//! 没加载的区块当成空气，孢子球飞过去，4 秒后自己消失。
//! 不打怪物；F5 关掉怪物时连孢子球一起清掉；吐它的紫蘑菇死了，已经吐出的接着飞。

pub mod model;
pub mod remote;
mod spore;

use std::f32::consts::TAU;

use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};

use crate::body::{Body, is_solid_for_collision};
use crate::camera::heading;
use crate::collision::Aabb;
use crate::combat::{
    Blast, SWORD_REACH, Sword, arrow_damage, blast, crit_damage, draw_from_net, ray_aabb,
};
use crate::maps::{Monsters, Roaming};
use crate::player::{self, EYE_HEIGHT, Player};
use crate::projectile::sweep;
use crate::rng::Rng;
use crate::world::World;
use crate::world::block::Block;
use model::{BLAST_TIME, EntityVertex, MAX_VERTICES_PER_MOB, Pose};
use spore::{Fate, Spore};

/// 游荡时走路的速度（格/秒）。
const WANDER_SPEED: f32 = 1.2;
/// 玩家在这个水平距离以内时开始追（刷怪点出的怪按刷怪点的 `wake`，见 `Mob::chase`）。
const CHASE_START: f32 = 20.0;
/// 追击中玩家离开"开始追"的距离再远这么多格就跟丢了：20 格开始追，28 格跟丢。
const CHASE_SLACK: f32 = 8.0;
/// 游荡时每次决定管多久（秒）：在这两个数之间随机。
const WANDER_MIN: f32 = 3.0;
const WANDER_MAX: f32 = 6.0;
/// 碰撞盒向四周扩大多少以后碰到玩家，就算贴身。
const REACH_MARGIN: f32 = 0.3;
/// 打一下以后隔多久（秒）才能再打。
const ATTACK_COOLDOWN: f32 = 1.0;
/// 紫蘑菇追的时候：离玩家（水平）不到这么远就后退，超过 `KEEP_FAR` 就走近，中间站住。
const KEEP_NEAR: f32 = 8.0;
const KEEP_FAR: f32 = 14.0;
/// 紫蘑菇离玩家（水平）这么近以内才吐孢子球，每隔 `SPIT_INTERVAL` 秒吐一个。
const SPIT_RANGE: f32 = 16.0;
const SPIT_INTERVAL: f32 = 3.0;
/// 紫蘑菇的嘴在脚底往上多高、往前多远（格）：孢子球从这里吐出去。
const MOUTH_HEIGHT: f32 = 0.55;
const MOUTH_FORWARD: f32 = 0.35;
/// 紫蘑菇两只眼睛中间在脚底往上多高、往前多远（格）：它从这里看玩家。和模型里眼睛的位置一样
/// （model/mod.rs 的 `mushroom`：眼睛在 0.72–0.82 高、菌柄正面再往前 0.01–0.02）。
const EYES_HEIGHT: f32 = 0.77;
const EYES_FORWARD: f32 = 0.31;
/// 孢子球打中玩家：扣 3 点血，沿飞行方向的水平分量推开 4、往上 3。
const SPORE_DAMAGE: u32 = 3;
const SPORE_PUSH: f32 = 4.0;
const SPORE_UP: f32 = 3.0;
/// 两个身体中心相距这么近（格）时点燃引信。
const FUSE_LIGHT: f32 = 3.0;
/// 引信烧着时，玩家跑到这么远（格）以外就熄灭。
const FUSE_OUT: f32 = 7.0;
/// 引信烧多久（秒）爆炸。
const FUSE_TIME: f32 = 1.5;
/// 烧的时候每隔多久（秒）闪一次白：前一半白，后一半不白。
const FLASH_PERIOD: f32 = 0.2;
/// 爆炸前身体变到多大（倍）。
const MAX_SWELL: f32 = 1.2;

/// 每隔多久（秒）试一次生成。
const SPAWN_INTERVAL: f32 = 2.0;
/// 生成点离玩家的水平距离范围（格）：太近会凭空出现在眼前，太远还没走过来就被移除了。
const SPAWN_MIN: f32 = 20.0;
const SPAWN_MAX: f32 = 36.0;
/// 离玩家水平超过这么远（格）就移除。
const DESPAWN_DISTANCE: f32 = 80.0;
/// 刷怪点水平这么多格以内有人时不出怪（不在人脸上冒出来）。
const NEST_CLEAR: f32 = 4.0;
/// 泥巴人打一下：伤害、水平击退速度、向上的速度（格/秒）。
const HIT_DAMAGE: u32 = 2;
const HIT_PUSH: f32 = 6.0;
const HIT_UP: f32 = 5.0;

/// 剑砍一下：伤害、水平击退速度、向上的速度（格/秒）。
const SWORD_DAMAGE: u32 = 5;
const STRIKE_PUSH: f32 = 8.0;
const STRIKE_UP: f32 = 5.0;
/// 拉满的一箭：水平击退速度、向上的速度（格/秒），都按拉弓的程度变小。伤害见 `combat::arrow_damage`。
const ARROW_PUSH: f32 = 5.0;
const ARROW_UP: f32 = 3.0;
/// 被砍中以后身体红多久（秒）。
const RED_TIME: f32 = 0.3;
/// 死了以后倒下要多久（秒），倒完就移除。
const FALL_TIME: f32 = 0.5;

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
struct Stats {
    width: f32,
    height: f32,
    health: u32,
    chase_speed: f32,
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
fn stats(kind: MobKind) -> &'static Stats {
    match kind {
        MobKind::Mudling => &MUDLING,
        MobKind::Keg => &KEG,
        MobKind::Mushroom => &MUSHROOM,
    }
}

/// 一个怪物走一步时做了什么（大多数时候什么也没做，是 `None`）。
#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    /// 泥巴人贴身打了玩家一下。
    Hit,
    /// 火药桶的引信烧完，炸了。
    Explode,
    /// 紫蘑菇吐了一个孢子球：从 `from`（它的嘴）对准 `at`（它看得见的那一点：玩家身体的中心，
    /// 或者玩家的眼睛，见 `Mob::sees`）。瞄的永远是刚看见的那一点。
    Spit { from: Vec3, at: Vec3 },
}

/// 这一步怪物们做了什么、在哪儿（`Mobs::update` 返回）。调用方拿它去炸方块、放声音（M10）。
/// 联机时主机把它们连同"怪物的样子"发给加入的人（M11c；变体的顺序不能改，只能往后加）。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Event {
    /// 一个火药桶的引信点着了，位置是它身体的中心。
    Lit(Vec3),
    /// 一个火药桶炸了，位置是爆炸的中心（它身体的中心）。炸方块由调用方去做。
    Exploded(Vec3),
    /// 一个紫蘑菇吐了一个孢子球，位置是它的嘴。
    Spat(Vec3),
    /// 一个怪物被炸死了，位置是它身体的中心（M10c：调用方让它惨叫）。
    /// 砍死、射死的不在这里，见 `Struck`。
    KilledByBlast(Vec3),
    /// `id` 号挨了打（泥巴人贴身打、孢子球、爆炸，M11c）：掉 `amount` 点血，
    /// 水平击退 `push`（格/秒）、向上 `up`（格/秒）。打在谁身上由调用方去做（`apply_hurts`）。
    ///
    /// `by_player`（M13）：是别人打的（剑、箭）。挨打的那台电脑扣血时最少留 1 点（`Player::hurt_by_player`）。
    Hurt {
        id: u8,
        amount: u32,
        push: Vec3,
        up: f32,
        by_player: bool,
    },
    /// `by` 号用剑砍中、用箭射中了一个怪物（M11d）：`at` 是它挨打时身体的中心，还剩 `health` 点血
    /// （0 就是打死了）。每台电脑都拿它放声音、记日志；`by` 是自己时还算一个击杀。
    Struck { by: u8, at: Vec3, health: u32 },
}

/// 怪物眼里的一个人（M11c：主机上不止一个；见模块注释"好几个人"）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    /// 他的编号（主机 0，加入的人 1–3）：打了谁，`Event::Hurt` 里报这个编号。
    pub id: u8,
    /// 脚底的中心。
    pub feet: Vec3,
    /// 活着。上一步还死着、这一步活了，就是刚复活：清掉他身边的怪物。
    pub alive: bool,
    /// 能被打：活着、在行走（规则只写在 `Player::vulnerable` 一处）。怪物只追、只打能被打的人。
    pub vulnerable: bool,
}

impl Target {
    /// 这台电脑上的玩家（编号 `id`）。
    pub fn of(id: u8, player: &Player) -> Target {
        Target {
            id,
            feet: player.feet(),
            alive: !player.health().is_dead(),
            vulnerable: player.vulnerable(),
        }
    }

    /// 他的身体（碰撞盒）：每个人一样大。
    fn body(&self) -> Aabb {
        player::aabb_at(self.feet)
    }
}

/// 把 `events` 里打在 `id` 号身上的（`Event::Hurt`）打在 `player` 身上（走 `Player::hurt`）。
pub fn apply_hurts(events: &[Event], id: u8, player: &mut Player) {
    for event in events {
        if let Event::Hurt {
            id: who,
            amount,
            push,
            up,
            by_player,
        } = *event
            && who == id
        {
            if by_player {
                player.hurt_by_player(amount, push, up);
            } else {
                player.hurt(amount, push, up);
            }
        }
    }
}

/// 挥一下剑的结果（见 `Mobs::swing`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Swing {
    /// 没对着怪物：调用方照常挖方块。
    Miss,
    /// 对着怪物，但剑还在冷却：只挥剑，不扣血，也不挖它身后的方块。
    Cooldown,
    /// 只对着正在倒下的怪物：它不再受伤，但还在眼前，也不挖它身后的方块。
    Falling,
    /// 砍中了 `id` 号。还剩多少血、砍没砍死，在下一步的 `Event::Struck` 里报（M11d：加入的一方砍的，
    /// 要等主机说）。
    Hit { id: u32 },
    /// 砍中了 `id` 号人（M13，见 `Session::swing`）：不是怪物，调用方只放"啪"，不挖方块。
    HitPlayer { id: u8 },
}

/// 挥剑、箭飞的时候对着什么（见 `aim_at`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aim {
    /// 一个没在倒下的怪物：它的编号。
    Standing(u32),
    /// 只对着正在倒下的怪物：它不再受伤，但还在眼前，不挖它身后的方块。
    Falling,
}

/// 对着 `aim` 挥一下剑（`aim` 见 `aim_at`）：对着没在倒下的怪物、剑冷却好了才砍中，开始冷却
/// （挥空、挖方块都不算）。一个人玩、主机（`Mobs::swing`）和加入的一方（`Session::swing`）都按这一条。
pub fn swing_on(aim: Option<Aim>, sword: &mut Sword) -> Swing {
    match aim {
        None => Swing::Miss,
        Some(Aim::Falling) => Swing::Falling,
        Some(Aim::Standing(_)) if !sword.ready() => Swing::Cooldown,
        Some(Aim::Standing(id)) => {
            sword.struck();
            Swing::Hit { id }
        }
    }
}

/// 从 `origin` 沿 `dir`（单位向量）看，`reach` 以内对着 `mobs`（编号, 碰撞盒, 没在倒下）里的哪个：
/// 最近的没在倒下的那个；倒下的不挡住后面的活怪物（见模块注释"挨剑"）。只对着倒下的是 `Falling`，
/// 什么也没对着是 `None`。自己的怪物（`Mobs::aim`）和加入的一方画着的主机的怪物（`Remote::aim`）
/// 都按这一条找。
fn aim_at(
    mobs: impl Iterator<Item = (u32, Aabb, bool)>,
    origin: Vec3,
    dir: Vec3,
    reach: f32,
) -> Option<Aim> {
    let mut nearest: Option<(u32, f32)> = None;
    let mut on_a_falling_mob = false;
    for (id, body, standing) in mobs {
        let Some(distance) = ray_aabb(origin, dir, &body).filter(|&d| d <= reach) else {
            continue;
        };
        if !standing {
            on_a_falling_mob = true;
        } else if nearest.is_none_or(|(_, near)| distance < near) {
            nearest = Some((id, distance));
        }
    }
    match nearest {
        Some((id, _)) => Some(Aim::Standing(id)),
        None => on_a_falling_mob.then_some(Aim::Falling),
    }
}

/// 用什么打中的（M11d，见 `Strike`、`Mob::struck`）。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Hit {
    /// 剑。`crit`：跳劈（M14b）——跳起来往下落的时候砍中的，伤害 1.5 倍（`combat::crit_damage`）。
    /// 是打的一方自己说的；主机按他最新报来的样子不能挨打（飞着、死了）或者不知道时，当平常的一下算。
    Sword { crit: bool },
    /// 箭：拉弓的程度（0..1）。
    Arrow { draw: f32 },
}

/// 加入的一方说"我打中了 `id` 号"（M11d，`ToHost::Strike`）：用 `hit` 打的，
/// `dir` 是剑的视线方向、箭的飞行方向（击退沿它的水平分量）。主机检查过再算数（`Mobs::struck_by`）。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Strike {
    pub id: u32,
    pub hit: Hit,
    pub dir: Vec3,
}

/// 主机检查别人的剑时，眼睛离怪物碰撞盒最远可以比剑的攻击距离多这么多（格）：
/// 他的位置是最近报来的，最多晚 0.05 秒，再加上怪物在主机上又走了一点。
pub(crate) const STRIKE_SLACK: f32 = 1.5;

/// 怪物现在在干什么。
enum Behavior {
    /// 直线朝玩家走（不寻路）。
    Chase,
    /// 游荡：这次决定还剩 `left` 秒，这段时间按 `velocity` 走（站着时是 0）。
    Wander { left: f32, velocity: Vec3 },
}

impl Behavior {
    /// 游荡、这次决定还剩 0 秒：下一步马上重新做决定。
    const DECIDE_NOW: Behavior = Behavior::Wander {
        left: 0.0,
        velocity: Vec3::ZERO,
    };
}

/// 一个怪物此刻的样子（M11c）：主机画它、发给加入的人画它，都从这里来（见 `pose_of`）。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MobState {
    /// 编号：从 0 起，生成一个加 1，不重复用（见 `Mobs::next_id`）。
    pub id: u32,
    pub kind: MobKind,
    /// 脚底的中心。
    pub feet: Vec3,
    /// 面朝的方向（和相机同一个约定）。
    pub yaw: f32,
    /// 一共走过的水平距离（格）：四肢摆到哪儿（`limb_swing`）。
    pub walked: f32,
    /// 刚挨了打，红着。
    pub red: bool,
    /// 死了以后倒下了多久（秒）；活着时是 `None`。
    pub dying: Option<f32>,
    /// 火药桶的引信烧了多久（秒）；没在烧是 `None`。
    pub fuse: Option<f32>,
}

impl MobState {
    /// 它这一刻的碰撞盒（加入的一方挥剑时对着它算，见 remote.rs 的 `aim`）。
    fn aabb(&self) -> Aabb {
        let stats = stats(self.kind);
        Body::new(self.feet, stats.width, stats.height).aabb()
    }
}

/// 所有怪物这一刻的样子（M11c）：主机每 3 个物理步发给每个加入的人一次。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MobsFrame {
    pub mobs: Vec<MobState>,
    /// 还在飞的孢子球：(编号, 位置)。
    pub spores: Vec<(u32, Vec3)>,
    /// 爆炸的橙黄色立方体：(爆炸中心, 炸了多久)。
    pub blasts: Vec<(Vec3, f32)>,
    /// 上一次发了以后这几步里发生的事（`Mobs::update` 返回的；由联机那边攒着放进来）。
    pub events: Vec<Event>,
}

/// 一个怪物。
struct Mob {
    /// 编号（见 `MobState::id`）。`Mob::new` 先给 0，`Mobs::add` 再给它一个新的。
    id: u32,
    kind: MobKind,
    body: Body,
    /// 面朝的方向，和相机同一个约定：`camera::heading(yaw)` 是前方。
    yaw: f32,
    behavior: Behavior,
    /// 上一步想往前走却被方块挡住了：这一步着地时起跳。
    bumped: bool,
    /// 攻击（泥巴人打一下、紫蘑菇吐一个孢子球）还要冷却多久（秒）。
    cooldown: f32,
    /// 还剩多少点血。
    health: u32,
    /// 被砍中以后还要红多久（秒）。
    red_left: f32,
    /// 死了以后倒下了多久（秒）；活着时是 `None`。
    dying: Option<f32>,
    /// 火药桶的引信烧了多久（秒）；没在烧（还有泥巴人）是 `None`。
    /// 烧满 `FUSE_TIME` 就是炸了（见 `exploded`）。
    fuse: Option<f32>,
    /// 哪个刷怪点（地图里的第几个）出的；到处乱出的是 `None`。
    nest: Option<usize>,
    /// 人在这么近（水平，格）以内时开始追：平常 20，刷怪点出的是它的 `wake`。
    /// 追的时候人跑到再远 8 格（`CHASE_SLACK`）以外才跟丢。
    chase: f32,
}

impl Mob {
    /// 脚底在 `feet` 的新怪物。一开始是"游荡、这次决定还剩 0 秒"，第一步就会做决定。
    fn new(kind: MobKind, feet: Vec3) -> Mob {
        let &Stats {
            width,
            height,
            health,
            ..
        } = stats(kind);
        Mob {
            id: 0,
            kind,
            body: Body::new(feet, width, height),
            yaw: 0.0,
            behavior: Behavior::DECIDE_NOW,
            bumped: false,
            cooldown: 0.0,
            health,
            red_left: 0.0,
            dying: None,
            fuse: None,
            nest: None,
            chase: CHASE_START,
        }
    }

    fn feet(&self) -> Vec3 {
        self.body.feet()
    }

    /// 身体（碰撞盒）的中心：火药桶点燃引信、爆炸都按它量距离。
    fn center(&self) -> Vec3 {
        self.body.aabb().center()
    }

    /// 紫蘑菇的嘴（世界坐标）：脚底往上 0.55 格、往前（面朝的方向）0.35 格，菌柄的正面。
    fn mouth(&self) -> Vec3 {
        self.feet() + Vec3::Y * MOUTH_HEIGHT + heading(self.yaw) * MOUTH_FORWARD
    }

    /// 紫蘑菇两只眼睛中间（见 `EYES_HEIGHT`）。
    fn eyes(&self) -> Vec3 {
        self.feet() + Vec3::Y * EYES_HEIGHT + heading(self.yaw) * EYES_FORWARD
    }

    /// 紫蘑菇看得见玩家（碰撞盒 `player`）身上的哪一点：先看身体的中心，看不见再看眼睛。
    /// 从它两只眼睛中间连一条线过去，线段上没有实心方块（`is_solid`）就算看得见；都看不见是 `None`。
    /// 和孢子球飞的时候查方块用同一个 `sweep`（体素 DDA：线段经过的每一格按顺序查，一格也不漏；
    /// 起点所在的那一格不查）。
    fn sees(&self, player: &Aabb, is_solid: impl Fn(IVec3) -> bool) -> Option<Vec3> {
        let eye = player.center().with_y(player.min.y + EYE_HEIGHT);
        [player.center(), eye]
            .into_iter()
            .find(|&at| sweep(self.eyes(), at, &is_solid).is_none())
    }

    /// 火药桶已经炸了：不再动，这一步结束时移除。
    fn exploded(&self) -> bool {
        self.fuse.is_some_and(|time| time >= FUSE_TIME)
    }

    fn is_chasing(&self) -> bool {
        matches!(self.behavior, Behavior::Chase)
    }

    /// 倒完了，该移除了。
    fn fallen(&self) -> bool {
        self.dying.is_some_and(|time| time >= FALL_TIME)
    }

    /// 被 `by` 号用 `hit` 打中（`dir` 是剑的视线、箭的飞行方向）：扣血、变红、击退。
    /// 返回"打中了"这件事（在哪儿挨的打按挨打前身体的中心）。
    fn struck(&mut self, by: u8, hit: Hit, dir: Vec3) -> Event {
        let at = self.center();
        let health = match hit {
            Hit::Sword { crit } => self.strike(dir, crit),
            Hit::Arrow { draw } => self.shot(dir, draw),
        };
        Event::Struck { by, at, health }
    }

    /// 被剑砍中（视线方向 `look`）：沿视线的水平方向击退。`crit` 是跳劈，伤害 1.5 倍（M14b）。
    /// 返回还剩多少血。
    fn strike(&mut self, look: Vec3, crit: bool) -> u32 {
        let damage = if crit {
            crit_damage(SWORD_DAMAGE)
        } else {
            SWORD_DAMAGE
        };
        // 正对着上下看时没有水平方向：只往上弹，不会算出 NaN。
        self.hurt(
            damage,
            horizontal(look).normalize_or_zero() * STRIKE_PUSH,
            STRIKE_UP,
        )
    }

    /// 被力度 `draw` 的箭射中（飞行方向 `dir`）：沿飞行方向的水平分量击退。返回还剩多少血。
    fn shot(&mut self, dir: Vec3, draw: f32) -> u32 {
        // 直上直下射中时没有水平方向：只往上弹，不会算出 NaN。
        self.hurt(
            arrow_damage(draw),
            horizontal(dir).normalize_or_zero() * ARROW_PUSH * draw,
            ARROW_UP * draw,
        )
    }

    /// 受伤（被剑砍、被箭射、被炸）：扣 `amount` 点血、变红、击退 `push`（水平，格/秒）、向上 `up`（格/秒），
    /// 血到 0 就开始倒下。返回还剩多少血。
    fn hurt(&mut self, amount: u32, push: Vec3, up: f32) -> u32 {
        self.health = self.health.saturating_sub(amount);
        self.red_left = RED_TIME;
        self.body.knock(push, up);
        if self.health == 0 {
            self.dying = Some(0.0);
        }
        self.health
    }

    /// 此刻的样子（见 `MobState`）。
    fn state(&self) -> MobState {
        MobState {
            id: self.id,
            kind: self.kind,
            feet: self.body.feet(),
            yaw: self.yaw,
            walked: self.body.walked(),
            red: self.red_left > 0.0,
            dying: self.dying,
            fuse: self.fuse,
        }
    }

    /// 画这个怪物用的姿势：位置在上一步和这一步之间按 `alpha`（0..1）插值，画面才平滑。
    fn pose(&self, alpha: f32) -> Pose {
        let state = MobState {
            feet: self.body.interpolated_feet(alpha),
            ..self.state()
        };
        pose_of(&state, self.body.horizontal_step())
    }

    /// 走一个物理步。`target` 是可以追、可以打的玩家的碰撞盒：玩家死了或者在飞时是 `None`。
    /// 返回这一步做了什么：泥巴人打玩家（贴身并且冷却好了）、火药桶爆炸、
    /// 紫蘑菇吐孢子球（16 格以内、冷却好了、看得见玩家），或者 `None`。
    fn step(
        &mut self,
        target: Option<&Aabb>,
        rng: &mut Rng,
        dt: f32,
        is_solid: impl Fn(IVec3) -> bool,
    ) -> Option<Act> {
        if self.exploded() {
            return None;
        }
        // 先记下现在的位置：渲染时从这里插值到这一步走完的位置（见 `pose`）。
        self.body.begin_step();
        // 倒下的时候自己不走、不打、引信也不管（砍死的火药桶不会爆炸），只受重力和击退。
        if let Some(time) = &mut self.dying {
            *time += dt;
            self.body.walk(Vec3::ZERO, false, dt, is_solid);
            return None;
        }
        self.red_left = (self.red_left - dt).max(0.0);
        // 怪物指向玩家的水平向量。
        let to_player = target.map(|player| horizontal(feet_of(player) - self.body.feet()));
        // 已经够得着玩家了（见 `touches`）：追的时候就站住打，不往玩家身体里钻。
        let in_reach = target.is_some_and(|player| touches(&self.body.aabb(), player));
        // 火药桶的引信烧着时站住不走（见模块注释"火药桶的引信"）。
        let burning = self.kind == MobKind::Keg && self.tend_fuse(target, dt);
        let velocity = if burning {
            Vec3::ZERO
        } else {
            self.decide(to_player, in_reach, rng, dt)
        };
        // 追的时候面朝玩家（站住打人、站住烧引信时也是），溜达时面朝移动的方向；
        // 方向是 0（站着不动、或者正好站在玩家的位置上）时保持原来的朝向。
        // heading(yaw) = (sin, 0, −cos)，所以 yaw = atan2(x, −z)。
        let facing = match to_player {
            Some(to_player) if self.is_chasing() || burning => to_player,
            _ => velocity,
        };
        if facing != Vec3::ZERO {
            self.yaw = facing.x.atan2(-facing.z);
        }

        let blocked = self.body.walk(velocity, self.bumped, dt, &is_solid);
        self.bumped = (blocked.x || blocked.z) && velocity != Vec3::ZERO;

        if self.exploded() {
            return Some(Act::Explode);
        }

        // 只有泥巴人贴身打人；紫蘑菇离玩家 16 格以内时吐孢子球（16 比开始追的 20 近，
        // 上面的 `decide` 已经让它追起来了）。两个都按冷却来。
        // 紫蘑菇还要看得见玩家（`sees`；M10b，以前隔着墙也吐，孢子球走的是弧线，会从墙上面
        // 飞过去打中人）。看不见时冷却照样走，一看得见马上吐。
        self.cooldown = (self.cooldown - dt).max(0.0);
        if self.cooldown > 0.0 {
            return None;
        }
        match (self.kind, target, to_player) {
            (MobKind::Mudling, Some(player), _) if touches(&self.body.aabb(), player) => {
                self.cooldown = ATTACK_COOLDOWN;
                Some(Act::Hit)
            }
            // 从嘴吐，瞄它看得见的那一点：孢子球的弧线在这条直线上面，直线下面的土坎挡不住它。
            (MobKind::Mushroom, Some(player), Some(to_player))
                if to_player.length() <= SPIT_RANGE =>
            {
                let at = self.sees(player, &is_solid)?;
                self.cooldown = SPIT_INTERVAL;
                Some(Act::Spit {
                    from: self.mouth(),
                    at,
                })
            }
            _ => None,
        }
    }

    /// 火药桶的引信：点燃、烧、熄灭（见模块注释）。返回这一步引信是不是烧着。
    fn tend_fuse(&mut self, target: Option<&Aabb>, dt: f32) -> bool {
        // 两个身体中心的距离；看不到玩家（死了、在飞）时是 `None`。
        let distance = target.map(|player| player.center().distance(self.center()));
        match self.fuse {
            Some(_) if distance.is_some_and(|d| d > FUSE_OUT) => {
                self.fuse = None;
                log::info!("A powder keg's fuse went out");
            }
            Some(time) => self.fuse = Some(time + dt),
            None if distance.is_some_and(|d| d <= FUSE_LIGHT) => {
                self.fuse = Some(0.0);
                log::info!("A powder keg's fuse is lit");
            }
            None => {}
        }
        self.fuse.is_some()
    }

    /// 更新追击 / 游荡的状态（见模块注释），返回这一步想走的水平速度。
    /// `in_reach`：已经贴身、够得着玩家了。
    fn decide(&mut self, to_player: Option<Vec3>, in_reach: bool, rng: &mut Rng, dt: f32) -> Vec3 {
        let range = if self.is_chasing() {
            self.chase + CHASE_SLACK
        } else {
            self.chase
        };
        match to_player {
            Some(to_player) if to_player.length() <= range => {
                self.behavior = Behavior::Chase;
                // 正好站在玩家的位置上时方向是 0：原地不动，不会算出 NaN。
                let toward = to_player.normalize_or_zero() * stats(self.kind).chase_speed;
                // 紫蘑菇不贴身：远了走近、近了后退、中间站住（见模块注释"紫蘑菇"）。
                if self.kind == MobKind::Mushroom {
                    let distance = to_player.length();
                    return if distance > KEEP_FAR {
                        toward
                    } else if distance < KEEP_NEAR {
                        -toward
                    } else {
                        Vec3::ZERO
                    };
                }
                // 贴身了就站住。要是一直往玩家的中心走，每步 0.05 格，会走过头、掉头、又走过头，
                // 在玩家身体中间来回抖：脸一会儿朝这边一会儿朝那边，打人往哪推也成了随机的。
                if in_reach {
                    return Vec3::ZERO;
                }
                return toward;
            }
            // 刚跟丢：马上重新做一次游荡的决定。
            _ if self.is_chasing() => self.behavior = Behavior::DECIDE_NOW,
            _ => {}
        }
        let Behavior::Wander { left, velocity } = &mut self.behavior else {
            unreachable!("not chasing means wandering");
        };
        if *left <= 0.0 {
            *left = rng.range(WANDER_MIN, WANDER_MAX);
            *velocity = if rng.next_f32() < 0.5 {
                Vec3::ZERO
            } else {
                heading(rng.range(0.0, TAU)) * WANDER_SPEED
            };
        }
        *left -= dt;
        *velocity
    }
}

/// 按样子 `state` 画怪物的姿势：主机画自己的怪物、加入的一方画主机发来的，都用它，两边画得一样。
/// `step` 是这一步（加入的一方：前后两个样子之间）走了多远：四肢摆动的相位跟着走过的距离走，
/// 所以走得快摆得也快，站着时四肢是直的。
fn pose_of(state: &MobState, step: f32) -> Pose {
    let swing = model::limb_swing(state.walked, step);
    // 倒下的时候一直是红的，四肢不摆（就算被击退推着滑）。
    let (red, fall, swing) = match state.dying {
        Some(time) => (true, (time / FALL_TIME).min(1.0), 0.0),
        None => (state.red, 0.0, swing),
    };
    // 引信烧着（并且没在倒下）时：每 0.2 秒的前一半闪白；
    // 身体从 1 倍慢慢变到 1.2 倍，正好在爆炸时变满。
    let (white, scale) = match state.fuse.filter(|_| state.dying.is_none()) {
        Some(time) => (
            time % FLASH_PERIOD < FLASH_PERIOD / 2.0,
            1.0 + (MAX_SWELL - 1.0) * (time / FUSE_TIME).min(1.0),
        ),
        None => (false, 1.0),
    };
    Pose {
        kind: state.kind,
        feet: state.feet,
        yaw: state.yaw,
        swing,
        red,
        fall,
        white,
        scale,
    }
}

/// 怪物的碰撞盒（`mob`）向四周扩大 0.3 格以后和玩家的碰撞盒重叠：够得着，算贴身。
fn touches(mob: &Aabb, player: &Aabb) -> bool {
    mob.expand(REACH_MARGIN).intersects(player)
}

/// 去掉竖直分量。
fn horizontal(v: Vec3) -> Vec3 {
    v.with_y(0.0)
}

/// 碰撞盒的脚底中心。
fn feet_of(aabb: &Aabb) -> Vec3 {
    aabb.center().with_y(aabb.min.y)
}

/// 所有怪物，和生成它们要用的东西。
pub struct Mobs {
    list: Vec<Mob>,
    /// 怪物只在主线程上一个一个地更新，一个随机数生成器按顺序取数就行。
    rng: Rng,
    /// F5：关掉时没有怪物，也不生成。
    enabled: bool,
    /// 地图里的怪物怎么出（到处乱出、刷怪点、复活清多远）。
    monsters: Monsters,
    /// 离上一次试着生成过了多久（秒）。
    spawn_timer: f32,
    /// 每个刷怪点醒着以后过了多久（秒）没试了；和 `monsters.nests` 一一对应。
    nest_timers: Vec<f32>,
    /// 上一步死着的人的编号（见模块注释"生成和消失"）。
    dead: Vec<u8>,
    /// 砍中、射中了（`Event::Struck`），下一步 `update` 最先交出去（M11d）。
    pending: Vec<Event>,
    /// 爆炸处的橙黄色立方体：(爆炸中心, 炸了多久)。
    blasts: Vec<(Vec3, f32)>,
    /// 紫蘑菇吐出来、还在飞的孢子球。
    spores: Vec<Spore>,
    /// 下一个怪物、孢子球的编号（见 `next_id`）。
    next_id: u32,
}

impl Mobs {
    /// 没有怪物、开着；按地图的 `monsters` 出怪。
    pub fn new(seed: u64, monsters: Monsters) -> Mobs {
        Mobs {
            list: Vec::new(),
            rng: Rng::new(seed),
            enabled: true,
            nest_timers: vec![0.0; monsters.nests.len()],
            monsters,
            spawn_timer: 0.0,
            dead: Vec::new(),
            pending: Vec::new(),
            blasts: Vec::new(),
            spores: Vec::new(),
            next_id: 0,
        }
    }

    /// 新的编号：从 0 起，一个一个往上加，用过的不再用（M11c：加入的一方按编号插值，
    /// M11d 打怪时说"打了几号"）。怪物和孢子球共用一个计数，`u32` 一秒生成一个也要一百多年才用完。
    fn next_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        id
    }

    /// 在 `feet` 生成一个 `kind`，给它一个新编号，返回编号。
    pub(crate) fn add(&mut self, kind: MobKind, feet: Vec3) -> u32 {
        let id = self.next_id();
        self.list.push(Mob {
            id,
            ..Mob::new(kind, feet)
        });
        id
    }

    /// 所有怪物、孢子球、爆炸的立方体这一刻的样子，带上上一次发了以后发生的事 `events`
    /// （联机那边攒着的，见 `MobsFrame`）。
    pub fn frame(&self, events: Vec<Event>) -> MobsFrame {
        MobsFrame {
            mobs: self.list.iter().map(Mob::state).collect(),
            spores: self
                .spores
                .iter()
                .map(|spore| (spore.id, spore.position(1.0)))
                .collect(),
            blasts: self.blasts.clone(),
            events,
        }
    }

    /// `by` 号从眼睛 `eye` 沿视线 `look` 挥一下剑：`reach` 以内最近的、没在倒下的怪物挨砍（见模块注释、
    /// `swing_on`）。
    pub fn swing(&mut self, by: u8, eye: Vec3, look: Vec3, reach: f32, sword: &mut Sword) -> Swing {
        let swing = swing_on(self.aim(eye, look, reach), sword);
        if let Swing::Hit { id } = swing {
            self.hit(
                by,
                id,
                Hit::Sword {
                    crit: sword.falling(),
                },
                look,
            );
        }
        swing
    }

    /// `by` 号射的、力度 `draw` 的箭这一步从 `from` 沿 `dir`（单位向量）飞了 `reach` 格：
    /// 路上最近的、没在倒下的怪物挨这一箭（见模块注释"挨箭"）。
    /// 射中了返回 `true`（还剩多少血在 `Event::Struck` 里报）；路上没有怪物时是 `false`，箭接着飞。
    pub fn arrow_hit(&mut self, by: u8, from: Vec3, dir: Vec3, reach: f32, draw: f32) -> bool {
        let Some(Aim::Standing(id)) = self.aim(from, dir, reach) else {
            return false;
        };
        self.hit(by, id, Hit::Arrow { draw }, dir);
        true
    }

    /// `by` 号说他打中了 `strike.id` 号（M11d：加入的一方在自己画的怪物上判断的）。主机检查：
    /// 这个编号的怪物还在、没在倒下；剑还要看 `by` 的眼睛 `eye`（最近报来的位置）离它的碰撞盒
    /// 不超过剑的攻击距离加 1.5 格，不知道他在哪时不算；箭不查远近，拉得比满还满的按拉满算。
    /// 数不对（方向、力度不是有限的数，方向长度是 0）也不算。算数时和自己打的一样扣血、变红、击退，
    /// 记一个 `Event::Struck`，返回 `true`。
    pub fn struck_by(&mut self, by: u8, eye: Option<Vec3>, strike: Strike) -> bool {
        let Some(dir) = strike.dir.try_normalize() else {
            return false;
        };
        let Some(mob) = self
            .list
            .iter_mut()
            .find(|mob| mob.id == strike.id && mob.dying.is_none())
        else {
            return false;
        };
        let hit = match strike.hit {
            Hit::Sword { crit } => {
                // 眼睛到碰撞盒的距离：把眼睛夹进盒子里，就是盒子上离它最近的点。
                // 眼睛是 NaN 时距离也是 NaN，比较是假的：也不算。
                let body = mob.body.aabb();
                let near = eye.is_some_and(|eye| {
                    eye.distance(eye.clamp(body.min, body.max)) <= SWORD_REACH + STRIKE_SLACK
                });
                if !near {
                    return false;
                }
                Hit::Sword { crit }
            }
            Hit::Arrow { draw } => {
                let Some(draw) = draw_from_net(draw) else {
                    return false;
                };
                Hit::Arrow { draw }
            }
        };
        self.pending.push(mob.struck(by, hit, dir));
        true
    }

    /// 从 `origin` 沿 `dir`（单位向量）看，`reach` 以内对着哪个怪物（见 `aim_at`）。
    pub(crate) fn aim(&self, origin: Vec3, dir: Vec3, reach: f32) -> Option<Aim> {
        let mobs = self
            .list
            .iter()
            .map(|mob| (mob.id, mob.body.aabb(), mob.dying.is_none()));
        aim_at(mobs, origin, dir, reach)
    }

    /// `by` 号用 `hit` 打中了 `id` 号（`dir` 是剑的视线、箭的飞行方向），记下这件事。
    fn hit(&mut self, by: u8, id: u32, hit: Hit, dir: Vec3) {
        if let Some(mob) = self.list.iter_mut().find(|mob| mob.id == id) {
            self.pending.push(mob.struck(by, hit, dir));
        }
    }

    pub fn count(&self) -> usize {
        self.list.len()
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// 开 ↔ 关。关掉时移除所有怪物、爆炸的立方体和孢子球。
    pub fn toggle(&mut self) {
        self.enabled = !self.enabled;
        if !self.enabled {
            self.clear();
        }
    }

    /// 移除所有怪物、爆炸的立方体和孢子球，开关不变：关怪物（`toggle`）和再来一局（M12d）都用它。
    /// 刷怪点、到处乱出照常，之后再出新的。
    pub fn clear(&mut self) {
        self.list.clear();
        self.blasts.clear();
        self.spores.clear();
    }

    /// 所有怪物、爆炸的立方体和孢子球拼成的一个顶点数组（世界坐标），一次 draw call 画完。
    /// `alpha` 见 `Mob::pose`。
    pub fn vertices(&self, alpha: f32) -> Vec<EntityVertex> {
        let mut out = Vec::with_capacity(
            self.list.len() * MAX_VERTICES_PER_MOB
                + (self.blasts.len() + self.spores.len()) * model::BOX_VERTICES,
        );
        for mob in &self.list {
            model::mob_vertices(&mob.pose(alpha), &mut out);
        }
        for &(center, age) in &self.blasts {
            model::blast_vertices(center, age, &mut out);
        }
        for spore in &self.spores {
            model::spore_vertices(spore.position(alpha), &mut out);
        }
        out
    }

    /// 到处乱出：每 2 秒给每个人（按编号）试一次，他周围的怪物还不到 `max_near` 个，就在他周围找生成点。
    fn roam(&mut self, roaming: Roaming, world: &World, players: &[Target], dt: f32) {
        self.spawn_timer += dt;
        if self.spawn_timer < SPAWN_INTERVAL {
            return;
        }
        self.spawn_timer -= SPAWN_INTERVAL;
        for player in players {
            let around = self
                .list
                .iter()
                .filter(|mob| near(mob.feet(), player.feet, DESPAWN_DISTANCE))
                .count();
            if around < roaming.max_near
                && let Some(feet) = spawn_spot(world, player.feet, &mut self.rng)
                && clear_of_others(feet, player, players)
            {
                let kind = roaming.weights.pick(self.rng.next_f32());
                self.add(kind, feet);
            }
        }
    }

    /// 刷怪点（按地图里的顺序，见模块注释"刷怪点"）：醒着才计时，到点了、条件都满足就出一个。
    fn nests(&mut self, world: &World, players: &[Target], dt: f32) {
        for i in 0..self.monsters.nests.len() {
            let nest = self.monsters.nests[i];
            let center = Vec3::new(nest.column.x as f32 + 0.5, 0.0, nest.column.y as f32 + 0.5);
            let awake = players
                .iter()
                .any(|player| player.alive && near(player.feet, center, nest.wake));
            if !awake {
                self.nest_timers[i] = 0.0;
                continue;
            }
            self.nest_timers[i] += dt;
            if self.nest_timers[i] < nest.every {
                continue;
            }
            self.nest_timers[i] -= nest.every;
            let alive = self.list.iter().filter(|mob| mob.nest == Some(i)).count();
            let crowded = players
                .iter()
                .any(|player| near(player.feet, center, NEST_CLEAR));
            if alive < nest.max_alive
                && !crowded
                && let Some(y) = world.highest_solid(nest.column.x, nest.column.y)
            {
                let kind = nest.weights.pick(self.rng.next_f32());
                let id = self.next_id();
                self.list.push(Mob {
                    id,
                    nest: Some(i),
                    chase: nest.wake,
                    ..Mob::new(kind, center.with_y((y + 1) as f32))
                });
            }
        }
    }

    /// 走一个物理步，在 `player::update` 之后调用（怪物追的是玩家这一步走到的位置）。
    /// `players` 是所有的人：一个人玩时只有自己，主机上还有每个加入的人（M11c）。
    /// 返回这一步发生的事（大多数时候是空的）：炸方块、放声音、打在谁身上由调用方去做。
    pub fn update(&mut self, world: &World, players: &[Target], dt: f32) -> Vec<Event> {
        for (_, age) in &mut self.blasts {
            *age += dt;
        }
        self.blasts.retain(|&(_, age)| age < BLAST_TIME);

        // 刚复活的人：移除他复活点周围（地图定多远，`hills` 是 16 格）的怪物。
        let clear = self.monsters.respawn_clear;
        for player in players {
            if player.alive && self.dead.contains(&player.id) {
                self.list
                    .retain(|mob| !near(mob.feet(), player.feet, clear));
            }
        }

        if self.enabled {
            if let Some(roaming) = self.monsters.roaming {
                self.roam(roaming, world, players, dt);
            }
            self.nests(world, players, dt);
        }

        // 能被打的人（活着、在行走）：死了、在飞（相当于创造模式）的不追、不打（见 `Player::vulnerable`）。
        let targets: Vec<(u8, Aabb)> = players
            .iter()
            .filter(|player| player.vulnerable)
            .map(|player| (player.id, player.body()))
            .collect();

        // 上一步以后砍中、射中的最先交出去；
        // 孢子球先走，怪物后走：这一步刚吐出来的，下一步才开始飞（见模块注释"孢子球"）。
        let mut events = std::mem::take(&mut self.pending);
        self.spores.retain_mut(
            |spore| match spore.step(&targets, dt, |pos| world.is_solid(pos)) {
                Fate::Flying => true,
                Fate::Gone => false,
                Fate::HitPlayer { id, dir } => {
                    log::info!("A spore ball hit player {id}");
                    events.push(Event::Hurt {
                        id,
                        amount: SPORE_DAMAGE,
                        push: horizontal(dir).normalize_or_zero() * SPORE_PUSH,
                        up: SPORE_UP,
                        by_player: false,
                    });
                    false
                }
            },
        );

        let mut centers = Vec::new();
        // 这一步吐出来的孢子球：怪物都走完了再放进去（要给它们编号，走的时候借着 `self.list`）。
        let mut spits = Vec::new();
        for mob in &mut self.list {
            let was_lit = mob.fuse.is_some();
            // 追离它最近的那个能被打的人（水平距离）。
            let target = nearest_target(mob.feet(), &targets);
            let act = mob.step(target.map(|(_, body)| body), &mut self.rng, dt, |pos| {
                is_solid_for_collision(world, pos)
            });
            match (act, target) {
                (Some(Act::Hit), Some(&(id, body))) => {
                    // 从怪物指向他；正好站在同一点上时没有方向，就往怪物面朝的方向推。
                    let away =
                        horizontal(feet_of(&body) - mob.feet()).normalize_or(heading(mob.yaw));
                    events.push(Event::Hurt {
                        id,
                        amount: HIT_DAMAGE,
                        push: away * HIT_PUSH,
                        up: HIT_UP,
                        by_player: false,
                    });
                }
                (Some(Act::Explode), _) => centers.push(mob.center()),
                (Some(Act::Spit { from, at }), _) => {
                    log::debug!("A mushroom spat a spore ball");
                    spits.push((from, at));
                    events.push(Event::Spat(from));
                }
                _ => {}
            }
            // 引信这一步刚点着（灭了以后再点着也算）。
            if !was_lit && mob.fuse.is_some() {
                events.push(Event::Lit(mob.center()));
            }
        }

        for (from, at) in spits {
            let id = self.next_id();
            self.spores.push(Spore::launch(id, from, at));
        }

        // 所有怪物都走完了再炸：这一步谁先走谁后走，受的伤都一样（见模块注释"爆炸"）。
        for &center in &centers {
            for &(id, body) in &targets {
                if let Some(Blast { damage, push, up }) = blast(center, body.center()) {
                    events.push(Event::Hurt {
                        id,
                        amount: damage,
                        push,
                        up,
                        by_player: false,
                    });
                }
            }
            for mob in &mut self.list {
                if mob.dying.is_none()
                    && !mob.exploded()
                    && let Some(Blast { damage, push, up }) = blast(center, mob.center())
                {
                    // 炸死了：告诉调用方，让它惨叫（M10c）。
                    if mob.hurt(damage, push, up) == 0 {
                        events.push(Event::KilledByBlast(mob.center()));
                    }
                }
            }
            self.blasts.push((center, 0.0));
        }

        // 离每个人都超过 80 格、或者所在的区块没有网格的，移除。
        self.list.retain(|mob| {
            !mob.fallen()
                && !mob.exploded()
                && players
                    .iter()
                    .any(|player| near(mob.feet(), player.feet, DESPAWN_DISTANCE))
                && world.is_meshed(mob.body.chunk())
        });
        self.dead.clear();
        self.dead.extend(
            players
                .iter()
                .filter(|player| !player.alive)
                .map(|player| player.id),
        );
        events.extend(centers.into_iter().map(Event::Exploded));
        events
    }
}

/// 离 `feet` 最近（水平距离）的那个人：(编号, 身体)。没有人时是 `None`。
fn nearest_target(feet: Vec3, targets: &[(u8, Aabb)]) -> Option<&(u8, Aabb)> {
    targets.iter().min_by(|a, b| {
        let distance = |body: &Aabb| horizontal(feet_of(body) - feet).length();
        distance(&a.1).total_cmp(&distance(&b.1))
    })
}

/// `a` 和 `b` 水平相距不超过 `distance`。
fn near(a: Vec3, b: Vec3, distance: f32) -> bool {
    horizontal(a - b).length() <= distance
}

/// 在 `player` 周围找到的生成点 `spot` 离别的人都至少 20 格（`SPAWN_MIN`）：
/// 不然可能就生成在另一个人眼前。离 `player` 自己的距离不再看（取整到列中心，可能差一点不到 20）。
fn clear_of_others(spot: Vec3, player: &Target, players: &[Target]) -> bool {
    players
        .iter()
        .filter(|other| other.id != player.id)
        .all(|other| horizontal(spot - other.feet).length() >= SPAWN_MIN)
}

/// 在 `around` 周围水平 20–36 格的随机一列找生成点（见 `spawn_feet`）。
fn spawn_spot(world: &World, around: Vec3, rng: &mut Rng) -> Option<Vec3> {
    let angle = rng.range(0.0, TAU);
    let distance = rng.range(SPAWN_MIN, SPAWN_MAX);
    let spot = around + heading(angle) * distance;
    spawn_feet(world, spot.x.floor() as i32, spot.z.floor() as i32)
}

/// 在 (x, z) 这一列生成时怪物的脚底：站在最高的方块上，在这一列的中心。
/// 这一列没有网格、或者最高的方块不是天然的地面（树、玩家盖的木板）时返回 `None`。
/// （区块没有网格时 `World::block` 把它当作没加载，`highest_solid` 就是 `None`。）
///
/// 不用再检查"身体放不放得下"：最高的方块上面全是空气，
/// 而身体比一格窄、站在这一列的中心，碰不到旁边的列，所以一定放得下。
fn spawn_feet(world: &World, x: i32, z: i32) -> Option<Vec3> {
    let y = world.highest_solid(x, z)?;
    let natural = matches!(
        world.block(IVec3::new(x, y, z)),
        Some(Block::Grass | Block::Dirt | Block::Sand | Block::Stone)
    );
    natural.then(|| Vec3::new(x as f32 + 0.5, (y + 1) as f32, z as f32 + 0.5))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::sword_reach;
    use crate::maps::{Nest, Weights};
    use crate::player::{MoveInput, spawn_point};
    use glam::IVec2;
    use std::f32::consts::FRAC_PI_2;

    #[test]
    fn clear_removes_every_mob_but_stays_on() {
        let mut mobs = Mobs::new(1, Monsters::hills());
        mobs.add(MobKind::Mudling, Vec3::new(3.0, 70.0, 5.0));
        mobs.clear();
        assert_eq!(mobs.count(), 0);
        assert!(mobs.enabled());
    }

    const DT: f32 = crate::timestep::PHYSICS_DT;

    /// 地面顶面在 y = 64。
    fn ground(p: IVec3) -> bool {
        p.y <= 63
    }

    /// 一个人玩时的一步（M11c 以前的 `update`）：只有这一个人（0 号），打他的马上打在他身上
    /// （`apply_hurts`）。返回除了"谁挨了打"以外的事。
    fn step_alone(mobs: &mut Mobs, world: &World, player: &mut Player) -> Vec<Event> {
        let events = mobs.update(world, &[Target::of(0, player)], DT);
        apply_hurts(&events, 0, player);
        events
            .into_iter()
            .filter(|event| !matches!(event, Event::Hurt { .. }))
            .collect()
    }

    /// 别人打的（M13）最多打到剩 1 点；怪物打的照旧能打死人。
    #[test]
    fn hurts_by_players_spare_the_last_point() {
        let hurt = |by_player| Event::Hurt {
            id: 0,
            amount: 30,
            push: Vec3::X,
            up: 4.0,
            by_player,
        };
        let mut player = Player::new(Vec3::new(0.5, 65.0, 0.5));
        apply_hurts(&[hurt(true)], 0, &mut player);
        assert_eq!(player.health().points(), 1);

        let mut player = Player::new(Vec3::new(0.5, 65.0, 0.5));
        apply_hurts(&[hurt(false)], 0, &mut player);
        assert!(player.health().is_dead());
    }

    /// 脚底在 `feet` 的一个人：活着、在行走（能被打）。
    fn walker(id: u8, feet: Vec3) -> Target {
        Target {
            id,
            feet,
            alive: true,
            vulnerable: true,
        }
    }

    /// 这一步的事件里，"谁挨了打"的那些：(编号, 掉几点血, 水平击退)。
    fn hurts(events: &[Event]) -> Vec<(u8, u32, Vec3)> {
        events
            .iter()
            .filter_map(|event| match *event {
                Event::Hurt {
                    id, amount, push, ..
                } => Some((id, amount, push)),
                _ => None,
            })
            .collect()
    }

    fn mudling_at(x: f32, z: f32) -> Mob {
        Mob::new(MobKind::Mudling, Vec3::new(x, 64.0, z))
    }

    /// 脚底在 (x, 64, z) 的玩家的碰撞盒。
    fn player_at(x: f32, z: f32) -> Aabb {
        Player::new(Vec3::new(x, 64.0, z)).aabb()
    }

    #[test]
    fn a_mudling_chases_a_player_within_20_blocks_at_3_blocks_per_second() {
        let mut rng = Rng::new(1);
        let mut mob = mudling_at(0.5, 0.5);
        let player = player_at(15.5, 0.5);
        for _ in 0..60 {
            mob.step(Some(&player), &mut rng, DT, ground);
        }
        assert!(mob.is_chasing());
        assert!((mob.feet().x - 3.5).abs() < 0.1, "x {}", mob.feet().x);
        assert!(heading(mob.yaw).dot(Vec3::X) > 0.99);
    }

    #[test]
    fn a_chasing_mudling_stops_within_reach_and_keeps_facing_the_player() {
        let mut rng = Rng::new(1);
        let mut mob = mudling_at(0.5, 0.5);
        let player_feet = Vec3::new(5.5, 64.0, 0.5);
        let player = Player::new(player_feet).aabb();
        for i in 0..180 {
            mob.step(Some(&player), &mut rng, DT, ground);
            let distance = horizontal(player_feet - mob.feet()).length();
            // 两个身体的半宽加起来是 0.35 + 0.3 = 0.65：不能钻进玩家的身体里。
            assert!(distance >= 0.65, "step {i}: {distance}");
            // 走到了（3 格/秒走 4 格多，1.5 秒内）以后一直面朝 +X（yaw = π/2）。
            if i >= 90 {
                assert!(
                    (mob.yaw - FRAC_PI_2).abs() < 0.1,
                    "step {i}: yaw {}",
                    mob.yaw
                );
            }
        }
    }

    #[test]
    fn a_player_21_blocks_away_is_not_noticed() {
        let mut rng = Rng::new(1);
        let mut mob = mudling_at(0.5, 0.5);
        mob.step(Some(&player_at(21.5, 0.5)), &mut rng, DT, ground);
        assert!(!mob.is_chasing());
    }

    #[test]
    fn a_chase_continues_to_28_blocks_and_is_lost_beyond() {
        let mut rng = Rng::new(1);
        let mut mob = mudling_at(0.5, 0.5);
        mob.step(Some(&player_at(15.5, 0.5)), &mut rng, DT, ground);
        assert!(mob.is_chasing());
        let x = mob.feet().x;
        mob.step(Some(&player_at(x + 27.5, 0.5)), &mut rng, DT, ground);
        assert!(mob.is_chasing());
        let x = mob.feet().x;
        mob.step(Some(&player_at(x + 28.6, 0.5)), &mut rng, DT, ground);
        assert!(!mob.is_chasing());
    }

    #[test]
    fn without_a_target_the_chase_stops_at_once() {
        let mut rng = Rng::new(1);
        let mut mob = mudling_at(0.5, 0.5);
        mob.step(Some(&player_at(10.5, 0.5)), &mut rng, DT, ground);
        assert!(mob.is_chasing());
        mob.step(None, &mut rng, DT, ground);
        assert!(!mob.is_chasing());
    }

    #[test]
    fn wandering_is_standing_or_walking_at_1_2_and_each_choice_lasts_3_to_6_seconds() {
        let (mut stood, mut walked) = (false, false);
        for seed in 1..=20 {
            let mut rng = Rng::new(seed);
            let mut mob = mudling_at(0.5, 0.5);
            // 每一步的水平位移，连续相同的算一段
            let mut runs: Vec<(Vec3, usize)> = Vec::new();
            for _ in 0..(40.0 / DT) as usize {
                let before = mob.feet();
                mob.step(None, &mut rng, DT, ground);
                let offset = horizontal(mob.feet() - before);
                let speed = offset.length() / DT;
                assert!(
                    speed < 1e-3 || (speed - 1.2).abs() < 0.01,
                    "seed {seed}: speed {speed}"
                );
                stood |= speed < 1e-3;
                walked |= speed > 1.0;
                match runs.last_mut() {
                    Some((last, count)) if last.distance(offset) < 1e-4 => *count += 1,
                    _ => runs.push((offset, 1)),
                }
            }
            runs.pop(); // 最后一段被 40 秒截断了
            for (_, count) in &runs {
                assert!(
                    *count >= 179,
                    "seed {seed}: a choice lasted only {count} steps"
                );
            }
        }
        assert!(stood && walked);
    }

    #[test]
    fn a_blocked_mudling_jumps_onto_a_one_block_step() {
        let step_up = |p: IVec3| p.y <= 63 || (p.x >= 3 && p.y <= 64);
        let mut rng = Rng::new(1);
        let mut mob = mudling_at(0.5, 0.5);
        let player = Player::new(Vec3::new(10.5, 65.0, 0.5)).aabb();
        for _ in 0..180 {
            mob.step(Some(&player), &mut rng, DT, step_up);
        }
        assert!(mob.feet().x > 3.5, "x {}", mob.feet().x);
        assert!((mob.feet().y - 65.0).abs() < 0.01, "y {}", mob.feet().y);
    }

    #[test]
    fn touching_means_the_box_grown_by_0_3_overlaps_the_player() {
        let mob = mudling_at(0.0, 0.5);
        assert!(touches(&mob.body.aabb(), &player_at(0.94, 0.5)));
        assert!(!touches(&mob.body.aabb(), &player_at(0.96, 0.5)));
    }

    #[test]
    fn a_mudling_next_to_the_player_attacks_once_a_second() {
        let mut rng = Rng::new(1);
        let mut mob = mudling_at(0.5, 0.5);
        let player = player_at(1.4, 0.5);
        let attacks: Vec<usize> = (1..=150)
            .filter(|_| mob.step(Some(&player), &mut rng, DT, ground) == Some(Act::Hit))
            .collect();
        assert_eq!(attacks.len(), 3, "{attacks:?}");
        assert_eq!(attacks[0], 1);
        for pair in attacks.windows(2) {
            assert!((60..=61).contains(&(pair[1] - pair[0])), "{attacks:?}");
        }
    }

    #[test]
    fn a_mudling_standing_exactly_on_the_player_stays_finite() {
        let mut rng = Rng::new(1);
        let mut mob = mudling_at(0.5, 0.5);
        let player = player_at(0.5, 0.5);
        for _ in 0..60 {
            mob.step(Some(&player), &mut rng, DT, ground);
        }
        assert!(mob.feet().is_finite());
        assert!(mob.yaw.is_finite());
    }

    #[test]
    fn a_mudling_has_a_0_7_by_1_6_body() {
        let mob = mudling_at(0.5, 0.5);
        let aabb = mob.body.aabb();
        assert!((aabb.max - aabb.min - Vec3::new(0.7, 1.6, 0.7)).length() < 1e-5);
    }

    #[test]
    fn a_standing_mudling_has_straight_limbs() {
        let mut mob = mudling_at(0.5, 0.5);
        let wander = |mob: &mut Mob, speed: f32, steps: usize| {
            mob.behavior = Behavior::Wander {
                left: 5.0,
                velocity: Vec3::X * speed,
            };
            for _ in 0..steps {
                mob.step(None, &mut Rng::new(1), DT, ground);
            }
        };
        // 以 1.2 格/秒走 24 步（每步 0.02 格，一共 0.48 格），再站住：走过的距离不是 0，四肢也是直的。
        wander(&mut mob, 1.2, 24);
        wander(&mut mob, 0.0, 1);
        assert_eq!(mob.pose(1.0).swing, 0.0);
        // 再走一步，一共 0.5 格：按走过的距离摆，摆到 0.6 × sin(0.5π) = 0.6。
        wander(&mut mob, 1.2, 1);
        assert!(
            (mob.pose(1.0).swing - 0.6).abs() < 1e-3,
            "{}",
            mob.pose(1.0).swing
        );
    }

    #[test]
    fn an_unhurt_mudling_is_neither_red_nor_fallen() {
        let mut mob = mudling_at(0.5, 0.5);
        mob.step(None, &mut Rng::new(1), DT, ground);
        let pose = mob.pose(1.0);
        assert!(!pose.red);
        assert_eq!(pose.fall, 0.0);
    }

    // ---- 火药桶 ----

    fn keg_at(x: f32, z: f32) -> Mob {
        Mob::new(MobKind::Keg, Vec3::new(x, 64.0, z))
    }

    /// 火药桶在 (0.5, 0.5)，玩家在 (0.5, 3.3)：两个身体中心相距 √(2.8² + 0.3²) ≈ 2.82，
    /// 第一步就点燃。返回点燃以后的火药桶、玩家、随机数。
    fn lit_keg() -> (Mob, Aabb, Rng) {
        let mut rng = Rng::new(1);
        let mut keg = keg_at(0.5, 0.5);
        let player = player_at(0.5, 3.3);
        assert_eq!(keg.step(Some(&player), &mut rng, DT, ground), None);
        assert_eq!(keg.fuse, Some(0.0));
        (keg, player, rng)
    }

    /// 接着走 `steps` 步（玩家是 `player`），返回第几步（从 1 数）爆炸了。
    fn steps_until_it_blows(
        keg: &mut Mob,
        player: &Aabb,
        rng: &mut Rng,
        steps: usize,
    ) -> Vec<usize> {
        (1..=steps)
            .filter(|_| keg.step(Some(player), rng, DT, ground) == Some(Act::Explode))
            .collect()
    }

    #[test]
    fn a_keg_has_a_0_8_by_1_2_body_and_10_health() {
        let keg = keg_at(0.5, 0.5);
        let aabb = keg.body.aabb();
        assert!((aabb.max - aabb.min - Vec3::new(0.8, 1.2, 0.8)).length() < 1e-5);
        assert_eq!(keg.health, 10);
    }

    /// `hills` 的怪物（原来的规则）：3 : 1 : 1，和以前一样切。`Weights::only` 只出一种。
    #[test]
    fn spawns_are_three_mudlings_to_one_keg_to_one_mushroom() {
        let weights = Monsters::hills().roaming.unwrap().weights;
        assert_eq!(weights.pick(0.0), MobKind::Mudling);
        assert_eq!(weights.pick(0.59), MobKind::Mudling);
        assert_eq!(weights.pick(0.6), MobKind::Keg);
        assert_eq!(weights.pick(0.79), MobKind::Keg);
        assert_eq!(weights.pick(0.8), MobKind::Mushroom);
        assert_eq!(weights.pick(0.99), MobKind::Mushroom);
        for r in [0.0, 0.5, 0.999] {
            assert_eq!(Weights::only(MobKind::Keg).pick(r), MobKind::Keg);
        }
    }

    // ---- 紫蘑菇 ----

    fn mushroom_at(x: f32, z: f32) -> Mob {
        Mob::new(MobKind::Mushroom, Vec3::new(x, 64.0, z))
    }

    /// 紫蘑菇对着 `player` 走 `steps` 步，返回每一步做了什么。
    fn mushroom_steps(mob: &mut Mob, player: Option<&Aabb>, steps: usize) -> Vec<Option<Act>> {
        let mut rng = Rng::new(1);
        (0..steps)
            .map(|_| mob.step(player, &mut rng, DT, ground))
            .collect()
    }

    /// 地面，再加上 x = 5 那一排 4 格高（y 64..=67）的墙，沿 Z 一直延伸。
    fn ground_and_wall(p: IVec3) -> bool {
        ground(p) || (p.x == 5 && (64..=67).contains(&p.y))
    }

    /// 地面，x = 5 往后的区块还没加载：碰撞的规则里没加载的区块是实心的，
    /// 从地底一直到天上（`is_solid_for_collision`），也看不过去。
    fn ground_then_unloaded(p: IVec3) -> bool {
        ground(p) || p.x >= 5
    }

    #[test]
    fn a_mushroom_sees_a_head_over_a_low_bump() {
        // 平地上正中间一格高的一块方块：挡住了身体的中心，挡不住眼睛对眼睛（M10b 复查：
        // 以前只看身体中心，你整个上半身露在外面它也不吐）。瞄你的眼睛。
        let bump = |p: IVec3| ground(p) || (p.x == 5 && p.y == 64 && p.z == 0);
        let mut rng = Rng::new(1);
        let mut mob = mushroom_at(0.5, 0.5);
        let player = player_at(11.5, 0.5);
        let act = mob.step(Some(&player), &mut rng, DT, bump);
        let eye = player.center().with_y(64.0 + EYE_HEIGHT);
        assert!(
            sweep(mob.mouth(), player.center(), bump).is_some(),
            "the bump must hide the body centre from the mouth"
        );
        let aim = Act::Spit {
            from: mob.mouth(),
            at: eye,
        };
        assert_eq!(act, Some(aim));
    }

    fn is_spit(act: &Option<Act>) -> bool {
        matches!(act, Some(Act::Spit { .. }))
    }

    #[test]
    fn a_mushroom_does_not_spit_at_what_it_cannot_see() {
        let blockers = [
            ("wall", ground_and_wall as fn(IVec3) -> bool),
            ("unloaded", ground_then_unloaded),
        ];
        for (name, blocked) in blockers {
            let mut rng = Rng::new(1);
            let mut mob = mushroom_at(0.5, 0.5);
            let player = player_at(11.5, 0.5);
            for _ in 0..60 {
                let act = mob.step(Some(&player), &mut rng, DT, blocked);
                assert_eq!(act, None, "{name}");
            }
            // 挡着的没了：冷却早就好了（没吐也没白等），马上吐，从嘴对准玩家身体的中心。
            let act = mob.step(Some(&player), &mut rng, DT, ground);
            let aim = Act::Spit {
                from: mob.mouth(),
                at: player.center(),
            };
            assert_eq!(act, Some(aim), "{name}");
        }
    }

    #[test]
    fn a_mushroom_has_a_0_8_by_1_4_body_and_dies_to_3_sword_hits() {
        let mut mob = mushroom_at(0.5, 0.5);
        let aabb = mob.body.aabb();
        assert!((aabb.max - aabb.min - Vec3::new(0.8, 1.4, 0.8)).length() < 1e-5);
        assert_eq!(mob.strike(Vec3::X, false), 7);
        assert_eq!(mob.strike(Vec3::X, false), 2);
        assert_eq!(mob.strike(Vec3::X, false), 0);
    }

    #[test]
    fn a_far_mushroom_walks_closer_at_2_blocks_per_second() {
        // 玩家在 18.5 格外：比 14 格远，走近；1 秒走 2 格，还在 14 格以外。
        let mut mob = mushroom_at(0.5, 0.5);
        mushroom_steps(&mut mob, Some(&player_at(19.0, 0.5)), 60);
        assert!(mob.is_chasing());
        assert!((mob.feet().x - 2.5).abs() < 0.1, "x {}", mob.feet().x);
        assert!(heading(mob.yaw).dot(Vec3::X) > 0.99);
    }

    #[test]
    fn a_near_mushroom_backs_off_facing_the_player() {
        // 玩家在 +X 方向 5 格外：不到 8 格，往 −X 退，脸还朝着 +X。
        let mut mob = mushroom_at(0.5, 0.5);
        mushroom_steps(&mut mob, Some(&player_at(5.5, 0.5)), 60);
        assert!(
            (mob.feet().x - (0.5 - 2.0)).abs() < 0.1,
            "x {}",
            mob.feet().x
        );
        assert!(heading(mob.yaw).dot(Vec3::X) > 0.99);
    }

    #[test]
    fn between_8_and_14_blocks_a_mushroom_stands() {
        let mut mob = mushroom_at(0.5, 0.5);
        mushroom_steps(&mut mob, Some(&player_at(11.5, 0.5)), 60);
        let moved = horizontal(mob.feet() - Vec3::new(0.5, 0.0, 0.5)).length();
        assert!(moved < 0.05, "{moved}");
        assert!(heading(mob.yaw).dot(Vec3::X) > 0.99);
    }

    #[test]
    fn a_mushroom_spits_at_once_and_then_every_3_seconds() {
        let mut mob = mushroom_at(0.5, 0.5);
        let acts = mushroom_steps(&mut mob, Some(&player_at(11.5, 0.5)), 186);
        assert!(is_spit(&acts[0]));
        assert!(acts[1..=174].iter().all(Option::is_none));
        // 3 秒是 180 步；冷却按 f32 一步一步减，可能早一步或者晚一步到 0。
        let again = acts[175..].iter().filter(|act| is_spit(act));
        assert_eq!(again.count(), 1);
    }

    #[test]
    fn a_mushroom_does_not_spit_beyond_16_blocks() {
        let mut mob = mushroom_at(0.5, 0.5);
        let acts = mushroom_steps(&mut mob, Some(&player_at(19.0, 0.5)), 30);
        assert!(mob.is_chasing());
        assert!(acts.iter().all(Option::is_none));
    }

    #[test]
    fn a_mushroom_without_a_target_never_spits() {
        let mut mob = mushroom_at(0.5, 0.5);
        let acts = mushroom_steps(&mut mob, None, 300);
        assert!(acts.iter().all(Option::is_none));
    }

    #[test]
    fn a_dying_mushroom_does_not_spit() {
        let mut mob = mushroom_at(0.5, 0.5);
        mob.hurt(12, Vec3::ZERO, 0.0);
        let acts = mushroom_steps(&mut mob, Some(&player_at(11.5, 0.5)), 120);
        assert!(acts.iter().all(Option::is_none));
    }

    #[test]
    fn a_mushroom_on_top_of_the_player_stays_finite() {
        let mut mob = mushroom_at(0.5, 0.5);
        mushroom_steps(&mut mob, Some(&player_at(0.5, 0.5)), 60);
        assert!(mob.feet().is_finite(), "{}", mob.feet());
        assert!(mob.yaw.is_finite());
    }

    #[test]
    fn the_mouth_is_in_front_of_the_face() {
        let mut mob = mushroom_at(0.5, 0.5);
        mob.yaw = FRAC_PI_2;
        let mouth = mob.mouth() - mob.feet();
        assert!(
            mouth.abs_diff_eq(Vec3::new(0.35, 0.55, 0.0), 1e-5),
            "{mouth}"
        );
    }

    #[test]
    fn a_keg_chases_at_2_5_blocks_per_second() {
        let mut rng = Rng::new(1);
        let mut keg = keg_at(0.5, 0.5);
        let player = player_at(15.5, 0.5);
        for _ in 0..60 {
            keg.step(Some(&player), &mut rng, DT, ground);
        }
        assert!(keg.is_chasing());
        assert!((keg.feet().x - 3.0).abs() < 0.1, "x {}", keg.feet().x);
    }

    #[test]
    fn a_keg_lights_its_fuse_within_3_blocks_and_stands_still() {
        let (mut keg, player, mut rng) = lit_keg();
        let feet = keg.feet();
        for _ in 0..30 {
            assert_eq!(keg.step(Some(&player), &mut rng, DT, ground), None);
        }
        assert!(
            horizontal(keg.feet() - feet).length() < 1e-4,
            "{}",
            keg.feet()
        );
        // 脸朝着玩家（+Z）。
        assert!(heading(keg.yaw).dot(Vec3::Z) > 0.99);
    }

    #[test]
    fn a_keg_does_not_light_its_fuse_for_a_player_3_5_blocks_away() {
        let mut keg = keg_at(0.5, 0.5);
        // 中心距离 √(3.5² + 0.3²) ≈ 3.51。
        let player = player_at(0.5, 4.0);
        keg.step(Some(&player), &mut Rng::new(1), DT, ground);
        assert_eq!(keg.fuse, None);
        assert!(keg.feet().z > 0.52, "{}", keg.feet());
    }

    #[test]
    fn a_lit_keg_explodes_after_1_5_seconds() {
        let (mut keg, player, mut rng) = lit_keg();
        let blows = steps_until_it_blows(&mut keg, &player, &mut rng, 93);
        assert_eq!(blows.len(), 1, "{blows:?}");
        // 87 步是 1.45 秒，93 步是 1.55 秒。
        assert!(blows[0] > 87, "{blows:?}");
    }

    #[test]
    fn the_fuse_goes_out_when_the_player_is_beyond_7_and_the_keg_chases_again() {
        let (mut keg, player, mut rng) = lit_keg();
        for _ in 0..30 {
            keg.step(Some(&player), &mut rng, DT, ground);
        }
        let before = keg.feet();
        keg.step(Some(&player_at(0.5, 8.5)), &mut rng, DT, ground);
        assert_eq!(keg.fuse, None);
        assert!(
            keg.feet().z > before.z + 0.02,
            "{} -> {}",
            before,
            keg.feet()
        );
        // 玩家又回到身边：重新点燃，计时从 0 开始。
        keg.step(Some(&player), &mut rng, DT, ground);
        assert_eq!(keg.fuse, Some(0.0));
        assert!(steps_until_it_blows(&mut keg, &player, &mut rng, 87).is_empty());
    }

    #[test]
    fn a_burning_keg_keeps_burning_while_the_player_is_between_3_and_7() {
        let (mut keg, _, mut rng) = lit_keg();
        // 中心距离 ≈ 5.5。
        let player = player_at(0.5, 6.0);
        assert_eq!(
            steps_until_it_blows(&mut keg, &player, &mut rng, 93).len(),
            1
        );
    }

    #[test]
    fn a_sword_hit_does_not_put_the_fuse_out() {
        let (mut keg, player, mut rng) = lit_keg();
        for _ in 0..10 {
            keg.step(Some(&player), &mut rng, DT, ground);
        }
        assert_eq!(keg.strike(Vec3::NEG_Z, false), 5);
        assert!(keg.fuse.is_some());
        assert_eq!(
            steps_until_it_blows(&mut keg, &player, &mut rng, 83).len(),
            1
        );
    }

    #[test]
    fn a_keg_killed_while_burning_never_explodes() {
        let (mut keg, player, mut rng) = lit_keg();
        keg.strike(Vec3::NEG_Z, false);
        assert_eq!(keg.strike(Vec3::NEG_Z, false), 0);
        assert!(steps_until_it_blows(&mut keg, &player, &mut rng, 120).is_empty());
    }

    #[test]
    fn a_keg_never_hits_the_player_in_melee() {
        let mut rng = Rng::new(1);
        let mut keg = keg_at(0.5, 0.5);
        let player = player_at(0.5, 0.9);
        // 引信会点着、1.5 秒后爆炸：只看前 80 步。
        for _ in 0..80 {
            assert_ne!(
                keg.step(Some(&player), &mut rng, DT, ground),
                Some(Act::Hit)
            );
        }
    }

    #[test]
    fn a_burning_keg_flashes_white_every_0_2_s_and_swells_to_1_2() {
        let mut keg = keg_at(0.5, 0.5);
        let pose_at = |keg: &mut Mob, fuse: Option<f32>| {
            keg.fuse = fuse;
            let pose = keg.pose(1.0);
            (pose.white, pose.scale)
        };
        assert!(pose_at(&mut keg, Some(0.05)).0);
        assert!(!pose_at(&mut keg, Some(0.15)).0);
        assert!(pose_at(&mut keg, Some(0.25)).0);
        assert_eq!(pose_at(&mut keg, Some(0.0)).1, 1.0);
        assert!((pose_at(&mut keg, Some(0.75)).1 - 1.1).abs() < 1e-5);
        assert!((pose_at(&mut keg, Some(1.5)).1 - 1.2).abs() < 1e-5);
        assert_eq!(pose_at(&mut keg, None), (false, 1.0));
        keg.dying = Some(0.1);
        assert_eq!(pose_at(&mut keg, Some(0.05)), (false, 1.0));
    }

    // ---- 挨剑（Mobs::swing）----

    /// 挥剑的眼睛：地面 64 上方 0.8 格，正好对着泥巴人的身体（64..65.6），
    /// 也不在方块 y = 64..65 的边界上。
    const EYE: Vec3 = Vec3::new(0.5, 64.8, 0.5);

    /// 只有 `list` 这些怪物，编号按顺序从 0 起（和 `Mobs::add` 一样不重复）。
    fn mobs_with(list: Vec<Mob>) -> Mobs {
        let mut mobs = Mobs::new(1, Monsters::hills());
        for mob in list {
            let id = mobs.next_id();
            mobs.list.push(Mob { id, ..mob });
        }
        mobs
    }

    /// 0 号从 `EYE` 沿 −Z 平视，用一把冷却好了的剑挥一下。
    fn swing_at(mobs: &mut Mobs, reach: f32) -> Swing {
        mobs.swing(0, EYE, Vec3::NEG_Z, reach, &mut Sword::default())
    }

    /// 还没交出去的"打中了"（`Event::Struck`）：(谁打的, 还剩多少血)。
    fn struck(mobs: &Mobs) -> Vec<(u8, u32)> {
        mobs.pending
            .iter()
            .filter_map(|event| match *event {
                Event::Struck { by, health, .. } => Some((by, health)),
                _ => None,
            })
            .collect()
    }

    /// `events` 里打死了几个（`Struck` 剩 0 点血；炸死的不算）。
    fn kills_in(events: &[Event]) -> usize {
        events
            .iter()
            .filter(|event| matches!(event, Event::Struck { health: 0, .. }))
            .count()
    }

    /// 跳劈（M14b）：砍怪物 8 点，自己砍的、别人说他砍的都一样。
    #[test]
    fn a_falling_sword_hit_takes_8() {
        let mut mobs = mobs_with(vec![mudling_at(0.5, -1.5)]);
        let mut sword = Sword::default();
        sword.swing(true);
        let swing = mobs.swing(0, EYE, Vec3::NEG_Z, SWORD_REACH, &mut sword);
        assert_eq!(swing, Swing::Hit { id: 0 });
        assert_eq!(struck(&mobs), [(0, 12)]);
        let mut mobs = mobs_with(vec![mudling_at(0.5, -1.5)]);
        assert!(strike_first(
            &mut mobs,
            1,
            Some(EYE),
            Hit::Sword { crit: true }
        ));
        assert_eq!(mobs.list[0].health, 12);
    }

    /// 剑在冷却时往下掉着挥也砍不中：不扣血。
    #[test]
    fn a_falling_swing_on_cooldown_strikes_nothing() {
        let mut mobs = mobs_with(vec![mudling_at(0.5, -1.5)]);
        let mut sword = Sword::default();
        sword.swing(false);
        mobs.swing(0, EYE, Vec3::NEG_Z, SWORD_REACH, &mut sword);
        sword.swing(true);
        let swing = mobs.swing(0, EYE, Vec3::NEG_Z, SWORD_REACH, &mut sword);
        assert_eq!(swing, Swing::Cooldown);
        assert_eq!(struck(&mobs), [(0, 15)]);
    }

    #[test]
    fn four_sword_hits_kill_a_mudling() {
        let mut mobs = mobs_with(vec![mudling_at(0.5, -1.5)]);
        let hits: Vec<Swing> = (0..4).map(|_| swing_at(&mut mobs, SWORD_REACH)).collect();
        assert_eq!(hits, [Swing::Hit { id: 0 }; 4]);
        assert_eq!(struck(&mobs), [(0, 15), (0, 10), (0, 5), (0, 0)]);
        assert_eq!(kills_in(&mobs.pending), 1);
    }

    #[test]
    fn a_sword_hit_is_reported_with_who_where_and_health() {
        let world = world();
        let mut mobs = mobs_with(vec![mudling_at(0.5, -1.5)]);
        let center = mobs.list[0].center();
        assert_eq!(
            mobs.swing(2, EYE, Vec3::NEG_Z, SWORD_REACH, &mut Sword::default()),
            Swing::Hit { id: 0 }
        );
        // 下一步 `update` 先交出这件事（不管这一步还发生了什么）。
        let events = mobs.update(&world, &[], DT);
        assert_eq!(
            events.first(),
            Some(&Event::Struck {
                by: 2,
                at: center,
                health: 15
            })
        );
        assert!(mobs.pending.is_empty());
    }

    #[test]
    fn an_arrow_hit_is_reported() {
        let world = world();
        let mut mobs = mobs_with(vec![mudling_at(0.5, -1.5)]);
        let center = mobs.list[0].center();
        assert!(mobs.arrow_hit(3, EYE, Vec3::NEG_Z, 10.0, 1.0));
        let events = mobs.update(&world, &[], DT);
        assert_eq!(
            events.first(),
            Some(&Event::Struck {
                by: 3,
                at: center,
                health: 14
            })
        );
    }

    #[test]
    fn a_struck_mudling_turns_red_for_0_3_s_and_is_pushed_along_the_view() {
        let mut mobs = mobs_with(vec![mudling_at(0.5, -1.5)]);
        // 往下 45° 看：击退只用视线的水平方向（−Z）。
        let look = Vec3::new(0.0, -1.0, -1.0).normalize();
        assert_eq!(
            mobs.swing(
                0,
                Vec3::new(0.5, 66.5, 1.0),
                look,
                SWORD_REACH,
                &mut Sword::default()
            ),
            Swing::Hit { id: 0 }
        );
        let mob = &mut mobs.list[0];
        assert!(mob.pose(1.0).red);
        let mut rng = Rng::new(1);
        let before = mob.feet();
        mob.step(None, &mut rng, DT, ground);
        let moved = mob.feet() - before;
        assert!(moved.z < -0.05, "{moved}");
        assert!(moved.y > 0.0, "{moved}");
        // 游荡一步最多走 0.02 格。
        assert!(moved.x.abs() < 0.03, "{moved}");
        for _ in 1..17 {
            mob.step(None, &mut rng, DT, ground);
        }
        assert!(mob.pose(1.0).red, "still red after 17 steps");
        for _ in 17..19 {
            mob.step(None, &mut rng, DT, ground);
        }
        assert!(!mob.pose(1.0).red, "red after 19 steps");
    }

    #[test]
    fn the_sword_misses_a_mudling_beyond_reach() {
        // 近面在 z = −3.1，离眼睛 3.6。
        let mut mobs = mobs_with(vec![mudling_at(0.5, -3.45)]);
        assert_eq!(swing_at(&mut mobs, SWORD_REACH), Swing::Miss);
        assert_eq!(mobs.list[0].health, 20);
        // 近面在 z = −2.9，离眼睛 3.4。
        let mut mobs = mobs_with(vec![mudling_at(0.5, -3.25)]);
        assert_eq!(swing_at(&mut mobs, SWORD_REACH), Swing::Hit { id: 0 });
        assert_eq!(mobs.list[0].health, 15);
    }

    #[test]
    fn the_nearer_of_two_mudlings_in_line_takes_the_hit() {
        let mut mobs = mobs_with(vec![mudling_at(0.5, -2.5), mudling_at(0.5, -1.5)]);
        assert_eq!(swing_at(&mut mobs, SWORD_REACH), Swing::Hit { id: 1 });
        assert_eq!(mobs.list[0].health, 20);
        assert_eq!(mobs.list[1].health, 15);
    }

    #[test]
    fn a_swing_in_cooldown_at_a_mudling_neither_hurts_nor_counts_as_a_miss() {
        let mut mobs = mobs_with(vec![mudling_at(0.5, -1.5)]);
        let mut sword = Sword::default();
        sword.struck();
        assert_eq!(
            mobs.swing(0, EYE, Vec3::NEG_Z, SWORD_REACH, &mut sword),
            Swing::Cooldown
        );
        assert_eq!(mobs.list[0].health, 20);
        assert!(!mobs.list[0].pose(1.0).red);
    }

    #[test]
    fn only_a_hit_starts_the_sword_s_cooldown() {
        let mut sword = Sword::default();
        let mut nobody = mobs_with(vec![]);
        assert_eq!(
            nobody.swing(0, EYE, Vec3::NEG_Z, SWORD_REACH, &mut sword),
            Swing::Miss
        );
        assert!(sword.ready());
        let mut mobs = mobs_with(vec![mudling_at(0.5, -1.5)]);
        assert_eq!(
            mobs.swing(0, EYE, Vec3::NEG_Z, SWORD_REACH, &mut sword),
            Swing::Hit { id: 0 }
        );
        assert_eq!(
            mobs.swing(0, EYE, Vec3::NEG_Z, SWORD_REACH, &mut sword),
            Swing::Cooldown
        );
        sword.update(0.4);
        assert_eq!(
            mobs.swing(0, EYE, Vec3::NEG_Z, SWORD_REACH, &mut sword),
            Swing::Hit { id: 0 }
        );
        assert_eq!(mobs.list[0].health, 10);
    }

    #[test]
    fn a_mudling_behind_the_targeted_block_is_not_hit() {
        let swing_past = |block: IVec3| {
            let mut mobs = mobs_with(vec![mudling_at(0.5, -2.5)]);
            let reach = sword_reach(EYE, Vec3::NEG_Z, Some(block));
            swing_at(&mut mobs, reach)
        };
        // 方块 (0, 64, −2) 的近面离眼睛 1.5，泥巴人的近面 2.65：躲在方块后面。
        assert_eq!(swing_past(IVec3::new(0, 64, -2)), Swing::Miss);
        // 方块在泥巴人后面：砍得到。
        assert_eq!(swing_past(IVec3::new(0, 64, -5)), Swing::Hit { id: 0 });
    }

    #[test]
    fn a_falling_mudling_is_skipped_by_the_sword_and_counted_once() {
        let mut mobs = mobs_with(vec![mudling_at(0.5, -1.5), mudling_at(0.5, -2.5)]);
        for _ in 0..4 {
            swing_at(&mut mobs, SWORD_REACH);
        }
        assert_eq!(mobs.list[0].health, 0);
        // 倒下的那个不挡路，第 5 下砍到它后面的。
        assert_eq!(swing_at(&mut mobs, SWORD_REACH), Swing::Hit { id: 1 });
        assert_eq!(kills_in(&mobs.pending), 1);
        assert_eq!(mobs.list[0].health, 0);
        assert_eq!(mobs.list[1].health, 15);
    }

    #[test]
    fn a_click_on_a_falling_mudling_digs_nothing_behind_it() {
        let mut mobs = mobs_with(vec![mudling_at(0.5, -1.5)]);
        for _ in 0..4 {
            swing_at(&mut mobs, SWORD_REACH);
        }
        // 砍死以后马上再点（剑还在冷却），和冷却好了再点：都不是"没对着怪物"，不挖它身后的方块。
        let mut cooling = Sword::default();
        cooling.struck();
        assert_eq!(
            mobs.swing(0, EYE, Vec3::NEG_Z, SWORD_REACH, &mut cooling),
            Swing::Falling
        );
        assert_eq!(swing_at(&mut mobs, SWORD_REACH), Swing::Falling);
        assert_eq!(kills_in(&mobs.pending), 1);
        assert_eq!(mobs.list[0].health, 0);
    }

    // ---- 挨箭 ----

    /// 0 号从 `EYE` 沿 −Z 射一箭，力度 `draw`，射程 10 格。
    fn shoot_at(mobs: &mut Mobs, draw: f32) -> bool {
        mobs.arrow_hit(0, EYE, Vec3::NEG_Z, 10.0, draw)
    }

    #[test]
    fn four_full_draw_arrows_kill_a_mudling_and_count_as_a_kill() {
        let mut mobs = mobs_with(vec![mudling_at(0.5, -1.5)]);
        let hits: Vec<bool> = (0..4).map(|_| shoot_at(&mut mobs, 1.0)).collect();
        assert_eq!(hits, [true; 4]);
        assert_eq!(struck(&mobs), [(0, 14), (0, 8), (0, 2), (0, 0)]);
        assert_eq!(kills_in(&mobs.pending), 1);
    }

    #[test]
    fn two_full_draw_arrows_kill_a_keg() {
        let mut mobs = mobs_with(vec![keg_at(0.5, -1.5)]);
        assert!(shoot_at(&mut mobs, 1.0));
        assert!(shoot_at(&mut mobs, 1.0));
        assert_eq!(struck(&mobs), [(0, 4), (0, 0)]);
        assert_eq!(kills_in(&mobs.pending), 1);
    }

    #[test]
    fn an_arrow_stops_at_its_reach() {
        // 近面在 z = −1.15，离眼睛 1.65。
        let mut mobs = mobs_with(vec![mudling_at(0.5, -1.5)]);
        assert!(!mobs.arrow_hit(0, EYE, Vec3::NEG_Z, 1.6, 1.0));
        assert_eq!(mobs.list[0].health, 20);
        assert!(struck(&mobs).is_empty());
        assert!(mobs.arrow_hit(0, EYE, Vec3::NEG_Z, 1.7, 1.0));
        assert_eq!(mobs.list[0].health, 14);
    }

    #[test]
    fn an_arrow_flies_past_a_falling_mob_into_the_one_behind() {
        let mut mobs = mobs_with(vec![mudling_at(0.5, -1.5), mudling_at(0.5, -2.5)]);
        for _ in 0..4 {
            shoot_at(&mut mobs, 1.0);
        }
        assert_eq!(mobs.list[0].health, 0);
        assert!(shoot_at(&mut mobs, 1.0));
        assert_eq!(mobs.list[1].health, 14);
        assert_eq!(kills_in(&mobs.pending), 1);
    }

    /// 被射中以后走一步，挪了多少。
    fn moved_after_one_step(mob: &mut Mob) -> Vec3 {
        let before = mob.feet();
        mob.step(None, &mut Rng::new(1), DT, ground);
        mob.feet() - before
    }

    #[test]
    fn an_arrow_pushes_along_its_flight_and_lifts_by_its_draw() {
        // 箭往前下方飞：击退只用水平方向（−Z）。
        let dir = Vec3::new(0.0, -0.5, -1.0).normalize();
        for (draw, health) in [(1.0, 14), (0.5, 17)] {
            let mut mobs = mobs_with(vec![mudling_at(0.5, -1.5)]);
            assert!(mobs.arrow_hit(0, Vec3::new(0.5, 65.8, 1.0), dir, 10.0, draw));
            assert_eq!(mobs.list[0].health, health);
            let mob = &mut mobs.list[0];
            assert!(mob.pose(1.0).red);
            let moved = moved_after_one_step(mob);
            // 竖直速度直接设成 3 × d，这一步先减掉重力再走。
            let lift = (ARROW_UP * draw - 32.0 * DT) * DT;
            assert!((moved.y - lift).abs() < 2e-3, "{draw}: {moved} vs {lift}");
            // 击退水平 5 × d 格/秒，这一步往 −Z 推了大约 5 × d / 60；游荡的那一点抵不掉它。
            assert!(moved.z < -0.05 * draw, "{draw}: {moved}");
            // 游荡一步最多走 0.02 格。
            assert!(moved.x.abs() < 0.03, "{draw}: {moved}");
        }
    }

    #[test]
    fn an_arrow_fired_straight_down_only_lifts() {
        let mut mobs = mobs_with(vec![mudling_at(0.5, 0.5)]);
        assert!(mobs.arrow_hit(0, Vec3::new(0.5, 70.0, 0.5), Vec3::NEG_Y, 10.0, 1.0));
        assert_eq!(mobs.list[0].health, 14);
        let moved = moved_after_one_step(&mut mobs.list[0]);
        assert!(moved.is_finite(), "{moved}");
        assert!(moved.y > 0.0, "{moved}");
        assert!(moved.x.abs() < 0.03 && moved.z.abs() < 0.03, "{moved}");
    }

    #[test]
    fn an_arrow_killed_burning_keg_never_explodes() {
        let (keg, player, mut rng) = lit_keg();
        let mut mobs = mobs_with(vec![keg]);
        let from = Vec3::new(0.5, 64.6, 3.0);
        assert!(mobs.arrow_hit(0, from, Vec3::NEG_Z, 10.0, 1.0));
        assert_eq!(mobs.list[0].health, 4);
        // 射中不会熄灭引信。
        assert!(mobs.list[0].fuse.is_some());
        assert!(mobs.arrow_hit(0, from, Vec3::NEG_Z, 10.0, 1.0));
        assert_eq!(mobs.list[0].health, 0);
        assert!(steps_until_it_blows(&mut mobs.list[0], &player, &mut rng, 120).is_empty());
    }

    // ---- 别人打的（M11d：主机收到加入的一方说"打中了几号"）----

    /// `by` 号说他用 `hit` 朝 −Z 打中了第一个怪物，主机知道他的眼睛在 `eye`。
    fn strike_first(mobs: &mut Mobs, by: u8, eye: Option<Vec3>, hit: Hit) -> bool {
        let id = mobs.list[0].id;
        let dir = Vec3::NEG_Z;
        mobs.struck_by(by, eye, Strike { id, hit, dir })
    }

    #[test]
    fn a_guest_sword_hit_within_reach_hurts_the_mob() {
        let mut mobs = mobs_with(vec![mudling_at(0.5, -1.5)]);
        assert!(strike_first(
            &mut mobs,
            1,
            Some(EYE),
            Hit::Sword { crit: false }
        ));
        assert_eq!(mobs.list[0].health, 15);
        assert!(mobs.list[0].pose(1.0).red);
        assert_eq!(struck(&mobs), [(1, 15)]);
    }

    #[test]
    fn a_guest_sword_hit_out_of_reach_is_ignored() {
        // 泥巴人的近面在 z = −1.15：眼睛离它 4.9 格还算（3.5 格加 1.5 格的余量），5.1 格不算。
        let mut mobs = mobs_with(vec![mudling_at(0.5, -1.5)]);
        assert!(!strike_first(
            &mut mobs,
            1,
            Some(Vec3::new(0.5, 64.8, 3.95)),
            Hit::Sword { crit: false }
        ));
        assert_eq!(mobs.list[0].health, 20);
        assert!(struck(&mobs).is_empty());
        assert!(strike_first(
            &mut mobs,
            1,
            Some(Vec3::new(0.5, 64.8, 3.75)),
            Hit::Sword { crit: false }
        ));
        assert_eq!(mobs.list[0].health, 15);
    }

    #[test]
    fn a_guest_sword_hit_without_a_known_eye_is_ignored() {
        let mut mobs = mobs_with(vec![mudling_at(0.5, -1.5)]);
        assert!(!strike_first(
            &mut mobs,
            1,
            None,
            Hit::Sword { crit: false }
        ));
        assert!(!strike_first(
            &mut mobs,
            1,
            Some(Vec3::NAN),
            Hit::Sword { crit: false }
        ));
        assert_eq!(mobs.list[0].health, 20);
    }

    #[test]
    fn a_hit_on_a_falling_or_missing_mob_is_ignored() {
        let mut mobs = mobs_with(vec![mudling_at(0.5, -1.5)]);
        for _ in 0..4 {
            swing_at(&mut mobs, SWORD_REACH);
        }
        mobs.pending.clear();
        // 主机上已经砍死、正在倒下。
        assert!(!strike_first(
            &mut mobs,
            1,
            Some(EYE),
            Hit::Sword { crit: false }
        ));
        assert!(!strike_first(&mut mobs, 2, None, Hit::Arrow { draw: 1.0 }));
        // 主机上已经没有这个编号了（倒完了、走远消失了）。
        let gone = Strike {
            id: 99,
            hit: Hit::Arrow { draw: 1.0 },
            dir: Vec3::NEG_Z,
        };
        assert!(!mobs.struck_by(1, Some(EYE), gone));
        assert!(struck(&mobs).is_empty());
    }

    #[test]
    fn a_guest_arrow_hit_is_not_range_checked() {
        let mut mobs = mobs_with(vec![mudling_at(0.5, -1.5)]);
        assert!(strike_first(&mut mobs, 2, None, Hit::Arrow { draw: 1.0 }));
        assert_eq!(mobs.list[0].health, 14);
        assert_eq!(struck(&mobs), [(2, 14)]);
    }

    #[test]
    fn an_arrow_draw_over_full_counts_as_full() {
        let mut mobs = mobs_with(vec![mudling_at(0.5, -1.5)]);
        assert!(strike_first(&mut mobs, 2, None, Hit::Arrow { draw: 7.0 }));
        assert_eq!(mobs.list[0].health, 14);
    }

    #[test]
    fn two_hits_that_kill_report_one_kill() {
        let mut mobs = mobs_with(vec![mudling_at(0.5, -1.5)]);
        for _ in 0..3 {
            swing_at(&mut mobs, SWORD_REACH);
        }
        // 同一帧里 1 号的剑和 2 号的箭先后到：剑砍死了，箭打在正在倒下的怪物上，不算。
        assert!(strike_first(
            &mut mobs,
            1,
            Some(EYE),
            Hit::Sword { crit: false }
        ));
        assert!(!strike_first(&mut mobs, 2, None, Hit::Arrow { draw: 1.0 }));
        assert_eq!(kills_in(&mobs.pending), 1);
        assert_eq!(struck(&mobs).last(), Some(&(1, 0)));
    }

    #[test]
    fn a_strike_with_a_bad_direction_is_ignored() {
        let mut mobs = mobs_with(vec![mudling_at(0.5, -1.5)]);
        let id = mobs.list[0].id;
        for (hit, dir) in [
            (Hit::Sword { crit: false }, Vec3::NAN),
            (Hit::Sword { crit: false }, Vec3::ZERO),
            (Hit::Arrow { draw: 1.0 }, Vec3::INFINITY),
            (Hit::Arrow { draw: f32::NAN }, Vec3::NEG_Z),
        ] {
            assert!(!mobs.struck_by(1, Some(EYE), Strike { id, hit, dir }));
        }
        assert_eq!(mobs.list[0].health, 20);
        assert!(mobs.list[0].feet().is_finite());
    }

    // ---- 所有怪物（Mobs）----

    const SEED: u32 = 2026;
    const STILL: MoveInput = MoveInput {
        forward: 0.0,
        right: 0.0,
        up: 0.0,
        run: false,
    };

    /// 有网格的区块是 −3..=3（方块 x、z 在 −48..64）。
    fn world() -> World {
        World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 3)
    }

    fn player_at_spawn(world: &World) -> Player {
        Player::new(spawn_point(world, 0).unwrap())
    }

    fn flying_player(world: &World) -> Player {
        let mut player = player_at_spawn(world);
        crate::player::toggle_mode(&mut player, world);
        player
    }

    /// 离玩家脚底 `offset` 的泥巴人。
    fn mudling_near(player: &Player, offset: Vec3) -> Mob {
        Mob::new(MobKind::Mudling, player.feet() + offset)
    }

    // ---- 爆炸 ----
    // 出生点是 (0.5, 65, 0.5)。那一行 x 在 −1..3 的四列和出生点一样高（脚底 y = 65），
    // 往西地面一格一格变低（x = −5、−4 两列的脚底是 y = 63），往东 x = 3 起是一棵树。
    // 只看怪物的测试用飞着的玩家：它不是目标，泥巴人不追，只游荡（一步最多 0.02 格）。

    /// 离玩家脚底 `offset`、引信已经烧了 `fuse` 秒的火药桶。
    fn burning_keg(player: &Player, offset: Vec3, fuse: f32) -> Mob {
        let mut keg = Mob::new(MobKind::Keg, player.feet() + offset);
        keg.fuse = Some(fuse);
        keg
    }

    /// 引信快烧完的火药桶：下一步就爆炸。
    fn keg_about_to_blow(player: &Player, offset: Vec3) -> Mob {
        burning_keg(player, offset, 1.49)
    }

    /// 爆炸中心在 `center` 时，身体中心在 `target` 的一方掉几点血（按 `combat::blast`，够不着是 0）。
    fn blast_damage(center: Vec3, target: Vec3) -> u32 {
        blast(center, target).map_or(0, |blast| blast.damage)
    }

    /// 这一步的事件里，爆炸的那些的中心。
    fn blasts(events: Vec<Event>) -> Vec<Vec3> {
        events
            .into_iter()
            .filter_map(|event| match event {
                Event::Exploded(center) => Some(center),
                _ => None,
            })
            .collect()
    }

    /// 这些顶点的包围盒。
    fn bounds(vertices: &[EntityVertex]) -> Aabb {
        Aabb::enclosing(vertices.iter().map(|v| Vec3::from_array(v.position))).unwrap()
    }

    #[test]
    fn an_exploding_keg_is_removed_and_its_centre_reported() {
        let world = world();
        let mut player = player_at_spawn(&world);
        let keg = keg_about_to_blow(&player, Vec3::X * 2.0);
        let center = keg.center();
        let mut mobs = mobs_with(vec![keg]);
        let events = step_alone(&mut mobs, &world, &mut player);
        assert_eq!(kills_in(&events), 0);
        let blasts = blasts(events);
        assert_eq!(blasts.len(), 1, "{blasts:?}");
        assert!(
            blasts[0].abs_diff_eq(center, 1e-3),
            "{blasts:?} vs {center}"
        );
        assert_eq!(mobs.count(), 0);
    }

    #[test]
    fn a_blast_hurts_and_pushes_the_player() {
        let world = world();
        let mut player = player_at_spawn(&world);
        let start = player.feet();
        let mut mobs = mobs_with(vec![keg_about_to_blow(&player, Vec3::X * 2.0)]);
        let center = blasts(step_alone(&mut mobs, &world, &mut player))[0];
        let damage = blast_damage(center, player.aabb().center());
        assert!(damage > 0);
        assert_eq!(player.health().points(), 20 - damage);
        crate::player::update(&mut player, &world, &STILL, 0.0, DT);
        // 从爆炸中心往外推：火药桶在 +X，玩家就往 −X；还往上。
        assert!(player.feet().x < start.x - 0.05, "{}", player.feet());
        assert!(player.feet().y > start.y, "{}", player.feet());
    }

    #[test]
    fn a_blast_hurts_and_pushes_a_mudling_nearby_and_turns_it_red() {
        let world = world();
        let mut player = flying_player(&world);
        let mut mobs = mobs_with(vec![
            keg_about_to_blow(&player, Vec3::NEG_X),
            mudling_near(&player, Vec3::X),
        ]);
        let center = blasts(step_alone(&mut mobs, &world, &mut player))[0];
        assert_eq!(mobs.count(), 1);
        let mudling = &mobs.list[0];
        let damage = blast_damage(center, mudling.center());
        assert!(damage > 0);
        assert_eq!(mudling.health, 20 - damage);
        assert!(mudling.pose(1.0).red);
        let before = horizontal_distance(mudling.feet(), center);
        step_alone(&mut mobs, &world, &mut player);
        let after = horizontal_distance(mobs.list[0].feet(), center);
        assert!(after > before + 0.05, "{before} -> {after}");
    }

    #[test]
    fn a_mudling_killed_by_a_blast_falls_over_but_is_not_a_kill() {
        let world = world();
        let mut player = flying_player(&world);
        let mut mudling = mudling_near(&player, Vec3::ZERO);
        for _ in 0..3 {
            mudling.strike(Vec3::X, false);
        }
        assert_eq!(mudling.health, 5);
        let mut mobs = mobs_with(vec![keg_about_to_blow(&player, Vec3::NEG_X), mudling]);
        let mut events = step_alone(&mut mobs, &world, &mut player);
        assert_eq!(mobs.list[0].health, 0);
        assert!(mobs.list[0].dying.is_some());
        events.extend(step_alone(&mut mobs, &world, &mut player));
        assert!(mobs.list[0].pose(1.0).fall > 0.0);
        assert_eq!(kills_in(&events), 0);
    }

    #[test]
    fn a_mob_killed_by_a_blast_is_reported() {
        // 砍死、射死的，`swing` 和 `arrow_hit` 会告诉调用方；炸死的在这里报，调用方才能让它惨叫。
        let world = world();
        let player = flying_player(&world);
        let mut weak = mudling_near(&player, Vec3::ZERO);
        for _ in 0..3 {
            weak.strike(Vec3::X, false);
        }
        let mut mobs = mobs_with(vec![
            keg_about_to_blow(&player, Vec3::NEG_X),
            weak,
            mudling_near(&player, Vec3::X),
        ]);
        let killed: Vec<Event> = mobs
            .update(&world, &[Target::of(0, &player)], DT)
            .into_iter()
            .filter(|event| matches!(event, Event::KilledByBlast(_)))
            .collect();
        // 炸死的那只报了，在它身体的中心；只受了伤的那只不报；炸掉的火药桶自己也不报。
        assert_eq!(mobs.list[0].health, 0);
        assert!((1..20).contains(&mobs.list[1].health));
        assert_eq!(killed, [Event::KilledByBlast(mobs.list[0].center())]);
    }

    #[test]
    fn a_keg_killed_by_a_blast_does_not_explode_in_turn() {
        let world = world();
        let mut player = flying_player(&world);
        let mut second = burning_keg(&player, Vec3::ZERO, 1.0);
        second.strike(Vec3::X, false);
        assert_eq!(second.health, 5);
        let mut mobs = mobs_with(vec![keg_about_to_blow(&player, Vec3::NEG_X), second]);
        assert_eq!(blasts(step_alone(&mut mobs, &world, &mut player)).len(), 1);
        assert!(mobs.list[0].dying.is_some());
        // 没被炸死的话，它的引信再烧 0.5 秒就该爆炸了。
        for _ in 0..120 {
            assert!(blasts(step_alone(&mut mobs, &world, &mut player)).is_empty());
        }
    }

    #[test]
    fn nothing_beyond_5_8_blocks_is_hurt_or_pushed() {
        let world = world();
        let mut player = flying_player(&world);
        // 火药桶在 x = 2.5，泥巴人在水平 6.5 格外的 x = −4（那里的地面低两格）。
        let mut mobs = mobs_with(vec![
            keg_about_to_blow(&player, Vec3::X * 2.0),
            mudling_near(&player, Vec3::new(-4.5, -2.0, 0.0)),
        ]);
        let center = blasts(step_alone(&mut mobs, &world, &mut player))[0];
        let mudling = &mobs.list[0];
        assert!(horizontal_distance(mudling.feet(), center) > 6.4);
        assert_eq!(mudling.health, 20);
        assert!(!mudling.pose(1.0).red);
        let before = mudling.feet();
        step_alone(&mut mobs, &world, &mut player);
        let moved = horizontal_distance(mobs.list[0].feet(), before);
        assert!(moved < 0.03, "{moved}");
    }

    #[test]
    fn a_lit_keg_still_explodes_after_the_player_takes_off_but_spares_the_flier() {
        let world = world();
        let mut player = player_at_spawn(&world);
        let mut mobs = mobs_with(vec![burning_keg(&player, Vec3::X * 2.0, 1.0)]);
        crate::player::toggle_mode(&mut player, &world);
        let blasts: usize = (0..60)
            .map(|_| step_alone(&mut mobs, &world, &mut player).len())
            .sum();
        assert_eq!(blasts, 1);
        assert_eq!(player.health().points(), 20);
    }

    #[test]
    fn the_blast_cube_grows_from_1_to_4_blocks_in_a_quarter_second_then_goes() {
        let world = world();
        let mut player = flying_player(&world);
        let mut mobs = mobs_with(vec![keg_about_to_blow(&player, Vec3::ZERO)]);
        let center = blasts(step_alone(&mut mobs, &world, &mut player))[0];
        let cube = mobs.vertices(1.0);
        assert_eq!(cube.len(), 36);
        // 橙黄色，不按面的朝向变暗。
        assert!(cube.iter().all(|v| v.color == [1.0, 0.515, 0.021]));
        let cube = bounds(&cube);
        assert!(
            (cube.max - cube.min).abs_diff_eq(Vec3::ONE, 1e-4),
            "{cube:?}"
        );
        assert!(cube.center().abs_diff_eq(center, 1e-4), "{cube:?}");

        for _ in 0..7 {
            step_alone(&mut mobs, &world, &mut player);
        }
        let cube = bounds(&mobs.vertices(1.0));
        let side = 1.0 + 3.0 * (7.0 * DT) / 0.25;
        assert!(
            (cube.max - cube.min).abs_diff_eq(Vec3::splat(side), 0.05),
            "{cube:?}"
        );

        for _ in 7..14 {
            step_alone(&mut mobs, &world, &mut player);
        }
        assert_eq!(mobs.vertices(1.0).len(), 36);
        step_alone(&mut mobs, &world, &mut player);
        assert!(mobs.vertices(1.0).is_empty());
    }

    #[test]
    fn turning_mobs_off_also_clears_the_blast_cube() {
        let world = world();
        let mut player = flying_player(&world);
        let mut mobs = mobs_with(vec![keg_about_to_blow(&player, Vec3::ZERO)]);
        step_alone(&mut mobs, &world, &mut player);
        assert!(!mobs.vertices(1.0).is_empty());
        mobs.toggle();
        assert!(mobs.vertices(1.0).is_empty());
    }

    fn horizontal_distance(a: Vec3, b: Vec3) -> f32 {
        horizontal(a - b).length()
    }

    #[test]
    fn a_spawn_column_needs_natural_ground_and_room_for_the_body() {
        let mut world = world();
        let spawn = spawn_point(&world, 0).unwrap();
        assert_eq!(spawn_feet(&world, 0, 0), Some(spawn));

        // 玩家盖的木板上不生成。
        let top = spawn.as_ivec3() - IVec3::Y;
        let above = spawn.as_ivec3();
        world.set_block(above, Block::Planks).unwrap();
        assert_eq!(spawn_feet(&world, 0, 0), None);
        world.set_block(above, Block::Air).unwrap();

        // 树上（最高的是树叶）不生成。
        world.set_block(top, Block::Leaves).unwrap();
        assert_eq!(spawn_feet(&world, 0, 0), None);
    }

    /// 硬石（M12a，地图上的墙、柱子）不算天然的地面：墙头上不乱出怪。
    #[test]
    fn nothing_spawns_on_hardstone() {
        let mut builder = crate::maps::Builder::new(1, crate::maps::Terrain::Flat { height: 60 });
        builder.set(IVec3::new(0, 60, 0), Block::Hardstone);
        let map = crate::maps::Map::new(
            "test",
            "Test",
            "A test map.",
            1,
            IVec2::ZERO,
            Monsters::none(),
            builder,
        );
        let world = World::generate(std::sync::Arc::new(map), IVec2::ZERO, 1);
        assert_eq!(spawn_feet(&world, 0, 0), None);
        assert!(spawn_feet(&world, 1, 0).is_some());
    }

    #[test]
    fn no_spawn_spot_in_an_unloaded_column() {
        assert_eq!(spawn_feet(&world(), 1000, 0), None);
    }

    #[test]
    fn spawn_spots_are_20_to_36_blocks_away() {
        let world = world();
        let around = spawn_point(&world, 0).unwrap();
        let mut rng = Rng::new(7);
        let spots: Vec<Vec3> = (0..200)
            .filter_map(|_| spawn_spot(&world, around, &mut rng))
            .collect();
        assert!(spots.len() >= 20, "only {} spots", spots.len());
        for spot in spots {
            // 取整到列中心，最多偏 √2/2 ≈ 0.71。
            let distance = horizontal_distance(spot, around);
            assert!((19.2..36.8).contains(&distance), "{distance}");
        }
    }

    #[test]
    fn mobs_appear_at_most_one_per_2_seconds_up_to_10() {
        let world = world();
        let mut player = flying_player(&world);
        let mut mobs = Mobs::new(1, Monsters::hills());
        let (mut last_spawn, mut previous, mut peak) = (None::<usize>, 0, 0);
        let mut closest = usize::MAX;
        for i in 0..120 * 60 {
            step_alone(&mut mobs, &world, &mut player);
            let count = mobs.count();
            assert!(count <= 10, "{count} mobs");
            if i < 119 {
                assert_eq!(count, 0, "step {i}");
            }
            if count > previous {
                assert_eq!(count, previous + 1, "step {i}");
                if let Some(last) = last_spawn {
                    assert!(i - last >= 119, "spawns at {last} and {i}");
                    closest = closest.min(i - last);
                }
                last_spawn = Some(i);
            }
            peak = peak.max(count);
            previous = count;
        }
        assert_eq!(peak, 10, "the cap is never reached");
        // 有连着两次都找到生成点的时候：最近的两次只隔 2 秒。
        assert!(
            closest <= 121,
            "the closest two spawns are {closest} steps apart"
        );
    }

    #[test]
    fn toggling_off_removes_every_mob_and_stops_spawning() {
        let world = world();
        let mut player = flying_player(&world);
        let mut mobs = Mobs::new(1, Monsters::hills());
        assert!(mobs.enabled());
        for _ in 0..60 * 60 {
            step_alone(&mut mobs, &world, &mut player);
            if mobs.count() > 0 {
                break;
            }
        }
        assert!(mobs.count() > 0);

        mobs.toggle();
        assert_eq!(mobs.count(), 0);
        assert!(!mobs.enabled());
        for _ in 0..30 * 60 {
            step_alone(&mut mobs, &world, &mut player);
        }
        assert_eq!(mobs.count(), 0);

        mobs.toggle();
        assert!(mobs.enabled());
        let mut appeared = false;
        for _ in 0..30 * 60 {
            step_alone(&mut mobs, &world, &mut player);
            appeared |= mobs.count() > 0;
        }
        assert!(appeared);
    }

    #[test]
    fn mobs_beyond_80_blocks_disappear() {
        let world = world();
        // 玩家在 x ≈ −40：+81 和 +60 两处都有网格，只有距离不同。
        let mut player = Player::new(Vec3::new(-39.5, 80.0, 0.5));
        let mut mobs = Mobs::new(1, Monsters::hills());
        let far = mudling_near(&player, Vec3::X * 81.0);
        let near = mudling_near(&player, Vec3::X * 60.0);
        assert!(world.is_meshed(far.body.chunk()) && world.is_meshed(near.body.chunk()));
        mobs.list.push(far);
        mobs.list.push(near);
        step_alone(&mut mobs, &world, &mut player);
        assert_eq!(mobs.count(), 1);
        let left = &mobs.list[0];
        assert!((horizontal_distance(left.feet(), player.feet()) - 60.0).abs() < 1.0);
    }

    #[test]
    fn every_mob_is_drawn_into_one_vertex_list() {
        let mut mobs = Mobs::new(1, Monsters::hills());
        assert!(mobs.vertices(0.5).is_empty());
        mobs.list.push(mudling_at(0.5, 0.5));
        mobs.list.push(mudling_at(5.5, 0.5));
        assert_eq!(mobs.vertices(0.5).len(), 2 * model::MAX_VERTICES_PER_MOB);
    }

    #[test]
    fn mobs_in_unloaded_chunks_disappear_even_when_close() {
        let world = world();
        let mut player = player_at_spawn(&world);
        let mut mobs = Mobs::new(1, Monsters::hills());
        // x = 70 在区块 4：有数据，没有网格；离玩家不到 80 格。
        mobs.list
            .push(Mob::new(MobKind::Mudling, Vec3::new(70.5, 80.0, 0.5)));
        step_alone(&mut mobs, &world, &mut player);
        assert_eq!(mobs.count(), 0);
    }

    // ---- 好几个人（M11c）----

    #[test]
    fn a_mob_chases_the_nearest_walking_player() {
        let world = world();
        let spawn = spawn_point(&world, 0).unwrap();
        let mut mobs = mobs_with(vec![Mob::new(MobKind::Mudling, spawn)]);
        let far = walker(1, spawn + Vec3::X * 10.0);
        // 离得近的那个在飞：不追他。
        let mut near = walker(2, spawn - Vec3::X * 5.0);
        near.vulnerable = false;
        mobs.update(&world, &[far, near], DT);
        assert!(mobs.list[0].is_chasing());
        assert!(heading(mobs.list[0].yaw).dot(Vec3::X) > 0.99);
        // 他落地了：改追他。
        near.vulnerable = true;
        mobs.update(&world, &[far, near], DT);
        assert!(heading(mobs.list[0].yaw).dot(-Vec3::X) > 0.99);
    }

    #[test]
    fn a_mudling_hitting_another_player_reports_their_id() {
        let world = world();
        let spawn = spawn_point(&world, 0).unwrap();
        let host = walker(0, spawn + Vec3::Z * 30.0);
        let guest = walker(2, spawn);
        let mut mobs = mobs_with(vec![Mob::new(MobKind::Mudling, spawn + Vec3::X * 0.9)]);
        let events = mobs.update(&world, &[host, guest], DT);
        let hurts = hurts(&events);
        assert_eq!(hurts.len(), 1, "{events:?}");
        let (id, amount, push) = hurts[0];
        assert_eq!((id, amount), (2, HIT_DAMAGE));
        // 泥巴人在他东边：往西推。
        assert!(push.x < 0.0, "{push}");
    }

    #[test]
    fn a_blast_hurts_every_player_in_range() {
        let world = world();
        let spawn = spawn_point(&world, 0).unwrap();
        let keg = keg_about_to_blow(&Player::new(spawn), Vec3::X * 2.0);
        let center = keg.center();
        let mut mobs = mobs_with(vec![keg]);
        let flying = Target {
            vulnerable: false,
            ..walker(2, spawn + Vec3::X)
        };
        let players = [
            walker(0, spawn),
            walker(1, spawn + Vec3::new(2.0, 0.0, 2.0)),
            flying,
        ];
        let events = mobs.update(&world, &players, DT);
        assert_eq!(blasts(events.clone()).len(), 1);
        let hurt: Vec<(u8, u32)> = hurts(&events)
            .into_iter()
            .map(|(id, amount, _)| (id, amount))
            .collect();
        let expected: Vec<(u8, u32)> = players[..2]
            .iter()
            .map(|p| (p.id, blast_damage(center, p.body().center())))
            .collect();
        assert_eq!(hurt, expected);
        assert!(expected.iter().all(|&(_, damage)| damage > 0));
    }

    #[test]
    fn each_player_gets_mobs_spawned_around_them() {
        let mut world = World::new(crate::maps::hills_with_seed(SEED));
        let far_chunk = IVec2::new(18, 0);
        crate::world::loader::load_around(&mut world, &[IVec2::ZERO, far_chunk], 3);
        let feet_at = |x: i32, z: i32| {
            let y = world.highest_solid(x, z).unwrap();
            Vec3::new(x as f32 + 0.5, (y + 1) as f32, z as f32 + 0.5)
        };
        // 两个人都在飞：不追不打，只看生成。
        let players = [0, 1].map(|id| Target {
            vulnerable: false,
            ..walker(id, feet_at(id as i32 * 296, 8))
        });
        let mut mobs = Mobs::new(1, Monsters::hills());
        for _ in 0..60 * 60 {
            mobs.update(&world, &players, DT);
        }
        for player in &players {
            let near = mobs
                .list
                .iter()
                .filter(|mob| horizontal_distance(mob.feet(), player.feet) <= 80.0)
                .count();
            assert!(near > 0, "no mob around player {}", player.id);
        }
    }

    #[test]
    fn a_spawn_spot_near_another_player_is_skipped() {
        let me = walker(0, Vec3::ZERO);
        let other = walker(1, Vec3::new(30.0, 0.0, 0.0));
        let players = [me, other];
        assert!(clear_of_others(Vec3::new(-25.0, 0.0, 0.0), &me, &players));
        // 离 1 号只有 5 格。
        assert!(!clear_of_others(Vec3::new(25.0, 0.0, 0.0), &me, &players));
        // 离自己近一点（取整到列中心）不算：只看别人。
        assert!(clear_of_others(Vec3::new(-19.6, 0.0, 0.0), &me, &players));
    }

    #[test]
    fn mobs_far_from_one_player_stay_near_another() {
        let world = world();
        let one = Player::new(Vec3::new(-39.5, 80.0, 0.5));
        let far = mudling_near(&one, Vec3::X * 81.0);
        let mut mobs = mobs_with(vec![far]);
        let other = walker(1, Vec3::new(50.5, 80.0, 0.5));
        mobs.update(&world, &[Target::of(0, &one), other], DT);
        assert_eq!(mobs.count(), 1);
        mobs.update(&world, &[Target::of(0, &one)], DT);
        assert_eq!(mobs.count(), 0);
    }

    #[test]
    fn a_respawning_player_clears_mobs_near_them_only() {
        let world = world();
        let spawn = spawn_point(&world, 0).unwrap();
        let host = walker(0, spawn);
        let guest_feet = Vec3::new(-39.5, 80.0, 0.5);
        let mut guest = Target {
            alive: false,
            vulnerable: false,
            ..walker(1, guest_feet)
        };
        let near_guest = Mob::new(MobKind::Mudling, guest_feet + Vec3::Z * 5.0);
        let near_host = Mob::new(MobKind::Mudling, spawn + Vec3::Z * 5.0);
        let mut mobs = mobs_with(vec![near_guest, near_host]);
        mobs.update(&world, &[host, guest], DT);
        assert_eq!(mobs.count(), 2);
        guest.alive = true;
        guest.vulnerable = true;
        mobs.update(&world, &[host, guest], DT);
        assert_eq!(mobs.count(), 1);
        assert!(horizontal_distance(mobs.list[0].feet(), spawn) < 10.0);
    }

    // ---- 地图里的怪物（M12a）----

    /// 平地（地面 y = 60，脚站在 61），有网格的区块是 −3..=3（方块 x、z 在 −48..64）。
    fn flat_world() -> World {
        let map = crate::maps::Map::new(
            "test",
            "Test",
            "A test map.",
            1,
            IVec2::ZERO,
            Monsters::none(),
            crate::maps::Builder::new(1, crate::maps::Terrain::Flat { height: 60 }),
        );
        World::generate(std::sync::Arc::new(map), IVec2::ZERO, 3)
    }

    /// (10, 0) 这一列的刷怪点：每 `every` 秒、最多 `max_alive` 个火药桶，`wake` 格以内有人就醒着。
    fn keg_nest(every: f32, max_alive: usize, wake: f32) -> Nest {
        Nest {
            column: IVec2::new(10, 0),
            weights: Weights::only(MobKind::Keg),
            max_alive,
            every,
            wake,
        }
    }

    /// 只有这些刷怪点、不乱出怪的怪物。
    fn nest_mobs(nests: Vec<Nest>) -> Mobs {
        Mobs::new(
            1,
            Monsters {
                nests,
                ..Monsters::none()
            },
        )
    }

    /// 飞着的人：活着（叫得醒刷怪点），但不能被打，怪物不追他（不会被火药桶炸掉）。
    fn flyer(feet: Vec3) -> Target {
        Target {
            vulnerable: false,
            ..walker(0, feet)
        }
    }

    /// 走 `seconds` 秒，`players` 站着不动。
    fn run(mobs: &mut Mobs, world: &World, players: &[Target], seconds: f32) {
        for _ in 0..(seconds / DT).round() as usize {
            mobs.update(world, players, DT);
        }
    }

    const ORIGIN: Vec3 = Vec3::new(0.5, 61.0, 0.5);

    #[test]
    fn no_roaming_means_no_random_spawns() {
        let world = flat_world();
        let mut mobs = Mobs::new(1, Monsters::none());
        run(&mut mobs, &world, &[walker(0, ORIGIN)], 60.0);
        assert_eq!(mobs.count(), 0);
    }

    #[test]
    fn a_nest_spawns_after_every_seconds_while_awake() {
        let world = flat_world();
        let mut mobs = nest_mobs(vec![keg_nest(3.0, 5, 20.0)]);
        let players = [flyer(ORIGIN)];
        run(&mut mobs, &world, &players, 2.95);
        assert_eq!(mobs.count(), 0);
        run(&mut mobs, &world, &players, 0.1);
        assert_eq!(mobs.count(), 1);
        let mob = &mobs.list[0];
        assert_eq!(mob.kind, MobKind::Keg);
        assert_eq!(mob.nest, Some(0));
        assert!(
            mob.feet().distance(Vec3::new(10.5, 61.0, 0.5)) < 0.1,
            "{}",
            mob.feet()
        );
    }

    /// 睡着时不计时，醒来以后重新数 `every` 秒：先醒 2 秒、再睡 10 秒，回来以后还要等满 3 秒。
    #[test]
    fn a_sleeping_nest_does_not_count_time() {
        let world = flat_world();
        let mut mobs = nest_mobs(vec![keg_nest(3.0, 5, 20.0)]);
        let players = [flyer(ORIGIN)];
        run(&mut mobs, &world, &players, 2.0);
        run(
            &mut mobs,
            &world,
            &[flyer(Vec3::new(40.5, 61.0, 0.5))],
            10.0,
        );
        assert_eq!(mobs.count(), 0);
        run(&mut mobs, &world, &players, 2.9);
        assert_eq!(mobs.count(), 0);
        run(&mut mobs, &world, &players, 0.2);
        assert_eq!(mobs.count(), 1);
    }

    #[test]
    fn a_nest_keeps_at_most_max_alive() {
        let world = flat_world();
        let mut mobs = nest_mobs(vec![keg_nest(1.0, 2, 20.0)]);
        run(&mut mobs, &world, &[flyer(ORIGIN)], 20.0);
        assert_eq!(mobs.count(), 2);
        assert!(mobs.list.iter().all(|mob| mob.nest == Some(0)));
    }

    #[test]
    fn a_nest_does_not_spawn_next_to_a_player() {
        let world = flat_world();
        let mut mobs = nest_mobs(vec![keg_nest(1.0, 5, 20.0)]);
        run(
            &mut mobs,
            &world,
            &[flyer(Vec3::new(13.5, 61.0, 0.5))],
            10.0,
        );
        assert_eq!(mobs.count(), 0);
    }

    #[test]
    fn a_nest_waits_for_its_chunk() {
        let world = flat_world();
        let far = Nest {
            column: IVec2::new(200, 0),
            ..keg_nest(1.0, 5, 20.0)
        };
        let mut mobs = nest_mobs(vec![far]);
        run(
            &mut mobs,
            &world,
            &[flyer(Vec3::new(190.5, 61.0, 0.5))],
            10.0,
        );
        assert_eq!(mobs.count(), 0);
    }

    #[test]
    fn nests_are_quiet_while_mobs_are_off() {
        let world = flat_world();
        let mut mobs = nest_mobs(vec![keg_nest(1.0, 5, 20.0)]);
        mobs.toggle();
        run(&mut mobs, &world, &[flyer(ORIGIN)], 10.0);
        assert_eq!(mobs.count(), 0);
    }

    #[test]
    fn a_dead_player_does_not_wake_a_nest() {
        let world = flat_world();
        let mut mobs = nest_mobs(vec![keg_nest(1.0, 5, 20.0)]);
        let dead = Target {
            alive: false,
            vulnerable: false,
            ..walker(0, ORIGIN)
        };
        run(&mut mobs, &world, &[dead], 10.0);
        assert_eq!(mobs.count(), 0);
    }

    /// 刷怪点出的怪冲着人来：`wake` 是 40 时，30 格外的人也追；普通的怪 30 格外不理。
    #[test]
    fn a_nest_mob_chases_from_the_nest_wake_distance() {
        let world = flat_world();
        let player = walker(0, Vec3::new(-20.5, 61.0, 0.5));
        let mudlings = Nest {
            weights: Weights::only(MobKind::Mudling),
            ..keg_nest(1.0, 1, 40.0)
        };
        let mut mobs = nest_mobs(vec![mudlings]);
        run(&mut mobs, &world, &[player], 1.1);
        assert_eq!(mobs.count(), 1);
        assert!(mobs.list[0].is_chasing());

        let mut plain = mobs_with(vec![Mob::new(MobKind::Mudling, Vec3::new(10.5, 61.0, 0.5))]);
        plain.update(&world, &[player], DT);
        assert!(!plain.list[0].is_chasing());
    }

    /// 地图定复活时清掉多远的怪：6 格时，3 格外的清掉，10 格外的留着。
    #[test]
    fn respawning_clears_only_the_maps_radius() {
        let world = flat_world();
        let mut mobs = Mobs::new(
            1,
            Monsters {
                respawn_clear: 6.0,
                ..Monsters::none()
            },
        );
        for x in [3.0, 10.0] {
            mobs.add(MobKind::Mudling, ORIGIN + Vec3::X * x);
        }
        let mut player = Target {
            alive: false,
            vulnerable: false,
            ..walker(0, ORIGIN)
        };
        mobs.update(&world, &[player], DT);
        assert_eq!(mobs.count(), 2);
        player.alive = true;
        mobs.update(&world, &[player], DT);
        assert_eq!(mobs.count(), 1);
        assert!(horizontal_distance(mobs.list[0].feet(), ORIGIN) > 9.0);
    }

    /// 城堡（M12a 复查）：有人站在院子正中间时，泥巴人从南边的门洞走进院子
    /// （怪不寻路：门洞正南的刷怪点出泥巴人，直着走过来正好穿过门洞）。
    #[test]
    fn castle_mudlings_come_in_through_the_gate() {
        let castle = (crate::maps::find("castle").unwrap().build)();
        let mut mobs = Mobs::new(1, castle.monsters.clone());
        let world = World::generate(std::sync::Arc::new(castle), IVec2::ZERO, 3);
        let player = walker(0, Vec3::new(0.5, 61.0, 0.5));
        let mut inside = false;
        for _ in 0..(40.0 / DT) as usize {
            mobs.update(&world, &[player], DT);
            inside |= mobs.list.iter().any(|mob| {
                let feet = mob.feet();
                mob.kind == MobKind::Mudling && feet.x.abs() < 11.0 && feet.z.abs() < 11.0
            });
        }
        assert!(inside, "no mudling got into the courtyard");
    }

    // ---- 编号和"怪物的样子"（M11c）----

    #[test]
    fn ids_are_never_reused() {
        let mut mobs = Mobs::new(1, Monsters::hills());
        let first = mobs.add(MobKind::Mudling, Vec3::ZERO);
        let second = mobs.add(MobKind::Keg, Vec3::X);
        mobs.list.clear();
        let third = mobs.add(MobKind::Mushroom, Vec3::Z);
        assert_eq!((first, second, third), (0, 1, 2));
        assert_eq!(mobs.list[0].id, 2);
    }

    #[test]
    fn a_frame_lists_every_mob_spore_and_blast() {
        let mut mobs = Mobs::new(1, Monsters::hills());
        let id = mobs.add(MobKind::Keg, Vec3::new(3.5, 64.0, 0.5));
        mobs.list[0].fuse = Some(0.5);
        mobs.list[0].red_left = 0.1;
        let spore = mobs.next_id();
        mobs.spores
            .push(Spore::launch(spore, Vec3::new(0.5, 65.0, 0.5), Vec3::X));
        mobs.blasts.push((Vec3::new(9.0, 64.0, 2.0), 0.1));
        let frame = mobs.frame(Vec::new());
        assert_eq!(
            frame.mobs,
            [MobState {
                id,
                kind: MobKind::Keg,
                feet: Vec3::new(3.5, 64.0, 0.5),
                yaw: 0.0,
                walked: 0.0,
                red: true,
                dying: None,
                fuse: Some(0.5),
            }]
        );
        assert_eq!(frame.spores, [(spore, Vec3::new(0.5, 65.0, 0.5))]);
        assert_eq!(frame.blasts, [(Vec3::new(9.0, 64.0, 2.0), 0.1)]);
        assert!(frame.events.is_empty());
        assert_ne!(id, spore);
    }

    // ---- 孢子球 ----
    // 出生点那一行 x 在 −1..3 的四列一样高：紫蘑菇放在玩家东边 2 格，中间是平地。

    /// 玩家站着不动，和怪物一起走 `steps` 步（和游戏里一样：先玩家，再怪物）。
    fn stand_with(mobs: &mut Mobs, player: &mut Player, world: &World, steps: usize) {
        for _ in 0..steps {
            crate::player::update(player, world, &STILL, 0.0, DT);
            step_alone(mobs, world, player);
        }
    }

    #[test]
    fn a_keg_reports_its_fuse_lighting_once() {
        let world = world();
        let mut player = player_at_spawn(&world);
        let keg = Mob::new(MobKind::Keg, player.feet() + Vec3::X * 2.0);
        let center = keg.center();
        let mut mobs = mobs_with(vec![keg]);
        let events = step_alone(&mut mobs, &world, &mut player);
        assert_eq!(events.len(), 1, "{events:?}");
        let Event::Lit(at) = events[0] else {
            panic!("{events:?}");
        };
        assert!(at.abs_diff_eq(center, 1e-3), "{at} vs {center}");
        let again = step_alone(&mut mobs, &world, &mut player);
        assert!(
            !again.iter().any(|e| matches!(e, Event::Lit(_))),
            "{again:?}"
        );
    }

    #[test]
    fn a_mushroom_reports_its_spit_at_its_mouth() {
        let world = world();
        let mut player = player_at_spawn(&world);
        let mushroom = Mob::new(MobKind::Mushroom, player.feet() + Vec3::X * 2.0);
        let mut mobs = mobs_with(vec![mushroom]);
        let events = step_alone(&mut mobs, &world, &mut player);
        assert_eq!(events, [Event::Spat(mobs.list[0].mouth())]);
    }

    /// 玩家东边 2 格的紫蘑菇，已经走了一步：吐出了第一个孢子球。
    fn spat_at(world: &World) -> (Player, Mobs) {
        let mut player = player_at_spawn(world);
        let mushroom = Mob::new(MobKind::Mushroom, player.feet() + Vec3::X * 2.0);
        let mut mobs = mobs_with(vec![mushroom]);
        step_alone(&mut mobs, world, &mut player);
        assert_eq!(mobs.spores.len(), 1);
        (player, mobs)
    }

    #[test]
    fn a_mushroom_next_to_the_player_spits_a_spore_that_hurts() {
        let world = world();
        let (mut player, mut mobs) = spat_at(&world);
        stand_with(&mut mobs, &mut player, &world, 60);
        // 1 秒里只吐了一个（每 3 秒一个），打中了：掉 3 点血，孢子球没了。
        assert_eq!(player.health().points(), 17);
        assert!(mobs.spores.is_empty());
    }

    #[test]
    fn a_spore_hit_pushes_the_player_away_from_the_mushroom() {
        let world = world();
        let (mut player, mut mobs) = spat_at(&world);
        let start = player.feet();
        stand_with(&mut mobs, &mut player, &world, 60);
        // 孢子球从 +X 飞过来，把玩家往 −X 推。
        assert!(player.feet().x < start.x - 0.05, "{}", player.feet());
    }

    #[test]
    fn turning_mobs_off_removes_the_spores() {
        let world = world();
        let (_, mut mobs) = spat_at(&world);
        mobs.toggle();
        assert!(mobs.spores.is_empty());
        assert!(mobs.vertices(1.0).is_empty());
    }

    #[test]
    fn flying_players_are_not_hit_by_spores() {
        let world = world();
        let (mut player, mut mobs) = spat_at(&world);
        crate::player::toggle_mode(&mut player, &world);
        // 走着的玩家十来步就被打中了（孢子球没了）；飞着的，孢子球从身上穿过去，还在飞。
        for _ in 0..15 {
            step_alone(&mut mobs, &world, &mut player);
        }
        assert_eq!(mobs.spores.len(), 1);
        assert_eq!(player.health().points(), 20);
    }

    #[test]
    fn spores_are_drawn_with_the_mobs() {
        let world = world();
        let (_, mobs) = spat_at(&world);
        assert_eq!(
            mobs.vertices(1.0).len(),
            model::MAX_VERTICES_PER_MOB + model::BOX_VERTICES
        );
    }

    #[test]
    fn a_mudling_hits_a_walking_player_for_2_and_pushes_them_away() {
        let world = world();
        let mut player = player_at_spawn(&world);
        let start = player.feet();
        let mut mobs = Mobs::new(1, Monsters::hills());
        mobs.list.push(mudling_near(&player, Vec3::X * 0.9));
        step_alone(&mut mobs, &world, &mut player);
        assert_eq!(player.health().points(), 18);
        for _ in 0..20 {
            crate::player::update(&mut player, &world, &STILL, 0.0, DT);
        }
        assert!(player.feet().x < start.x - 0.4, "{}", player.feet());
    }

    #[test]
    fn every_hit_of_a_chasing_mudling_pushes_the_player_the_same_way() {
        let world = world();
        let mut player = player_at_spawn(&world);
        let mut mobs = Mobs::new(1, Monsters::hills());
        mobs.list.push(mudling_near(&player, -Vec3::X * 6.0));
        // 每次挨打时"怪物 → 玩家"的水平方向（也就是这一下把人往哪推）。
        let mut pushes = Vec::new();
        for _ in 0..10 * 60 {
            let before = player.health().points();
            crate::player::update(&mut player, &world, &STILL, 0.0, DT);
            step_alone(&mut mobs, &world, &mut player);
            if player.health().points() < before {
                let mob = &mobs.list[0];
                pushes.push(horizontal(player.feet() - mob.feet()).normalize());
            }
            if pushes.len() == 3 {
                break;
            }
        }
        assert_eq!(pushes.len(), 3, "{pushes:?}");
        for push in &pushes {
            assert!(push.dot(pushes[0]) > 0.0, "{pushes:?}");
        }
    }

    #[test]
    fn a_hit_from_exactly_the_same_spot_pushes_along_the_mudling_s_facing() {
        let world = world();
        let mut player = player_at_spawn(&world);
        let start = player.feet();
        let mut mobs = Mobs::new(1, Monsters::hills());
        let mut mob = mudling_near(&player, Vec3::ZERO);
        mob.yaw = FRAC_PI_2; // 面朝 +X
        mobs.list.push(mob);
        step_alone(&mut mobs, &world, &mut player);
        assert_eq!(player.health().points(), 18);
        for _ in 0..20 {
            crate::player::update(&mut player, &world, &STILL, 0.0, DT);
        }
        assert!(player.feet().is_finite());
        assert!(player.feet().x > start.x, "{}", player.feet());
    }

    #[test]
    fn a_flying_player_is_neither_chased_nor_hit() {
        let world = world();
        let mut player = flying_player(&world);
        let mut mobs = Mobs::new(1, Monsters::hills());
        mobs.list.push(mudling_near(&player, Vec3::X * 0.9));
        for _ in 0..3 * 60 {
            step_alone(&mut mobs, &world, &mut player);
            assert!(!mobs.list[0].is_chasing());
        }
        assert_eq!(player.health().points(), 20);
    }

    #[test]
    fn a_dead_player_is_not_hit_and_respawning_clears_mobs_within_16_blocks() {
        let world = world();
        let mut player = player_at_spawn(&world);
        assert!(player.hurt(20, Vec3::ZERO, 0.0));
        assert!(player.health().is_dead());
        let mut mobs = Mobs::new(1, Monsters::hills());
        let thirty = player.feet() + Vec3::X * 30.0;
        mobs.list.push(mudling_near(&player, Vec3::X * 0.9));
        mobs.list.push(mudling_near(&player, Vec3::X * 10.0));
        mobs.list.push(mudling_near(&player, Vec3::X * 30.0));

        let within_16 = |mobs: &Mobs, player: &Player| {
            mobs.list
                .iter()
                .filter(|mob| horizontal_distance(mob.feet(), player.feet()) <= 16.0)
                .count()
        };
        let mut steps = 0;
        loop {
            // 和游戏里一样：点击发生在两个物理步之间，先请求复活，再走一步。
            player.request_respawn();
            crate::player::update(&mut player, &world, &STILL, 0.0, DT);
            step_alone(&mut mobs, &world, &mut player);
            if !player.health().is_dead() {
                break;
            }
            // 死着的时候：不追，也还没清场。
            assert!(
                mobs.list.iter().all(|mob| !mob.is_chasing()),
                "step {steps}"
            );
            assert_eq!(within_16(&mobs, &player), 2, "step {steps}");
            steps += 1;
            assert!(steps <= 2 * 60, "never respawned");
        }

        assert_eq!(player.health().points(), 20);
        assert_eq!(within_16(&mobs, &player), 0);
        assert!(
            mobs.list
                .iter()
                .any(|mob| horizontal_distance(mob.feet(), thirty) < 4.0)
        );
    }

    /// 出生点 +X 方向的两列和出生点一样高：泥巴人放在那里，眼睛稍微往下看就对着它的身体。
    fn kill_the_mudling_at(mobs: &mut Mobs, player: &Player) {
        let look = Vec3::new(1.0, -0.3, 0.0).normalize();
        for _ in 0..4 {
            assert_eq!(
                mobs.swing(0, player.eye(), look, SWORD_REACH, &mut Sword::default()),
                Swing::Hit { id: 0 }
            );
        }
        assert_eq!(mobs.list.last().map(|mob| mob.health), Some(0));
    }

    #[test]
    fn a_killed_mudling_falls_over_in_half_a_second_then_disappears() {
        let world = world();
        let mut player = player_at_spawn(&world);
        let mut mobs = Mobs::new(1, Monsters::hills());
        mobs.list.push(mudling_near(&player, Vec3::X * 2.0));
        kill_the_mudling_at(&mut mobs, &player);
        assert_eq!(kills_in(&mobs.pending), 1);
        let mut killed = 0;
        for step in 1..=31 {
            killed += kills_in(&step_alone(&mut mobs, &world, &mut player));
            if step == 15 {
                let pose = mobs.list[0].pose(1.0);
                assert!((pose.fall - 0.5).abs() < 0.05, "fall {}", pose.fall);
                assert!(pose.red);
            }
            if step == 29 {
                assert_eq!(mobs.count(), 1, "gone too early");
            }
        }
        assert_eq!(mobs.count(), 0);
        assert_eq!(killed, 1);
    }

    #[test]
    fn a_falling_mudling_neither_attacks_nor_chases() {
        let world = world();
        let mut player = player_at_spawn(&world);
        let mut mobs = Mobs::new(1, Monsters::hills());
        // 贴身：一下就能打到玩家。
        mobs.list.push(mudling_near(&player, Vec3::X * 0.9));
        kill_the_mudling_at(&mut mobs, &player);
        let mut distance = horizontal_distance(mobs.list[0].feet(), player.feet());
        for step in 0..25 {
            step_alone(&mut mobs, &world, &mut player);
            let mob = &mobs.list[0];
            let now = horizontal_distance(mob.feet(), player.feet());
            assert!(now >= distance - 1e-6, "step {step}: came closer");
            distance = now;
            assert_eq!(mob.pose(1.0).swing, 0.0);
        }
        assert_eq!(player.health().points(), 20);
    }
}
