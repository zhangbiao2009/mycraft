//! 调试用的开关和统计信息。
//!
//! 这里只放状态和计算，不碰 wgpu / winit：按键怎么改开关在 app/input.rs 里，
//! 开关怎么影响画面在 `renderer` 里。

use glam::Vec3;

use crate::health::MAX_HEALTH;
use crate::player::Mode;
use crate::world::block::Block;

/// 调试开关的当前状态。F1 / F2 / F3 / F4 分别切换其中一项。
#[derive(Clone, Copy, Debug)]
pub struct DebugSettings {
    /// F1：只画三角形的边（线框），能看清网格里到底有哪些面。
    pub wireframe: bool,
    /// F2：背面剔除。关掉以后背对相机的面也会画，线框模式下能看出剔除省掉了多少面。
    pub cull_back_faces: bool,
    /// F3：冻结视锥。冻结后，视锥剔除一直用冻结那一刻的视锥（见 frustum.rs），
    /// 相机飞出去以后，能从外面看到哪些区块没有画。
    pub freeze_frustum: bool,
    /// F4：垂直同步。关掉以后帧率不再被锁在屏幕刷新率上，才看得出真实性能。
    pub vsync: bool,
}

impl Default for DebugSettings {
    /// 启动时：正常画面（不是线框），开背面剔除，视锥跟着相机，开 VSync。
    fn default() -> DebugSettings {
        DebugSettings {
            wireframe: false,
            cull_back_faces: true,
            freeze_frustum: false,
            vsync: true,
        }
    }
}

/// 一帧实际画了多少：视锥里的区块数，和它们的三角形数。
#[derive(Clone, Copy, Debug, Default)]
pub struct DrawCounts {
    pub chunks: usize,
    pub triangles: u32,
}

/// 标题栏多久更新一次统计，单位：秒。每帧都改标题的话数字跳得太快看不清，改标题本身也有开销。
const TITLE_UPDATE_INTERVAL: f32 = 0.5;

/// 累计帧数和时间，每过 `TITLE_UPDATE_INTERVAL` 秒算一次平均值。
#[derive(Default)]
pub struct FrameStats {
    /// 这段时间里画了多少帧。
    frames: u32,
    /// 这段时间一共过了多少秒。
    elapsed: f32,
}

/// 一段时间内的平均帧率和平均帧时间。
///
/// 看性能时帧时间比 FPS 更好用：FPS 从 60 掉到 50，每帧只多花了 3.3 ms；
/// 从 30 掉到 20，每帧却多花了 16.7 ms。同样是"掉 10 FPS"，代价差了 5 倍。
/// 帧时间直接告诉你每帧多花了多少毫秒，可以直接加减比较。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameReport {
    /// 每秒多少帧。
    pub fps: f32,
    /// 平均每帧多少毫秒。
    pub frame_ms: f32,
}

impl FrameStats {
    /// 记一帧，`dt` 是这一帧花的秒数。累计满 `TITLE_UPDATE_INTERVAL` 秒时返回这段时间的平均值，
    /// 然后清零重新累计；没满就返回 None。
    ///
    /// 只在累计满时才做除法，那时 `frames` 至少是 1、`elapsed` 至少是 0.5 秒，
    /// 所以结果总是有限的数，不会出现除以零得到的 inf 或 NaN。
    pub fn record(&mut self, dt: f32) -> Option<FrameReport> {
        self.frames += 1;
        self.elapsed += dt;
        if self.elapsed < TITLE_UPDATE_INTERVAL {
            return None;
        }
        let frames = self.frames as f32;
        let report = FrameReport {
            fps: frames / self.elapsed,
            frame_ms: self.elapsed * 1000.0 / frames,
        };
        *self = FrameStats::default();
        Some(report)
    }
}

/// 标题栏要显示的玩家信息。
#[derive(Clone, Copy, Debug)]
pub struct PlayerStatus {
    /// 玩家（相机）的位置。
    pub position: Vec3,
    /// 行走还是飞行。
    pub mode: Mode,
    /// 还剩多少点血，0 表示死了。
    pub health: u32,
}

/// 标题栏要显示的怪物信息。
#[derive(Clone, Copy, Debug)]
pub struct MobStatus {
    /// 现在有几个怪物；F5 关掉时是 `None`（显示 `mobs off`）。
    pub count: Option<usize>,
    /// 一共砍死了几个。
    pub kills: u32,
}

