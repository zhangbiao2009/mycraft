//! 画一帧：窗口要重画（`RedrawRequested`）时 `App::frame` 按顺序走完下面这些步骤。
//! 每一步是一个方法；一步算出来、后面要用的（这一刻、别人的样子、怪物的事……）当返回值和参数传下去。
//! 为什么是这个顺序，见 ARCHITECTURE.md 二。

use std::time::Instant;

use super::chunks::{load_centers, load_chunks, remesh_dirty};
use super::edits::{blast_edits, change_blocks, receive};
use super::{App, window_title};
use crate::body::limb_swing;
use crate::camera::View;
use crate::combat::{self, Bow, Sword, Weapon};
use crate::debug::{self, MobStatus, PlayerStatus};
use crate::goal;
use crate::health::{Health, MAX_HEALTH};
use crate::mobs::{self, Event, Target};
use crate::model;
use crate::net::protocol::Act;
use crate::player::{self, Player, PlayerState};
use crate::renderer::{Place, Renderer};
use crate::sound::{self, Sound, Stride};
use crate::timestep::PHYSICS_DT;
use crate::watchdog::Stage;

impl App {
    /// 画一帧。顺序就是 ARCHITECTURE.md 二列的那几步；`window_event` 已经把渲染器拿出来了（见那里）。
    pub(super) fn frame(&mut self, renderer: &mut Renderer) {
        let (now, frame_time) = self.clock_and_title(renderer);
        let (others, me) = self.network(now);
        // 物理步之前的生命值、跑没跑：物理步之后比一比，就知道这一帧掉没掉血、是不是刚开始跑或者停下了。
        let before = *self.player.health();
        let was_running = self.player.running();
        let mob_events = self.physics(now, frame_time, me, &others);
        let from_host = self.after_physics(renderer, now, frame_time, me, before, was_running);
        self.flash_and_events(renderer, frame_time, me, mob_events, from_host);
        self.goal_text(renderer);
        self.animate_weapons(renderer, frame_time);
        self.load_and_remesh(renderer, &others);
        let alpha = self.camera_and_listener();
        self.build_scene(renderer, now, alpha);
        self.render_and_beat(renderer);
    }

    /// 1. 帧时间（距离上一帧过了多少秒），标题栏上的统计。
    fn clock_and_title(&mut self, renderer: &Renderer) -> (Instant, f32) {
        self.heartbeat.enter(Stage::Game);
        // 帧时间：距离上一帧过了多少秒。统计用真实值，不加上限，否则卡顿就看不出来了。
        let now = Instant::now();
        let frame_time = now.duration_since(self.last_frame).as_secs_f32();
        self.last_frame = now;
        if let Some(report) = self.frame_stats.record(frame_time) {
            // 标题在这一帧画之前生成，所以"画了几个区块"是上一帧的数。
            let player = PlayerStatus {
                position: self.camera.position(),
                mode: self.player.mode(),
                health: self.player.health().points(),
            };
            let stats = debug::stats_text(
                &report,
                player,
                MobStatus {
                    // 加入的一方数主机发来、这一刻画着的怪物（开没开由主机管，这边不知道）。
                    count: if self.session.runs_mobs() {
                        self.mobs.enabled().then_some(self.mobs.count())
                    } else {
                        Some(self.session.mob_count(now))
                    },
                    kills: self.kills,
                },
                self.selected,
                self.world.meshed_count(),
                renderer.drawn(),
                &self.debug,
            );
            let title = format!("{} | {stats}", window_title(self.session.map()));
            self.heartbeat
                .calling_window_system(|| renderer.window().set_title(&title));
        }
        (now, frame_time)
    }

