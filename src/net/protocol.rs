//! 联机的消息格式（M11，见 spec「局域网联机（M11）」的"连接"和"握手"）。
//!
//! ## TCP 送来的是一串字节，不是一条一条的消息
//!
//! TCP 保证字节按顺序、不丢地送到，但它像一根水管：这边连着写两条 26 字节的消息，
//! 那边可能先读到 10 个字节，再读到 42 个。它不知道"一条消息"在哪儿结束，这得我们自己标出来。
//! 办法是每条消息前面先写它有多长，像包裹上贴的标签：
//!
//! ```text
//! | 长度：4 字节，小端序 | 内容：postcard 编码，正好"长度"那么多字节 |
//!
//! 例子：加入的一方说"你好，我的版本是 1"（ToHost::Hello { version: 1 }）
//! | 02 00 00 00 | 00 01 |
//!   长度 = 2      变体编号 0（Hello）、版本号 1
//! ```
//!
//! 读的一方先读 4 个字节，知道后面还有几个；再等这么多字节都到齐（`read_exact`），才去解。
//! 长度是 0 的"空消息"是报平安用的（见 link.rs），读出来是 `None`。
//! 我们的消息都是枚举，编码出来至少有 1 个字节（变体编号），不会和空消息混淆。
//!
//! **为什么固定小端序**：一个 u32 在内存里是 4 个字节，有的 CPU 把低位字节放前面（小端），
//! 有的放后面（大端）。消息要在不同的电脑之间传，所以规定好用哪一种（`to_le_bytes` /
//! `from_le_bytes`），不看本机是哪种。x86 和 Apple 的 M 系列芯片碰巧都是小端，但规定好就不用碰运气。
//!
//! **长度有上限（16 MiB）**：读到的长度是坏的（比如对方发错了东西），按它去分配内存可能一下要 4 GB。
//! 超过上限就当作坏数据，断开连接；不去读、也不分配它的内容。
//!
//! ## 内容：serde + postcard
//!
//! serde 管"一个类型有哪些字段"：`#[derive(Serialize, Deserialize)]` 在编译时生成代码，
//! 把字段一个一个交给编码格式。postcard 管"每个字段写成什么字节"：
//! 整数用变长编码（varint：小的数只占 1 个字节），`f32` 固定 4 字节小端，
//! 枚举先写变体编号，`Vec` 先写个数，`Option` 先写一个 0 / 1。
//!
//! postcard 不在字节里写字段名（JSON 会写 `"feet":`），所以又小又快，但收发两边必须用
//! 同一份类型定义：消息改了，旧版本的游戏就解不对。所以握手时先比联机版本号（`NET_VERSION`）。
//!
//! 网络上来的东西什么样都可能有：解不出来就返回 `InvalidData` 错误，由调用方断开连接，
//! 绝不 panic。

use std::fmt;
use std::io::{self, ErrorKind, Read, Write};

use glam::Vec3;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::combat::draw_from_net;
use crate::goal::Score;
use crate::mobs::model::Held;
use crate::mobs::{MobsFrame, Strike};
use crate::pvp::PlayerHit;
use crate::world::BlockChange;

/// 联机版本号：消息或者联机的规则改了就加 1。握手时两边不一样，主机就拒绝。
/// 2：M11b 加了方块改动（`Blocks`）。
/// 3：M11c 加了怪物（`ToGuest::Mobs`），人的样子里加了活着没有、能不能挨打。
/// 4：M11d 加了"我打中了几号"（`ToHost::Strike`），发生的事里加了谁打中了怪物（`Event::Struck`）。
/// 5：M11e 人的样子里加了站没站在地上、还剩多少血（别人的脚步声、"哎"一声），
///    加了"我挥了一下剑、射了一支箭"（`ToHost::Act`、`ToGuest::Act`）。
/// 6：M12a 欢迎里带地图的 id 和 revision，不再带种子；加了硬石。
/// 7：M12d 加了目标的进度和结果（`ToGuest::Goal`）。
/// 8：M13 加了"我打中了几号人"（`ToHost::HitPlayer`），挨打的事里加了是不是玩家打的（`Event::Hurt` 的 `by_player`）。
/// 9：M14a 输了以后有人活着就重新开始。消息没变，规则变了：新旧版本混着玩时旧的一边会一直停在 `YOU LOST`。
/// 10：M14b 剑砍中时带上"是不是跳劈"（`Hit::Sword { crit }`）。
pub const NET_VERSION: u32 = 10;
/// 一条消息的内容最多多少字节。
pub const MAX_FRAME: usize = 16 * 1024 * 1024;

