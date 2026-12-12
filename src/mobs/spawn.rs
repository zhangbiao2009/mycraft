//! 出怪和消失：地图定的出怪设置（`Monsters`：到处乱出 `Roaming`、刷怪点 `Nest`、按权重选种类 `Weights`），
//! 每一步给谁出怪、在哪一列出（规则见 mobs/mod.rs 的模块注释"出怪"、"刷怪点"、"按权重随机"）。

use std::f32::consts::TAU;

use glam::{IVec2, IVec3, Vec3};

use super::{Mob, MobKind, Mobs, Target, horizontal};
use crate::camera::heading;
use crate::player;
use crate::rng::Rng;
use crate::world::World;
use crate::world::block::Block;

/// 每隔多久（秒）试一次生成。
const SPAWN_INTERVAL: f32 = 2.0;
/// 生成点离玩家的水平距离范围（格）：太近会凭空出现在眼前，太远还没走过来就被移除了。
const SPAWN_MIN: f32 = 20.0;
const SPAWN_MAX: f32 = 36.0;
/// 离玩家水平超过这么远（格）就移除。
const DESPAWN_DISTANCE: f32 = 80.0;
/// 刷怪点水平这么多格以内有人时不出怪（不在人脸上冒出来）。
const NEST_CLEAR: f32 = 4.0;

/// 三种怪物各占多少（按权重随机，见 mobs 的模块注释"按权重随机"）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weights {
    pub mudling: f32,
    pub keg: f32,
    pub mushroom: f32,
}

impl Weights {
    /// 只出 `kind` 这一种。
    pub fn only(kind: MobKind) -> Weights {
        let one = |k| if k == kind { 1.0 } else { 0.0 };
        Weights {
            mudling: one(MobKind::Mudling),
            keg: one(MobKind::Keg),
            mushroom: one(MobKind::Mushroom),
        }
    }

    /// 按权重选一种：`r` 是 0..1 的随机数。把 0..1 按权重切成三段，依次是泥巴人、火药桶、紫蘑菇。
    pub fn pick(&self, r: f32) -> MobKind {
        let x = r * (self.mudling + self.keg + self.mushroom);
        if x < self.mudling {
            MobKind::Mudling
        } else if x < self.mudling + self.keg {
            MobKind::Keg
        } else {
            MobKind::Mushroom
        }
    }
}

/// 到处乱出：每 2 秒给每个人试一次，他周围 80 格以内不到 `max_near` 个，就在 20–36 格外找一列生成。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Roaming {
    pub max_near: usize,
    pub weights: Weights,
}

/// 刷怪点：地图上固定的一列（见 spec「地图里的怪物」）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Nest {
    /// 哪一列 (x, z)：怪出在这一列最高的方块上面、这一格的中心。
    pub column: IVec2,
    pub weights: Weights,
    /// 它出的、还在的怪最多几个。
    pub max_alive: usize,
    /// 醒着时每过几秒试一次。
    pub every: f32,
    /// 有活着的人在它水平这么多格以内时醒着；它出的怪也从这么远开始追人。
    pub wake: f32,
}

/// 地图里的怪物。
#[derive(Clone, Debug, PartialEq)]
pub struct Monsters {
    /// 到处乱出；`None` 就是不乱出。
    pub roaming: Option<Roaming>,
    /// 刷怪点，按这个顺序试。
    pub nests: Vec<Nest>,
    /// 有人复活时，清掉复活点水平这么多格以内的怪物。
    pub respawn_clear: f32,
}

impl Monsters {
    /// 原来的规则（`hills` 用）：到处乱出，每人周围最多 10 个，泥巴人 : 火药桶 : 紫蘑菇 = 3 : 1 : 1；
    /// 没有刷怪点；复活清 16 格。
    pub fn hills() -> Monsters {
        Monsters {
            roaming: Some(Roaming {
                max_near: 10,
                weights: Weights {
                    mudling: 3.0,
                    keg: 1.0,
                    mushroom: 1.0,
                },
            }),
            nests: Vec::new(),
            respawn_clear: 16.0,
        }
    }

    /// 没有怪物（复活照样清 16 格，反正没有怪可清）。
    pub fn none() -> Monsters {
        Monsters {
            roaming: None,
            nests: Vec::new(),
            respawn_clear: 16.0,
        }
    }
}

impl Mobs {
    /// 出怪：怪物开着时到处乱出（地图要的话）、刷怪点出。
    pub(super) fn spawn(&mut self, world: &World, players: &[Target], dt: f32) {
        if self.enabled {
            if let Some(roaming) = self.monsters.roaming {
                self.roam(roaming, world, players, dt);
            }
            self.nests(world, players, dt);
        }
    }

    /// 消失：离每个人都太远、或者区块没有网格的，还有倒完的、炸了的，移除。
    pub(super) fn despawn(&mut self, world: &World, players: &[Target]) {
        // 离每个人都超过 80 格、或者所在的区块没有网格的，移除。
        self.list.retain(|mob| {
            !mob.fallen()
                && !mob.exploded()
                && players
                    .iter()
                    .any(|player| near(mob.feet(), player.feet, DESPAWN_DISTANCE))
                && world.is_meshed(mob.body.chunk())
        });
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
            let center = player::spawn_column(nest.column, 0.0);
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
                    ..Mob::new(kind, player::spawn_column(nest.column, (y + 1) as f32))
                });
            }
        }
    }
}

/// `a` 和 `b` 水平相距不超过 `distance`。
pub(super) fn near(a: Vec3, b: Vec3, distance: f32) -> bool {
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
    use crate::mobs::testing::*;
    use crate::player::{Player, spawn_point};
    use glam::IVec2;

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
        let map = crate::maps::test_map(builder, IVec2::ZERO);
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

    // ---- 地图里的怪物（M12a）----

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
}