    /// 2. 联机：收消息、改方块；别人的样子和我的编号这一帧里不再变，返回给后面几步用。
    fn network(&mut self, now: Instant) -> (Vec<(u8, PlayerState)>, u8) {
        // 联机：收别人发来的消息（不等网络）。要改的方块马上改进世界，物理这一帧就按新的方块算。
        receive(&mut self.session, &mut self.world, &mut self.audio);
        // 别人最新报来的样子（只有主机有）：这一帧怪物追他们、在他们身边加载区块（M11c）。
        // 收消息只在上面这一处，这一帧里它不会再变，取一次就够了。
        let others = self.session.remote_players();
        // 我的编号（一个人玩时是 0；和主机断了也不变）。
        let me = self.session.me();
        // 这一局（M12d）：一个人玩、主机第一帧开始；加入的人和主机断了以后自己算怪物，
        // 也从这时开始自己的一局（和怪物一样，见 `Session::runs_mobs`）。
        self.rounds.begin(self.session.runs_mobs());
        // 主机：加入的人说打中了的怪物，按收到的先后、用他最新报来的样子检查、算数（M11d）；
        // 结果（`Event::Struck`）下一个物理步交出来，跟着怪物的样子发给大家。
        self.mobs.apply_strikes(self.session.take_strikes());
        // 别人的脚步、"哎"、死掉的声音（M11e）：按这一帧画他的样子算，在他那里响。
        for (sound, at) in self.session.others_noises(now) {
            self.audio.play_at(sound, at);
        }
        // 别人挥剑、射箭（M11e）：和画他同一个时刻（晚 0.1 秒），在他眼睛那里"嗖"；
        // 射的箭这里也飞一支，下面和自己的箭一起按物理步走。
        for (by, act) in self.session.take_acts(now) {
            match act {
                Act::Swing { eye } => self.audio.play_at(Sound::Swing, eye),
                Act::Shot { eye, look, draw } => {
                    log::info!("Player {by} shot an arrow (draw {draw:.2})");
                    self.their_arrows.shoot(by, eye, look, draw);
                    self.audio.play_at(Sound::Shoot, eye);
                }
            }
        }
        (others, me)
    }

