//! 键盘、鼠标、焦点：`App::window_event` 按事件分到这里的方法（哪个分支什么时候走，见 app/mod.rs 里分支上面的注释）。
//! 移动键按着没有、连按两下跑不跑，记在 `crate::input::MoveKeys`（input.rs）。

use std::time::Instant;

use winit::event::{KeyEvent, MouseButton};
use winit::keyboard::{KeyCode, PhysicalKey};

use super::App;
use super::edits::change_blocks;
use crate::combat::{self, Swing, Weapon};
use crate::input::{self, MoveKeys};
use crate::net::protocol::{Act, Edits};
use crate::player;
use crate::renderer::Renderer;
use crate::sound::{self, Sound};
// 只有调试版的 F12（故意卡住主线程）用到。
#[cfg(debug_assertions)]
use crate::watchdog::Stage;
use crate::world::BlockChange;
use crate::world::block::Block;

/// 数字键 1–7，依次对应 `Block::HOTBAR` 里的方块。长度写成 `HOTBAR.len()`，两边对不上时编译不过。
const HOTBAR_KEYS: [KeyCode; Block::HOTBAR.len()] = [
    KeyCode::Digit1,
    KeyCode::Digit2,
    KeyCode::Digit3,
    KeyCode::Digit4,
    KeyCode::Digit5,
    KeyCode::Digit6,
    KeyCode::Digit7,
];
/// 调试版按 F12 时主线程故意卡住多久：比看门狗的两个阈值（3 秒、10 秒）都长。
#[cfg(debug_assertions)]
const SIMULATED_HANG: std::time::Duration = std::time::Duration::from_secs(15);

impl App {
    /// 没锁定时左键点窗口：只锁定鼠标。
    pub(super) fn grab_on_click(&mut self, renderer: &Renderer) {
        // 先告诉看门狗"锁着"再去锁：X 服务器一抓上，桌面就被锁住了（见 `Heartbeat::grab`）。
        self.heartbeat.grab(|| {
            input::grab_cursor(renderer.window(), &mut self.cursor_grabbed);
            self.cursor_grabbed
        });
    }

    /// 锁定以后按下鼠标键：挥剑、挖、拉弓、放方块；死了时左键是复活。
    pub(super) fn press_button(&mut self, button: MouseButton) {
        if self.player.health().is_dead() {
            if button == MouseButton::Left && self.player.request_respawn() {
                log::info!("Respawned");
            }
            return;
        }
        let (eye, look) = (self.camera.position(), self.camera.forward());
        let hit = player::target(&self.world, eye, look);
        match button {
            MouseButton::Left if self.weapon == Weapon::Bow => self.bow.start(),
            MouseButton::Left => {
                // 每次按下都挥一下剑（"嗖"）；砍不砍得到怪物，看下面。
                self.sword.swing(self.player.falling());
                self.audio.play(Sound::Swing);
                // 别人那里在我眼睛那儿"嗖"一声（M11e）。
                self.session.act(Act::Swing { eye });
                // 怪物要在 3.5 格以内，并且比准星对着的方块近（不能隔着方块砍）。
                let reach = combat::sword_reach(eye, look, hit.map(|hit| hit.block));
                // 一个人玩、主机对着自己的 `Mobs` 挥剑；加入的一方对着画着的主机的怪物挥剑，
                // 砍中了告诉主机（M11d，见 `Session::swing`）。
                let swing = self.session.swing(
                    Instant::now(),
                    &mut self.mobs,
                    eye,
                    look,
                    reach,
                    &mut self.sword,
                );
                match swing {
                    // 没对着怪物：和原来一样挖方块（联机时由主机说了算，见 `change_blocks`）。
                    Swing::Miss => {
                        if let Some(hit) = hit {
                            change_blocks(
                                &self.session,
                                &mut self.world,
                                &mut self.audio,
                                Edits::one(BlockChange {
                                    pos: hit.block,
                                    block: Block::Air,
                                }),
                            );
                        }
                    }
                    // 对着怪物但还在冷却，或者只对着正在倒下的怪物：
                    // 只挥剑，不扣血，也不挖它身后的方块。
                    Swing::Cooldown | Swing::Falling => {}
                    // 砍中了（剑的冷却已经开始了，见 `combat::swing_on`）："啪"马上响，
                    // 跳劈是"咔啪"（M14b，`sound::sword_hit`）。
                    // 怪物就在 3.5 格以内，声音直接放在玩家身上。还剩多少血、砍没砍死
                    // 在 `Event::Struck` 里报（见 app/frame.rs 的 `flash_and_events`）。
                    Swing::Hit { .. } => self.audio.play(sound::sword_hit(&self.sword)),
                    // 砍中了别人（M13）："啪"马上响，不挖他身后的方块。他掉没掉血、
                    // "哎"不"哎"，由主机算好、他那台电脑扣（见 `Session::take_hurts`）。
                    Swing::HitPlayer { id } => {
                        log::info!("Hit player {id}");
                        self.audio.play(sound::sword_hit(&self.sword));
                    }
                }
            }
            // 检查会不会放进身体里时，自己用物理上的真实位置，不用插值后的相机位置；
            // 联机时别人的身体也挡路，按这一刻画他的位置（自己屏幕上看到的）。
            // 没对着方块时什么也不放。
            MouseButton::Right => {
                let Some(hit) = hit else {
                    return;
                };
                let mut bodies = vec![self.player.aabb()];
                bodies.extend(
                    self.session
                        .others_feet(Instant::now())
                        .into_iter()
                        .map(player::aabb_at),
                );
                match player::place_target(&self.world, hit, &bodies) {
                    Ok(pos) => change_blocks(
                        &self.session,
                        &mut self.world,
                        &mut self.audio,
                        Edits::one(BlockChange {
                            pos,
                            block: self.selected,
                        }),
                    ),
                    Err(reason) => {
                        log::info!("Cannot place {:?}: {reason:?}", self.selected)
                    }
                }
            }
            _ => {}
        }
    }

