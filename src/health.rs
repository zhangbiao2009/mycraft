//! 生命值：受伤、无敌时间、自然回血、死亡和复活的计时，以及摔伤的公式。
//!
//! 这里只有数字和计时，不管伤害从哪里来（摔下来、以后的怪物和爆炸），也不管怎么画
//! （心和闪红在 `renderer/hud.rs`）。
//!
//! ## 为什么要无敌时间
//!
//! 伤害是在物理步里算的，一秒 60 步。如果一下伤害（比如怪物挥一拳）在接下来的几步里
//! 一直满足"打中了"的条件，不加限制的话每一步都会扣一次血，一拳就能打掉好几颗心。
//! 所以受伤以后的 0.5 秒里不再受伤，同一下伤害只算一次。
//! 无敌时间里被打不会延长无敌时间：否则一直被打就一直无敌，反而永远不掉血。
//!
//! ## 固定步长里怎么计时
//!
//! 物理每一步过 `dt` = 1/60 秒（见 timestep.rs）。计时器就是一个累加的数：每一步加上 `dt`，
//! 到了就触发。不用 `Instant`（真实时间）：卡顿的时候物理最多补 5 步，多出来的时间被丢掉，
//! 游戏会"慢一下"；计时器跟着物理走，回血、复活也跟着慢一下，和画面里看到的一致。
//! 测试也因此能一步一步地推时间，结果完全确定。
//!
//! ```text
//!  受伤         0.3 s       0.5 s                    5 s           6 s     7 s
//!   │───闪红淡出──│            │                        │             │       │
//!   │───────无敌─────────────│                        │──攒 1 秒───+1 点──+1 点 …
//! ```

/// 满血是多少点。
pub const MAX_HEALTH: u32 = 20;
/// 屏幕上画几颗心：每颗代表 2 点。
pub const HEART_COUNT: usize = (MAX_HEALTH / 2) as usize;

/// 受伤以后多久之内不再受伤，单位：秒。
const INVULNERABLE_TIME: f32 = 0.5;
/// 受伤时屏幕闪红多久（从最红淡到没有），单位：秒。
const HURT_FLASH_TIME: f32 = 0.3;
/// 刚受伤那一刻，盖在屏幕上的红色有多不透明（0 完全透明，1 完全盖住）。
const HURT_FLASH_OPACITY: f32 = 0.35;
/// 死了以后，盖在屏幕上的红色有多不透明。
const DEATH_OPACITY: f32 = 0.45;
/// 最后一次受伤以后，过多久开始回血，单位：秒。
const REGEN_DELAY: f32 = 5.0;
/// 开始回血以后，每过多久回 1 点，单位：秒。
const REGEN_INTERVAL: f32 = 1.0;
/// 死了以后过多久才能点击复活，单位：秒。这之前的点击不算：
/// 正挥着剑被打死时，手还在连点，不能一下就跳过死亡画面。
const RESPAWN_DELAY: f32 = 1.0;
/// 死亡画面上鼠标的左键一亮一暗的周期，单位：秒。前一半亮，后一半暗
/// （和火药桶闪白的写法一样，见 mobs/mob.rs 的 `FLASH_PERIOD`）。
const BLINK_PERIOD: f32 = 1.0;
/// 落差不超过这么多格就不掉血。
const SAFE_FALL: f32 = 3.0;
/// 算摔伤时留的余量，单位：格（见 `fall_damage`）。
const FALL_TOLERANCE: f32 = 0.01;

/// 从 `height` 格高的地方掉下来（落差）掉多少点血。
///
/// 超过 3 格的部分，每格 1 点，不足 1 格按 1 格算（向上取整）：落差 4 格掉 1 点，10 格掉 7 点，
/// 23 格掉 20 点，正好摔死。
///
/// 为什么减掉一点余量再取整：落地时脚停在方块顶面上方一点点（碰撞留的间隙 `SKIN`，0.001 格），
/// 从 74 掉到 64 算出来的落差是 9.999 而不是 10；反过来也可能是 10.001。
/// 直接向上取整的话，10.001 − 3 = 7.001 会变成 8 点，"整数落差"会因为浮点误差多掉 1 点。
/// 先减掉 0.01 再取整，误差就被吃掉了。
///
/// 落差是负数（落到了更高的地方）或者 NaN 时都是 0：`max(0.0)` 把负数变成 0，
/// `as u32` 把 NaN 变成 0。
pub fn fall_damage(height: f32) -> u32 {
    (height - SAFE_FALL - FALL_TOLERANCE).ceil().max(0.0) as u32
}

