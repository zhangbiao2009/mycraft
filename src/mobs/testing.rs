//! 怪物的测试里几个文件都要用的东西：世界、站在出生点的人、一个物理步……
//! （各文件自己才用的帮手留在那个文件的测试里。）

#![cfg(test)]

use super::*;
use crate::player::spawn_point;
use glam::{IVec2, IVec3};

pub(super) const DT: f32 = crate::timestep::PHYSICS_DT;

/// 地面顶面在 y = 64。
pub(super) fn ground(p: IVec3) -> bool {
    p.y <= 63
}

/// 一个人玩时的一步（M11c 以前的 `update`）：只有这一个人（0 号），打他的马上打在他身上
/// （`apply_hurts`）。返回除了"谁挨了打"以外的事。
pub(super) fn step_alone(mobs: &mut Mobs, world: &World, player: &mut Player) -> Vec<Event> {
    let events = mobs.update(world, &[Target::of(0, player)], DT);
    apply_hurts(&events, 0, player);
    events
        .into_iter()
        .filter(|event| !matches!(event, Event::Hurt { .. }))
        .collect()
}

/// 脚底在 `feet` 的一个人：活着、在行走（能被打）。
pub(super) fn walker(id: u8, feet: Vec3) -> Target {
    Target {
        id,
        feet,
        alive: true,
        vulnerable: true,
    }
}

pub(super) fn mudling_at(x: f32, z: f32) -> Mob {
    Mob::new(MobKind::Mudling, Vec3::new(x, 64.0, z))
}

/// 脚底在 (x, 64, z) 的玩家的碰撞盒。
pub(super) fn player_at(x: f32, z: f32) -> Aabb {
    Player::new(Vec3::new(x, 64.0, z)).aabb()
}

pub(super) fn keg_at(x: f32, z: f32) -> Mob {
    Mob::new(MobKind::Keg, Vec3::new(x, 64.0, z))
}

/// 火药桶在 (0.5, 0.5)，玩家在 (0.5, 3.3)：两个身体中心相距 √(2.8² + 0.3²) ≈ 2.82，
/// 第一步就点燃。返回点燃以后的火药桶、玩家、随机数。
pub(super) fn lit_keg() -> (Mob, Aabb, Rng) {
    let mut rng = Rng::new(1);
    let mut keg = keg_at(0.5, 0.5);
    let player = player_at(0.5, 3.3);
    assert_eq!(keg.step(Some(&player), &mut rng, DT, ground), None);
    assert_eq!(keg.fuse, Some(0.0));
    (keg, player, rng)
}

/// 接着走 `steps` 步（玩家是 `player`），返回第几步（从 1 数）爆炸了。
pub(super) fn steps_until_it_blows(
    keg: &mut Mob,
    player: &Aabb,
    rng: &mut Rng,
    steps: usize,
) -> Vec<usize> {
    (1..=steps)
        .filter(|_| keg.step(Some(player), rng, DT, ground) == Some(Act::Explode))
        .collect()
}

pub(super) fn mushroom_at(x: f32, z: f32) -> Mob {
    Mob::new(MobKind::Mushroom, Vec3::new(x, 64.0, z))
}

/// 只有 `list` 这些怪物，编号按顺序从 0 起（和 `Mobs::add` 一样不重复）。
pub(super) fn mobs_with(list: Vec<Mob>) -> Mobs {
    let mut mobs = Mobs::new(1, Monsters::hills());
    for mob in list {
        let id = mobs.next_id();
        mobs.list.push(Mob { id, ..mob });
    }
    mobs
}

pub(super) const SEED: u32 = 2026;

/// 有网格的区块是 −3..=3（方块 x、z 在 −48..64）。
pub(super) fn world() -> World {
    World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 3)
}

pub(super) fn player_at_spawn(world: &World) -> Player {
    Player::new(spawn_point(world, 0).unwrap())
}

pub(super) fn flying_player(world: &World) -> Player {
    let mut player = player_at_spawn(world);
    crate::player::toggle_mode(&mut player, world);
    player
}

/// 离玩家脚底 `offset` 的泥巴人。
pub(super) fn mudling_near(player: &Player, offset: Vec3) -> Mob {
    Mob::new(MobKind::Mudling, player.feet() + offset)
}

pub(super) fn horizontal_distance(a: Vec3, b: Vec3) -> f32 {
    horizontal(a - b).length()
}

/// 平地（地面 y = 60，脚站在 61），有网格的区块是 −3..=3（方块 x、z 在 −48..64）。
pub(super) fn flat_world() -> World {
    let map = crate::maps::test_map(
        crate::maps::Builder::new(1, crate::maps::Terrain::Flat { height: 60 }),
        IVec2::ZERO,
    );
    World::generate(std::sync::Arc::new(map), IVec2::ZERO, 3)
}

/// 走 `seconds` 秒，`players` 站着不动。
pub(super) fn run(mobs: &mut Mobs, world: &World, players: &[Target], seconds: f32) {
    for _ in 0..(seconds / DT).round() as usize {
        mobs.update(world, players, DT);
    }
}

pub(super) const ORIGIN: Vec3 = Vec3::new(0.5, 61.0, 0.5);