    /// 松开左键：拉着弓就射出去。
    pub(super) fn release_left(&mut self) {
        if let Some(draw) = self.bow.release() {
            let (eye, look) = (self.camera.position(), self.camera.forward());
            self.arrows.shoot(self.session.me(), eye, look, draw);
            self.audio.play(Sound::Shoot);
            // 别人那里也飞一支一样的箭（M11e）。
            self.session.act(Act::Shot { eye, look, draw });
            log::info!("Shot an arrow (draw {draw:.2})");
        }
    }

    /// 按下、松开一个键（不含自动重复）。
    pub(super) fn press_key(&mut self, renderer: &Renderer, event: KeyEvent) {
        let PhysicalKey::Code(code) = event.physical_key else {
            return;
        };
        let pressed = event.state.is_pressed();
        // 带上按下的时刻：连按两下 W 就跑（M14b，见 input.rs）。
        self.keys.set(code, pressed, Instant::now());
        if !pressed {
            return;
        }
        match code {
            KeyCode::Escape => {
                self.heartbeat.calling_window_system(|| {
                    input::release_cursor(renderer.window(), &mut self.cursor_grabbed)
                });
                self.heartbeat.set_grabbed(self.cursor_grabbed);
            }
            // 换武器（拉到一半的弓在下一帧松掉，见 `can_draw`）。
            KeyCode::KeyQ => {
                self.weapon = self.weapon.toggle();
                log::info!("Weapon: {}", self.weapon.name());
            }
            KeyCode::KeyM => {
                let state = if self.audio.toggle_mute() {
                    "off"
                } else {
                    "on"
                };
                log::info!("Sound: {state}");
            }
            KeyCode::KeyV => {
                self.view = self.view.toggle();
                log::info!("View: {}", self.view.name());
            }
            // 再来一局（M12d）：只有主机（和一个人玩）说了算，和 F5 一样。
            // 结束了才有用（返回 true）：进度清零，怪物也清掉，大家重新开始打。
            KeyCode::Enter | KeyCode::NumpadEnter => {
                if self.rounds.enter(self.session.runs_mobs()) {
                    self.mobs.clear();
                }
            }
            KeyCode::F1 if renderer.supports_wireframe() => {
                toggle(&mut self.debug.wireframe, "Wireframe");
            }
            KeyCode::F1 => {
                log::warn!("Wireframe mode is not supported on this GPU backend")
            }
            KeyCode::F2 => toggle(&mut self.debug.cull_back_faces, "Back-face culling"),
            KeyCode::F3 => toggle(&mut self.debug.freeze_frustum, "Frozen frustum"),
            KeyCode::F4 => toggle(&mut self.debug.vsync, "VSync"),
            // 怪物在主机上算（M11c）：加入的人按 F5 不起作用。
            KeyCode::F5 if !self.session.runs_mobs() => {
                log::info!("Monsters are switched on and off by the host");
            }
            KeyCode::F5 => {
                self.mobs.toggle();
                let state = if self.mobs.enabled() { "on" } else { "off" };
                log::info!("Mobs: {state}");
            }
            // 死了的时候 `toggle_mode` 什么也不做（见 player.rs）。
            KeyCode::KeyF => {
                player::toggle_mode(&mut self.player, &self.world);
                log::info!("Mode: {}", self.player.mode().name());
            }
            // 只在调试版里有：故意让主线程卡住，用来检查看门狗（见 watchdog.rs）。
            #[cfg(debug_assertions)]
            KeyCode::F12 => {
                log::warn!(
                    "F12: simulating a stuck main thread for {} s",
                    SIMULATED_HANG.as_secs()
                );
                self.heartbeat.enter(Stage::SimulatedHang);
                std::thread::sleep(SIMULATED_HANG);
                self.heartbeat.enter(Stage::Waiting);
            }
            _ => {
                if let Some(slot) = HOTBAR_KEYS.iter().position(|&key| key == code) {
                    self.selected = Block::HOTBAR[slot];
                    log::info!("Selected {:?}", self.selected);
                }
            }
        }
    }

    /// 窗口失去焦点。
    pub(super) fn lose_focus(&mut self, renderer: &Renderer) {
        self.heartbeat.calling_window_system(|| {
            input::release_cursor(renderer.window(), &mut self.cursor_grabbed)
        });
        self.heartbeat.set_grabbed(self.cursor_grabbed);
        self.keys = MoveKeys::default();
    }
}

/// 切换一个调试开关，并在日志里打出新状态。
fn toggle(flag: &mut bool, name: &str) {
    *flag = !*flag;
    log::info!("{name}: {flag}");
}
