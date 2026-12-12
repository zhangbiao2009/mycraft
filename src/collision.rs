//! AABB 和方块世界的碰撞，还有射线打盒子（`ray_aabb`：剑砍谁、孢子打中谁，都靠它）。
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
//! ## 移动和碰撞
//!
//! `move_and_collide` 让 AABB 走一段位移，碰到实心方块就停下。三个要点：
//!
//! **三个轴分开走**（先 X、再 Y、最后 Z）。每个轴单独移动、单独被挡，
//! 所以斜着撞墙时，被墙挡住的只是垂直于墙的那个轴，另一个轴照走，人就沿着墙滑过去；
//! 一起算的话，就要判断"先碰到哪个面"，角落里很容易整个卡住。
//!
//! **停在方块前面留一点间隙（`SKIN` = 0.001 格）**。如果正好停在方块表面上，
//! 下一步的浮点误差可能让位置变成"陷进去 0.0000001 格"，再算就成了"已经在方块里面"。
//! 留一点间隙，下一步一定是从方块外面开始算。
//!
//! **一步走太远就拆成子步**（任何一个轴超过 0.5 格）。只看终点有没有方块的写法会"隧穿"
//! （tunneling）：一步走得比墙还厚，终点是空的，就直接穿过去了。这里每个轴都检查移动的那一面
//! 扫过的每一层格子，所以单个轴不会穿墙；拆子步是为了斜着高速移动时三个轴交替推进，
//! 不会因为 X 先一口气走完而绕过本该先在 Y 方向撞上的方块。
//!
//! ```text
//!   这一步开始       这一步结束           只看终点：终点是空的，
//!     ┌─┐           ┌─┐                   就直接穿过了中间那堵薄墙。
//!     │ │    ███    │ │
//!     └─┘    ███    └─┘                   逐格检查 + 子步：先碰到墙就停下。
//!   ──────────────────────→ x（一步走 3 格）
//! ```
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

use std::ops::RangeInclusive;

use glam::{BVec3, IVec3, Vec3};

/// 停下时和方块表面留的间隙，单位：格。
pub const SKIN: f32 = 0.001;
/// 一个子步里每个轴最多走多远，单位：格。超过就拆成多个子步。
const MAX_SUBSTEP: f32 = 0.5;

/// 判断重叠时，比这还浅的"重叠"只算贴着，单位：格。
///
/// 规则是"贴着不算重叠"：站在方块上时脚底正好等于方块的顶面，这时可以往脚下放方块；
/// 沿着墙走时身体正好贴着墙面，也不能算撞进墙里。可位置是浮点数一步步加出来的，
/// "正好贴着"常常算成"陷进去 0.000002 格"。比这个容差还浅的重叠，一律当作贴着。
/// 放方块（`Aabb::overlaps_block`）和碰撞（`move_and_collide`）都用这一条规则（`overlapped_cells`）。
const TOUCH_TOLERANCE: f32 = 1e-4;

/// 和坐标轴对齐的长方体，用最小的角和最大的角表示。
/// 碰撞（玩家的身体）和视锥剔除（区块网格的范围，见 frustum.rs）都用它。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    /// 包住所有点的最小的盒子；没有点时返回 `None`。
    /// 视锥剔除用它从网格的顶点算出区块的盒子：y 方向正好是网格实际的最低点到最高点。
    pub fn enclosing(points: impl IntoIterator<Item = Vec3>) -> Option<Aabb> {
        let mut points = points.into_iter();
        let first = points.next()?;
        Some(points.fold(
            Aabb {
                min: first,
                max: first,
            },
            |aabb, point| Aabb {
                min: aabb.min.min(point),
                max: aabb.max.max(point),
            },
        ))
    }

    /// 和 `block` 这一格方块（`[x, x+1] × [y, y+1] × [z, z+1]`）有没有重叠。
    ///
    /// 只是贴着不算重叠（见 `TOUCH_TOLERANCE`）：三个轴上，这一格都在 AABB 真的重叠到的格子里。
    pub fn overlaps_block(&self, block: IVec3) -> bool {
        (0..3).all(|axis| overlapped_cells(self.min[axis], self.max[axis]).contains(&block[axis]))
    }

    /// 六个方向各往外扩大 `margin`。怪物的"够得着"就是碰撞盒扩大 0.3 格（见 mobs）。
    pub fn expand(&self, margin: f32) -> Aabb {
        Aabb {
            min: self.min - Vec3::splat(margin),
            max: self.max + Vec3::splat(margin),
        }
    }

    /// 盒子的中心。爆炸按身体中心到爆炸中心的距离算伤害（见 combat.rs）。
    pub fn center(&self) -> Vec3 {
        (self.min + self.max) / 2.0
    }

    /// 和另一个盒子有没有重叠：三个轴上的区间都真的重叠，只是贴着（边正好相等）不算。
    pub fn intersects(&self, other: &Aabb) -> bool {
        self.min.cmplt(other.max).all() && other.min.cmplt(self.max).all()
    }
}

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