/// 一个人此刻的样子：每个人每秒报 20 次（见 spec「报状态」）。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlayerState {
    /// 脚底的中心（世界坐标）。
    pub feet: Vec3,
    /// 朝向和抬头低头（弧度，和 `Camera` 一样）。
    pub yaw: f32,
    pub pitch: f32,
    /// 一共走过的水平距离（格）：别的电脑用它算手脚摆到哪儿（`limb_swing`）。
    pub walked: f32,
    /// 手里拿着什么、挥到哪儿或者拉了多少。
    pub held: Held,
    /// 还活着没有（M11c）：主机看他是不是刚复活（上一步还死着、这一步活了），
    /// 是就清掉他复活点附近的怪物。
    pub alive: bool,
    /// 能不能挨打（M11c，见 `Player::vulnerable`）：活着、并且在行走。死了、在飞的人怪物不追、不打。
    pub vulnerable: bool,
    /// 站没站在地上（M11e）：别的电脑按它和走过的距离放他的脚步声（规则和自己的一样，`sound::footstep`）。
    pub on_ground: bool,
    /// 还剩多少点血（M11e）：别的电脑看它少了，就在他那里"哎"一声（`sound::hurt_sound`）。
    pub health: u32,
}

/// 一批方块改动（见 spec「方块（M11b）」）。两个方向都用它：加入的一方说"我想这样改"，
/// 主机说"我这样改了"。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Edits {
    pub changes: Vec<BlockChange>,
    /// 一格一格挖的、放的：改的时候在那一格出声。爆炸炸掉的、后加入时补发的不出声。
    pub noisy: bool,
}

impl Edits {
    /// 挖了、放了一格：出声。
    pub fn one(change: BlockChange) -> Edits {
        Edits {
            changes: vec![change],
            noisy: true,
        }
    }

    /// 一下子改很多格（爆炸、补发以前的改动）：不出声。
    pub fn quiet(changes: Vec<BlockChange>) -> Edits {
        Edits {
            changes,
            noisy: false,
        }
    }
}

/// 加入的一方发给主机的消息。
///
/// 变体只能往后加、不能调顺序：postcard 按顺序给变体编号，网络上发的是编号。
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub enum ToHost {
    /// 连上以后的第一条：我的联机版本号。
    Hello { version: u32 },
    /// 我现在的样子（每 3 个物理步一次）。
    State(PlayerState),
    /// 我想这样改方块（挖、放、我这边的火药桶炸了）：主机照着改，再告诉所有人。
    Blocks(Edits),
    /// 我用剑砍中、用箭射中了你的一个怪物（M11d）：主机检查过再算数（`Mobs::struck_by`）。
    Strike(Strike),
    /// 我挥了一下剑、射了一支箭（M11e）：主机自己做（"嗖"、飞一支箭），再转给别的加入的人。
    Act(Act),
    /// 我用剑砍中、用箭射中了几号人（M13）：主机检查过再算数（`pvp::check`）。
    HitPlayer(PlayerHit),
}

/// 主机发给加入的一方的消息（变体的顺序同样不能改）。
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub enum ToGuest {
    /// 握手成功：你是几号，玩哪张地图（`map` 是它的 `id`，`revision` 是它的样子改到第几版，
    /// 加入的一方用它们在自己那边找到同一张地图，M12a），
    /// 紧接着补发的以前的改动一共几格（`earlier`，见 spec「方块（M11b）」"后加入的人"）。
    Welcome {
        id: u8,
        map: String,
        revision: u32,
        earlier: u32,
    },
    /// 握手失败，连接随后断开。
    Refused(Refusal),
    /// 大家的样子：除了收的这个人以外，每个报过状态的人（编号，最新的状态）。
    Players(Vec<(u8, PlayerState)>),
    /// 主机改了这些方块（谁挖的、放的、炸的都一样）；刚加入时补发的以前的改动也是它。
    Blocks(Edits),
    /// 怪物此刻的样子，和上一次以来发生的事（M11c，每 3 个物理步一次，跟着 `Players` 发）。
    Mobs(MobsFrame),
    /// `by` 号挥了一下剑、射了一支箭（M11e）：主机自己的，和别的加入的人报来的（不转回给他自己）。
    Act { by: u8, act: Act },
    /// 这一局的进度和结果（M12d，见 goal.rs）：主机这边变了才发给大家；新来的人坐下时单独发一次。
    Goal(Score),
}

