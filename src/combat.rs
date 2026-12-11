//! 战斗用的纯函数：射线打盒子、剑能砍多远、剑的计时、拉弓的计时和箭的伤害。
//!
//! ## 射线和盒子求交：slab 方法
//!
//! 和坐标轴对齐的盒子，可以看成三对平行平面夹出来的三块"板"（slab）的公共部分：
//! x 在 min.x..max.x 之间的一块、y 的一块、z 的一块。射线 `origin + t · dir` 穿过每一块板
//! 都对应 t 的一段区间（进板、出板）；三段区间的**交集**就是射线在盒子里的那一段。
//!
//! ```text
//!            x 板
//!          │     │
//!   ───────┼─────┼─────── z 板的上沿
//!          │ ┌───┼──╱      射线先进 x 板（t₁），再进 z 板（t₂），
//!          │ │盒子│ ╱       先出 z 板（t₃）……
//!          │ └───┼╱         进盒子 = 最晚的"进"（max），出盒子 = 最早的"出"（min）。
//!   ───────┼────╱┼─────── z 板的下沿   max(进) ≤ min(出) 才真的穿过了盒子。
//!          │  ╱  │
//!          │╱    │
//!         ╱│     │
//! ```
//!
//! 再要求"出"不在身后（`min(出) ≥ 0`），盒子才在前面；进的那一刻在身后（起点在盒子里）时算 0。
//!
//! **方向某个分量是 0**（比如正对着 −Z 看，x、y 分量都是 0）：射线和这个轴的平面平行，
//! 永远进不了、也出不了这块板。不能照公式除：(min − origin) / 0 是 ±∞ 还好，
//! 起点正好在平面上时是 0 / 0 = NaN，比较全都变成 false，结果就乱了。
//! 所以单独处理：起点在这块板里（含边界），这个轴就不限制 t；在板外面，就永远碰不到。
//!
//! ## 爆炸
//!
//! 火药桶爆炸时，被炸的一方（玩家、别的怪物）按身体中心到爆炸中心的距离 d 受影响，
//! 离得越近越重，到 6 格正好变成 0：
//!
//! ```text
//!  伤害 = round(15 × (1 − d / 6))      d = 0 → 15，d = 3 → 7.5 → 8，d = 5.7 → 1
//!  击退 = 水平 12 × (1 − d / 6)，向上 6
//! ```
//!
//! 伤害四舍五入成 0（d > 5.8）就什么也不做，连击退也没有：和其他 0 点伤害一样（见 health.rs）。
//! 击退的方向只用水平分量：被炸的人在爆炸中心上面，也是"往外推、往上抛"，
//! 而不是被直直地按进地里。正好在中心正上方、或者就在中心时没有水平方向，只往上抛，不会算出 NaN。
//!
//! 闪白（`Flash`）也按距离：就在眼前时不透明度 0.8，16 格以外不闪，0.4 秒内淡完。
//!
//! ## 拉弓
//!
//! 弓只有两个状态：没在拉（`held` 是 `None`）、正在拉（记着拉了多久）。
//!
//! ```text
//!             按下左键 start()
//!   没在拉 ───────────────────→ 正在拉（held 从 0 往上涨）
//!     ↑                            │
//!     └── 松开 release() ──────────┤  射出一支箭，力度 d = min(held / 1 秒, 1)（只点了一下也射）
//!     └── 死了 / Esc / 失焦 / Q ───┘  cancel()：直接松掉，不射
//! ```
//!
//! 箭的伤害和击退都按 d 算：伤害 round(6 × d)，击退水平 5 × d、向上 3 × d。
//! 伤害至少 1 点：点一下的箭射中了也扣血。箭飞多快和 d 没关系（M9i，见 arrows.rs），
//! 所以拉多满只决定打得多疼、推得多远，不决定射到哪。
//!
//! M9f 时拉不到 0.1 秒（只是点了一下）不射，那时箭速是 40 × d，点一下的箭两格外就掉地上了。
//! M9i 起箭速不再跟着 d 变，点一下的箭也能射到准星那里，这条限制就去掉了：
//! 拿着弓时左键没有别的用处，不用担心误触。