    /// 3. 固定步长的物理步：玩家、怪物、这一局、箭，每步把我的样子发出去。返回这一帧怪物那边发生的事。
    fn physics(
        &mut self,
        now: Instant,
        frame_time: f32,
        me: u8,
        others: &[(u8, PlayerState)],
    ) -> Vec<Event> {
        // 物理用固定步长：这一帧的时间攒够几步就跑几步（最多 5 步），每步 1/60 秒。
        // 窗口最小化或被挡住后恢复，第一帧可能隔了好几秒，最多补 5 步，玩家不会一下子瞬移出去。
        let input = self.keys.move_input();
        let mut mob_events = Vec::new();
        for _ in 0..self.timestep.advance(frame_time) {
            let stride_before = stride(&self.player);
            player::update(
                &mut self.player,
                &self.world,
                &input,
                self.camera.yaw(),
                PHYSICS_DT,
            );
            // 脚步：能挨打（活着、在行走）才响，规则见 `sound::footstep`。
            if sound::footstep(
                self.player.vulnerable(),
                stride_before,
                stride(&self.player),
            ) {
                self.audio.play(Sound::Step);
            }
            // 怪物在玩家之后走：追的是玩家这一步走到的位置。打在我身上的马上打。
            // 联机时只有主机算怪物（M11c）：追的人里还有别人最新报来的样子；
            // 加入的一方不算，怪物从主机发来（见下面画的地方）。
            let events = if self.session.runs_mobs() {
                let targets = targets(Target::of(me, &self.player), others);
                let mut events = self.mobs.update(&self.world, &targets, PHYSICS_DT);
                // 别人打的（M13）：主机自己打中的、加入的人说的（主机检查过）。和怪物打人放在一起：
                // 打在我（主机）身上的这里扣，全部跟着"怪物的样子"发给大家（`session.step`）。
                events.extend(self.session.take_hurts());
                mobs::apply_hurts(&events, me, &mut self.player);
                events
            } else {
                Vec::new()
            };
            // 这一局走一步（M12d）：这一步谁打死了怪物；我和每个加入的人（按他最新报来的样子）
            // 是不是都死着。只有一个人玩和主机有一局。输了以后有人活过来了，
            // 这一局自己重新开始（M14a）：和按回车一样把怪物清掉。
            let others_alive = others.iter().map(|(_, state)| state.alive);
            if self
                .rounds
                .step(&events, self.player.health().is_dead(), others_alive)
            {
                self.mobs.clear();
            }
            // 箭在怪物之后走：射的是怪物这一步走到的位置。方块按拾取的规则判断
            // （没加载的区块当空气，箭飞进去不会插在看不见的墙上）。
            // 和挥剑一样，加入的一方的箭射的是画着的主机的怪物和画着的别的玩家
            // （见 `Session::arrow_hit`，射中谁、记日志都在那里）。
            let hits = self.arrows.update(
                |pos| self.world.is_solid(pos),
                |_, from, dir, reach, draw| {
                    self.session
                        .arrow_hit(now, &mut self.mobs, from, dir, reach, draw)
                },
                PHYSICS_DT,
            );
            // 射中了"啪"马上响，插住了"笃"（`sound::arrow_sound`）。
            for event in hits {
                if let Some((sound, at)) = sound::arrow_sound(event, true) {
                    self.audio.play_at(sound, at);
                }
            }
            // 别人的箭（M11e）：和自己的一样飞、插在方块上"笃"；碰到这里画着的怪物、
            // 射箭的人以外的玩家（包括我，M13）就消失，不扣血、不出声
            // （怪物的"啪"跟着 `Event::Struck` 来，见下面；我挨的箭跟着 `Event::Hurt` 来）。
            let theirs = self.their_arrows.update(
                |pos| self.world.is_solid(pos),
                |by, from, dir, reach, _| {
                    self.session
                        .arrow_touches(now, &self.mobs, by, from, dir, reach)
                },
                PHYSICS_DT,
            );
            for event in theirs {
                if let Some((sound, at)) = sound::arrow_sound(event, false) {
                    self.audio.play_at(sound, at);
                }
            }
            // 联机：我这一步走完的样子，和怪物这一步走完的样子、发生的事
            // （每 3 步发一次，见 net/mod.rs）。
            self.session.step(
                PlayerState {
                    feet: self.player.feet(),
                    yaw: self.camera.yaw(),
                    pitch: self.camera.pitch(),
                    walked: self.player.body().walked(),
                    held: held(self.weapon, &self.sword, &self.bow),
                    alive: !self.player.health().is_dead(),
                    vulnerable: self.player.vulnerable(),
                    on_ground: self.player.body().on_ground(),
                    health: self.player.health().points(),
                },
                &self.mobs,
                &events,
            );
            mob_events.extend(events);
        }
        mob_events
    }

    /// 4. 物理步之后：主机那边发生的事、要不要存档、弓能不能拉、跑步时的视野、受伤的声音。返回主机那边发生的事。
    fn after_physics(
        &mut self,
        renderer: &mut Renderer,
        now: Instant,
        frame_time: f32,
        me: u8,
        before: Health,
        was_running: bool,
    ) -> Vec<Event> {
        // 加入的一方：主机那边发生的事（晚 0.1 秒，和画的怪物同一个时刻）。打在我身上的在这里打，
        // 和自己算的一样走 `Player::hurt`，下面"哎"一声、记掉血的日志都照常（M11d）。
        let from_host = self.session.mob_events(now);
        // 每 30 秒看一次要不要存档（M12b）：只编码，写文件在后台线程上，不等磁盘。
        if let Some(autosave) = &mut self.autosave {
            autosave.tick(&self.world, now);
        }
        mobs::apply_hurts(&from_host, me, &mut self.player);
        // 不能再拉弓了（死了、鼠标没锁、换成了剑）：拉到一半的弓直接松掉，不射。
        if !combat::can_draw(self.weapon, self.cursor_grabbed, self.player.health()) {
            self.bow.cancel();
        }
        log_health_change(&before, self.player.health());
        // 跑（M14b）：开始跑、不跑了各记一行；视野跟着慢慢变宽、变回来。
        if self.player.running() != was_running {
            log::info!(
                "{}",
                if self.player.running() {
                    "Running"
                } else {
                    "Stopped running"
                }
            );
        }
        self.camera.ease_fov(self.player.running(), frame_time);
        // 这一帧受了伤（怪打、摔、炸、孢子球都算）就"哎"一声，死了换成更长的那声。
        if let Some(sound) = sound::hurt_sound(before.points(), self.player.health().points()) {
            self.audio.play(sound);
        }
        renderer.set_health(self.player.health());
        from_host
    }