/// 离原点这么远（格）以外的位置当作坏数据（M11e）：那里的格子编号装不下 `i32`，扫方块会出错。
/// 一个人走 100 万格要走好几十个小时，玩的时候到不了。
const MAX_COORD: f32 = 1.0e6;

/// 一个人做了什么（M11e，见 acts.rs）：一下就过去的事，不是样子（`PlayerState`）里的一项。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Act {
    /// 按了一下左键挥剑：在他眼睛 `eye` 那里"嗖"一声。
    Swing { eye: Vec3 },
    /// 射了一支箭：和自己射箭（`Arrows::shoot`）用的一样，从眼睛 `eye` 沿视线 `look`、拉了 `draw`。
    Shot { eye: Vec3, look: Vec3, draw: f32 },
}

impl Act {
    /// 网络上来的数检查一遍：不是有限的数、离原点太远（`MAX_COORD`）、视线方向长度是 0 的不要（`None`）；
    /// 视线换成单位向量，拉得比满还满的按拉满算，比 0 还小的按 0 算。
    pub fn checked(self) -> Option<Act> {
        let near = |eye: Vec3| eye.is_finite() && eye.abs().max_element() <= MAX_COORD;
        match self {
            Act::Swing { eye } => near(eye).then_some(self),
            Act::Shot { eye, look, draw } => {
                if !near(eye) {
                    return None;
                }
                Some(Act::Shot {
                    eye,
                    look: look.try_normalize()?,
                    draw: draw_from_net(draw)?,
                })
            }
        }
    }
}

/// 主机为什么不让进。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Refusal {
    /// 版本不一样：带上主机的版本号，日志里写清楚是谁该更新。
    WrongVersion { host: u32 },
    /// 人满了。
    Full,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Refusal::WrongVersion { host } => write!(
                f,
                "the host runs net version {host} and this game runs {NET_VERSION}; \
                 update both to the same version"
            ),
            Refusal::Full => write!(f, "the game is full"),
        }
    }
}

/// 写一条消息：4 字节长度，再是 postcard 编码的内容。拼成一整块再一次写出去：
/// 连接开了 `nodelay`，分两次写可能就分成两个网络包。
pub fn write_frame<T: Serialize>(out: &mut impl Write, msg: &T) -> io::Result<()> {
    // 先空出 4 个字节放长度，内容直接接在后面编码，不用再复制一遍。
    // 一开始就留够 64 字节（一个人的样子三十来个字节），编码时不用一次次地扩大。
    let mut frame = Vec::with_capacity(64);
    frame.extend_from_slice(&[0; 4]);
    let mut frame = postcard::to_extend(msg, frame).map_err(bad_data)?;
    let len = frame.len() - 4;
    check_len(len)?;
    frame[..4].copy_from_slice(&(len as u32).to_le_bytes());
    out.write_all(&frame)
}

/// 写一条报平安的空消息：长度 0，没有内容。
pub fn write_keepalive(out: &mut impl Write) -> io::Result<()> {
    out.write_all(&0u32.to_le_bytes())
}

/// 读一条消息：一直等到整条都到齐。空消息（报平安）是 `Ok(None)`。
/// 长度超过上限、内容解不出来是 `InvalidData`；读到一半连接关了是 `UnexpectedEof`。
pub fn read_frame<T: DeserializeOwned>(input: &mut impl Read) -> io::Result<Option<T>> {
    let mut header = [0; 4];
    input.read_exact(&mut header)?;
    let len = u32::from_le_bytes(header) as usize;
    if len == 0 {
        return Ok(None);
    }
    check_len(len)?;
    let mut body = vec![0; len];
    input.read_exact(&mut body)?;
    postcard::from_bytes(&body).map(Some).map_err(bad_data)
}

/// 一条消息的内容不能超过 `MAX_FRAME`：写的时候不发，读的时候不收。
fn check_len(len: usize) -> io::Result<()> {
    if len > MAX_FRAME {
        return Err(bad_data(format!(
            "a message of {len} bytes is over the limit of {MAX_FRAME}"
        )));
    }
    Ok(())
}