use glam::{IVec3, Vec3};

use crate::collision::Aabb;

/// 剑最远能砍到多远（格），从眼睛量起。
pub const SWORD_REACH: f32 = 3.5;
/// 挥一下剑的动画多长（秒）。
const SWING_TIME: f32 = 0.25;
/// 砍中以后多久（秒）才能再造成伤害。
const ATTACK_COOLDOWN: f32 = 0.4;
/// 跳劈（M14b）：跳起来往下落的时候砍中，伤害乘这么多。
pub const CRIT: f32 = 1.5;
/// 爆炸把方块炸成空气的半径（格）：方块中心离爆炸中心不超过它的都炸掉。
pub const BLAST_RADIUS: f32 = 3.0;
/// 爆炸中心的伤害，离得越远越小。
const BLAST_DAMAGE: f32 = 15.0;
/// 爆炸的伤害和击退能到多远（格）：到这里正好减到 0。
const BLAST_REACH: f32 = 6.0;
/// 爆炸中心的水平击退（格/秒），和伤害一样随距离减小。
const BLAST_PUSH: f32 = 12.0;
/// 爆炸往上抛的速度（格/秒），不随距离变。
const BLAST_UP: f32 = 6.0;
/// 闪白：爆炸就在眼前时有多不透明。
const FLASH_PEAK: f32 = 0.8;
/// 闪白：玩家离爆炸多远以外就不闪了（格）。
const FLASH_RANGE: f32 = 16.0;
/// 闪白多久淡完（秒）。
const FLASH_TIME: f32 = 0.4;
/// 拉满弓要多久（秒）。
const FULL_DRAW: f32 = 1.0;
/// 拉满时一箭的伤害。
const ARROW_DAMAGE: f32 = 6.0;

/// 射线 `origin + t · dir` 进入 `aabb` 时的 t（`dir` 是单位向量时就是距离）。
/// 起点在盒子里面（含边界）时是 0；盒子在身后、或者碰不到时是 `None`。
/// 边界算碰到：正好擦着面、棱走也算打中。原理见模块注释。
pub fn ray_aabb(origin: Vec3, dir: Vec3, aabb: &Aabb) -> Option<f32> {
    let mut enter = f32::NEG_INFINITY;
    let mut exit = f32::INFINITY;
    for axis in 0..3 {
        let (min, max) = (aabb.min[axis], aabb.max[axis]);
        if dir[axis] == 0.0 {
            // 和这块板平行：在板里就不限制，在板外就永远碰不到。
            if origin[axis] < min || origin[axis] > max {
                return None;
            }
            continue;
        }
        let t_min = (min - origin[axis]) / dir[axis];
        let t_max = (max - origin[axis]) / dir[axis];
        // 方向是负的时，先碰到的是 max 那个平面。
        enter = enter.max(t_min.min(t_max));
        exit = exit.min(t_min.max(t_max));
    }
    (enter <= exit && exit >= 0.0).then_some(enter.max(0.0))
}

/// 剑这一下最远能砍到多远：3.5 格，但不能隔着准星对着的方块 `block` 砍（怪物要比它近）。
/// 方块的距离用同一个 `ray_aabb` 和那一格的单位立方体求。
pub fn sword_reach(eye: Vec3, look: Vec3, block: Option<IVec3>) -> f32 {
    let block_distance = block.and_then(|block| {
        let min = block.as_vec3();
        ray_aabb(
            eye,
            look,
            &Aabb {
                min,
                max: min + Vec3::ONE,
            },
        )
    });
    block_distance.map_or(SWORD_REACH, |distance| distance.min(SWORD_REACH))
}