/// 一颗心的样子。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heart {
    /// 2 点都在。
    Full,
    /// 只剩 1 点。
    Half,
    /// 0 点。
    Empty,
}

/// 死亡画面上要画什么（不写字，全是像素画，见 renderer/hud.rs）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeathScreen {
    /// 活着：什么也不画。
    Hidden,
    /// 刚死不到 `RESPAWN_DELAY` 秒：只有碎掉的心。
    Heart,
    /// 可以点击复活了：碎掉的心，下面一个鼠标，左键亮或暗（提示"点一下"）。
    Click { lit: bool },
}

/// 生命值，以及和它有关的几个计时器。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Health {
    /// 还剩多少点，0..=`MAX_HEALTH`。0 就是死了。
    points: u32,
    /// 离最后一次受伤过了多少秒。闪红、无敌、回血、复活都看它。
    /// 从来没受过伤时是无穷大：不闪红、不无敌，满血也用不着回血。
    since_damage: f32,
    /// 开始回血以后攒了多少秒，攒满 `REGEN_INTERVAL` 回 1 点。
    regen_timer: f32,
}

impl Default for Health {
    /// 满血，从来没受过伤。
    fn default() -> Health {
        Health {
            points: MAX_HEALTH,
            since_damage: f32::INFINITY,
            regen_timer: 0.0,
        }
    }
}

impl Health {
    pub fn points(&self) -> u32 {
        self.points
    }

    pub fn is_dead(&self) -> bool {
        self.points == 0
    }

    /// 受到 `amount` 点伤害。
    ///
    /// 这三种情况什么也不做（连计时器都不动）：
    /// - 已经死了：死人不会再受伤；
    /// - `amount` 是 0：站在地上时每一步都会算一次"落差 0 的摔伤"，
    ///   它不能闪红、不能触发无敌，也不能把回血的计时清零，否则永远不回血；
    /// - 还在无敌时间里：同一下伤害只算一次，并且不延长无敌时间。
    ///
    /// 伤害比剩下的血多时扣到 0 为止（`saturating_sub`，不会溢出成一个很大的数）。
    ///
    /// 返回这次伤害有没有生效（真的扣了血）。被怪物打时，生效了才击退（见 `Player::hurt`）。
    pub fn damage(&mut self, amount: u32) -> bool {
        if self.is_dead() || amount == 0 || self.since_damage < INVULNERABLE_TIME {
            return false;
        }
        self.points = self.points.saturating_sub(amount);
        self.since_damage = 0.0;
        self.regen_timer = 0.0;
        true
    }

    /// 过了 `dt` 秒（一个物理步）。活着、没满、并且离最后一次受伤已经 `REGEN_DELAY` 秒时，
    /// 每攒满 `REGEN_INTERVAL` 秒回 1 点。死了不回血：回血会把人"救活"，跳过复活。
    pub fn tick(&mut self, dt: f32) {
        self.since_damage += dt;
        if self.is_dead() || self.points >= MAX_HEALTH || self.since_damage < REGEN_DELAY {
            return;
        }
        self.regen_timer += dt;
        if self.regen_timer >= REGEN_INTERVAL {
            self.regen_timer -= REGEN_INTERVAL;
            self.points += 1;
        }
    }

    /// 死了至少 `RESPAWN_DELAY` 秒，点一下就能复活了。致命的那一下也是"最后一次受伤"，
    /// 所以 `since_damage` 就是死了多久。不点就一直死着：死亡画面停在那里等玩家。
    pub fn can_respawn(&self) -> bool {
        self.is_dead() && self.since_damage >= RESPAWN_DELAY
    }