/// 坏数据：解不出来，或者长度不对。
fn bad_data(err: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::Hit;
    use crate::goal::{Outcome, Score};
    use crate::mobs::{Event, MobKind, MobState, MobsFrame};
    use crate::world::block::Block;
    use glam::IVec3;

    /// 联机的规则或者消息改了就加 1（M14a 规则变了：输了以后谁复活都重新开始；M14b 消息变了：
    /// 剑砍中时带上是不是跳劈）。新旧版本混着玩时，旧的一边会一直停在 `YOU LOST`、解不开新的剑，
    /// 不如一开始就连不上、日志说清楚。
    #[test]
    fn the_net_version_changes_with_the_rules() {
        assert_eq!(NET_VERSION, 10);
    }

    fn state(held: Held) -> PlayerState {
        PlayerState {
            feet: Vec3::new(12.5, 70.0, -3.25),
            yaw: 1.57,
            pitch: -0.2,
            walked: 31.5,
            held,
            alive: true,
            vulnerable: true,
            on_ground: false,
            health: 13,
        }
    }

    /// 写一条消息、再读回来。
    fn round_trip<T>(msg: &T) -> T
    where
        T: Serialize + DeserializeOwned,
    {
        let mut buf = Vec::new();
        write_frame(&mut buf, msg).unwrap();
        read_frame(&mut buf.as_slice()).unwrap().unwrap()
    }

    #[test]
    fn hello_is_a_length_then_postcard() {
        let mut buf = Vec::new();
        write_frame(&mut buf, &ToHost::Hello { version: 1 }).unwrap();
        // 长度 2（小端，4 字节），然后是 postcard：变体编号 0、版本号 1。
        assert_eq!(buf, [2, 0, 0, 0, 0, 1]);
    }

    #[test]
    fn one_edit_is_noisy_and_a_batch_is_quiet() {
        let change = BlockChange {
            pos: IVec3::ZERO,
            block: Block::Stone,
        };
        assert_eq!(
            Edits::one(change),
            Edits {
                changes: vec![change],
                noisy: true
            }
        );
        assert!(!Edits::quiet(vec![change, change]).noisy);
    }

    /// 每种消息的样例，每个变体至少一条。两个测试共用：编了再解回来一样（`every_message_comes_back_the_same`）、
    /// 字节和存着的一样（`messages_keep_their_bytes`）。
    fn messages() -> (Vec<ToHost>, Vec<ToGuest>) {
        let s = state(Held::Bow(Some(0.5)));
        let s2 = state(Held::Sword(None));
        let dig = BlockChange {
            pos: IVec3::new(-3, 64, 20),
            block: Block::Air,
        };
        let place = BlockChange {
            pos: IVec3::new(5, 127, -9),
            block: Block::Planks,
        };
        let to_host = vec![
            ToHost::Hello { version: 1 },
            ToHost::State(s),
            ToHost::Blocks(Edits::one(place)),
            ToHost::Strike(Strike {
                id: 7,
                hit: Hit::Sword { crit: false },
                dir: Vec3::new(0.6, -0.8, 0.0),
            }),
            ToHost::Strike(Strike {
                id: 4_000_000_000,
                hit: Hit::Arrow { draw: 0.25 },
                dir: Vec3::NEG_Z,
            }),
            ToHost::Act(Act::Swing {
                eye: Vec3::new(1.0, 71.6, -2.5),
            }),
            ToHost::Act(Act::Shot {
                eye: Vec3::new(1.0, 71.6, -2.5),
                look: Vec3::new(0.0, 0.6, -0.8),
                draw: 0.75,
            }),
            ToHost::HitPlayer(PlayerHit {
                id: 2,
                hit: Hit::Sword { crit: true },
                dir: Vec3::new(0.0, -0.6, 0.8),
            }),
        ];
        let to_guest = vec![
            ToGuest::Welcome {
                id: 2,
                map: "castle".into(),
                revision: 3,
                earlier: 5000,
            },
            ToGuest::Refused(Refusal::WrongVersion { host: 7 }),
            ToGuest::Refused(Refusal::Full),
            ToGuest::Players(vec![(0, s), (3, s2)]),
            ToGuest::Blocks(Edits::quiet(vec![dig, place])),
            ToGuest::Mobs(MobsFrame {
                mobs: vec![MobState {
                    id: 41,
                    kind: MobKind::Keg,
                    feet: Vec3::new(3.5, 64.0, -7.5),
                    yaw: -2.0,
                    walked: 12.25,
                    red: true,
                    dying: None,
                    fuse: Some(0.75),
                }],
                spores: vec![(42, Vec3::new(1.0, 66.5, 0.25))],
                blasts: vec![(Vec3::new(9.0, 64.6, 2.0), 0.1)],
                events: vec![
                    Event::Exploded(Vec3::new(9.0, 64.6, 2.0)),
                    Event::Hurt {
                        id: 2,
                        amount: 9,
                        push: Vec3::new(-3.0, 0.0, 4.0),
                        up: 5.0,
                        by_player: false,
                    },
                    Event::Struck {
                        by: 3,
                        at: Vec3::new(1.0, 64.8, -2.0),
                        health: 0,
                    },
                ],
            }),
            ToGuest::Players(vec![(
                1,
                PlayerState {
                    alive: false,
                    vulnerable: false,
                    ..s
                },
            )]),
            ToGuest::Act {
                by: 3,
                act: Act::Shot {
                    eye: Vec3::ZERO,
                    look: Vec3::X,
                    draw: 1.0,
                },
            },
            ToGuest::Goal(Score {
                done: 12,
                outcome: Some(Outcome::Won),
            }),
            ToGuest::Goal(Score::default()),
            // 上面没出现过的变体：另外两种怪物、正在倒下的怪物、另外三种事、输了。
            ToGuest::Mobs(MobsFrame {
                mobs: vec![
                    MobState {
                        id: 7,
                        kind: MobKind::Mudling,
                        feet: Vec3::new(-1.5, 64.0, 2.5),
                        yaw: 0.5,
                        walked: 3.0,
                        red: false,
                        dying: Some(0.25),
                        fuse: None,
                    },
                    MobState {
                        id: 8,
                        kind: MobKind::Mushroom,
                        feet: Vec3::new(10.5, 65.0, -4.5),
                        yaw: 1.5,
                        walked: 0.0,
                        red: false,
                        dying: None,
                        fuse: None,
                    },
                ],
                spores: Vec::new(),
                blasts: Vec::new(),
                events: vec![
                    Event::Lit(Vec3::new(3.5, 64.0, -7.5)),
                    Event::Spat(Vec3::new(10.5, 66.0, -4.5)),
                    Event::KilledByBlast(Vec3::new(-1.5, 65.0, 2.5)),
                ],
            }),
            ToGuest::Goal(Score {
                done: 3,
                outcome: Some(Outcome::Lost),
            }),
        ];
        (to_host, to_guest)
    }

    #[test]
    fn every_message_comes_back_the_same() {
        let (to_host, to_guest) = messages();
        for msg in to_host {
            assert_eq!(round_trip(&msg), msg);
        }
        for msg in to_guest {
            assert_eq!(round_trip(&msg), msg);
        }
    }

    /// 一条消息的样子（出错时认得出是哪条）和游戏真发出去的字节（`write_frame`），去掉开头 4 个字节的
    /// 长度（长度怎么写由 `hello_is_a_length_then_postcard` 查）。字节写成十六进制，一个字节两位。
    fn wire<T: Serialize + fmt::Debug>(msg: &T) -> (String, String) {
        let mut frame = Vec::new();
        write_frame(&mut frame, msg).unwrap();
        let hex = frame[4..]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        (format!("{msg:?}"), hex)
    }

    /// `messages()` 里每条消息发出去的字节（不带 4 字节的长度），按顺序：先发给主机的，再发给加入的人的。
    const WIRE: &[&str] = &[
        "0001",
        "010000484100008c42000050c0c3f5c83fcdcc4cbe0000fc4101010000003f0101000d",
        "02010afe01110701",
        "030700009a99193fcdcc4cbf00000000",
        "0380d0acf30e010000803e0000000000000000000080bf",
        "04000000803f33338f42000020c0",
        "04010000803f33338f42000020c0000000009a99193fcdcc4cbf0000403f",
        "05020001000000009a9919bfcdcc4c3f",
        "000206636173746c65038827",
        "010007",
        "0101",
        "0202000000484100008c42000050c0c3f5c83fcdcc4cbe0000fc4101010000003f0101000d030000484100008c42000050c0c3f5c83fcdcc4cbe0000fc4100000101000d",
        "030205800128000afe01110700",
        "0401290100006040000080420000f0c0000000c0000044410100010000403f012a0000803f000085420000803e01000010413333814200000040cdcccc3d0301000010413333814200000040040209000040c000000000000080400000a0400005030000803f9a998142000000c000",
        "0201010000484100008c42000050c0c3f5c83fcdcc4cbe0000fc4101010000003f0000000d",
        "0503010000000000000000000000000000803f00000000000000000000803f",
        "060c0100",
        "060000",
        "040207000000c0bf00008042000020400000003f0000404000010000803e0008020000284100008242000090c00000c03f000000000000000000030000006040000080420000f0c0020000284100008442000090c0030000c0bf0000824200002040",
        "06030101",
    ];

    /// 联机的格式钉在这里。格式变了（加字段、调顺序、改类型），旧版本的游戏就解不对，
    /// 可编了再解回来照样一样，上面那个测试看不出来；发到网上的类型散在好几个模块里
    /// （清单见 ARCHITECTURE.md 第三节），改的时候不一定想得起 `NET_VERSION`。
    #[test]
    fn messages_keep_their_bytes() {
        let (to_host, to_guest) = messages();
        let encoded: Vec<(String, String)> = to_host
            .iter()
            .map(wire)
            .chain(to_guest.iter().map(wire))
            .collect();
        let now: Vec<&str> = encoded.iter().map(|(_, bytes)| bytes.as_str()).collect();
        for (i, (msg, bytes)) in encoded.iter().enumerate() {
            assert_eq!(
                WIRE.get(i).copied(),
                Some(bytes.as_str()),
                "联机消息的字节变了：第 {i} 条 {msg}。\n\
                 是故意改的格式，就给 NET_VERSION 加 1、在它上面的历史里写一行，再把 WIRE 换成：\n{now:#?}"
            );
        }
        assert_eq!(WIRE.len(), encoded.len(), "WIRE 换成：\n{now:#?}");
    }

    #[test]
    fn a_keepalive_reads_as_none() {
        let mut buf = Vec::new();
        write_keepalive(&mut buf).unwrap();
        write_frame(&mut buf, &ToHost::Hello { version: 3 }).unwrap();
        let mut input = buf.as_slice();
        assert_eq!(read_frame::<ToHost>(&mut input).unwrap(), None);
        assert_eq!(
            read_frame::<ToHost>(&mut input).unwrap(),
            Some(ToHost::Hello { version: 3 })
        );
    }

    /// 每次只给一个字节：TCP 送来的字节可能被拆成任意小的几段。
    struct OneByteAtATime<'a>(&'a [u8]);

    impl Read for OneByteAtATime<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            match (self.0.split_first(), buf.first_mut()) {
                (Some((&byte, rest)), Some(slot)) => {
                    *slot = byte;
                    self.0 = rest;
                    Ok(1)
                }
                _ => Ok(0),
            }
        }
    }

    #[test]
    fn a_frame_that_arrives_one_byte_at_a_time_is_whole() {
        let msg = ToGuest::Players(vec![(1, state(Held::Sword(Some(0.3))))]);
        let mut buf = Vec::new();
        write_frame(&mut buf, &msg).unwrap();
        let read = read_frame::<ToGuest>(&mut OneByteAtATime(&buf)).unwrap();
        assert_eq!(read, Some(msg));
    }

    #[test]
    fn a_frame_longer_than_the_limit_is_bad_data() {
        // 只有长度，没有内容：超长的消息不应该去读（更不应该先分配）它的内容。
        let header = (MAX_FRAME as u32 + 1).to_le_bytes();
        let err = read_frame::<ToGuest>(&mut header.as_slice()).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::InvalidData);
    }

    #[test]
    fn garbage_is_bad_data_not_a_panic() {
        let bytes = [3, 0, 0, 0, 0xff, 0xff, 0xff];
        let err = read_frame::<ToGuest>(&mut bytes.as_slice()).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::InvalidData);
    }

    #[test]
    fn a_connection_closed_mid_frame_is_an_error() {
        let bytes = [5, 0, 0, 0, 0];
        let err = read_frame::<ToGuest>(&mut bytes.as_slice()).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::UnexpectedEof);
    }
}