/// AABB 覆盖到的格子里，有没有实心的、并且真的和它重叠（只是贴着不算）。
pub fn overlaps_solid(aabb: &Aabb, is_solid: impl Fn(IVec3) -> bool) -> bool {
    let [xs, ys, zs] = [0, 1, 2].map(|axis| overlapped_cells(aabb.min[axis], aabb.max[axis]));
    xs.into_iter().any(|x| {
        ys.clone()
            .any(|y| zs.clone().any(|z| is_solid(IVec3::new(x, y, z))))
    })
}

/// 一个轴上，`[min, max]` 这段真的重叠到的格子：只是贴着、或者因为浮点误差陷进去不到
/// `TOUCH_TOLERANCE` 的格子不算。
///
/// 把区间两头各往里收 `TOUCH_TOLERANCE`，再看它盖住了哪些格子：格子 k 占 `[k, k + 1]`，
/// 所以第一个是 `floor(min + 容差)`，最后一个是 `ceil(max - 容差) - 1`。
fn overlapped_cells(min: f32, max: f32) -> RangeInclusive<i32> {
    (min + TOUCH_TOLERANCE).floor() as i32..=(max - TOUCH_TOLERANCE).ceil() as i32 - 1
}

/// `move_and_collide` 的结果。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moved {
    /// 实际移动的距离。
    pub offset: Vec3,
    /// 每个轴有没有被方块挡住。
    pub blocked: BVec3,
}

/// 让 `aabb` 移动 `displacement`，碰到实心方块就停下（见模块注释）。
pub fn move_and_collide(aabb: Aabb, displacement: Vec3, is_solid: impl Fn(IVec3) -> bool) -> Moved {
    let longest = displacement.abs().max_element();
    let substeps = (longest / MAX_SUBSTEP).ceil().max(1.0) as u32;
    let step = displacement / substeps as f32;

    let mut aabb = aabb;
    let mut offset = Vec3::ZERO;
    let mut blocked = BVec3::FALSE;
    for _ in 0..substeps {
        for axis in 0..3 {
            // 这个轴被挡住以后，后面的子步不再往这个方向走。
            if blocked.test(axis) {
                continue;
            }
            let (moved, hit) = clip_axis(&aabb, axis, step[axis], &is_solid);
            aabb.min[axis] += moved;
            aabb.max[axis] += moved;
            offset[axis] += moved;
            blocked.set(axis, hit);
        }
    }
    Moved { offset, blocked }
}

