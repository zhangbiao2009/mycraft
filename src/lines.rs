//! 屏幕上要写的字：一行字（`Line`）、怎么对齐、用什么颜色。不碰 GPU：
//! 规则和界面（goal.rs、menu.rs）只说要写什么，排版和画在 renderer/text.rs。
//! 颜色是线性空间的 RGBA（为什么见 `renderer/flat.rs` 的 `HudVertex`），心和蓄力条（renderer/hud.rs）也用这几种。

/// 心满的部分（hud.rs）：sRGB (220, 30, 30) 的线性值。`YOU LOST` 也是这个红（M12d）。
pub const RED: [f32; 4] = [0.716, 0.013, 0.013, 1.0];
/// 字的默认颜色；死亡画面上鼠标的身体、没拉满的蓄力条（hud.rs）：sRGB (231, 231, 231) 的线性值。
pub const WHITE: [f32; 4] = [0.8, 0.8, 0.8, 1.0];
/// 亮着的左键、拉满的蓄力条（hud.rs，金黄色）：sRGB (255, 220, 60) 的线性值。暗着时左键和身体一样白。
pub const GOLD: [f32; 4] = [1.0, 0.716, 0.045, 1.0];
/// 提示用的浅灰色：sRGB (160, 160, 160) 的线性值。比心空的部分的灰（hud.rs 的 `EMPTY_GREY`，70）亮，深色底上看得清。
pub const GREY: [f32; 4] = [0.352, 0.352, 0.352, 1.0];

/// 一行字在整块字里怎么摆。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
}

/// 一行字。
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub text: String,
    /// 线性空间的 RGBA（为什么见 `renderer/flat.rs` 的 `HudVertex`）。
    pub color: [f32; 4],
    /// 一个字的点阵里一个点画成几个"单位"见方：1 是普通字，2 是大字（标题）。
    pub size: u32,
    pub align: Align,
}

impl Line {
    /// 一行普通大小、靠左、白色的字。
    pub fn new(text: impl Into<String>) -> Line {
        Line {
            text: text.into(),
            color: WHITE,
            size: 1,
            align: Align::Left,
        }
    }

    /// 大字：每个点 2 × 2 个单位。
    pub fn big(self) -> Line {
        Line { size: 2, ..self }
    }

    /// 在整块字里居中。
    pub fn centered(self) -> Line {
        Line {
            align: Align::Center,
            ..self
        }
    }

    pub fn color(self, color: [f32; 4]) -> Line {
        Line { color, ..self }
    }
}