/// 标题栏里的统计文字，例如
/// `64 FPS | 15.6 ms | xyz 0.5 66.6 -3.2 | walk | HP 20/20 | 0 mobs, 0 kills | Planks | 289 chunks, 97 drawn | 31200 triangles | VSync on | Frustum live`。
///
/// `player` 是位置、行走 / 飞行和生命值（死了显示 `dead`），`selected` 是数字键选中、右键要放的方块，
/// `loaded` 是已经加载了（网格建好了）的区块数，`drawn` 是一帧实际画了多少（三角形数只算画了的），
/// `settings` 里取 VSync 和视锥是否冻结。
pub fn stats_text(
    report: &FrameReport,
    player: PlayerStatus,
    mobs: MobStatus,
    selected: Block,
    loaded: usize,
    drawn: DrawCounts,
    settings: &DebugSettings,
) -> String {
    let vsync = if settings.vsync { "on" } else { "off" };
    let frustum = if settings.freeze_frustum {
        "frozen"
    } else {
        "live"
    };
    let health = match player.health {
        0 => "dead".to_string(),
        points => format!("HP {points}/{MAX_HEALTH}"),
    };
    // 击杀数一直显示（F5 关掉怪物不清零）。
    let kills = mobs.kills;
    // F5 关掉怪物时显示 mobs off。
    let mobs = match mobs.count {
        Some(count) => format!("{count} mobs"),
        None => "mobs off".to_string(),
    };
    let position = player.position;
    format!(
        "{:.0} FPS | {:.1} ms | xyz {:.1} {:.1} {:.1} | {} | {health} | {mobs}, {kills} kills | {selected:?} | {loaded} chunks, {} drawn | {} triangles | VSync {vsync} | Frustum {frustum}",
        report.fps,
        report.frame_ms,
        position.x,
        position.y,
        position.z,
        player.mode.name(),
        drawn.chunks,
        drawn.triangles
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_settings_start_with_culling_and_vsync_on_and_the_frustum_live() {
        let settings = DebugSettings::default();
        assert!(!settings.wireframe);
        assert!(settings.cull_back_faces);
        assert!(settings.vsync);
        assert!(!settings.freeze_frustum);
    }

    /// 1/64 秒在二进制里能精确表示，32 帧正好 0.5 秒，不会有浮点误差。
    const FRAME: f32 = 1.0 / 64.0;

    #[test]
    fn reports_nothing_before_half_a_second() {
        let mut stats = FrameStats::default();
        for _ in 0..31 {
            assert!(stats.record(FRAME).is_none());
        }
    }

    #[test]
    fn reports_fps_and_average_frame_time_every_half_second() {
        let mut stats = FrameStats::default();
        for _ in 0..31 {
            stats.record(FRAME);
        }
        let report = stats.record(FRAME).expect("0.5 s have passed");
        assert_eq!(
            report,
            FrameReport {
                fps: 64.0,
                frame_ms: 15.625
            }
        );
    }

    #[test]
    fn starts_over_after_each_report() {
        let mut stats = FrameStats::default();
        for _ in 0..32 {
            stats.record(FRAME);
        }
        for _ in 0..31 {
            assert!(stats.record(FRAME).is_none());
        }
        assert!(stats.record(FRAME).is_some());
    }

    #[test]
    fn a_single_long_frame_reports_finite_numbers() {
        let mut stats = FrameStats::default();
        let report = stats.record(5.0).expect("5 s have passed");
        assert_eq!(
            report,
            FrameReport {
                fps: 0.2,
                frame_ms: 5000.0
            }
        );
    }

    #[test]
    fn stats_text_shows_mobs_and_kills_loaded_and_drawn_chunks_drawn_triangles_vsync_and_the_frustum()
     {
        let report = FrameReport {
            fps: 64.0,
            frame_ms: 15.625,
        };
        let drawn = DrawCounts {
            chunks: 97,
            triangles: 31200,
        };
        assert_eq!(
            stats_text(
                &report,
                PlayerStatus {
                    position: Vec3::new(0.5, 66.62, -3.27),
                    mode: Mode::Walk,
                    health: 20,
                },
                MobStatus {
                    count: Some(3),
                    kills: 2,
                },
                Block::Planks,
                289,
                drawn,
                &DebugSettings::default()
            ),
            "64 FPS | 15.6 ms | xyz 0.5 66.6 -3.3 | walk | HP 20/20 | 3 mobs, 2 kills | Planks | 289 chunks, 97 drawn | 31200 triangles | VSync on | Frustum live"
        );
        let settings = DebugSettings {
            vsync: false,
            freeze_frustum: true,
            ..DebugSettings::default()
        };
        assert_eq!(
            stats_text(
                &report,
                PlayerStatus {
                    position: Vec3::ZERO,
                    mode: Mode::Fly,
                    health: 7,
                },
                MobStatus {
                    count: None,
                    kills: 0,
                },
                Block::Grass,
                0,
                DrawCounts::default(),
                &settings
            ),
            "64 FPS | 15.6 ms | xyz 0.0 0.0 0.0 | fly | HP 7/20 | mobs off, 0 kills | Grass | 0 chunks, 0 drawn | 0 triangles | VSync off | Frustum frozen"
        );
    }

    #[test]
    fn stats_text_shows_dead_when_health_is_zero() {
        let report = FrameReport {
            fps: 60.0,
            frame_ms: 16.7,
        };
        let player = PlayerStatus {
            position: Vec3::ZERO,
            mode: Mode::Walk,
            health: 0,
        };
        let text = stats_text(
            &report,
            player,
            MobStatus {
                count: Some(0),
                kills: 0,
            },
            Block::Planks,
            1,
            DrawCounts::default(),
            &DebugSettings::default(),
        );
        assert!(text.contains("| walk | dead | 0 mobs, 0 kills | Planks |"));
    }
}
