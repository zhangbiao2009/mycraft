//! 写字（M12c）：把几行英文排在窗口中间，算出要画的小方块。纯几何，有单元测试；
//! 画还是走 HUD 的管线（见 hud.rs）。
//!
//! ## 字从哪里来
//!
//! `font8x8` 库里每个 ASCII 字符是 8 行、每行一个字节：第 i 位是 1，从左数第 i 列就亮。
//! 比如 "A"：
//!
//! ```text
//!  0x0C  ..##....      第 0 位在最左边，所以 0x0C = 0b0000_1100 是第 2、3 列
//!  0x1E  .####...
//!  0x33  ##..##..
//!  0x33  ##..##..
//!  0x3F  ######..
//!  0x33  ##..##..
//!  0x33  ##..##..
//!  0x00  ........
//! ```
//!
//! 每个亮的点画成一个小正方形。一行里挨着的亮点合成一个长条（一个矩形 6 个顶点），
//! 顶点少很多："A" 的第 4 行是一个矩形，不是 6 个。
//!
//! ## 怎么排、为什么不糊
//!
//! 一个点叫一个"单位"；普通字一个字 8 × 8 个单位，大字（`size` = 2）16 × 16。
//! 行和行之间空 4 个单位（大字空 8）。整块字有多宽、多高（单位）先数出来，
//! 再定一个单位是几个物理像素（`dot`）：放得下窗口的 90% 的最大**整数**。
//!
//! 为什么要整数：一个点要是 2.5 个像素，有的点画成 2 个像素宽、有的 3 个，字就歪歪扭扭、
//! 一边粗一边细（和心为什么要对齐到整像素一样，见 `hud::heart_row_vertices`）。
//! 整数的 `dot`、整数的左上角，每条边都正好在像素的边上，一个点永远是 `dot × dot` 的正方形，
//! 也不会被拉伸：窗口变宽变扁都一样。窗口小到放不下时 `dot` 是 1，字会超出窗口，但不会更小。
//!
//! ## 放在哪里（`Place`）
//!
//! - `Middle`：整块字放在窗口正中，`dot` 尽量大（上面说的 90%）。选地图的画面用（M12c），底色是深的。
//! - `Top`（M12d，目标的进度和输赢）：水平居中，离窗口上边 `TOP_MARGIN` 个单位。`dot` 固定是
//!   2 × 缩放比例（取整，至少 1），和心一样跟着屏幕的缩放走，不跟着窗口大小变；窗口窄到一行放不下
//!   90% 的宽时才缩小。这些字画在世界上面，天是浅蓝的，白字看不清，所以每个字先在右下方错开
//!   一个单位画一遍深色的影子，再画字本身：先画完所有影子，影子就不会盖住别的字。

use font8x8::legacy::BASIC_LEGACY;

pub use crate::renderer::hud::{GOLD, RED, WHITE};
use crate::renderer::hud::{HudVertex, OUTLINE, pixel_rect};

/// 提示用的浅灰色：sRGB (160, 160, 160) 的线性值。比 HUD 里空心的灰（70）亮，深色底上看得清。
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
    /// 线性空间的 RGBA（为什么见 `HudVertex`）。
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

    /// 这一行有多宽（单位）。
    fn width(&self) -> u32 {
        self.text.chars().count() as u32 * GLYPH * self.size
    }
}

/// 一整块字放在窗口的哪里（见模块注释"放在哪里"）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// 窗口正中，字尽量大：选地图的画面。
    Middle,
    /// 窗口上方正中，字的大小跟着缩放比例走，带影子：玩的时候目标的进度和输赢。
    Top,
}

/// `Top` 的字离窗口上边几个单位。
const TOP_MARGIN: u32 = 6;
/// `Top` 的一个单位是缩放比例的几倍（物理像素）：和心的一格一样大。
const TOP_DOT: f32 = 2.0;

/// 一个字的点阵是 8 × 8 个点。
const GLYPH: u32 = 8;
/// 每行字下面空几个单位（大字加倍）。
const LINE_GAP: u32 = 4;

/// 排好的一整块字在窗口里的位置，单位是物理像素（从窗口左上角数起）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// 一个单位是几个物理像素（整数）。
    pub dot: u32,
    pub left: u32,
    pub top: u32,
    pub width: u32,
    pub height: u32,
}