    /// 5. 闪白、爆炸炸掉的方块、各种事件的日志和声音。
    fn flash_and_events(
        &mut self,
        renderer: &mut Renderer,
        frame_time: f32,
        me: u8,
        mut mob_events: Vec<Event>,
        from_host: Vec<Event>,
    ) {
        // 闪白先按这一帧的时间淡一点，再换上这一帧的爆炸：刚炸的那一帧是最亮的。
        self.flash.update(frame_time);
        // 我这里算的怪物炸了（一个人玩、主机）：炸掉的方块和挖的一样由主机说了算（见 `change_blocks`）。
        // 主机发来的爆炸不在这里面：坑由主机炸好了再发过来（M11c），这边不再炸一遍。
        for &event in &mob_events {
            if let Event::Exploded(center) = event {
                let blast = blast_edits(&self.world, center);
                change_blocks(&self.session, &mut self.world, &mut self.audio, blast);
            }
        }
        // 主机那边发生的事和自己算的一样放声音、闪白。
        mob_events.extend(from_host);
        for &event in &mob_events {
            match event {
                // 有人砍中、射中了怪物：记日志；我打死的算我一个。
                Event::Struck { by, health, .. } => {
                    if by != me {
                        log::info!("Player {by} hit a mob, {health} health left");
                    } else {
                        log::info!("Hit a mob, {health} health left");
                        if event.is_kill() {
                            self.kills += 1;
                            log::info!("Killed a mob ({} kills)", self.kills);
                        }
                    }
                }
                // 闪白每台电脑自己来（坑上面已经炸了）。
                Event::Exploded(center) => {
                    log::info!("A powder keg exploded at {center:.1}");
                    self.flash
                        .start(center.distance(self.player.aabb().center()));
                }
                // 打在我身上的，物理步里已经打了（"哎"一声按这一帧掉了多少血放，见上面）。
                Event::Hurt { .. } => {}
                // 点着引信、吐孢子、炸死怪物：只出声（见下面）。
                Event::Lit(_) | Event::Spat(_) | Event::KilledByBlast(_) => {}
            }
            // 每件事出什么声（别人打的"啪"、惨叫、"嘶"、"轰"……）见 `sound::event_sounds`。
            if let Some((sounds, at)) = sound::event_sounds(event, me) {
                for &sound in sounds {
                    self.audio.play_at(sound, at);
                }
            }
        }
        renderer.set_flash(self.flash.opacity());
    }

    /// 6. 目标的文字（和下面剑和弓的动画是同一步）。
    fn goal_text(&mut self, renderer: &mut Renderer) {
        // 目标的进度和输赢（M12d）：自己算的发给加入的人；加入的人写主机发来的。
        // 没有目标的地图什么也不写。每帧都给，字没变时 HUD 不重写。
        let score = match self.rounds.score() {
            Some(score) => {
                self.session.share_goal(score);
                score
            }
            None => self.session.goal(),
        };
        renderer.set_text(
            goal::lines(self.session.map().goal, score, self.session.runs_mobs()),
            Place::Top,
        );
    }

    /// 6. 剑和弓的动画、蓄力条：按帧走，不进物理步，动画才平滑。
    fn animate_weapons(&mut self, renderer: &mut Renderer, frame_time: f32) {
        // 剑的动画和冷却按这一帧的时间走（不放进物理步：动画才和帧率一样平滑）。
        self.sword.update(frame_time);
        self.bow.update(frame_time);
        // 准星下面的蓄力条跟着这一帧拉了多满走；松手、拉到一半被松掉（上面的 `cancel`）时就不画了。
        renderer.set_charge(self.bow.draw());
    }