    /// 这一刻的死亡画面：死了不到 `RESPAWN_DELAY` 秒只有心；之后加上鼠标，
    /// 左键每 `BLINK_PERIOD` 秒亮、暗各一次，鼠标刚出现时是亮的。
    pub fn death_screen(&self) -> DeathScreen {
        if !self.is_dead() {
            DeathScreen::Hidden
        } else if !self.can_respawn() {
            DeathScreen::Heart
        } else {
            let t = self.since_damage - RESPAWN_DELAY;
            DeathScreen::Click {
                lit: t % BLINK_PERIOD < BLINK_PERIOD / 2.0,
            }
        }
    }

    /// 盖在屏幕上的红色有多不透明：死了一直是 `DEATH_OPACITY`；
    /// 刚受伤时是 `HURT_FLASH_OPACITY`，在 `HURT_FLASH_TIME` 秒内线性地淡到 0。
    pub fn screen_tint(&self) -> f32 {
        if self.is_dead() {
            DEATH_OPACITY
        } else if self.since_damage < HURT_FLASH_TIME {
            HURT_FLASH_OPACITY * (1.0 - self.since_damage / HURT_FLASH_TIME)
        } else {
            0.0
        }
    }

    /// 10 颗心各是满、半还是空。第 i 颗（从 0 数）管第 2i + 1、2i + 2 这两点。
    pub fn hearts(&self) -> [Heart; HEART_COUNT] {
        std::array::from_fn(|i| {
            let full_at = 2 * i as u32 + 2;
            if self.points >= full_at {
                Heart::Full
            } else if self.points + 1 == full_at {
                Heart::Half
            } else {
                Heart::Empty
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = crate::timestep::PHYSICS_DT;

    /// 让时间过去大约 `seconds` 秒（按 1/60 秒一步）。
    fn wait(health: &mut Health, seconds: f32) {
        for _ in 0..(seconds / DT).round() as usize {
            health.tick(DT);
        }
    }

    #[test]
    fn falls_up_to_three_blocks_cost_nothing_and_each_block_beyond_costs_one_point() {
        assert_eq!(fall_damage(-5.0), 0);
        assert_eq!(fall_damage(0.0), 0);
        assert_eq!(fall_damage(3.0), 0);
        assert_eq!(fall_damage(3.02), 1);
        assert_eq!(fall_damage(4.0), 1);
        assert_eq!(fall_damage(4.5), 2);
        assert_eq!(fall_damage(10.0), 7);
        assert_eq!(fall_damage(23.0), 20);
    }

    /// 落地时脚停在方块顶面上方 SKIN（0.001）处，落差会差一点点。
    #[test]
    fn float_error_on_a_whole_number_fall_does_not_cost_an_extra_point() {
        assert_eq!(fall_damage(3.005), 0);
        assert_eq!(fall_damage(4.001), 1);
        assert_eq!(fall_damage(9.999), 7);
        assert_eq!(fall_damage(10.001), 7);
    }

    #[test]
    fn a_new_health_is_full_with_ten_full_hearts_and_no_tint() {
        let health = Health::default();
        assert_eq!(health.points(), 20);
        assert!(!health.is_dead());
        assert_eq!(health.hearts(), [Heart::Full; HEART_COUNT]);
        assert_eq!(health.screen_tint(), 0.0);
    }

    #[test]
    fn hearts_show_two_points_each_with_a_half_heart_for_an_odd_point() {
        let mut health = Health::default();
        health.damage(7); // 剩 13：6 颗满、1 颗半、3 颗空
        let mut expected = [Heart::Empty; HEART_COUNT];
        expected[..6].fill(Heart::Full);
        expected[6] = Heart::Half;
        assert_eq!(health.hearts(), expected);
    }

    #[test]
    fn damage_flashes_red_and_the_flash_fades_within_0_3_seconds() {
        let mut health = Health::default();
        health.damage(3);
        assert_eq!(health.points(), 17);
        assert!((health.screen_tint() - 0.35).abs() < 1e-6);
        wait(&mut health, 0.15);
        assert!((health.screen_tint() - 0.175).abs() < 0.01);
        wait(&mut health, 0.2);
        assert_eq!(health.screen_tint(), 0.0);
    }

    #[test]
    fn damage_during_invulnerability_is_ignored_and_does_not_extend_it() {
        let mut health = Health::default();
        health.damage(5);
        wait(&mut health, 0.2);
        health.damage(5); // 无敌中：不扣血
        wait(&mut health, 0.2);
        health.damage(5); // 还在无敌中（离第一次 0.4 秒）
        assert_eq!(health.points(), 15);
        wait(&mut health, 0.2); // 离第一次 0.6 秒：如果第二、三次延长了无敌，这里还扣不了
        health.damage(5);
        assert_eq!(health.points(), 10);
    }

    #[test]
    fn zero_damage_changes_nothing() {
        let mut health = Health::default();
        health.damage(4);
        wait(&mut health, 5.5);
        let before = health;
        health.damage(0);
        assert_eq!(health, before);
        // 回血照常：受伤后第 6 秒回第 1 点
        wait(&mut health, 0.6);
        assert_eq!(health.points(), 17);
    }

    #[test]
    fn health_comes_back_one_point_per_second_starting_six_seconds_after_the_last_damage() {
        let mut health = Health::default();
        health.damage(10);
        wait(&mut health, 5.9);
        assert_eq!(health.points(), 10);
        wait(&mut health, 0.2); // 6.1 秒
        assert_eq!(health.points(), 11);
        wait(&mut health, 3.0); // 9.1 秒：第 6、7、8、9 秒各 1 点
        assert_eq!(health.points(), 14);
        wait(&mut health, 30.0);
        assert_eq!(health.points(), 20);
    }

    #[test]
    fn new_damage_restarts_the_wait_before_regeneration() {
        let mut health = Health::default();
        health.damage(10);
        wait(&mut health, 5.5); // 回血计时已经攒了 0.5 秒
        health.damage(2);
        // 离第二次受伤 5.6 秒：第一点要到 6 秒才回。
        // 如果第二次受伤没把攒的 0.5 秒清零，这里已经回了 1 点。
        wait(&mut health, 5.6);
        assert_eq!(health.points(), 8);
    }

    #[test]
    fn damage_beyond_the_remaining_points_stops_at_zero_and_kills() {
        let mut health = Health::default();
        health.damage(25);
        assert_eq!(health.points(), 0);
        assert!(health.is_dead());
        assert_eq!(health.hearts(), [Heart::Empty; HEART_COUNT]);
    }

    #[test]
    fn a_dead_player_does_not_regenerate_or_take_more_damage() {
        let mut health = Health::default();
        health.damage(20);
        wait(&mut health, 10.0);
        health.damage(1);
        assert_eq!(health.points(), 0);
    }

    #[test]
    fn a_dead_player_can_respawn_after_one_second_and_stays_dead_until_then() {
        let mut health = Health::default();
        health.damage(20);
        wait(&mut health, 0.9);
        assert!(!health.can_respawn());
        wait(&mut health, 0.2);
        assert!(health.can_respawn());
        wait(&mut health, 60.0);
        assert!(health.is_dead() && health.can_respawn());
        assert!((health.screen_tint() - 0.45).abs() < 1e-6);
    }

    #[test]
    fn a_living_player_can_never_respawn() {
        let mut health = Health::default();
        health.damage(19);
        wait(&mut health, 10.0);
        assert!(!health.can_respawn());
    }

    #[test]
    fn the_death_screen_shows_the_heart_then_a_mouse_whose_button_blinks() {
        let mut health = Health::default();
        assert_eq!(health.death_screen(), DeathScreen::Hidden);
        health.damage(20);
        wait(&mut health, 0.5);
        assert_eq!(health.death_screen(), DeathScreen::Heart);
        for (at, lit) in [(1.1, true), (1.6, false), (2.1, true), (2.6, false)] {
            let mut h = health;
            wait(&mut h, at - 0.5);
            assert_eq!(h.death_screen(), DeathScreen::Click { lit }, "at {at} s");
        }
    }

    #[test]
    fn damage_reports_whether_it_took_effect() {
        let mut health = Health::default();
        assert!(health.damage(2));
        assert!(!health.damage(2));
        wait(&mut health, 1.0);
        assert!(!health.damage(0));
        assert!(health.damage(20));
        wait(&mut health, 1.0);
        assert!(!health.damage(1));
    }
}