/// 把 `lines` 排在 `width × height` 的窗口里 `place` 那里（见模块注释）。`scale` 是窗口的缩放比例，
/// 只有 `Top` 用。
pub fn layout(lines: &[Line], place: Place, width: u32, height: u32, scale: f32) -> Layout {
    // 整块字的宽、高（单位）。最后一行下面不空。
    let units_wide = lines.iter().map(Line::width).max().unwrap_or(0);
    let units_high = lines
        .iter()
        .map(|line| (GLYPH + LINE_GAP) * line.size)
        .sum::<u32>()
        .saturating_sub(lines.last().map_or(0, |line| LINE_GAP * line.size));
    // 一个单位几个像素：宽、高都放得下 90% 的最大整数，至少 1。
    let fit = |room: u32, units: u32| (room * 9 / 10).checked_div(units).unwrap_or(u32::MAX);
    let dot = match place {
        Place::Middle => fit(width, units_wide).min(fit(height, units_high)),
        // 上方的字只看宽：高度不够时往下超出去也比字小得看不清好。
        Place::Top => ((TOP_DOT * scale).round().max(1.0) as u32).min(fit(width, units_wide)),
    }
    .max(1);
    let (block_width, block_height) = (units_wide * dot, units_high * dot);
    Layout {
        dot,
        left: width.saturating_sub(block_width) / 2,
        top: match place {
            Place::Middle => height.saturating_sub(block_height) / 2,
            Place::Top => TOP_MARGIN * dot,
        },
        width: block_width,
        height: block_height,
    }
}

/// `lines` 要画的小矩形（排法见 `layout`）：每个字的每一行里，连着的亮点一个矩形。
/// `Top` 的字前面先放一遍影子（见模块注释）。
pub fn text_vertices(
    lines: &[Line],
    place: Place,
    width: u32,
    height: u32,
    scale: f32,
) -> Vec<HudVertex> {
    let at = layout(lines, place, width, height, scale);
    let mut out = Vec::new();
    if place == Place::Top {
        draw_lines(lines, at, (width, height), Some(OUTLINE), &mut out);
    }
    draw_lines(lines, at, (width, height), None, &mut out);
    out
}

/// 把排好（`at`）的 `lines` 画成小矩形加到 `out` 后面。`shadow` 是影子的颜色：
/// 有的话每个矩形往右、往下各错开一个单位，都用这个颜色；没有就是字本身。
fn draw_lines(
    lines: &[Line],
    at: Layout,
    (width, height): (u32, u32),
    shadow: Option<[f32; 4]>,
    out: &mut Vec<HudVertex>,
) {
    let screen = (width as f32, height as f32);
    // 这一行的顶边离整块的顶边几个单位。
    let mut row_top = 0;
    for line in lines {
        let unit = at.dot * line.size;
        let indent = match line.align {
            Align::Left => 0,
            Align::Center => (at.width - line.width() * at.dot) / 2,
        };
        // 影子错开一个单位：往右是 x 加，往下是"从上边数"加。
        let shift = if shadow.is_some() { unit } else { 0 };
        let line_left = at.left + indent + shift;
        let color = shadow.unwrap_or(line.color);
        for (index, c) in line.text.chars().enumerate() {
            let char_left = line_left + index as u32 * GLYPH * unit;
            for (row, bits) in glyph(c).into_iter().enumerate() {
                // 从窗口上边数的像素；`pixel_rect` 要从下边数，换一下。
                let top = at.top + row_top * at.dot + row as u32 * unit + shift;
                let (y_low, y_high) = (
                    height as f32 - (top + unit) as f32,
                    height as f32 - top as f32,
                );
                for (start, end) in runs(bits) {
                    let lo = (char_left + start * unit, y_low);
                    let hi = (char_left + end * unit, y_high);
                    out.extend(pixel_rect(
                        (lo.0 as f32, lo.1),
                        (hi.0 as f32, hi.1),
                        screen,
                        color,
                    ));
                }
            }
        }
        row_top += (GLYPH + LINE_GAP) * line.size;
    }
}

/// 一个字符的 8 行点阵（第 0 行在上）。不是 ASCII 的字符（比如中文、é）画成 `?`：
/// font8x8 的这张表只有 ASCII，中文要字体文件，不做（见规格）。
fn glyph(c: char) -> [u8; 8] {
    let c = if c.is_ascii() { c } else { '?' };
    BASIC_LEGACY[c as usize]
}

