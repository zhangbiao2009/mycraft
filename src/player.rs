//! 玩家：身体的大小和位置（AABB）、准星对着哪个方块、新方块能放在哪一格。
//!
//! AABB（Axis-Aligned Bounding Box）的六个面都和坐标轴垂直，所以只要记住两个角：
//! 最小的角 `min` 和最大的角 `max`。两个 AABB 重不重叠，三个轴分开看就行：
//! 每个轴上两段区间都有交集，才算重叠。
//!
//! ```text
//!   y                         x 轴上：[min.x, max.x] 和 [方块 x, 方块 x + 1]
//!   ↑    ┌──┐ ← 头顶 max.y     y 轴上：[min.y, max.y] 和 [方块 y, 方块 y + 1]
//!   │    │  │                  z 轴上：……
//!   │    │  │  1.8 高          三个轴都有交集 → 重叠
//!   │    └──┘ ← 脚底 min.y
//!   └──────→ x
//!       0.6 宽
//! ```
//!
//! M4 只用 AABB 检查"能不能把方块放在这里"（不能放进自己身体里），M5 再拿它做碰撞。

use glam::{IVec3, Vec3};

use crate::raycast::{RayHit, raycast};
use crate::world::World;
use crate::world::block::Block;

/// 眼睛离脚底多高。相机的位置就是眼睛的位置。
const EYE_HEIGHT: f32 = 1.62;
/// 身体的宽度（x 和 z 方向一样）。比一格窄，才能钻进一格宽的通道。
const PLAYER_WIDTH: f32 = 0.6;
/// 身体的高度。比两格矮，才能钻进两格高的洞。
const PLAYER_HEIGHT: f32 = 1.8;
/// 最远能挖、放多远的方块，单位：格。
const REACH: f32 = 6.0;
/// 判断重叠时，比这还浅的"重叠"只算贴着，单位：格。
///
/// 脚底的高度是用眼睛的高度减 1.62 算出来的，而眼睛的高度又是脚底加 1.62 来的。
/// 浮点数加一次、减一次不一定回到原来的值：脚底在 y = 31（站在 y = 30 那块方块的顶面上）时，
/// 算回来的脚底是 30.999998，比顶面低了一点点。不容忍这点误差的话，在某些高度上就没法往脚下放方块。
const TOUCH_TOLERANCE: f32 = 1e-4;

/// 和坐标轴对齐的长方体，用最小的角和最大的角表示。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    /// 和 `block` 这一格方块（`[x, x+1] × [y, y+1] × [z, z+1]`）有没有重叠。
    ///
    /// 只是贴着不算重叠：比如站在方块上，脚底正好等于方块的顶面，这时可以在脚下放方块。
    /// 所以比较用严格的 `<`，并且把方块每一面往里收 `TOUCH_TOLERANCE`，容忍浮点误差。
    pub fn overlaps_block(&self, block: IVec3) -> bool {
        let lo = block.as_vec3() + TOUCH_TOLERANCE;
        let hi = block.as_vec3() + 1.0 - TOUCH_TOLERANCE;
        self.min.cmplt(hi).all() && lo.cmplt(self.max).all()
    }
}

/// 眼睛在 `eye` 时，玩家身体的 AABB：脚底在眼睛下面 `EYE_HEIGHT`，x、z 方向以眼睛为中心。
pub fn player_aabb(eye: Vec3) -> Aabb {
    let half_width = PLAYER_WIDTH / 2.0;
    let feet = eye.y - EYE_HEIGHT;
    Aabb {
        min: Vec3::new(eye.x - half_width, feet, eye.z - half_width),
        max: Vec3::new(eye.x + half_width, feet + PLAYER_HEIGHT, eye.z + half_width),
    }
}

/// 脚踩在 `feet` 时，眼睛（相机）的位置。
pub fn eye_above_feet(feet: Vec3) -> Vec3 {
    feet + Vec3::new(0.0, EYE_HEIGHT, 0.0)
}

