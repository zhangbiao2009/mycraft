//! 选地图的画面（M12c）：按键进来，要写的几行字和选好的地图出去。纯逻辑，有单元测试；
//! 窗口、画字在 launch.rs 和 renderer/text.rs。
//!
//! ```text
//!                 MYCRAFT
//!
//!  Choose a map                          （当主机时：Choose a map to host）
//!
//!  > 1  Hills    The rolling hills you know. Monsters
//!                roam everywhere.
//!    2  Arena    A walled arena. Monsters pour out of  saved
//!                four corner pens - fight them together.
//!    …
//!
//!  Up/Down or 1-4 to choose, Enter to play
//! ```
//!
//! 两种样子：地图列表（上下键、W / S、数字键换一行，回车选）；选了有存档的地图时问一句
//! （C 接着玩，N 从头开始，Esc 回到列表）。只用键盘：菜单还没锁鼠标，也不用鼠标。
use std::sync::Arc;

use winit::keyboard::KeyCode;

use crate::maps::Map;
use crate::renderer::{GOLD, GREY, Line, WHITE};

/// 选好了：玩哪张地图，要不要从头开始（`--new`）。
pub struct Choice {
    pub map: Arc<Map>,
    pub new: bool,
}

/// 按了一个键以后。
pub enum Press {
    /// 这个键在这里没用。
    Nothing,
    /// 画面变了（换了一行、问了一句、回到了列表），要重写字。
    Changed,
    Chosen(Choice),
}

/// 介绍从第几个字符开始（"> 1  Hills    " 后面），折行时也接在这一列下面。
const ABOUT_COLUMN: usize = 14;
/// 介绍一行最多几个字符，再长就折到下一行。
const ABOUT_WIDTH: usize = 48;
/// 有存档的地图，第一行补空格补到这么长，后面写 `saved`：所有的 `saved` 对齐在同一列。
const SAVED_COLUMN: usize = ABOUT_COLUMN + ABOUT_WIDTH + 2;

/// 选地图的画面现在的样子。
pub struct Menu {
    /// 所有的地图（按 `maps::MAPS` 的顺序），和每张有没有存档。
    maps: Vec<Arc<Map>>,
    saved: Vec<bool>,
    /// 选着第几张。
    selected: usize,
    /// 在问"这张地图有存档，接着玩还是从头开始"。
    asking: bool,
    /// 当主机：标题写 "Choose a map to host"。
    host: bool,
}

impl Menu {
    /// `saved[i]`：第 i 张地图有没有存档。一开始选着第一张。
    pub fn new(maps: Vec<Arc<Map>>, saved: Vec<bool>, host: bool) -> Menu {
        assert_eq!(maps.len(), saved.len(), "one saved flag per map");
        Menu {
            maps,
            saved,
            selected: 0,
            asking: false,
            host,
        }
    }

    /// 按了一个键（只算按下，不算松开和自动重复）。
    pub fn press(&mut self, key: KeyCode) -> Press {
        if self.asking {
            return match key {
                KeyCode::KeyC => self.choose(false),
                KeyCode::KeyN => self.choose(true),
                KeyCode::Escape => {
                    self.asking = false;
                    Press::Changed
                }
                _ => Press::Nothing,
            };
        }
        let count = self.maps.len();
        match key {
            // 上下都绕回来：最上面再往上是最下面。
            KeyCode::ArrowUp | KeyCode::KeyW => {
                self.selected = (self.selected + count - 1) % count;
                Press::Changed
            }
            KeyCode::ArrowDown | KeyCode::KeyS => {
                self.selected = (self.selected + 1) % count;
                Press::Changed
            }
            KeyCode::Enter | KeyCode::NumpadEnter if self.saved[self.selected] => {
                self.asking = true;
                Press::Changed
            }
            KeyCode::Enter | KeyCode::NumpadEnter => self.choose(false),
            // 数字键只换到那一行，不直接开始（下面的提示说回车才开始）。
            _ => match digit(key) {
                Some(row) if row < count => {
                    self.selected = row;
                    Press::Changed
                }
                _ => Press::Nothing,
            },
        }
    }