/// 主机检查别人的剑时（M11d），眼睛离被砍的碰撞盒最远可以比剑的攻击距离多这么多（格）：
/// 他的位置是最近报来的，最多晚 0.05 秒，再加上怪物在主机上又走了一点。
const STRIKE_SLACK: f32 = 1.5;

/// 主机检查别人的剑够不够得着：眼睛 `eye`（他最近报来的位置）到被砍的碰撞盒 `body`
/// 不超过剑的攻击距离加 `STRIKE_SLACK`。查怪物（`Mobs::struck_by`）和查人（`pvp::check`）都用它。
pub(crate) fn within_sword_reach(eye: Vec3, body: &Aabb) -> bool {
    // 眼睛到碰撞盒的距离：把眼睛夹进盒子里，就是盒子上离它最近的点。
    // 眼睛是 NaN 时距离也是 NaN，比较是假的：不算。
    eye.distance(eye.clamp(body.min, body.max)) <= SWORD_REACH + STRIKE_SLACK
}

/// 剑的两个计时：挥砍动画、攻击冷却。
///
/// 两个是分开的：每次按左键都挥一下（动画从头开始），但只有**砍中**怪物才开始冷却。
/// 对着方块挖、对着空气挥，都不用等冷却。
#[derive(Default)]
pub struct Sword {
    /// 挥砍动画还剩多久（秒），0 表示没在挥。
    swing_left: f32,
    /// 还要冷却多久（秒）才能再造成伤害。
    cooldown: f32,
    /// 最近这一下是不是往下落的时候挥的（M14b 跳劈）：砍中了伤害乘 `CRIT`。
    falling: bool,
}

impl Sword {
    /// 按下左键：挥一下，动画从头开始。`falling`：挥的时候人正往下落（`Player::falling`）。
    pub fn swing(&mut self, falling: bool) {
        self.swing_left = SWING_TIME;
        self.falling = falling;
    }

    /// 最近这一下是跳劈（往下落的时候挥的）。
    pub fn falling(&self) -> bool {
        self.falling
    }

    /// 挥砍进度：刚按下是 0，挥完是 1；没在挥时是 `None`。
    pub fn progress(&self) -> Option<f32> {
        (self.swing_left > 0.0).then(|| 1.0 - self.swing_left / SWING_TIME)
    }

    /// 冷却好了，这一下能造成伤害。
    pub fn ready(&self) -> bool {
        self.cooldown <= 0.0
    }

    /// 砍中了怪物：开始冷却。
    pub fn struck(&mut self) {
        self.cooldown = ATTACK_COOLDOWN;
    }

    /// 过了 `dt` 秒。
    pub fn update(&mut self, dt: f32) {
        self.swing_left = (self.swing_left - dt).max(0.0);
        self.cooldown = (self.cooldown - dt).max(0.0);
    }
}

/// 右手拿的武器，按 Q 切换。开局拿剑。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Weapon {
    #[default]
    Sword,
    Bow,
}

impl Weapon {
    /// 剑 ↔ 弓。
    pub fn toggle(self) -> Weapon {
        match self {
            Weapon::Sword => Weapon::Bow,
            Weapon::Bow => Weapon::Sword,
        }
    }

    /// 日志里用的名字。
    pub fn name(self) -> &'static str {
        match self {
            Weapon::Sword => "sword",
            Weapon::Bow => "bow",
        }
    }
}

/// 弓：拉了多久（见模块注释"拉弓"）。
#[derive(Default)]
pub struct Bow {
    /// 正在拉时是拉了多久（秒）；没在拉时是 `None`。
    held: Option<f32>,
}

impl Bow {
    /// 按下左键：从头开始拉。
    pub fn start(&mut self) {
        self.held = Some(0.0);
    }

    /// 过了 `dt` 秒：正在拉的话，接着往后拉。
    pub fn update(&mut self, dt: f32) {
        if let Some(held) = &mut self.held {
            *held += dt;
        }
    }