/// 准星对着的方块：从眼睛 `eye` 沿视线方向 `look` 做射线拾取，最远 `REACH` 格。
/// 世界外面（y 超出范围、没有网格的区块）当作空气，打不中。
pub fn target(world: &World, eye: Vec3, look: Vec3) -> Option<RayHit> {
    raycast(eye, look, REACH, |pos| {
        world.block(pos).is_some_and(|block| block != Block::Air)
    })
}

/// 方块放不下的原因。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlaceError {
    /// 目标格在世界外面：y 超出 0..=127，或者所在的区块没有网格。
    OutsideWorld,
    /// 目标格已经有方块了。相机钻进方块里时会这样：射线忽略起始格，
    /// 瞄准的面外面就是相机所在的那一格。
    Occupied,
    /// 目标格和玩家的身体重叠。
    OverlapsPlayer,
}

/// 右键瞄准 `hit` 时，新方块放在哪一格：被瞄准的那个面外面的一格（`hit.block + hit.normal`）。
/// 那一格必须在世界里、是空气，并且不和眼睛在 `eye` 的玩家身体重叠。
pub fn place_target(world: &World, hit: RayHit, eye: Vec3) -> Result<IVec3, PlaceError> {
    let pos = hit.block + hit.normal;
    match world.block(pos) {
        None => Err(PlaceError::OutsideWorld),
        Some(Block::Air) if player_aabb(eye).overlaps_block(pos) => Err(PlaceError::OverlapsPlayer),
        Some(Block::Air) => Ok(pos),
        Some(_) => Err(PlaceError::Occupied),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::IVec2;

    const SEED: u32 = 2026;
    /// y = 30 在任何地方都是石头（地面最低 40，表面 4 层以下全是石头）。
    const DEEP: i32 = 30;

    #[test]
    fn the_eyes_are_1_62_above_the_feet_and_the_body_stands_on_the_feet() {
        let feet = Vec3::new(0.5, 64.0, 0.5);
        let eye = eye_above_feet(feet);
        assert!((eye.y - 65.62).abs() < 1e-4);
        assert!((player_aabb(eye).min.y - 64.0).abs() < 1e-4);
    }

    /// 站在方块上：脚底算出来可能比方块顶面低一点点浮点误差（比如 feet = 31 时是 30.999998），
    /// 这不能算重叠，否则在某些高度上没法往脚下放方块。
    #[test]
    fn standing_on_a_block_at_any_height_does_not_overlap_it() {
        for y in 0..=128 {
            let eye = eye_above_feet(Vec3::new(0.5, y as f32, 0.5));
            assert!(
                !player_aabb(eye).overlaps_block(IVec3::new(0, y - 1, 0)),
                "feet at {y}"
            );
        }
    }

    #[test]
    fn chunks_without_a_mesh_count_as_air_when_aiming() {
        let world = World::generate(SEED, IVec2::ZERO, 1);
        // 眼睛在最外一圈的区块 (2, 0) 里、地下深处。往 -X 看：先穿过那一圈看不见的石头，
        // 打中区块 (1, 0) 最东边的那一格。
        let eye = Vec3::new(33.5, DEEP as f32 + 0.5, 5.5);
        assert_eq!(
            target(&world, eye, Vec3::NEG_X),
            Some(RayHit {
                block: IVec3::new(31, DEEP, 5),
                normal: IVec3::X
            })
        );
        // 往 +X 看：前面全是没有网格的区块，什么也打不中。
        assert_eq!(target(&world, eye, Vec3::X), None);
    }

    /// 在区块 (0, 0) 地下深处挖出一格空气 `hole`，瞄准它下面那一格的顶面。
    fn world_with_a_hole() -> (World, RayHit, IVec3) {
        let mut world = World::generate(SEED, IVec2::ZERO, 1);
        let hole = IVec3::new(5, DEEP, 7);
        world.set_block(hole, Block::Air);
        let hit = RayHit {
            block: hole - IVec3::Y,
            normal: IVec3::Y,
        };
        (world, hit, hole)
    }

    #[test]
    fn a_block_goes_into_the_empty_cell_outside_the_aimed_face() {
        let (world, hit, hole) = world_with_a_hole();
        let far_away = Vec3::splat(100.0);
        assert_eq!(place_target(&world, hit, far_away), Ok(hole));
    }

    #[test]
    fn a_block_cannot_go_inside_the_player_but_can_go_under_the_feet() {
        let (world, hit, hole) = world_with_a_hole();
        let center = hole.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
        let standing_in_the_hole = eye_above_feet(center);
        assert_eq!(
            place_target(&world, hit, standing_in_the_hole),
            Err(PlaceError::OverlapsPlayer)
        );
        let standing_on_the_hole = eye_above_feet(center + Vec3::Y);
        assert_eq!(place_target(&world, hit, standing_on_the_hole), Ok(hole));
    }

    #[test]
    fn a_block_cannot_replace_another_block_or_leave_the_world() {
        let world = World::generate(SEED, IVec2::ZERO, 1);
        let far_away = Vec3::splat(100.0);
        // 相机在石头里面时，射线忽略起始格，瞄准的面外面就是相机所在的那块石头。
        let into_stone = RayHit {
            block: IVec3::new(5, DEEP, 7),
            normal: IVec3::Y,
        };
        assert_eq!(
            place_target(&world, into_stone, far_away),
            Err(PlaceError::Occupied)
        );
        let above_the_top = RayHit {
            block: IVec3::new(5, 127, 7),
            normal: IVec3::Y,
        };
        assert_eq!(
            place_target(&world, above_the_top, far_away),
            Err(PlaceError::OutsideWorld)
        );
    }

    #[test]
    fn the_player_is_0_6_wide_and_1_8_tall_with_eyes_1_62_above_the_feet() {
        let aabb = player_aabb(Vec3::new(0.5, 65.62, 0.5));
        assert!(aabb.min.abs_diff_eq(Vec3::new(0.2, 64.0, 0.2), 1e-4));
        assert!(aabb.max.abs_diff_eq(Vec3::new(0.8, 65.8, 0.8), 1e-4));
    }

    #[test]
    fn blocks_at_the_feet_and_at_the_head_overlap_the_player() {
        let aabb = player_aabb(Vec3::new(0.5, 65.62, 0.5));
        assert!(aabb.overlaps_block(IVec3::new(0, 64, 0)));
        assert!(aabb.overlaps_block(IVec3::new(0, 65, 0)));
    }

    /// 用二进制能精确表示的数（0.25、0.75……），"正好贴着"才不受浮点误差影响。
    #[test]
    fn a_block_that_only_touches_the_box_does_not_overlap() {
        let aabb = Aabb {
            min: Vec3::new(0.25, 64.0, 0.25),
            max: Vec3::new(1.0, 66.0, 0.75),
        };
        assert!(!aabb.overlaps_block(IVec3::new(0, 63, 0))); // 脚底下那格，顶面贴着脚底
        assert!(!aabb.overlaps_block(IVec3::new(0, 66, 0))); // 头顶上面那格，底面贴着头顶
        assert!(!aabb.overlaps_block(IVec3::new(1, 64, 0))); // 旁边那格，正好贴着身体的 +X 面
        assert!(aabb.overlaps_block(IVec3::new(0, 65, 0)));
    }

    #[test]
    fn a_player_on_a_block_corner_overlaps_all_four_columns() {
        // 站在 (0, 0) 这个角上：身体横跨 x = -1、0 和 z = -1、0 四列，包括负数坐标那几列。
        let aabb = player_aabb(Vec3::new(0.0, 65.62, 0.0));
        for (x, z) in [(-1, -1), (-1, 0), (0, -1), (0, 0)] {
            assert!(aabb.overlaps_block(IVec3::new(x, 64, z)), "({x}, {z})");
        }
        assert!(!aabb.overlaps_block(IVec3::new(1, 64, 0)));
        assert!(!aabb.overlaps_block(IVec3::new(-2, 64, 0)));
    }
}