/// 沿着 `axis` 轴走 `delta`，返回实际能走多远，以及有没有被挡住。
///
/// 只看"移动的那一面"扫过的格子：往正方向走看 `max` 面，往负方向走看 `min` 面。
/// 那一面会进入、或者正好碰到的格子里，离得最近的、横截面上有实心方块的那一层挡住它，
/// 停在那一层前面 `SKIN` 处。已经贴着或者陷进去一点（不到 `TOUCH_TOLERANCE`）时，
/// 算出来的距离是负的（往回退），这时改成不动。
///
/// ```text
///   往 +x 走：max 面从 m 走到 m + delta
///          m        m+delta
///   ───────┼──┬─────┼──┬───→ x
///          │  k     │  k+1
///   检查的层：ceil(m - TOUCH_TOLERANCE) ..= floor(m + delta)
///   （m 正好是整数 k、或者因为浮点误差比 k 大一点点时，k 这一层也算：贴着也要停）
/// ```
fn clip_axis(
    aabb: &Aabb,
    axis: usize,
    delta: f32,
    is_solid: impl Fn(IVec3) -> bool,
) -> (f32, bool) {
    // 这一层有没有挡路的方块：把 AABB 在移动的轴上换成 [layer, layer + 1]，
    // 另外两个轴（横截面）不变，看它和实心方块重不重叠。
    let layer_is_solid = |layer: i32| {
        let mut slab = *aabb;
        slab.min[axis] = layer as f32;
        slab.max[axis] = (layer + 1) as f32;
        overlaps_solid(&slab, &is_solid)
    };

    if delta > 0.0 {
        let face = aabb.max[axis];
        let first = (face - TOUCH_TOLERANCE).ceil() as i32;
        let last = (face + delta).floor() as i32;
        if let Some(layer) = (first..=last).find(|&layer| layer_is_solid(layer)) {
            return ((layer as f32 - SKIN - face).clamp(0.0, delta), true);
        }
    } else if delta < 0.0 {
        let face = aabb.min[axis];
        let first = (face + TOUCH_TOLERANCE).floor() as i32 - 1;
        let last = (face + delta).ceil() as i32 - 1;
        if let Some(layer) = (last..=first).rev().find(|&layer| layer_is_solid(layer)) {
            return (((layer + 1) as f32 + SKIN - face).clamp(delta, 0.0), true);
        }
    }
    (delta, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 地面：y ≤ 63 的格子都是实心的，顶面在 y = 64。
    fn ground(p: IVec3) -> bool {
        p.y <= 63
    }

    /// 最小角在 `min`、0.6 × 1.8 × 0.6 的盒子（和玩家一样大）。
    fn body(min: Vec3) -> Aabb {
        Aabb {
            min,
            max: min + Vec3::new(0.6, 1.8, 0.6),
        }
    }

    #[test]
    fn the_box_around_points_spans_their_lowest_and_highest_coordinates() {
        let points = [
            Vec3::new(1.0, 5.0, 2.0),
            Vec3::new(3.0, -1.0, 0.0),
            Vec3::new(2.0, 7.0, 9.0),
        ];
        assert_eq!(
            Aabb::enclosing(points),
            Some(Aabb {
                min: Vec3::new(1.0, -1.0, 0.0),
                max: Vec3::new(3.0, 7.0, 9.0),
            })
        );
    }

    #[test]
    fn no_points_have_no_box() {
        assert_eq!(Aabb::enclosing([]), None);
    }

    #[test]
    fn falling_onto_the_ground_stops_one_skin_above_it() {
        let moved = move_and_collide(
            body(Vec3::new(0.2, 65.0, 0.2)),
            Vec3::new(0.0, -2.0, 0.0),
            ground,
        );
        assert!((65.0 + moved.offset.y - (64.0 + SKIN)).abs() < 1e-5);
        assert_eq!(moved.blocked, BVec3::new(false, true, false));
    }

    #[test]
    fn resting_on_the_ground_and_pushing_down_stays_put_and_is_blocked() {
        let moved = move_and_collide(
            body(Vec3::new(0.2, 64.0 + SKIN, 0.2)),
            Vec3::new(0.0, -0.01, 0.0),
            ground,
        );
        assert!(moved.offset.y.abs() < 1e-6);
        assert!(moved.blocked.y);
    }

    #[test]
    fn a_wall_stops_one_axis_and_the_others_still_move() {
        let wall = |p: IVec3| p.x >= 10;
        let moved = move_and_collide(
            body(Vec3::new(8.9, 64.0, 0.2)),
            Vec3::new(1.0, 0.0, 0.5),
            wall,
        );
        assert!((8.9 + 0.6 + moved.offset.x - (10.0 - SKIN)).abs() < 1e-5);
        assert_eq!(moved.offset.z, 0.5);
        assert_eq!(moved.blocked, BVec3::new(true, false, false));
    }

    #[test]
    fn open_air_does_not_block() {
        let d = Vec3::new(0.3, -0.4, 0.2);
        assert_eq!(
            move_and_collide(body(Vec3::ZERO), d, |_| false),
            Moved {
                offset: d,
                blocked: BVec3::FALSE
            }
        );
    }

    /// 一步下落 25 格，也不能穿过 1 格厚的地板。
    #[test]
    fn a_fast_fall_does_not_pass_through_a_one_block_floor() {
        let floor = |p: IVec3| p.y == 10;
        let moved = move_and_collide(
            body(Vec3::new(0.2, 30.0, 0.2)),
            Vec3::new(0.0, -25.0, 0.0),
            floor,
        );
        assert!((30.0 + moved.offset.y - (11.0 + SKIN)).abs() < 1e-4);
    }

    /// 正好贴着墙（没有间隙）：往墙里推不动、也不往回退；沿着墙走不受影响。
    #[test]
    fn a_body_touching_a_wall_slides_along_it_but_does_not_move_into_it() {
        let wall = |p: IVec3| p.x >= 10;
        let touching = body(Vec3::new(9.4, 64.0, 0.2));
        assert_eq!(
            move_and_collide(touching, Vec3::new(0.0, 0.0, 1.0), wall).offset,
            Vec3::new(0.0, 0.0, 1.0)
        );
        let pushed = move_and_collide(touching, Vec3::new(0.1, 0.0, 0.0), wall);
        assert_eq!(pushed.offset.x, 0.0);
        assert!(pushed.blocked.x);
    }

    #[test]
    fn a_body_only_touching_blocks_does_not_overlap_them() {
        assert!(!overlaps_solid(&body(Vec3::new(0.2, 64.0, 0.2)), ground));
        assert!(overlaps_solid(&body(Vec3::new(0.2, 63.9, 0.2)), ground));
    }

    #[test]
    fn blocks_at_the_feet_and_at_the_head_overlap_the_player() {
        let aabb = body(Vec3::new(0.2, 64.0, 0.2));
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
        let aabb = body(Vec3::new(-0.3, 64.0, -0.3));
        for (x, z) in [(-1, -1), (-1, 0), (0, -1), (0, 0)] {
            assert!(aabb.overlaps_block(IVec3::new(x, 64, z)), "({x}, {z})");
        }
        assert!(!aabb.overlaps_block(IVec3::new(1, 64, 0)));
        assert!(!aabb.overlaps_block(IVec3::new(-2, 64, 0)));
    }

    // ---- 变异测试补的 ----

    /// 斜着高速移动（每个轴 1 格）：拆成子步后，身体先往下落到方块旁边，再从侧面撞上它。
    /// 不拆的话 X 一口气走完（那时身体还在方块上面），会直接落到方块顶上。
    #[test]
    fn a_fast_diagonal_move_hits_the_side_of_a_block_it_would_otherwise_land_on() {
        let block = |p: IVec3| p == IVec3::new(1, 10, 0);
        let start = body(Vec3::new(-0.3, 11.2, 0.2));
        let moved = move_and_collide(start, Vec3::new(1.0, -1.0, 0.0), block);
        assert!((start.max.x + moved.offset.x - (1.0 - SKIN)).abs() < 1e-5);
        assert_eq!(moved.blocked, BVec3::new(true, false, false));
        assert_eq!(moved.offset.y, -1.0);
    }

    /// 一次走 1.5 格（3 个子步），墙在第二个子步才碰到：每个子步都要从新的位置往前找。
    #[test]
    fn a_wall_is_found_even_when_the_move_takes_several_substeps() {
        let wall = |p: IVec3| p.x >= 9;
        let start = body(Vec3::new(7.4, 64.0, 0.2));
        let moved = move_and_collide(start, Vec3::new(1.5, 0.0, 0.0), wall);
        assert!((start.max.x + moved.offset.x - (9.0 - SKIN)).abs() < 1e-5);
        assert!(moved.blocked.x);
    }

    /// 左右两面正好贴着墙、只往 +Z 走：不动的轴不算"被挡住"。
    #[test]
    fn an_axis_that_does_not_move_is_never_blocked_even_when_touching_blocks() {
        let walls = |p: IVec3| p.x <= 9 || p.x >= 11;
        let between = Aabb {
            min: Vec3::new(10.0, 64.0, 0.25),
            max: Vec3::new(11.0, 65.75, 0.75),
        };
        let d = Vec3::new(0.0, 0.0, 0.5);
        assert_eq!(
            move_and_collide(between, d, walls),
            Moved {
                offset: d,
                blocked: BVec3::FALSE
            }
        );
    }

    /// 身体卡在一个方块里（不该发生，但浮点误差、以后的新功能都可能造成）：
    /// 已经重叠的格子不挡路，往哪个方向都能走出来，不会被永远卡住。
    #[test]
    fn a_body_stuck_inside_a_block_can_move_out_of_it_in_every_direction() {
        let block = |p: IVec3| p == IVec3::new(0, 64, 0);
        let stuck = body(Vec3::new(0.2, 64.0, 0.2));
        for d in [
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::Z,
            Vec3::NEG_Z,
        ] {
            let d = d * 0.5;
            assert_eq!(
                move_and_collide(stuck, d, block),
                Moved {
                    offset: d,
                    blocked: BVec3::FALSE
                },
                "{d}"
            );
        }
    }

    #[test]
    fn expanded_boxes_touching_by_a_gap_do_not_intersect() {
        let unit = Aabb {
            min: Vec3::ZERO,
            max: Vec3::ONE,
        };
        let shifted = |x: f32| Aabb {
            min: Vec3::new(x, 0.0, 0.0),
            max: Vec3::new(x + 1.0, 1.0, 1.0),
        };
        let apart = shifted(1.5);
        assert!(!unit.intersects(&apart));
        assert!(!unit.expand(0.3).intersects(&apart));
        assert!(unit.expand(0.6).intersects(&apart));
        assert!(unit.intersects(&unit));
        assert!(!unit.intersects(&shifted(1.0)));
    }

    #[test]
    fn the_centre_of_a_box_is_halfway_between_its_corners() {
        let body = Aabb {
            min: Vec3::new(-0.3, 64.0, 1.0),
            max: Vec3::new(0.3, 65.8, 1.6),
        };
        assert!(body.center().abs_diff_eq(Vec3::new(0.0, 64.9, 1.3), 1e-5));
    }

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
}