    /// 7. 区块：跟着玩家加载、卸载，改了的重建网格。
    fn load_and_remesh(&mut self, renderer: &mut Renderer, others: &[(u8, PlayerState)]) {
        // 跟着玩家加载、卸载区块（物理跑完以后，用玩家这一帧的新位置）。
        load_chunks(
            &mut self.world,
            &mut self.loader,
            &self.workers,
            renderer,
            &self.heartbeat,
            &load_centers(self.player.chunk(), others),
        );
        // 只画自己周围的区块（主机还给别人加载着，那些不画，M11c）。
        renderer.set_draw_area(self.player.chunk(), self.loader.mesh_limit());
        // 这一帧改了的方块：每个区块重建一次网格，画之前做完。
        remesh_dirty(&mut self.world, renderer, &self.heartbeat);
    }

    /// 8. 相机按 alpha 插值，听声音的人跟着相机。返回 alpha，画怪物、箭、人也用它。
    fn camera_and_listener(&mut self) -> f32 {
        // 相机放在上一步和这一步之间（按 alpha 插值），画面才平滑。
        // 第三人称时画面从眼睛后面看过来，身后有墙就拉近（瞄准还是从眼睛，见 camera.rs）。
        let alpha = self.timestep.alpha();
        self.camera
            .set_position(self.player.interpolated_eye(alpha));
        self.camera
            .set_view(self.view, |pos| self.world.is_solid(pos));
        // 听声音的人在眼睛那里（第三人称也是），朝着视角的方向。
        self.audio
            .set_listener(self.camera.position(), self.camera.yaw());
        alpha
    }

    /// 9. 怪物、箭、别的玩家、自己的手拼成一个顶点数组；准星和选中框。
    fn build_scene(&mut self, renderer: &mut Renderer, now: Instant, alpha: f32) {
        // 箭和怪物拼进同一个顶点数组，一次画完。加入的一方自己的 `Mobs` 不走、是空的，
        // 画的是主机发来的怪物（M11c，`now − 0.1 秒` 那一刻，和别人同一个时刻）。
        let mut entities = Vec::new();
        let mobs = &self.mobs;
        model::mobs::vertices(
            mobs.poses(alpha),
            mobs.blasts(),
            mobs.spores(alpha),
            &mut entities,
        );
        self.session.mob_vertices(now, &mut entities);
        let arrows = self.arrows.shown(alpha);
        model::weapons::arrows(arrows.chain(self.their_arrows.shown(alpha)), &mut entities);
        // 联机：把别人也画进同一个顶点数组（他们的样子在这一帧开头收的）。
        self.session.figures(now, &mut entities);
        let held = held(self.weapon, &self.sword, &self.bow);
        // 自己的外套：按自己的编号（一个人玩时是 0 号的芥末黄）。
        let jacket = self.session.jacket();
        match self.view {
            // 第一人称：右下角拿着武器的手，跟着这一帧的相机（插值以后的位置）走。
            View::First => {
                renderer.set_hand(&model::hand_vertices(self.camera.to_world(), held, jacket));
            }
            // 第三人称：整个人和怪物一起画在世界里，右下角什么也不画。
            View::Third => {
                let figure = model::Figure {
                    feet: self.player.interpolated_feet(alpha),
                    yaw: self.camera.yaw(),
                    pitch: self.camera.pitch(),
                    swing: {
                        let body = self.player.body();
                        limb_swing(body.walked(), body.horizontal_step())
                    },
                    held,
                    camera_back: self.camera.back(),
                    jacket,
                };
                model::figure_vertices(&figure, &mut entities);
                renderer.set_hand(&[]);
            }
        }
        renderer.set_entities(&entities);
        // 相机动了，准星对着的方块可能也变了：每帧重新做一次射线拾取。
        let hit = player::target(&self.world, self.camera.position(), self.camera.forward());
        renderer.set_selection(hit.map(|hit| hit.block));
        // 第三人称不画准星（准星总在人的后脑勺上），选中框照样画。
        renderer.set_crosshair(self.view.shows_crosshair());
    }