    fn choose(&self, new: bool) -> Press {
        Press::Chosen(Choice {
            map: Arc::clone(&self.maps[self.selected]),
            new,
        })
    }

    /// 现在要写的几行字（样子见模块注释）。
    pub fn lines(&self) -> Vec<Line> {
        let mut lines = vec![Line::new("MYCRAFT").big().centered(), Line::new("")];
        if self.asking {
            let name = self.maps[self.selected].name;
            lines.extend([
                Line::new(format!("{name} has a save.")),
                Line::new(""),
                Line::new("C    Continue"),
                Line::new("N    Start over (the old save is kept as .old)"),
                Line::new("Esc  Back").color(GREY),
            ]);
            return lines;
        }
        lines.push(Line::new(if self.host {
            "Choose a map to host"
        } else {
            "Choose a map"
        }));
        lines.push(Line::new(""));
        for (index, map) in self.maps.iter().enumerate() {
            let chosen = index == self.selected;
            let marker = if chosen { '>' } else { ' ' };
            let color = if chosen { GOLD } else { WHITE };
            let mut about = wrap(map.about, ABOUT_WIDTH).into_iter();
            let mut first = format!(
                "{marker} {}  {:<8} {}",
                index + 1,
                map.name,
                about.next().unwrap_or_default()
            );
            if self.saved[index] {
                first = format!("{first:<SAVED_COLUMN$}saved");
            }
            lines.push(Line::new(first).color(color));
            for more in about {
                lines.push(Line::new(format!("{:ABOUT_COLUMN$}{more}", "")).color(color));
            }
        }
        lines.push(Line::new(""));
        lines.push(
            Line::new(format!(
                "Up/Down or 1-{} to choose, Enter to play",
                self.maps.len()
            ))
            .color(GREY),
        );
        // 当主机：选好地图才开端口（M12c），这之前别人 `--join` 找不到（M13）。
        if self.host {
            lines.push(Line::new("Others can join after you choose a map").color(GREY));
        }
        lines
    }
}

/// 数字键 1–9 是第几行（从 0 数）。
fn digit(key: KeyCode) -> Option<usize> {
    const DIGITS: [KeyCode; 9] = [
        KeyCode::Digit1,
        KeyCode::Digit2,
        KeyCode::Digit3,
        KeyCode::Digit4,
        KeyCode::Digit5,
        KeyCode::Digit6,
        KeyCode::Digit7,
        KeyCode::Digit8,
        KeyCode::Digit9,
    ];
    DIGITS.iter().position(|&d| d == key)
}