    /// 拉弓的程度 d（0..=1，1 秒拉满）；没在拉时是 `None`。
    pub fn draw(&self) -> Option<f32> {
        self.held.map(|held| (held / FULL_DRAW).min(1.0))
    }

    /// 松开左键：不再拉，返回这一箭的 d（只点了一下也射，d 很小）；没在拉时返回 `None`。
    pub fn release(&mut self) -> Option<f32> {
        let draw = self.draw();
        self.held = None;
        draw
    }

    /// 直接松掉，不射箭。
    pub fn cancel(&mut self) {
        self.held = None;
    }
}

/// 网络上来的拉弓程度（M11d 别人射中了怪物、M11e 别人射了一箭）：不是有限的数不要（`None`）；
/// 拉得比满还满的按拉满算，比 0 还小的按 0 算。
pub fn draw_from_net(draw: f32) -> Option<f32> {
    draw.is_finite().then(|| draw.clamp(0.0, 1.0))
}

/// 跳劈的伤害（M14b）：平常的 `damage` 乘 1.5，四舍五入成整数点（5 → 8，1 → 2）。
pub fn crit_damage(damage: u32) -> u32 {
    (damage as f32 * CRIT).round() as u32
}

/// 力度 d 的一箭扣多少血：round(6 × d)，至少 1 点（点一下的箭射中了也扣血）。
pub fn arrow_damage(draw: f32) -> u32 {
    (ARROW_DAMAGE * draw).round().max(1.0) as u32
}

/// 一次爆炸对被炸的一方的效果：扣多少血，水平往哪推多快（格/秒），往上抛多快（格/秒）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blast {
    pub damage: u32,
    pub push: Vec3,
    pub up: f32,
}

/// 中心在 `center` 的爆炸对身体中心在 `target` 的一方的效果（公式见模块注释）。
/// 伤害四舍五入成 0（离得太远）时是 `None`。
pub fn blast(center: Vec3, target: Vec3) -> Option<Blast> {
    let offset = target - center;
    // 1 − d / 6：中心是 1，6 格处是 0，再远是负的。
    let falloff = 1.0 - offset.length() / BLAST_REACH;
    let damage = (BLAST_DAMAGE * falloff).round();
    if damage < 1.0 {
        return None;
    }
    Some(Blast {
        damage: damage as u32,
        push: offset.with_y(0.0).normalize_or_zero() * BLAST_PUSH * falloff,
        up: BLAST_UP,
    })
}

/// 爆炸时屏幕闪白：盖一层白色，越近越亮，`FLASH_TIME` 秒内线性淡完（和受伤闪红一样）。
/// 刚建好时不闪。
#[derive(Default)]
pub struct Flash {
    /// 这一次闪白一开始有多不透明。
    peak: f32,
    /// 这一次闪白开始了多久（秒）。
    age: f32,
}

impl Flash {
    /// 离玩家 `distance` 格的地方炸了一下。比现在还暗的新闪白不换上去：
    /// 两次爆炸挨得很近时，远的那一下不会把近的那一下的白光"调暗"。
    pub fn start(&mut self, distance: f32) {
        let peak = FLASH_PEAK * (1.0 - distance / FLASH_RANGE);
        if peak > 0.0 && peak >= self.opacity() {
            self.peak = peak;
            self.age = 0.0;
        }
    }

    /// 过了 `dt` 秒。
    pub fn update(&mut self, dt: f32) {
        self.age += dt;
    }