    /// 10. 画出来，请求下一帧，给看门狗记一次心跳。
    fn render_and_beat(&mut self, renderer: &mut Renderer) {
        // 画完一帧马上请求下一帧，这就是"连续渲染"。开着 VSync 时帧率被限制在屏幕刷新率。
        // 窗口看不见时 render 返回 false，这时先停下，等 `Resized` 或 `Occluded(false)`
        // 事件把它重新唤醒，
        // 免得在没有画面可交的情况下空转、占满 CPU。
        let keep_going = renderer.render(&self.camera, &self.debug, &self.heartbeat);
        // 这一帧处理完了：记一次心跳，并告诉看门狗渲染是继续还是暂停。
        self.heartbeat.set_rendering(keep_going);
        self.heartbeat.beat();
        self.heartbeat.enter(Stage::Waiting);
        if keep_going {
            renderer.window().request_redraw();
        }
    }
}

/// 怪物要追的人（M11c）：我自己，和别人最新报来的样子（只有主机有别人，见 `Session::remote_players`）。
fn targets(me: Target, others: &[(u8, PlayerState)]) -> Vec<Target> {
    let others = others.iter().map(|&(id, state)| Target {
        id,
        feet: state.feet,
        alive: state.alive,
        vulnerable: state.vulnerable,
    });
    std::iter::once(me).chain(others).collect()
}

/// 手里拿着什么、挥到哪儿或者拉了多少：画自己的手、自己的人形，和报给别人都用它。
fn held(weapon: Weapon, sword: &Sword, bow: &Bow) -> combat::Held {
    match weapon {
        Weapon::Sword => combat::Held::Sword(sword.progress()),
        Weapon::Bow => combat::Held::Bow(bow.draw()),
    }
}

/// 玩家这一步走过多少、在不在地上（判断要不要响脚步，见 `sound::footstep`）。
fn stride(player: &Player) -> Stride {
    Stride {
        walked: player.body().walked(),
        on_ground: player.body().on_ground(),
    }
}

/// 这一帧的物理跑完后，生命值和之前比有什么变化，写进日志：掉血、死了。
/// 回血一点一点地加，太频繁，不记。复活是点击触发的，在 app/input.rs 的 `press_button` 里记。
fn log_health_change(before: &Health, now: &Health) {
    if now.points() < before.points() {
        log::info!(
            "Took {} damage, health {}/{MAX_HEALTH}",
            before.points() - now.points(),
            now.points()
        );
    }
    // 复活不在物理循环里发生（是点击触发的，见 app/input.rs 的 `press_button`），那里自己打日志。
    if !before.is_dead() && now.is_dead() {
        log::info!("Player died");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::reported;
    use glam::Vec3;

    #[test]
    fn mobs_chase_me_and_everyone_who_reported() {
        let me = Target {
            id: 0,
            feet: Vec3::new(1.0, 70.0, 1.0),
            alive: true,
            vulnerable: true,
        };
        let others = [
            (1, reported(Vec3::new(40.0, 65.0, 2.0), true, true)),
            (3, reported(Vec3::new(-9.0, 80.0, 5.0), false, false)),
        ];
        let got = targets(me, &others);
        assert_eq!(got.len(), 3);
        assert_eq!(got[0].id, 0);
        assert_eq!(
            (got[1].id, got[1].feet, got[1].alive, got[1].vulnerable),
            (1, Vec3::new(40.0, 65.0, 2.0), true, true)
        );
        assert_eq!(
            (got[2].id, got[2].feet, got[2].alive, got[2].vulnerable),
            (3, Vec3::new(-9.0, 80.0, 5.0), false, false)
        );
    }
}