/// 一行点阵里连着的亮点：每段是 [开始列, 结束列)。第 i 位是从左数第 i 列。
fn runs(bits: u8) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let mut start = None;
    for col in 0..=GLYPH {
        let lit = col < GLYPH && bits & (1 << col) != 0;
        match (lit, start) {
            (true, None) => start = Some(col),
            (false, Some(from)) => {
                out.push((from, col));
                start = None;
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 顶点换回物理像素（从窗口左上角数起），每 6 个一个矩形：(左, 上, 右, 下)。
    fn rects(vertices: &[HudVertex], width: u32, height: u32) -> Vec<(f32, f32, f32, f32)> {
        vertices
            .chunks(6)
            .map(|quad| {
                let (mut left, mut right) = (f32::MAX, f32::MIN);
                let (mut top, mut bottom) = (f32::MAX, f32::MIN);
                for v in quad {
                    let x = (v.position[0] + 1.0) / 2.0 * width as f32;
                    let y = (1.0 - v.position[1]) / 2.0 * height as f32;
                    left = left.min(x);
                    right = right.max(x);
                    top = top.min(y);
                    bottom = bottom.max(y);
                }
                (left, top, right, bottom)
            })
            .collect()
    }

    fn menu_like() -> Vec<Line> {
        vec![
            Line::new("MYCRAFT").big().centered(),
            Line::new(""),
            Line::new("Choose a map"),
            Line::new("> 1  Hills    The rolling hills you know.").color(GOLD),
            Line::new("Up/Down or 1-4 to choose, Enter to play").color(GREY),
        ]
    }

    #[test]
    fn no_lines_no_vertices() {
        assert!(text_vertices(&[], Place::Middle, 1280, 720, 1.0).is_empty());
    }

    /// "A" 在 font8x8 里是 [0x0C, 0x1E, 0x33, 0x33, 0x3F, 0x33, 0x33, 0x00]，第 i 位是从左数第 i 列。
    #[test]
    fn a_letter_is_drawn_from_its_font8x8_dots() {
        let lines = [Line::new("A")];
        let at = layout(&lines, Place::Middle, 800, 600, 1.0);
        let d = at.dot as f32;
        let (left, top) = (at.left as f32, at.top as f32);
        let found = rects(
            &text_vertices(&lines, Place::Middle, 800, 600, 1.0),
            800,
            600,
        );
        let row = |r: f32| {
            let mut spans: Vec<(f32, f32)> = found
                .iter()
                .filter(|q| (q.1 - (top + r * d)).abs() < 0.01)
                // 顶点是 NDC 换回来的，有一点浮点误差：取整到点。
                .map(|q| (((q.0 - left) / d).round(), ((q.2 - left) / d).round()))
                .collect();
            spans.sort_by(|a, b| a.0.total_cmp(&b.0));
            spans
        };
        assert_eq!(row(0.0), vec![(2.0, 4.0)]);
        assert_eq!(row(1.0), vec![(1.0, 5.0)]);
        assert_eq!(row(2.0), vec![(0.0, 2.0), (4.0, 6.0)]);
        assert_eq!(row(4.0), vec![(0.0, 6.0)]);
        assert_eq!(row(7.0), vec![]);
        // 每一行都是 1 个点高。
        assert!(found.iter().all(|q| (q.3 - q.1 - d).abs() < 0.01));
    }

    #[test]
    fn every_vertex_sits_on_a_whole_physical_pixel() {
        for (width, height) in [(1280, 720), (1001, 777), (641, 479)] {
            for q in rects(
                &text_vertices(&menu_like(), Place::Middle, width, height, 1.0),
                width,
                height,
            ) {
                for v in [q.0, q.1, q.2, q.3] {
                    assert!(
                        (v - v.round()).abs() < 0.01,
                        "{v} in a {width}×{height} window"
                    );
                }
            }
        }
    }

    #[test]
    fn the_block_is_centred_in_any_window() {
        for (width, height) in [(1280, 720), (1001, 777), (641, 479)] {
            let at = layout(&menu_like(), Place::Middle, width, height, 1.0);
            assert!(
                [width, width - 1].contains(&(2 * at.left + at.width)),
                "{at:?}"
            );
            assert!(
                [height, height - 1].contains(&(2 * at.top + at.height)),
                "{at:?}"
            );
            // 画出来的点都在这一块里面。
            for q in rects(
                &text_vertices(&menu_like(), Place::Middle, width, height, 1.0),
                width,
                height,
            ) {
                assert!(q.0 >= at.left as f32 - 0.01 && q.2 <= (at.left + at.width) as f32 + 0.01);
                assert!(q.1 >= at.top as f32 - 0.01 && q.3 <= (at.top + at.height) as f32 + 0.01);
            }
        }
    }

    #[test]
    fn the_text_fills_at_most_nine_tenths_of_the_window() {
        for (width, height) in [(1280, 720), (1001, 777), (641, 479), (2560, 1440)] {
            let at = layout(&menu_like(), Place::Middle, width, height, 1.0);
            assert!(
                at.width * 10 <= width * 9 && at.height * 10 <= height * 9,
                "{at:?}"
            );
        }
        // 窗口大一倍，点至少大一倍（取整数：floor(2x) 可能比 2·floor(x) 多 1）。
        let small = layout(&menu_like(), Place::Middle, 1280, 720, 1.0).dot;
        assert!(layout(&menu_like(), Place::Middle, 2560, 1440, 1.0).dot >= 2 * small);
    }

    /// 一个点是正方形：普通字的每个矩形高 1 个点、宽是点的整数倍；大字的点是 2 倍。
    #[test]
    fn dots_are_square() {
        let lines = [Line::new("MYCRAFT").big(), Line::new("Hills and Arena")];
        let at = layout(&lines, Place::Middle, 1280, 720, 1.0);
        let d = at.dot as f32;
        // 大字那一行占上面 8 × 2 个单位。
        let big_bottom = at.top as f32 + 16.0 * d;
        for q in rects(
            &text_vertices(&lines, Place::Middle, 1280, 720, 1.0),
            1280,
            720,
        ) {
            let unit = if q.3 <= big_bottom + 0.01 { 2.0 * d } else { d };
            assert!((q.3 - q.1 - unit).abs() < 0.01, "{q:?}");
            let columns = (q.2 - q.0) / unit;
            assert!((columns - columns.round()).abs() < 0.01, "{q:?}");
        }
    }

    /// 居中的一行：整块 80 个单位宽（10 个字），"A" 8 个单位宽，从第 36 个单位开始；
    /// "A" 的第 0 行从它的第 2 列开始。
    #[test]
    fn a_centred_line_sits_in_the_middle_of_the_block() {
        let lines = [Line::new("A").centered(), Line::new("0123456789")];
        let at = layout(&lines, Place::Middle, 1280, 720, 1.0);
        let first_row = rects(
            &text_vertices(&lines, Place::Middle, 1280, 720, 1.0),
            1280,
            720,
        )
        .iter()
        .filter(|q| (q.1 - at.top as f32).abs() < 0.01)
        .map(|q| q.0)
        .fold(f32::MAX, f32::min);
        assert_eq!(first_row, (at.left + (36 + 2) * at.dot) as f32);
    }

    #[test]
    fn a_tiny_window_still_draws_one_pixel_dots() {
        let lines = [Line::new("x".repeat(60))];
        let at = layout(&lines, Place::Middle, 200, 120, 1.0);
        assert_eq!(at.dot, 1);
        assert!(!text_vertices(&lines, Place::Middle, 200, 120, 1.0).is_empty());
    }

    #[test]
    fn a_character_outside_ascii_is_drawn_as_a_question_mark() {
        let accented = text_vertices(&[Line::new("é")], Place::Middle, 800, 600, 1.0);
        assert!(!accented.is_empty());
        assert_eq!(
            accented,
            text_vertices(&[Line::new("?")], Place::Middle, 800, 600, 1.0)
        );
    }

    // ---- 屏幕上方的字（M12d）----

    #[test]
    fn top_text_uses_two_pixels_per_scale_under_a_margin() {
        let lines = [Line::new("Time left: 5:00").centered()];
        let at = layout(&lines, Place::Top, 1280, 720, 1.0);
        assert_eq!(at.dot, 2);
        assert_eq!(at.top, TOP_MARGIN * 2);
        assert_eq!(at.left, (1280 - at.width) / 2);
        assert_eq!(layout(&lines, Place::Top, 2560, 1440, 2.0).dot, 4);
        assert_eq!(layout(&lines, Place::Top, 1920, 1080, 1.5).dot, 3);
    }

    #[test]
    fn top_text_shrinks_to_fit_a_narrow_window() {
        // 25 个字 × 8 = 200 单位；窗口 300 宽：90% 是 270，一个单位只能 1 像素。
        let lines = [Line::new("Press Enter to play again")];
        let at = layout(&lines, Place::Top, 300, 600, 2.0);
        assert_eq!(at.dot, 1);
        assert!(at.width <= 270);
    }

    #[test]
    fn top_text_has_a_shadow_drawn_first() {
        let lines = [Line::new("I")];
        let middle = text_vertices(&lines, Place::Middle, 800, 600, 1.0);
        let top = text_vertices(&lines, Place::Top, 800, 600, 1.0);
        assert_eq!(top.len(), 2 * middle.len());
        let half = top.len() / 2;
        assert!(top[..half].iter().all(|v| v.color == OUTLINE));
        assert!(top[half..].iter().all(|v| v.color == WHITE));
        // 影子往右下错开一个单位（2 像素）：每个矩形都一样。
        let (shadows, letters) = (rects(&top[..half], 800, 600), rects(&top[half..], 800, 600));
        // 顶点是 NDC，换回像素有一点点误差，取整再比。
        for (shadow, letter) in shadows.iter().zip(&letters) {
            assert_eq!(shadow.0.round(), letter.0.round() + 2.0);
            assert_eq!(shadow.1.round(), letter.1.round() + 2.0);
        }
    }

    #[test]
    fn the_menu_has_no_shadow() {
        let lines = [Line::new("I")];
        let middle = text_vertices(&lines, Place::Middle, 800, 600, 1.0);
        assert!(middle.iter().all(|v| v.color == WHITE));
    }
}