    /// 现在盖在屏幕上的白色有多不透明（0 就是不闪）。
    pub fn opacity(&self) -> f32 {
        if self.age >= FLASH_TIME {
            0.0
        } else {
            self.peak * (1.0 - self.age / FLASH_TIME)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 脚底在原点、1 格宽 1 格高的盒子：(−0.5, 0, −0.5)..(0.5, 1, 0.5)。
    fn unit() -> Aabb {
        Aabb {
            min: Vec3::new(-0.5, 0.0, -0.5),
            max: Vec3::new(0.5, 1.0, 0.5),
        }
    }

    fn close(a: Option<f32>, b: f32, eps: f32) -> bool {
        a.is_some_and(|a| (a - b).abs() < eps)
    }

    #[test]
    fn a_ray_straight_at_a_box_enters_at_its_near_face() {
        let hit = ray_aabb(Vec3::new(0.0, 0.5, 5.0), Vec3::NEG_Z, &unit());
        assert!(close(hit, 4.5, 1e-5), "{hit:?}");
        let hit = ray_aabb(Vec3::new(0.0, 0.5, -5.0), Vec3::Z, &unit());
        assert!(close(hit, 4.5, 1e-5), "{hit:?}");
    }

    #[test]
    fn a_ray_grazing_the_edge_hits_and_one_just_outside_misses() {
        // 正好贴着 x = 0.5 那个面走：边界算碰到。
        let hit = ray_aabb(Vec3::new(0.5, 0.5, 5.0), Vec3::NEG_Z, &unit());
        assert!(close(hit, 4.5, 1e-5), "{hit:?}");
        assert_eq!(
            ray_aabb(Vec3::new(0.51, 0.5, 5.0), Vec3::NEG_Z, &unit()),
            None
        );
        // 斜着擦过 (−0.5, ·, 0.5) 那条竖着的棱。
        let dir = Vec3::new(1.0, 0.0, -1.0).normalize();
        let hit = ray_aabb(Vec3::new(-1.5, 0.5, 1.5), dir, &unit());
        assert!(close(hit, 2f32.sqrt(), 1e-4), "{hit:?}");
    }

    #[test]
    fn a_box_behind_the_ray_is_missed() {
        assert_eq!(ray_aabb(Vec3::new(0.0, 0.5, 5.0), Vec3::Z, &unit()), None);
    }

    #[test]
    fn a_direction_with_zero_components_hits_inside_the_slab_and_misses_outside() {
        // 往正下方看：x、z 分量都是 0。
        let hit = ray_aabb(Vec3::new(0.2, 3.0, 0.2), Vec3::NEG_Y, &unit());
        assert!(close(hit, 2.0, 1e-5), "{hit:?}");
        assert_eq!(
            ray_aabb(Vec3::new(0.7, 3.0, 0.2), Vec3::NEG_Y, &unit()),
            None
        );
    }

    #[test]
    fn a_ray_starting_inside_a_box_hits_at_zero() {
        let inside = Vec3::new(0.0, 0.5, 0.0);
        for dir in [Vec3::X, Vec3::NEG_Y, Vec3::new(0.3, -0.4, 0.5).normalize()] {
            assert_eq!(ray_aabb(inside, dir, &unit()), Some(0.0));
        }
    }

    #[test]
    fn the_sword_reaches_3_5_blocks_or_up_to_the_targeted_block() {
        let eye = Vec3::new(0.5, 0.5, 0.5);
        assert_eq!(sword_reach(eye, Vec3::NEG_Z, None), SWORD_REACH);
        assert_eq!(SWORD_REACH, 3.5);
        // 方块 (0, 0, −2) 占 z −2..−1，近面在 z = −1：离眼睛 1.5。
        let near = sword_reach(eye, Vec3::NEG_Z, Some(IVec3::new(0, 0, -2)));
        assert!((near - 1.5).abs() < 1e-5, "{near}");
        let far = sword_reach(eye, Vec3::NEG_Z, Some(IVec3::new(0, 0, -6)));
        assert_eq!(far, SWORD_REACH);
    }

    /// 跳劈（M14b）：伤害 1.5 倍，四舍五入成整数点。
    #[test]
    fn a_falling_hit_does_half_as_much_again() {
        assert_eq!(CRIT, 1.5);
        assert_eq!(crit_damage(5), 8);
        assert_eq!(crit_damage(1), 2);
        assert_eq!(crit_damage(0), 0);
    }

    /// 剑记着这一下是不是往下掉的时候挥的（M14b）。
    #[test]
    fn the_sword_remembers_a_falling_swing() {
        let mut sword = Sword::default();
        assert!(!sword.falling());
        sword.swing(true);
        assert!(sword.falling());
        sword.swing(false);
        assert!(!sword.falling());
    }

    #[test]
    fn a_swing_lasts_a_quarter_second() {
        let mut sword = Sword::default();
        assert_eq!(sword.progress(), None);
        sword.swing(false);
        assert_eq!(sword.progress(), Some(0.0));
        sword.update(0.125);
        assert!(close(sword.progress(), 0.5, 1e-5), "{:?}", sword.progress());
        sword.update(0.13);
        assert_eq!(sword.progress(), None);
    }

    #[test]
    fn clicking_again_mid_swing_restarts_the_swing() {
        let mut sword = Sword::default();
        sword.swing(false);
        sword.update(0.2);
        sword.swing(false);
        assert_eq!(sword.progress(), Some(0.0));
    }

    #[test]
    fn swinging_at_nothing_starts_no_cooldown() {
        let mut sword = Sword::default();
        sword.swing(false);
        assert!(sword.ready());
    }

    #[test]
    fn the_sword_is_ready_again_0_4_s_after_a_hit() {
        let mut sword = Sword::default();
        sword.struck();
        assert!(!sword.ready());
        sword.update(0.39);
        assert!(!sword.ready());
        sword.update(0.02);
        assert!(sword.ready());
    }

    // ---- 爆炸 ----

    /// 爆炸中心。
    const C: Vec3 = Vec3::new(0.0, 64.0, 0.0);

    fn damage_at(offset: Vec3) -> Option<u32> {
        blast(C, C + offset).map(|blast| blast.damage)
    }

    #[test]
    fn a_blast_hurts_15_at_its_centre_and_less_further_out() {
        assert_eq!(damage_at(Vec3::ZERO), Some(15));
        assert_eq!(damage_at(Vec3::X * 1.5), Some(11)); // 11.25
        assert_eq!(damage_at(Vec3::X * 3.0), Some(8)); // 7.5 四舍五入
        assert_eq!(damage_at(Vec3::X * 5.7), Some(1)); // 0.75
    }

    #[test]
    fn a_blast_does_nothing_from_5_8_blocks_on() {
        for d in [5.9, 6.0, 10.0] {
            assert_eq!(blast(C, C + Vec3::X * d), None, "{d}");
        }
    }

    #[test]
    fn a_blast_pushes_away_from_its_centre_horizontally_and_6_up() {
        let side = blast(C, C + Vec3::X * 3.0).unwrap();
        assert!(
            side.push.abs_diff_eq(Vec3::new(6.0, 0.0, 0.0), 1e-5),
            "{side:?}"
        );
        assert_eq!(side.up, 6.0);
        let below = blast(C, C + Vec3::new(0.0, 1.0, -2.0)).unwrap();
        assert_eq!((below.push.x, below.push.y), (0.0, 0.0), "{below:?}");
        let expected = 12.0 * (1.0 - 5f32.sqrt() / 6.0);
        assert!((below.push.z + expected).abs() < 1e-4, "{below:?}");
    }

    #[test]
    fn a_blast_from_straight_below_only_pushes_up() {
        let above = blast(C, C + Vec3::Y * 2.0).unwrap();
        assert_eq!(above.damage, 10);
        assert_eq!(above.push, Vec3::ZERO);
        assert_eq!(above.up, 6.0);
        assert_eq!(blast(C, C).unwrap().push, Vec3::ZERO);
    }

    fn flash_at(distance: f32) -> Flash {
        let mut flash = Flash::default();
        flash.start(distance);
        flash
    }

    #[test]
    fn a_flash_starts_brighter_when_nearer_and_fades_in_0_4_s() {
        assert_eq!(Flash::default().opacity(), 0.0);
        assert!((flash_at(0.0).opacity() - 0.8).abs() < 1e-6);
        assert!((flash_at(8.0).opacity() - 0.4).abs() < 1e-6);
        assert_eq!(flash_at(16.0).opacity(), 0.0);
        assert_eq!(flash_at(20.0).opacity(), 0.0);
        let mut flash = flash_at(0.0);
        flash.update(0.2);
        assert!((flash.opacity() - 0.4).abs() < 1e-5, "{}", flash.opacity());
        flash.update(0.2);
        assert_eq!(flash.opacity(), 0.0);
    }

    #[test]
    fn a_weaker_flash_does_not_dim_a_brighter_one() {
        let mut flash = flash_at(0.0);
        flash.start(12.0);
        assert!((flash.opacity() - 0.8).abs() < 1e-6);
        let mut flash = flash_at(8.0);
        flash.update(0.3);
        flash.start(8.0);
        assert!((flash.opacity() - 0.4).abs() < 1e-6);
    }

    // ---- 弓 ----

    #[test]
    fn the_game_starts_with_the_sword_and_q_alternates_with_the_bow() {
        assert_eq!(Weapon::default(), Weapon::Sword);
        assert_eq!(Weapon::Sword.toggle(), Weapon::Bow);
        assert_eq!(Weapon::Sword.toggle().toggle(), Weapon::Sword);
        assert_eq!(Weapon::Sword.name(), "sword");
        assert_eq!(Weapon::Bow.name(), "bow");
    }

    fn drawn_for(seconds: f32) -> Bow {
        let mut bow = Bow::default();
        bow.start();
        bow.update(seconds);
        bow
    }

    #[test]
    fn a_bow_draws_fully_in_one_second() {
        let mut bow = Bow::default();
        assert_eq!(bow.draw(), None);
        // 没在拉的时候，时间过去也不会自己拉起来。
        bow.update(1.0);
        assert_eq!(bow.draw(), None);
        bow.start();
        assert_eq!(bow.draw(), Some(0.0));
        bow.update(0.5);
        assert_eq!(bow.draw(), Some(0.5));
        bow.update(0.7);
        assert_eq!(bow.draw(), Some(1.0));
    }

    #[test]
    fn releasing_shoots_at_the_current_draw_and_stops_drawing() {
        let mut bow = drawn_for(0.6);
        assert!(close(bow.release(), 0.6, 1e-6));
        assert_eq!(bow.draw(), None);
        assert_eq!(bow.release(), None);
    }

    #[test]
    fn a_quick_tap_still_shoots() {
        assert!(close(drawn_for(0.03).release(), 0.03, 1e-6));
    }

    #[test]
    fn a_click_with_no_time_in_between_still_shoots() {
        let mut bow = Bow::default();
        bow.start();
        assert_eq!(bow.release(), Some(0.0));
        assert_eq!(arrow_damage(0.0), 1);
    }

    #[test]
    fn releasing_without_drawing_shoots_nothing() {
        assert_eq!(Bow::default().release(), None);
    }

    #[test]
    fn every_release_after_a_start_shoots_once() {
        let mut bow = Bow::default();
        for _ in 0..4 {
            bow.start();
            bow.update(0.12);
            assert!(close(bow.release(), 0.12, 1e-6));
            assert_eq!(bow.release(), None);
        }
    }

    #[test]
    fn cancelling_drops_the_draw_without_a_shot() {
        let mut bow = drawn_for(0.8);
        bow.cancel();
        assert_eq!(bow.draw(), None);
        assert_eq!(bow.release(), None);
    }

    #[test]
    fn a_full_draw_arrow_does_6_and_even_a_tap_does_1() {
        let damage = [1.0, 0.75, 0.5, 0.25, 0.1, 0.03, 0.0].map(arrow_damage);
        assert_eq!(damage, [6, 5, 3, 2, 1, 1, 1]);
    }
}