/// 把一段话按词折成每行最多 `width` 个字符；一个词比一行还长就硬切开。
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let mut word = word;
        // 一个词比一行还长：先切下放得下的部分。
        while word.len() > width {
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            let cut = word.floor_char_boundary(width);
            lines.push(word[..cut].to_string());
            word = &word[cut..];
        }
        if !line.is_empty() && line.len() + 1 + word.len() > width {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::maps::{Builder, Monsters, Terrain};

    /// 一行最多几个字符：真的地图和很长的介绍都不超过（最长的是有存档的一行，69 个）。
    const MENU_WIDTH: usize = 72;

    fn map(id: &'static str, name: &'static str, about: &'static str) -> Arc<Map> {
        Arc::new(Map::new(
            id,
            name,
            about,
            1,
            glam::IVec2::ZERO,
            Monsters::none(),
            Builder::new(1, Terrain::Flat { height: 60 }),
        ))
    }

    /// 四张地图，第二张（arena）有存档。
    fn menu(host: bool) -> Menu {
        Menu::new(
            vec![
                map("hills", "Hills", "Rolling hills."),
                map("arena", "Arena", "A walled arena."),
                map("castle", "Castle", "Hold the castle."),
                map("meadow", "Meadow", "A quiet meadow."),
            ],
            vec![false, true, false, false],
            host,
        )
    }

    /// 选好了的话：(地图的 id, 从不从头开始)。
    fn chosen(press: Press) -> Option<(&'static str, bool)> {
        match press {
            Press::Chosen(choice) => Some((choice.map.id, choice.new)),
            Press::Nothing | Press::Changed => None,
        }
    }

    fn texts(menu: &Menu) -> Vec<String> {
        menu.lines().into_iter().map(|line| line.text).collect()
    }

    /// 选着的那一行（以 `>` 开头的）。
    fn selected_row(menu: &Menu) -> String {
        texts(menu)
            .into_iter()
            .find(|text| text.starts_with('>'))
            .expect("one row is selected")
    }

    #[test]
    fn starts_on_the_first_map() {
        let menu = menu(false);
        assert!(selected_row(&menu).starts_with("> 1  Hills"));
    }

    #[test]
    fn down_and_s_move_down_and_wrap() {
        let mut menu = menu(false);
        assert!(matches!(menu.press(KeyCode::ArrowDown), Press::Changed));
        assert!(selected_row(&menu).starts_with("> 2  Arena"));
        assert!(matches!(menu.press(KeyCode::KeyS), Press::Changed));
        menu.press(KeyCode::ArrowDown);
        assert!(selected_row(&menu).starts_with("> 4  Meadow"));
        menu.press(KeyCode::KeyS);
        assert!(selected_row(&menu).starts_with("> 1  Hills"));
    }

    #[test]
    fn up_and_w_move_up_and_wrap() {
        let mut menu = menu(false);
        assert!(matches!(menu.press(KeyCode::ArrowUp), Press::Changed));
        assert!(selected_row(&menu).starts_with("> 4  Meadow"));
        menu.press(KeyCode::KeyW);
        assert!(selected_row(&menu).starts_with("> 3  Castle"));
    }

    #[test]
    fn a_digit_selects_that_map_without_starting_it() {
        let mut menu = menu(false);
        assert!(matches!(menu.press(KeyCode::Digit3), Press::Changed));
        assert!(selected_row(&menu).starts_with("> 3  Castle"));
    }

    #[test]
    fn a_digit_past_the_last_map_does_nothing() {
        let mut menu = menu(false);
        assert!(matches!(menu.press(KeyCode::Digit5), Press::Nothing));
        assert!(selected_row(&menu).starts_with("> 1  Hills"));
    }

    #[test]
    fn enter_without_a_save_plays_it_fresh() {
        let mut menu = menu(false);
        menu.press(KeyCode::Digit3);
        assert_eq!(chosen(menu.press(KeyCode::Enter)), Some(("castle", false)));
        let mut menu = self::menu(false);
        assert_eq!(
            chosen(menu.press(KeyCode::NumpadEnter)),
            Some(("hills", false))
        );
    }

    #[test]
    fn enter_with_a_save_asks_first() {
        let mut menu = menu(false);
        menu.press(KeyCode::Digit2);
        assert!(matches!(menu.press(KeyCode::Enter), Press::Changed));
        let shown = texts(&menu);
        assert!(
            shown.contains(&"Arena has a save.".to_string()),
            "{shown:?}"
        );
        assert!(shown.contains(&"C    Continue".to_string()), "{shown:?}");
        assert!(
            shown.contains(&"N    Start over (the old save is kept as .old)".to_string()),
            "{shown:?}"
        );
        assert!(shown.contains(&"Esc  Back".to_string()), "{shown:?}");
    }

    #[test]
    fn c_continues_and_n_starts_over() {
        let mut menu = menu(false);
        menu.press(KeyCode::Digit2);
        menu.press(KeyCode::Enter);
        assert_eq!(chosen(menu.press(KeyCode::KeyC)), Some(("arena", false)));
        let mut menu = self::menu(false);
        menu.press(KeyCode::Digit2);
        menu.press(KeyCode::Enter);
        assert_eq!(chosen(menu.press(KeyCode::KeyN)), Some(("arena", true)));
    }

    #[test]
    fn escape_goes_back_to_the_same_row() {
        let mut menu = menu(false);
        menu.press(KeyCode::Digit2);
        menu.press(KeyCode::Enter);
        assert!(matches!(menu.press(KeyCode::Escape), Press::Changed));
        assert!(selected_row(&menu).starts_with("> 2  Arena"));
        // 列表上按 Esc 什么也不做（关窗口才是退出）。
        assert!(matches!(menu.press(KeyCode::Escape), Press::Nothing));
    }

    #[test]
    fn while_asking_the_list_keys_do_nothing() {
        let mut menu = menu(false);
        menu.press(KeyCode::Digit2);
        menu.press(KeyCode::Enter);
        for key in [
            KeyCode::ArrowDown,
            KeyCode::ArrowUp,
            KeyCode::KeyS,
            KeyCode::Digit1,
            KeyCode::Enter,
        ] {
            assert!(matches!(menu.press(key), Press::Nothing), "{key:?}");
        }
        assert_eq!(chosen(menu.press(KeyCode::KeyC)), Some(("arena", false)));
    }

    #[test]
    fn lines_mark_the_selected_map_and_saved_maps() {
        let menu = menu(false);
        let lines = menu.lines();
        let row = |start: &str| {
            lines
                .iter()
                .find(|line| line.text.trim_start_matches(['>', ' ']).starts_with(start))
                .unwrap_or_else(|| panic!("no row {start}"))
        };
        assert_eq!(row("1  Hills").text, "> 1  Hills    Rolling hills.");
        assert_eq!(row("1  Hills").color, GOLD);
        let arena = row("2  Arena");
        assert!(arena.text.starts_with("  2  Arena    A walled arena."));
        assert!(arena.text.ends_with("saved"));
        assert_eq!(arena.text.len(), 69);
        assert_ne!(arena.color, GOLD);
        assert!(!row("3  Castle").text.contains("saved"));
        assert_eq!(lines[0].text, "MYCRAFT");
        assert_eq!(lines[0].size, 2);
        assert_eq!(
            lines.last().unwrap().text,
            "Up/Down or 1-4 to choose, Enter to play"
        );
    }

    #[test]
    fn the_host_is_asked_to_choose_a_map_to_host() {
        assert!(texts(&menu(true)).contains(&"Choose a map to host".to_string()));
        assert!(texts(&menu(false)).contains(&"Choose a map".to_string()));
    }

    /// 当主机时，地图列表最下面提醒：选好地图别人才能加入（M13）。问 Continue / Start over 的
    /// 那一屏不写；不当主机时不写。
    #[test]
    fn the_host_is_told_others_join_after_choosing() {
        const HINT: &str = "Others can join after you choose a map";
        let hosting = menu(true);
        let shown = texts(&hosting);
        assert_eq!(shown.last().map(String::as_str), Some(HINT), "{shown:?}");
        assert!(!texts(&menu(false)).contains(&HINT.to_string()));

        let mut asking = menu(true);
        asking.press(KeyCode::Digit2);
        assert!(matches!(asking.press(KeyCode::Enter), Press::Changed));
        assert!(!texts(&asking).contains(&HINT.to_string()));
    }

    /// 介绍太长就折到下一行（接在介绍下面），每一行都不超过菜单的宽度；真的地图也是。
    #[test]
    fn long_abouts_wrap_and_every_line_fits() {
        const LONG: &str = "Twenty words of about text that go on and on, much longer than the \
                            menu is wide, so they have to wrap twice.";
        assert!(LONG.len() >= 100);
        let menu = Menu::new(vec![map("long", "Long", LONG)], vec![true], false);
        let shown = texts(&menu);
        let first = shown
            .iter()
            .position(|t| t.starts_with("> 1  Long"))
            .unwrap();
        let indent = " ".repeat(14);
        assert!(shown[first + 1].starts_with(&indent));
        assert!(!shown[first + 1].trim_start().is_empty());
        let rebuilt: Vec<&str> = shown[first..]
            .iter()
            .take_while(|t| t.starts_with("> 1") || t.starts_with(&indent))
            .map(|t| {
                let about = &t[14..];
                about.strip_suffix("saved").unwrap_or(about).trim()
            })
            .collect();
        assert_eq!(rebuilt.join(" "), LONG);
        let real: Vec<Arc<Map>> = crate::maps::MAPS
            .iter()
            .map(|info| Arc::new((info.build)()))
            .collect();
        let saved = vec![true; real.len()];
        for menu in [menu, Menu::new(real, saved, true)] {
            for text in texts(&menu) {
                assert!(text.len() <= MENU_WIDTH, "{text:?} is {} long", text.len());
            }
        }
    }
}
