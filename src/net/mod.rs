//! 局域网联机（M11，见 spec 第 6 节「局域网联机（M11）」）。
//!
//! ## 谁说了算
//!
//! 一台电脑当主机（`--host`），别的电脑加入（`--join`）：
//!
//! ```text
//!  1 号的电脑 ──┐                       ┌── 每个人自己走路自己算，把样子报给主机（每秒 20 次）
//!               ├──→  主机（0 号）  ←───┤
//!  2 号的电脑 ──┘                       └── 主机把"大家的样子"转给每个人（不含收的人自己）
//! ```
//!
//! 主机说了算：方块改动（M11b）、怪物（M11c）都在主机上算；加入的人打中了怪物（M11d），
//! 也要主机检查过才算数。
//!
//! ## 方块（M11b）
//!
//! ```text
//!  加入的人挖了一格 ──"我想这样改"──→ 主机：照着改 ──"我这样改了"──→ 每个加入的人（包括他）
//!  主机挖了一格：马上改 ─────────────────────────"我这样改了"──→ 每个加入的人
//! ```
//!
//! 加入的一方自己从来不改方块，只照主机说的改。主机按收到的先后一个一个改，
//! 每个人收到的也是同样的先后（TCP 保证顺序），所以大家的世界永远一样：
//! 两个人同时往同一格放方块，后到主机的那个算数，每个人看到的都是它。
//!
//! 游戏这边只有一条路（app.rs）：想改方块先问 `propose`（我说了算就马上改），
//! 改完 `share`（主机告诉大家）；`poll` 送回来要改的（主机收到的请求、加入的一方收到的决定），
//! 照样改、再 `share`。
//!
//! ## 怪物（M11c）
//!
//! 怪物只在一个人玩和主机上算（`runs_mobs`）。主机的怪物追所有人：游戏把我自己和
//! `remote_players`（每个加入的人最新报来的样子，里面有活着没有、能不能挨打）一起交给 `Mobs::update`，
//! 再按每个人的位置加载区块（world/loader.rs，好几个中心）。
//!
//! ```text
//!  主机：每一步 Mobs::update ──事件──→ step(me, mobs, events) 攒着
//!        每 3 步 ──"怪物的样子"（所有怪物、孢子球、爆炸 + 这 3 步的事件）──→ 每个加入的人
//!  加入的一方：poll 收下放进 Remote（mobs/remote.rs）──→ 晚 0.1 秒画（mob_vertices）、
//!        到时候交出事件（mob_events）：和自己算的一样放声音、闪白，只是不再炸一遍方块
//! ```
//!
//! 主机的窗口看不见时不走物理步，怪物停住，也不发"怪物的样子"：加入的人看到它们停在原地。
//!
//! ## 别人做了什么（M11e）
//!
//! 别人的脚步、"哎"按画他的样子算（`others_noises`，见 track.rs 的 `Track::noises`），不用新消息；
//! 挥剑、射箭是一下就过去的事，一下发一条"做了什么"（`act`，见 acts.rs）：
//!
//! ```text
//!  加入的一方：ToHost::Act ──→ 主机：收下（晚 0.1 秒自己做），转给别的加入的人（ToGuest::Act，不转回给他）
//!  主机自己的：ToGuest::Act ──→ 每个加入的人
//!  收到的一方：晚 0.1 秒交出去（take_acts）："嗖"，射的箭这边也飞一支（碰到怪物、射箭的人以外的玩家只消失，见 `arrow_touches`）
//! ```
//!
//! ## 启动的顺序（main.rs）
//!
//! 1. 看启动参数（`parse_args`）：不加参数一个人玩，`--host` 当主机，`--join` 加入；
//!    一个人玩和当主机可以用 `--map ID` 选地图（M12a），不选就是 `hills`；
//! 2. 主机：绑好 TCP、UDP 41730（`Session::host`）；后台一个线程等人连进来、握手，
//!    另一个线程回答"主机在哪"（find.rs）；
//! 3. 加入的一方：先找主机（find.rs），连上、握手（`Session::connect`），拿到自己的编号和地图的
//!    `id`、`revision`（M12a），在自己这边找到同一张地图，然后才打开窗口、生成世界：
//!    地形、建筑和主机的一模一样。这边没有这张地图（`id` 不认识、`revision` 不一样，
//!    就是两边的游戏版本不一样）就加入失败；
//! 4. 游戏里每个物理步调一次 `step`（每 3 步发一次自己的样子），每帧调一次 `poll`（收消息、
//!    安排新来的人、发现谁走了，返回要改的方块）和 `figures`（画别人）。
//!
//! ## 座位和外套
//!
//! 最多 4 个人：主机是 0 号；加入的人按先来后到坐最小的空位（1–3 号），走了的人的位子空出来。
//! 编号决定外套的颜色（`JACKETS`）。
//!
//! 网络上来的东西不能让程序 panic：编号不在 0–3 里的"欢迎"当作握手失败，
//! 名单里编号不对的人不理（不然拿它去 `JACKETS` 里取颜色就越界了）。

mod acts;
pub mod find;
pub mod link;
pub mod protocol;
pub mod track;

use std::collections::BTreeMap;
use std::fmt;
use std::io::{self, ErrorKind};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use glam::Vec3;

use crate::collision::Aabb;
use crate::combat::Sword;
use crate::goal::{Outcome, Score};
use crate::maps::{self, Map, MapInfo};
use crate::mobs::model::{EntityVertex, JACKETS, figure_vertices};
use crate::mobs::remote::Remote;
use crate::mobs::{self, Aim, Event, Hit, Mobs, Strike, Swing};
use crate::player;
use crate::pvp::{self, PlayerHit};
use crate::sound::Sound;
use crate::world::{BlockChange, World};
use acts::Acts;
use find::{Answerer, find_host};
use link::{Link, Received};
use protocol::{Act, Edits, NET_VERSION, PlayerState, Refusal, ToGuest, ToHost};
use track::Track;

/// 游戏用的端口：TCP 用来玩，UDP 用来找主机（TCP 和 UDP 的端口号是分开的两套，可以用同一个数）。
pub const PORT: u16 = 41730;
/// 最多几个人：每人一件外套，有几种外套就最多几个人。
pub const MAX_PLAYERS: usize = JACKETS.len();
/// 每几个物理步报一次自己的样子：物理每秒 60 步，所以每秒 20 次。
const SEND_EVERY: u32 = 3;
/// 窗口看不见、游戏停住时（`idle`），每隔多久收发一次：和走物理步时一样，每秒 20 次。
const IDLE_EVERY: Duration = Duration::from_millis(50);
/// 后加入的人补发以前的改动时，一条消息最多几格：几千格也就几十 KB，
/// 一条消息再大也不会超过 `MAX_FRAME`。
const CATCH_UP_BATCH: usize = 4096;
/// `--join` 找主机最多找多久。
const FIND_TIMEOUT: Duration = Duration::from_secs(10);
/// 连主机、握手最多等多久。
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
/// 启动参数写错时日志里的那一行。
pub const USAGE: &str =
    "usage: mycraft [--map ID [--new]] [--host] | mycraft --join [ADDRESS[:PORT]]";

/// 怎么玩：启动参数决定。
#[derive(Debug, PartialEq)]
pub enum Mode {
    /// 一个人玩，不开任何端口。
    Alone,
    /// 一边玩一边当主机。
    Host,
    /// 加入：没给地址就在局域网里找。
    Join(Option<SocketAddr>),
}

/// 启动参数说的：怎么玩，选了哪张地图（没选是 `None`：先出选地图的画面，M12c；加入的人一定是 `None`），
/// 要不要从头开始（`--new`，M12b：不读存档，原来的存档留成 `.old`；只能和 `--map` 一起）。
pub struct Start {
    pub mode: Mode,
    pub map: Option<&'static MapInfo>,
    pub new: bool,
}

impl Start {
    /// 要不要先出选地图的画面（M12c）：没带 `--map`、又不是加入（加入的人玩主机的地图）。
    pub fn needs_menu(&self) -> bool {
        self.map.is_none() && !matches!(self.mode, Mode::Join(_))
    }
}

/// 看启动参数（不含程序名）：`--host`、`--join`、`--join 地址[:端口]`，或者什么都不加；
/// 一个人玩和当主机还可以加一个 `--map ID`、一个 `--new`，写在前面、后面都行。
/// 写错了是 `Err`，里面是给日志的一行话。
pub fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Start, String> {
    let args: Vec<String> = args.into_iter().collect();
    let mut rest: Vec<&str> = args.iter().map(String::as_str).collect();
    // 先把 `--map ID` 拿出来（只能有一个），剩下的和以前一样看。
    let map = match rest.iter().position(|&arg| arg == "--map") {
        None => None,
        Some(i) => {
            let id = *rest.get(i + 1).ok_or_else(|| USAGE.to_string())?;
            rest.drain(i..=i + 1);
            if rest.contains(&"--map") {
                return Err(USAGE.to_string());
            }
            let info = maps::find(id)
                .ok_or_else(|| format!("no map called {id}; the maps are: {}", maps::ids()))?;
            Some(info)
        }
    };
    // 再把 `--new` 拿出来（也只能有一个）。
    let new = match rest.iter().position(|&arg| arg == "--new") {
        None => false,
        Some(i) => {
            rest.remove(i);
            if rest.contains(&"--new") {
                return Err(USAGE.to_string());
            }
            true
        }
    };
    let mode = match rest[..] {
        [] => Mode::Alone,
        ["--host"] => Mode::Host,
        ["--join"] => Mode::Join(None),
        ["--join", address] => parse_address(address)
            .map(|addr| Mode::Join(Some(addr)))
            .ok_or_else(|| format!("not an address: {address}; {USAGE}"))?,
        _ => return Err(USAGE.to_string()),
    };
    if map.is_some() && matches!(mode, Mode::Join(_)) {
        return Err(format!(
            "--map does not go with --join: a guest plays the host's map; {USAGE}"
        ));
    }
    if new && matches!(mode, Mode::Join(_)) {
        return Err(format!(
            "--new does not go with --join: a guest plays the host's world; {USAGE}"
        ));
    }
    // 不带 `--map` 时先出选地图的画面，那里自己会问接着玩还是从头开始（M12c）。
    if new && map.is_none() {
        return Err(format!(
            "--new goes with --map: it starts that map over (without --map the menu asks); {USAGE}"
        ));
    }
    Ok(Start { mode, map, new })
}

/// `192.168.1.5`（用游戏的端口）或者 `192.168.1.5:5000`。
fn parse_address(text: &str) -> Option<SocketAddr> {
    text.parse().ok().or_else(|| {
        text.parse::<IpAddr>()
            .ok()
            .map(|ip| SocketAddr::new(ip, PORT))
    })
}

/// 加入失败的原因（写进日志）。
#[derive(Debug)]
pub enum JoinError {
    /// 局域网里没找到主机。
    NotFound,
    /// 连不上、握手时连接断了或者超时。
    Io(io::Error),
    /// 主机不让进。
    Refused(Refusal),
    /// 握手时主机发来了不该发的东西。
    Unexpected,
    /// 主机玩的地图这边没有：`id` 不认识，或者 `revision` 不一样（两边的游戏版本不一样，M12a）。
    UnknownMap { id: String, revision: u32 },
}

impl From<io::Error> for JoinError {
    fn from(err: io::Error) -> JoinError {
        JoinError::Io(err)
    }
}

impl fmt::Display for JoinError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            JoinError::NotFound => write!(
                f,
                "no host answered on the LAN within {} s; is a game running with --host, \
                 and has it chosen a map? You can also give the address shown in the host's log: \
                 --join ADDRESS",
                FIND_TIMEOUT.as_secs()
            ),
            JoinError::Io(err) => write!(f, "could not join the host: {err}"),
            JoinError::Refused(why) => write!(f, "the host turned us away: {why}"),
            JoinError::Unexpected => write!(f, "the host sent something unexpected while joining"),
            JoinError::UnknownMap { id, revision } => write!(
                f,
                "the host plays map '{id}' (revision {revision}), which this game doesn't have; \
                 update the game"
            ),
        }
    }
}

/// 主机"欢迎"里说的地图（`id` 和 `revision`）在这边做出来；这边没有、或者样子不一样就是
/// `UnknownMap`。先比 `revision` 再补收改动：对不上的话那些改动放在别的样子上也是乱的。
fn same_map(id: String, revision: u32) -> Result<Map, JoinError> {
    maps::find(&id)
        .map(|info| (info.build)())
        .filter(|map| map.revision == revision)
        .ok_or(JoinError::UnknownMap { id, revision })
}

/// 主机要的两个端口：TCP 等人连进来，UDP 回答"主机在哪"。有一个被占用（比如这台电脑上
/// 已经有一个主机）就是错误。
fn bind_host(addr: SocketAddr) -> io::Result<(TcpListener, UdpSocket)> {
    Ok((TcpListener::bind(addr)?, UdpSocket::bind(addr)?))
}

/// 联机在主线程上的这一头：我是几号、玩哪张地图，和别人的样子。
/// 所有方法都不等网络（网络在 link.rs 的后台线程上），可以每帧调用。
pub struct Session {
    me: u8,
    /// 玩哪张地图：一个人玩和主机用自己选的，加入的一方用主机的（M12a）。
    map: Arc<Map>,
    /// 调了几次 `step`：每 `SEND_EVERY` 次报一次样子。
    steps: u32,
    /// 我最新的样子：游戏停住时 `idle` 接着报它（人站着不动）。
    last: Option<PlayerState>,
    /// `idle` 下一次什么时候报。
    idle_due: Instant,
    role: Role,
}

enum Role {
    Alone,
    /// 主机带着三个座位，比别的大得多，放在堆上（`Box`）：`Role` 本身就不会因为它变大。
    Host(Box<Host>),
    Guest(Guest),
}

/// 主机：1–3 号三个座位。
struct Host {
    /// 回答"主机在哪"的后台线程；丢掉它时线程停下。
    _answerer: Answerer,
    /// 握手通过、等着安排座位的连接（等人连进来的线程送来）。
    arrivals: Receiver<Link<ToGuest, ToHost>>,
    /// 第 i 个是 i + 1 号。
    seats: [Option<Seat>; MAX_PLAYERS - 1],
    /// 上一次发"怪物的样子"以来发生的事（`step` 攒着，每 3 步跟着怪物的样子发出去）。
    events: Vec<Event>,
    /// 加入的人说"我打中了几号"（谁说的, 说了什么），按收到的先后排，等游戏拿走（`take_strikes`）。
    strikes: Vec<(u8, Strike)>,
    /// 加入的人挥剑、射箭（M11e）：晚 0.1 秒交给游戏（`take_acts`）。
    acts: Acts,
    /// 主机自己打中了别人（M13，`hit_player`）：记下的那几下，等游戏拿走（`take_hurts`）。
    hurts: Vec<Event>,
    /// 加入的人说"我打了几号人"（M13，谁说的, 说了什么），按收到的先后，等 `take_hurts` 检查。
    player_hits: Vec<(u8, PlayerHit)>,
    /// 上一次发给大家的这一局的进度和结果（M12d，`share_goal`）；`None`：还没发过
    /// （没有目标的地图一直是 `None`）。新来的人坐下时也发它（见 `seat`）。
    goal: Option<Score>,
}

/// 主机上一个加入的人。
struct Seat {
    link: Link<ToGuest, ToHost>,
    /// 他报来的样子：主机自己画他用，最新的一个转给别人（还没报过就不转）。
    track: Track,
}

/// 主机查加入的人说的跳劈（M14b）：是他自己说的"我往下落的时候砍的"，主机只能按他最新报来的样子
/// 查一下。不知道他什么样、或者他不能挨打（飞着没有往下落这回事；死了不该砍得着）时，
/// 跳劈当平常的一下算；别的原样不动。往下落没法再细查（报来的样子晚 0.1 秒，正好落地的那一下会冤枉人）。
fn fair(hit: Hit, striker: Option<PlayerState>) -> Hit {
    match hit {
        Hit::Sword { crit: true } if !striker.is_some_and(|state| state.vulnerable) => {
            Hit::Sword { crit: false }
        }
        _ => hit,
    }
}

/// 第 i 个座位上的人是几号（0 号是主机自己，座位从 1 号开始）。
fn seat_id(i: usize) -> u8 {
    i as u8 + 1
}

/// 加入的一方。和主机断了就不再是 `Guest`，换成一个人玩（`Role::Alone`）。
struct Guest {
    link: Link<ToHost, ToGuest>,
    /// 名单上的人（编号 → 收到的样子）。
    others: BTreeMap<u8, Track>,
    /// 加入时收齐的以前的改动（见 `connect`），第一次 `poll` 交出去。
    caught_up: Vec<Edits>,
    /// 主机发来的怪物（M11c）：晚 0.1 秒画出来，发生的事也晚 0.1 秒交出去。
    mobs: Remote,
    /// 别人挥剑、射箭（M11e）：晚 0.1 秒交给游戏（`take_acts`）。
    acts: Acts,
    /// 主机最新发来的这一局的进度和结果（M12d）。
    goal: Score,
}

impl Session {
    /// 一个人玩：0 号，什么网络都不碰。
    pub fn alone(map: Arc<Map>) -> Session {
        Session::with_role(0, map, Role::Alone)
    }

    /// 当主机：在所有网卡的 41730 端口上等人（TCP）、回答"主机在哪"（UDP）。
    pub fn host(map: Arc<Map>) -> io::Result<Session> {
        let (listener, finder) = bind_host(SocketAddr::from((Ipv4Addr::UNSPECIFIED, PORT)))?;
        Session::host_on(map, listener, finder)
    }

    /// 用绑好的两个端口当主机（测试里用本机的随机端口）。
    pub fn host_on(map: Arc<Map>, listener: TcpListener, finder: UdpSocket) -> io::Result<Session> {
        let port = listener.local_addr()?.port();
        let answerer = Answerer::start(finder, port)?;
        let (arrived, arrivals) = mpsc::channel();
        // 等人连进来的线程不 join：它一直卡在 `accept` 里，程序结束时跟着结束
        // （主线程这头没了以后，再有人连进来它就发现送不出去，自己退出）。
        thread::Builder::new()
            .name("net accept".into())
            .spawn(move || accept(&listener, &arrived))?;
        log::info!("Hosting a game on port {port}");
        // 告诉别人 `--join` 后面写什么（M13）：只开一个不发东西的 UDP socket，不等网络。
        log::info!("{}", find::join_hint(find::lan_address(), port));
        let host = Host {
            _answerer: answerer,
            arrivals,
            seats: Default::default(),
            events: Vec::new(),
            strikes: Vec::new(),
            acts: Acts::default(),
            hurts: Vec::new(),
            player_hits: Vec::new(),
            goal: None,
        };
        Ok(Session::with_role(0, map, Role::Host(Box::new(host))))
    }

    /// 加入：没给地址就先在局域网里找主机（最多 10 秒），然后连上、握手。
    pub fn join(target: Option<SocketAddr>) -> Result<Session, JoinError> {
        let addr = match target {
            Some(addr) => addr,
            None => {
                log::info!("Looking for a host on the LAN...");
                let targets = [
                    SocketAddr::from((Ipv4Addr::BROADCAST, PORT)),
                    SocketAddr::from((Ipv4Addr::LOCALHOST, PORT)),
                ];
                find_host(&targets, FIND_TIMEOUT)?.ok_or(JoinError::NotFound)?
            }
        };
        log::info!("Joining the game at {addr}");
        Session::connect(addr)
    }

    /// 连上 `addr` 的主机，握手：发"你好"，等"欢迎"或者"不行"；"欢迎"了再收齐紧跟着补发的
    /// 以前的改动（"欢迎"里说了一共几格），才算加入。一共最多等 5 秒。
    ///
    /// 收齐了才返回：游戏打开窗口之前就把它们改进世界，出生点按改过的地形算
    /// （不然出生点挖了个深坑，新来的人会站在原来的地面高度上，一进来就掉下去摔死）。
    ///
    /// 一连上就交给 `Link`：报平安的空消息它自己就扔掉了，这里只看真正的回答。
    /// 主机的窗口最小化了也照样回答（见 `idle`）；5 秒还没回答完就算失败。
    pub fn connect(addr: SocketAddr) -> Result<Session, JoinError> {
        let link = Link::new(TcpStream::connect_timeout(&addr, HANDSHAKE_TIMEOUT)?)?;
        link.send(ToHost::Hello {
            version: NET_VERSION,
        });
        let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
        match answer(&link, deadline)? {
            ToGuest::Welcome {
                id,
                map,
                revision,
                earlier,
            } if (1..MAX_PLAYERS).contains(&usize::from(id)) => {
                let map = same_map(map, revision)?;
                let caught_up = catch_up(&link, earlier, deadline)?;
                log::info!("Joined as player {id} ({earlier} earlier block changes)");
                let guest = Guest {
                    link,
                    others: BTreeMap::new(),
                    caught_up,
                    mobs: Remote::default(),
                    acts: Acts::default(),
                    goal: Score::default(),
                };
                Ok(Session::with_role(id, Arc::new(map), Role::Guest(guest)))
            }
            ToGuest::Refused(why) => Err(JoinError::Refused(why)),
            _ => Err(JoinError::Unexpected),
        }
    }

    fn with_role(me: u8, map: Arc<Map>, role: Role) -> Session {
        Session {
            me,
            map,
            steps: 0,
            last: None,
            idle_due: Instant::now(),
            role,
        }
    }

    /// 我的编号：一个人玩和主机是 0 号，加入的人 1–3 号。
    pub fn me(&self) -> u8 {
        self.me
    }

    /// 我穿哪件外套：按我的编号（一个人玩和主机都是 0 号）。
    pub fn jacket(&self) -> [f32; 3] {
        JACKETS[usize::from(self.me)]
    }

    /// 玩哪张地图：加入的一方用主机的。
    pub fn map(&self) -> &Arc<Map> {
        &self.map
    }

    /// 每个物理步调一次，`me` 是我这一步走完的样子。每 3 步：加入的一方把它报给主机；
    /// 主机给每个加入的人发"大家的样子"，再发"怪物的样子"（M11c）。
    ///
    /// `mobs` 是这一步走完的怪物，`events` 是这一步 `Mobs::update` 报的事：
    /// 主机攒着，跟着下一次"怪物的样子"一起发。一个人玩和加入的一方不用它们。
    pub fn step(&mut self, me: PlayerState, mobs: &Mobs, events: &[Event]) {
        self.last = Some(me);
        self.steps = self.steps.wrapping_add(1);
        let due = self.steps.is_multiple_of(SEND_EVERY);
        if due {
            self.send(me);
        }
        if let Role::Host(host) = &mut self.role {
            host.events.extend_from_slice(events);
            if due {
                host.send_mobs(mobs);
            }
        }
    }

    /// 怪物在这台电脑上算不算（M11c）：一个人玩和主机算；加入的一方不算，只画主机发来的
    /// （和主机断了就变回一个人玩，又自己算了）。
    pub fn runs_mobs(&self) -> bool {
        !self.is_guest()
    }

    /// 我是加入的一方：玩的是主机的世界，不读、不写存档（M12b）。
    pub fn is_guest(&self) -> bool {
        matches!(self.role, Role::Guest(_))
    }

    /// 别人最新报来的样子（编号, 样子）：主机上的怪物也追他们、在他们身边刷出来（M11c）。
    /// 只有主机有；一个人玩和加入的一方是空的。
    pub fn remote_players(&self) -> Vec<(u8, PlayerState)> {
        match &self.role {
            Role::Host(host) => host.reported().collect(),
            Role::Alone | Role::Guest(_) => Vec::new(),
        }
    }

    /// 把主机发来的怪物、孢子球、爆炸（`now − 0.1 秒` 那一刻）加到 `out` 后面。
    /// 只有加入的一方有；一个人玩和主机画自己的 `Mobs`。
    pub fn mob_vertices(&self, now: Instant, out: &mut Vec<EntityVertex>) {
        if let Role::Guest(guest) = &self.role {
            guest.mobs.vertices(now, out);
        }
    }

    /// 主机那边发生的、到 `now − 0.1 秒` 为止该出声出光的事（每件只交出一次）。
    /// 只有加入的一方有。
    pub fn mob_events(&mut self, now: Instant) -> Vec<Event> {
        match &mut self.role {
            Role::Guest(guest) => guest.mobs.take_events(now),
            Role::Alone | Role::Host(_) => Vec::new(),
        }
    }

    /// 我从眼睛 `eye` 沿视线 `look` 挥一下剑。视线上 `reach` 以内最近的那个挨砍：怪物（M11d）或者
    /// 别人（M13）。
    ///
    /// 先找视线上最近的、能挨打的别人（这台电脑上画着的样子，`others_bodies`），怪物只在比他近的地方找：
    /// 砍中了怪物、或者对着怪物但剑在冷却，就和以前一样（`swing_at_mobs`）；没对着怪物（或者只对着
    /// 倒下的怪物，它不挡后面的人）而对着人，就砍他：剑在冷却时只挥剑；砍中了开始冷却，记下"打了几号人"
    /// （`hit_player`），返回 `HitPlayer`。
    pub fn swing(
        &mut self,
        now: Instant,
        mobs: &mut Mobs,
        eye: Vec3,
        look: Vec3,
        reach: f32,
        sword: &mut Sword,
    ) -> Swing {
        let player = pvp::aim(&self.others_bodies(now), eye, look, reach);
        let mob_reach = player.map_or(reach, |(_, distance)| distance);
        let swing = self.swing_at_mobs(now, mobs, eye, look, mob_reach, sword);
        match (swing, player) {
            (Swing::Miss | Swing::Falling, Some((id, _))) => {
                if !sword.ready() {
                    return Swing::Cooldown;
                }
                sword.struck();
                self.hit_player(
                    id,
                    Hit::Sword {
                        crit: sword.falling(),
                    },
                    look,
                );
                Swing::HitPlayer { id }
            }
            _ => swing,
        }
    }

    /// 只对着怪物挥剑（M11d，规则见 `mobs::swing_on`）。怪物在哪台电脑上算，就对着哪儿的怪物：
    /// 一个人玩、主机对着自己的 `mobs` 挥（`Mobs::swing`）；加入的一方对着这一刻画着的主机的怪物挥，
    /// 砍中了告诉主机"我砍中了几号"（`dir` 是视线），"啪"马上就能响，还剩多少血等主机说。
    fn swing_at_mobs(
        &self,
        now: Instant,
        mobs: &mut Mobs,
        eye: Vec3,
        look: Vec3,
        reach: f32,
        sword: &mut Sword,
    ) -> Swing {
        let Role::Guest(guest) = &self.role else {
            return mobs.swing(self.me, eye, look, reach, sword);
        };
        let swing = mobs::swing_on(guest.mobs.aim(now, eye, look, reach), sword);
        if let Swing::Hit { id } = swing {
            guest.link.send(ToHost::Strike(Strike {
                id,
                hit: Hit::Sword {
                    crit: sword.falling(),
                },
                dir: look,
            }));
        }
        swing
    }

    /// 我的一支力度 `draw` 的箭这一步从 `from` 沿 `dir`（单位向量）飞了 `reach` 格：路上先碰到的
    /// 那个挨这一箭，返回 `true`（箭消失）；路上什么也没有就是 `false`，箭接着飞。
    /// 和挥剑一样先找路上最近的别人（M13），怪物只在比他近的地方找（M11d，`arrow_at_mobs`）。
    pub fn arrow_hit(
        &mut self,
        now: Instant,
        mobs: &mut Mobs,
        from: Vec3,
        dir: Vec3,
        reach: f32,
        draw: f32,
    ) -> bool {
        let player = pvp::aim(&self.others_bodies(now), from, dir, reach);
        let mob_reach = player.map_or(reach, |(_, distance)| distance);
        if self.arrow_at_mobs(now, mobs, from, dir, mob_reach, draw) {
            log::info!("Arrow hit a mob");
            return true;
        }
        let Some((id, _)) = player else {
            return false;
        };
        log::info!("Arrow hit player {id}");
        self.hit_player(id, Hit::Arrow { draw }, dir);
        true
    }

    /// 箭只对着怪物（M11d）：路上最近的、没在倒下的怪物挨这一箭。一个人玩、主机射自己的 `mobs`
    /// （`Mobs::arrow_hit`）；加入的一方射这一刻画着的主机的怪物，射中了告诉主机"我射中了几号"。
    fn arrow_at_mobs(
        &self,
        now: Instant,
        mobs: &mut Mobs,
        from: Vec3,
        dir: Vec3,
        reach: f32,
        draw: f32,
    ) -> bool {
        let Role::Guest(guest) = &self.role else {
            return mobs.arrow_hit(self.me, from, dir, reach, draw);
        };
        let Some(Aim::Standing(id)) = guest.mobs.aim(now, from, dir, reach) else {
            return false;
        };
        guest.link.send(ToHost::Strike(Strike {
            id,
            hit: Hit::Arrow { draw },
            dir,
        }));
        true
    }

    /// 我用 `hit` 打中了 `id` 号人，往 `dir` 打的（M13）。主机自己打的不用检查，直接记下那一下
    /// （`pvp::hurt`），等游戏拿走（`take_hurts`）；加入的一方告诉主机"我打了几号人"，主机检查过再算。
    fn hit_player(&mut self, id: u8, hit: Hit, dir: Vec3) {
        match &mut self.role {
            Role::Host(host) => {
                if let Some(hurt) = pvp::hurt(id, hit, dir) {
                    log::info!("Player {} hit player {id}", self.me);
                    host.hurts.push(hurt);
                }
            }
            Role::Guest(guest) => guest
                .link
                .send(ToHost::HitPlayer(PlayerHit { id, hit, dir })),
            // 一个人玩时没有别人，打不着人。
            Role::Alone => {}
        }
    }

    /// 主机：这一帧算数的"有人挨了别人打"（M13，`Event::Hurt { by_player: true, .. }`），拿走就清空。
    /// 先是主机自己打的，再是加入的人说的"我打了几号人"，按收到的先后，用两个人最新报来的样子检查
    /// （`pvp::check`；主机自己的样子是上一个物理步的 `last`）：通过的算数，不通过的不理，都记一行日志。
    ///
    /// 游戏把它们放进这一步的事里：打在主机身上的主机自己扣（`apply_hurts`），
    /// 全部跟着"怪物的样子"发给每个人（`step`）。一个人玩和加入的一方总是空的。
    pub fn take_hurts(&mut self) -> Vec<Event> {
        let (me, last) = (self.me, self.last);
        let Role::Host(host) = &mut self.role else {
            return Vec::new();
        };
        let mut hurts = std::mem::take(&mut host.hurts);
        let claims = std::mem::take(&mut host.player_hits);
        let latest = |id: u8| {
            if id == me {
                last
            } else {
                host.reported()
                    .find(|&(seat, _)| seat == id)
                    .map(|(_, state)| state)
            }
        };
        for (by, hit) in claims {
            let hit = PlayerHit {
                hit: fair(hit.hit, latest(by)),
                ..hit
            };
            let hurt = pvp::check(by, hit, latest(by), latest(hit.id))
                .then(|| pvp::hurt(hit.id, hit.hit, hit.dir))
                .flatten();
            match hurt {
                Some(hurt) => {
                    log::info!("Player {by} hit player {}", hit.id);
                    hurts.push(hurt);
                }
                None => log::info!("Ignored a hit from player {by} on player {}", hit.id),
            }
        }
        hurts
    }

    /// 主机：加入的人说"我打中了几号"（谁说的, 说了什么），按收到的先后，拿走就清空（`poll` 收进来的）。
    /// 跳劈先按他最新报来的样子查过（`fair`），够不够得着由游戏查（`apply_strikes`）。
    /// 一个人玩和加入的一方总是空的。
    pub fn take_strikes(&mut self) -> Vec<(u8, Strike)> {
        let Role::Host(host) = &mut self.role else {
            return Vec::new();
        };
        let strikes = std::mem::take(&mut host.strikes);
        strikes
            .into_iter()
            .map(|(by, strike)| {
                let striker = host
                    .reported()
                    .find(|&(seat, _)| seat == by)
                    .map(|(_, state)| state);
                let hit = fair(strike.hit, striker);
                (by, Strike { hit, ..strike })
            })
            .collect()
    }

    /// 加入的一方此刻画着几个怪物（调试信息用）。
    pub fn mob_count(&self, now: Instant) -> usize {
        match &self.role {
            Role::Guest(guest) => guest.mobs.count(now),
            Role::Alone | Role::Host(_) => 0,
        }
    }

    /// 窗口看不见的时候，游戏不画、也不走物理步（`step` 不调了），但联机不能跟着停：
    /// 主机停了，别人互相看着就不动了，新来的人也进不来，加入的人挖不了方块；
    /// 收到的消息也会一直攒着。所以这时游戏每隔一会儿先 `poll` 一次（收消息、安排新来的人、
    /// 改方块），再调一次它：每 50 毫秒把我最新的样子（停住时就站在那儿）报一次，
    /// 主机照样转发大家的样子。
    ///
    /// 返回下一次什么时候再醒过来；一个人玩是 `None`，不用醒。
    pub fn idle(&mut self, now: Instant) -> Option<Instant> {
        if matches!(self.role, Role::Alone) {
            return None;
        }
        if now >= self.idle_due {
            self.idle_due = now + IDLE_EVERY;
            if let Some(me) = self.last {
                self.send(me);
            }
        }
        Some(self.idle_due)
    }

    /// 加入的一方把我的样子报给主机；主机给每个加入的人发"大家的样子"。
    fn send(&self, me: PlayerState) {
        match &self.role {
            Role::Alone => {}
            Role::Host(host) => host.send_players(me),
            Role::Guest(guest) => guest.link.send(ToHost::State(me)),
        }
    }

    /// 每帧调一次：收消息，返回要改的方块（按收到的先后）。主机还要安排新来的人
    /// （先回"欢迎"，再把 `world` 的改动清单补发给他）、发现谁走了，返回的是加入的人想改的；
    /// 加入的一方返回的是主机改了的，发现和主机断了就接着一个人玩。
    ///
    /// 返回的每一批，游戏都马上改进世界，再 `share`（见模块注释"方块"）。
    pub fn poll(&mut self, world: &World) -> Vec<Edits> {
        let mut edits = Vec::new();
        match &mut self.role {
            Role::Alone => {}
            Role::Host(host) => host.poll(&self.map, world, &mut edits),
            Role::Guest(guest) => {
                if !guest.poll(&mut edits) {
                    log::warn!("Lost the connection to the host; playing alone");
                    self.role = Role::Alone;
                }
            }
        }
        edits
    }

    /// 我想改这些方块（挖、放、我这边的火药桶炸了）。我说了算（一个人玩、主机）就原样还回来：
    /// 游戏马上改，改完 `share`。加入的一方把它发给主机，返回 `None`：主机改了以后，
    /// 从 `poll` 送回来再改。
    pub fn propose(&self, edits: Edits) -> Option<Edits> {
        match &self.role {
            Role::Guest(guest) => {
                guest.link.send(ToHost::Blocks(edits));
                None
            }
            Role::Alone | Role::Host(_) => Some(edits),
        }
    }

    /// 这些方块改好了：主机告诉每个加入的人（也告诉想这样改的那个人）。
    /// 一个人玩和加入的一方什么也不做；什么也没改（`changes` 是空的）时不发。
    pub fn share(&self, edits: &Edits) {
        if let Role::Host(host) = &self.role
            && !edits.changes.is_empty()
        {
            for (_, seat) in host.occupied() {
                seat.link.send(ToGuest::Blocks(edits.clone()));
            }
        }
    }

    /// 把别人这一帧的样子（`now − 0.1 秒` 那一刻，见 track.rs）加到 `out` 后面。
    pub fn figures(&self, now: Instant, out: &mut Vec<EntityVertex>) {
        for (id, track) in self.others() {
            if let Some(figure) = JACKETS
                .get(id as usize)
                .and_then(|&jacket| track.figure(now, jacket))
            {
                figure_vertices(&figure, out);
            }
        }
    }

    /// 别人这一帧画在哪儿（脚的位置，和 `figures` 同一个时刻）：放方块时他们的身体挡路。
    pub fn others_feet(&self, now: Instant) -> Vec<Vec3> {
        self.others()
            .into_iter()
            .filter_map(|(_, track)| track.feet(now))
            .collect()
    }

    /// 别人（`by` 号）的一支箭这一步从 `from` 沿 `dir`（单位向量）飞了 `reach` 格（M11e）：碰没碰到这台电脑上画着的
    /// 怪物、人（M13）。碰到了箭消失，但谁也不挨打：打没打中是射的那台电脑说了算，打中了的"啪"、
    /// 惨叫跟着 `Event::Struck` 来。一个人玩、主机看自己的 `mobs`；加入的一方看这一刻画着的主机的怪物。
    ///
    /// 倒下的怪物也挡它（自己的箭不挡）：射死怪物的正是这一箭。主机上，加入的人的"打中了"一到就算，
    /// 这里的这支箭晚 0.1 秒才飞到，那时怪物已经在倒下了；不挡的话，箭会穿过它、插到后面的地上。
    pub fn arrow_touches(
        &self,
        now: Instant,
        mobs: &Mobs,
        by: u8,
        from: Vec3,
        dir: Vec3,
        reach: f32,
    ) -> bool {
        let aim = match &self.role {
            Role::Guest(guest) => guest.mobs.aim(now, from, dir, reach),
            Role::Alone | Role::Host(_) => mobs.aim(from, dir, reach),
        };
        // 人也挡它（M13）：这里画着的别人，还有我自己（上一个物理步的样子 `last`，能挨打时）。
        // 射它的 `by` 号不挡：箭是从他的眼睛（他身体里面）出发的。
        let me = self
            .last
            .filter(|state| state.vulnerable)
            .map(|state| (self.me, player::aabb_at(state.feet)));
        let bodies: Vec<(u8, Aabb)> = self
            .others_bodies(now)
            .into_iter()
            .chain(me)
            .filter(|&(id, _)| id != by)
            .collect();
        aim.is_some() || pvp::aim(&bodies, from, dir, reach).is_some()
    }

    /// 这台电脑上画着的、能挨打的别人（M13）：(编号, 身体)。和 `figures` 同一个时刻（`now − 0.1 秒`）；
    /// 飞着的、死了的不在里面（剑和箭从他们身上穿过去，见 `Player::vulnerable`）。
    fn others_bodies(&self, now: Instant) -> Vec<(u8, Aabb)> {
        self.others()
            .into_iter()
            .filter_map(|(id, track)| {
                let state = track.state(now).filter(|state| state.vulnerable)?;
                Some((id, player::aabb_at(state.feet)))
            })
            .collect()
    }

    /// 主机：这一局的进度和结果（M12d，每帧调一次）。和上一次发的不一样才发给每个加入的人：
    /// 进度一秒最多变一次，不用每帧都发。新来的人坐下时 `seat` 单独发给他现在的（不等这里）。
    /// 一个人玩、加入的一方什么也不做。
    pub fn share_goal(&mut self, score: Score) {
        if let Role::Host(host) = &mut self.role
            && host.goal != Some(score)
        {
            for (_, seat) in host.occupied() {
                seat.link.send(ToGuest::Goal(score));
            }
            host.goal = Some(score);
        }
    }

    /// 加入的一方：主机最新发来的这一局的进度和结果（还没收到时是 0、没结束）。
    /// 主机和一个人玩自己算（`Round`），这里总是 0。
    pub fn goal(&self) -> Score {
        match &self.role {
            Role::Guest(guest) => guest.goal,
            _ => Score::default(),
        }
    }

    /// 我挥了一下剑、射了一支箭（M11e）：告诉别人，他们那里"嗖"一声、也飞一支箭。
    /// 主机发给每个加入的人；加入的一方发给主机，主机再转给别人；一个人玩什么也不做。
    pub fn act(&self, act: Act) {
        match &self.role {
            Role::Alone => {}
            Role::Host(host) => host.relay(self.me, act),
            Role::Guest(guest) => guest.link.send(ToHost::Act(act)),
        }
    }

    /// 别人挥剑、射箭，到 `now − 0.1 秒` 为止该做的（谁, 做了什么），每条只交一次（见 acts.rs）。
    /// 每帧调一次。
    pub fn take_acts(&mut self, now: Instant) -> Vec<(u8, Act)> {
        match &mut self.role {
            Role::Alone => Vec::new(),
            Role::Host(host) => host.acts.take(now),
            Role::Guest(guest) => guest.acts.take(now),
        }
    }

    /// 别人这一帧该响的脚步、"哎"、死掉的声音和在哪儿响（M11e，见 `Track::noises`）。每帧调一次。
    pub fn others_noises(&mut self, now: Instant) -> Vec<(Sound, Vec3)> {
        self.others_mut()
            .into_iter()
            .flat_map(|(_, track)| track.noises(now))
            .collect()
    }

    /// 和 `others` 一样，但能改（`Track::noises` 要记下这一帧显示的样子）。
    fn others_mut(&mut self) -> Vec<(u8, &mut Track)> {
        match &mut self.role {
            Role::Alone => Vec::new(),
            Role::Host(host) => host
                .occupied_mut()
                .map(|(id, seat)| (id, &mut seat.track))
                .collect(),
            Role::Guest(guest) => guest
                .others
                .iter_mut()
                .map(|(&id, track)| (id, track))
                .collect(),
        }
    }

    /// 别人：(编号, 收到的样子)。主机是坐着人的座位，加入的一方是名单上的人。
    fn others(&self) -> Vec<(u8, &Track)> {
        match &self.role {
            Role::Alone => Vec::new(),
            Role::Host(host) => host
                .occupied()
                .map(|(id, seat)| (id, &seat.track))
                .collect(),
            Role::Guest(guest) => guest
                .others
                .iter()
                .map(|(&id, track)| (id, track))
                .collect(),
        }
    }
}

impl Host {
    /// 新来的人坐最小的空位，回"欢迎"、补发 `world` 的改动；满了回"不行"。
    /// 然后收每个人报来的样子和想改的方块（放进 `edits`），连接断了的人让出座位。
    ///
    /// 想改的方块按收到的先后排（不管是谁的）：两个人这一帧都想改同一格时，后到的算数，
    /// 每个人的世界都按主机收到的先后顺序改（见 spec「方块（M11b）」）。
    fn poll(&mut self, map: &Map, world: &World, edits: &mut Vec<Edits>) {
        while let Ok(link) = self.arrivals.try_recv() {
            self.seat(link, map, world);
        }
        let mut asked = Vec::new();
        let mut struck = Vec::new();
        let mut acted = Vec::new();
        let mut hit_players = Vec::new();
        for (i, slot) in self.seats.iter_mut().enumerate() {
            let Some(seat) = slot else { continue };
            let here = seat.link.drain(|Received { at, msg }| match msg {
                ToHost::State(state) => seat.track.push(at, state),
                ToHost::Blocks(blocks) => asked.push((at, blocks)),
                ToHost::Strike(strike) => struck.push((at, seat_id(i), strike)),
                ToHost::Act(act) => acted.push((at, seat_id(i), act)),
                ToHost::HitPlayer(hit) => hit_players.push((at, seat_id(i), hit)),
                // 握手早就做完了，多余的"你好"不理。
                ToHost::Hello { .. } => {}
            });
            if !here {
                log::info!("Player {} left", seat_id(i));
                *slot = None;
            }
        }
        // 稳定排序：同一个人的请求本来就按先后，时间一样的不会换位置。
        asked.sort_by_key(|&(at, _)| at);
        edits.extend(asked.into_iter().map(|(_, blocks)| blocks));
        // "打中了"也按收到的先后：两个人同时打一个怪物，先到的先算（M11d）。
        struck.sort_by_key(|&(at, ..)| at);
        self.strikes
            .extend(struck.into_iter().map(|(_, id, strike)| (id, strike)));
        // "我打了几号人"（M13）也按收到的先后，`take_hurts` 检查。
        hit_players.sort_by_key(|&(at, ..)| at);
        self.player_hits
            .extend(hit_players.into_iter().map(|(_, id, hit)| (id, hit)));
        // 挥剑、射箭（M11e）：主机自己晚 0.1 秒做，再转给别的加入的人（不转回给他自己）。
        // 数不对的主机不收，也不转（收到的人自己也还会再查一遍）。
        for (at, by, act) in acted {
            if let Some(act) = self.acts.push(at, by, act) {
                self.relay(by, act);
            }
        }
    }

    /// 把 `by` 号做的事（M11e）发给每个加入的人，不发回给他自己（主机自己是 0 号，没有 0 号座位）。
    fn relay(&self, by: u8, act: Act) {
        for (_, seat) in self.occupied().filter(|&(id, _)| id != by) {
            seat.link.send(ToGuest::Act { by, act });
        }
    }

    /// 坐着人的座位：(编号, 座位)。
    fn occupied(&self) -> impl Iterator<Item = (u8, &Seat)> {
        self.seats
            .iter()
            .enumerate()
            .filter_map(|(i, seat)| Some((seat_id(i), seat.as_ref()?)))
    }

    /// 和 `occupied` 一样，但能改。
    fn occupied_mut(&mut self) -> impl Iterator<Item = (u8, &mut Seat)> {
        self.seats
            .iter_mut()
            .enumerate()
            .filter_map(|(i, seat)| Some((seat_id(i), seat.as_mut()?)))
    }

    /// 报过样子的人：(编号, 最新的样子)。
    fn reported(&self) -> impl Iterator<Item = (u8, PlayerState)> {
        self.occupied()
            .filter_map(|(id, seat)| Some((id, seat.track.latest()?)))
    }

    /// 安排一个握手通过的人。坐下以后先补发以前所有的改动（改动清单里每一格最后是什么），
    /// 之后主机再改的，`share` 会发给他：一格也不会漏，也不会重复。
    fn seat(&mut self, link: Link<ToGuest, ToHost>, map: &Map, world: &World) {
        match self.seats.iter().position(Option::is_none) {
            Some(i) => {
                let id = seat_id(i);
                let earlier: Vec<BlockChange> = world.edits().collect();
                link.send(ToGuest::Welcome {
                    id,
                    map: map.id.to_string(),
                    revision: map.revision,
                    earlier: earlier.len() as u32,
                });
                for batch in earlier.chunks(CATCH_UP_BATCH) {
                    link.send(ToGuest::Blocks(Edits::quiet(batch.to_vec())));
                }
                // 这一局现在的进度和结果（M12d）：坐下就发，不等下一帧的 `share_goal`——主机的窗口
                // 藏着时游戏不走、不会调它，新来的人也要马上看到。必须排在补发的改动后面：
                // 加入的一方收齐改动（`catch_up`）之前，只认 `Blocks`。
                if let Some(score) = self.goal {
                    link.send(ToGuest::Goal(score));
                }
                log::info!(
                    "Player {id} joined from {} ({} earlier block changes sent)",
                    link.peer(),
                    earlier.len()
                );
                self.seats[i] = Some(Seat {
                    link,
                    track: Track::default(),
                });
            }
            // 丢掉 `link` 时，它的发信线程先把"不行"发完再断开（见 link.rs）。
            None => {
                log::info!("Turned away {}: the game is full", link.peer());
                link.send(ToGuest::Refused(Refusal::Full));
            }
        }
    }

    /// 给每个加入的人发"大家的样子"：主机自己的，加上别的座位上报过的（不含收的人自己）。
    fn send_players(&self, me: PlayerState) {
        for (id, seat) in self.occupied() {
            let others = self.reported().filter(|&(other, _)| other != id);
            let players = std::iter::once((0, me)).chain(others).collect();
            seat.link.send(ToGuest::Players(players));
        }
    }

    /// 给每个加入的人发"怪物的样子"和攒着的事。没人加入时攒着的事也扔掉：
    /// 后来的人不用知道以前哪儿炸过。
    fn send_mobs(&mut self, mobs: &Mobs) {
        let events = std::mem::take(&mut self.events);
        if self.occupied().next().is_none() {
            return;
        }
        let frame = mobs.frame(events);
        for (_, seat) in self.occupied() {
            seat.link.send(ToGuest::Mobs(frame.clone()));
        }
    }
}

impl Guest {
    /// 收主机发来的"大家的样子"和改了的方块（放进 `edits`；加入时收齐的以前的改动排在最前面）。
    /// 返回和主机还连着没有。
    fn poll(&mut self, edits: &mut Vec<Edits>) -> bool {
        edits.append(&mut self.caught_up);
        self.link.drain(|Received { at, msg }| match msg {
            ToGuest::Players(players) => update_others(&mut self.others, at, players),
            ToGuest::Blocks(told) => edits.push(told),
            ToGuest::Mobs(frame) => self.mobs.push(at, frame),
            ToGuest::Act { by, act } => {
                self.acts.push(at, by, act);
            }
            ToGuest::Goal(score) => {
                // 结果变了（赢了、输了、再来一局）写一行日志；进度天天变，不写。
                if score.outcome != self.goal.outcome {
                    let what = match score.outcome {
                        Some(Outcome::Won) => "YOU WIN!",
                        Some(Outcome::Lost) => "YOU LOST",
                        None => "started again",
                    };
                    log::info!("Goal from the host: {what}");
                }
                self.goal = score;
            }
            // 握手以后不该再有"欢迎""不行"：不理。
            ToGuest::Welcome { .. } | ToGuest::Refused(_) => {}
        })
    }
}

/// 加入时等主机的下一条消息，最晚等到 `deadline`。
fn answer(link: &Link<ToHost, ToGuest>, deadline: Instant) -> Result<ToGuest, JoinError> {
    let wait = deadline.saturating_duration_since(Instant::now());
    match link.recv_timeout(wait) {
        Ok(received) => Ok(received.msg),
        Err(RecvTimeoutError::Timeout) => Err(JoinError::Io(io::Error::new(
            ErrorKind::TimedOut,
            format!(
                "the host did not answer within {} s",
                HANDSHAKE_TIMEOUT.as_secs()
            ),
        ))),
        Err(RecvTimeoutError::Disconnected) => Err(JoinError::Io(io::Error::new(
            ErrorKind::ConnectionAborted,
            "the host closed the connection",
        ))),
    }
}

/// 收"欢迎"后面紧跟着补发的以前的改动，收够 `earlier` 格为止。主机发完"欢迎"马上一批一批地发它们，
/// 中间不会夹着别的消息（见 `Host::seat`），夹着别的就是出错了。
fn catch_up(
    link: &Link<ToHost, ToGuest>,
    earlier: u32,
    deadline: Instant,
) -> Result<Vec<Edits>, JoinError> {
    let mut batches = Vec::new();
    let mut got = 0;
    while got < earlier as usize {
        let ToGuest::Blocks(edits) = answer(link, deadline)? else {
            return Err(JoinError::Unexpected);
        };
        got += edits.changes.len();
        batches.push(edits);
    }
    Ok(batches)
}

/// 按一份名单更新别人：名单上没有的人走了；名单上的人收下这个样子（新来的从这时开始画）。
/// 编号不是 0–3 的不理。
fn update_others(others: &mut BTreeMap<u8, Track>, at: Instant, players: Vec<(u8, PlayerState)>) {
    others.retain(|id, _| {
        let here = players.iter().any(|(player, _)| player == id);
        if !here {
            log::info!("Player {id} left");
        }
        here
    });
    for (id, state) in players {
        if id as usize >= MAX_PLAYERS {
            continue;
        }
        others
            .entry(id)
            .or_insert_with(|| {
                log::info!("Player {id} is here");
                Track::default()
            })
            .push(at, state);
    }
}

/// 等人连进来的线程：每个连接先握手（`greet`），通过了就交给主线程安排座位。
fn accept(listener: &TcpListener, arrived: &Sender<Link<ToGuest, ToHost>>) {
    for stream in listener.incoming() {
        let stream = match stream {
            Ok(stream) => stream,
            Err(err) => {
                log::debug!("Could not accept a connection: {err}");
                continue;
            }
        };
        match greet(stream) {
            Ok(Some(link)) => {
                // 主线程这头没了（主机关掉了）。
                if arrived.send(link).is_err() {
                    return;
                }
            }
            Ok(None) => {}
            Err(err) => log::info!("A connection failed its handshake: {err}"),
        }
    }
}

/// 握手：等"你好"、比版本号。版本一样就交给主线程安排座位；不一样回"不行"、断开（`None`）。
/// 5 秒没说"你好"、说的不是"你好"、没说就断开了都是错误。
fn greet(stream: TcpStream) -> io::Result<Option<Link<ToGuest, ToHost>>> {
    let link = Link::new(stream)?;
    let peer = link.peer();
    match link
        .recv_timeout(HANDSHAKE_TIMEOUT)
        .map(|received| received.msg)
    {
        Ok(ToHost::Hello { version }) if version == NET_VERSION => Ok(Some(link)),
        Ok(ToHost::Hello { version }) => {
            log::info!("Turned away {peer}: it runs net version {version}, we run {NET_VERSION}");
            // 丢掉 `link` 时，它的发信线程先把"不行"发完再断开（见 link.rs）。
            link.send(ToGuest::Refused(Refusal::WrongVersion {
                host: NET_VERSION,
            }));
            Ok(None)
        }
        Ok(other) => Err(io::Error::new(
            ErrorKind::InvalidData,
            format!("{peer} did not say hello first: {other:?}"),
        )),
        Err(RecvTimeoutError::Timeout) => Err(io::Error::new(
            ErrorKind::TimedOut,
            format!("{peer} did not say hello"),
        )),
        Err(RecvTimeoutError::Disconnected) => Err(io::Error::new(
            ErrorKind::ConnectionAborted,
            format!("{peer} left before saying hello"),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 找不到主机时的报错（M13）：问问主机选好地图了没有（选好才开端口），
    /// 地址写成 ADDRESS，不举一个像真的一样、会被照着抄的地址。
    #[test]
    fn not_finding_a_host_asks_whether_it_has_chosen_a_map() {
        assert_eq!(
            JoinError::NotFound.to_string(),
            "no host answered on the LAN within 10 s; is a game running with --host, \
             and has it chosen a map? You can also give the address shown in the host's log: \
             --join ADDRESS"
        );
    }
    use crate::combat::{SWORD_REACH, Sword};
    use crate::health::MAX_HEALTH;
    use crate::mobs::model::Held;
    use crate::mobs::{Event, Hit, MobKind, Mobs, Strike, Swing};
    use crate::world::block::Block;
    use glam::IVec3;
    use protocol::{read_frame, write_frame};
    use std::collections::HashSet;
    use track::DELAY;

    /// 没有改动的世界：只是给 `poll` 用的（后加入的人补发的改动从这里来）。
    fn no_edits() -> World {
        World::new(crate::maps::hills_with_seed(77))
    }

    /// 看启动参数，交出怎么玩和选了哪张地图的 id（没选是 `None`）。
    fn args(list: &[&str]) -> Result<(Mode, Option<&'static str>), String> {
        parse_args(list.iter().map(|arg| arg.to_string()))
            .map(|start| (start.mode, start.map.map(|info| info.id)))
    }

    /// 本机的一张地图（`id` 一定有）。
    fn map(id: &str) -> Arc<Map> {
        Arc::new((crate::maps::find(id).unwrap().build)())
    }

    #[test]
    fn no_arguments_is_alone() {
        assert_eq!(args(&[]), Ok((Mode::Alone, None)));
    }

    #[test]
    fn host_and_join() {
        assert_eq!(args(&["--host"]), Ok((Mode::Host, None)));
        assert_eq!(args(&["--join"]), Ok((Mode::Join(None), None)));
        assert_eq!(
            args(&["--join", "192.168.1.5"]),
            Ok((
                Mode::Join(Some(SocketAddr::from(([192, 168, 1, 5], PORT)))),
                None
            ))
        );
        assert_eq!(
            args(&["--join", "192.168.1.5:5000"]),
            Ok((
                Mode::Join(Some(SocketAddr::from(([192, 168, 1, 5], 5000)))),
                None
            ))
        );
    }

    /// `--map` 选地图：一个人玩、当主机都行，写在 `--host` 前面、后面都行。
    #[test]
    fn map_chooses_the_map() {
        assert_eq!(args(&["--map", "arena"]), Ok((Mode::Alone, Some("arena"))));
        assert_eq!(
            args(&["--host", "--map", "castle"]),
            Ok((Mode::Host, Some("castle")))
        );
        assert_eq!(
            args(&["--map", "castle", "--host"]),
            Ok((Mode::Host, Some("castle")))
        );
    }

    /// `--new`（M12b）：一个人玩、当主机都能加，写在哪儿都行；不加就是接着玩。
    #[test]
    fn new_starts_over() {
        for list in [
            &["--map", "arena", "--new"][..],
            &["--new", "--map", "castle", "--host"],
            &["--host", "--new", "--map", "meadow"],
        ] {
            let start = parse_args(list.iter().map(|arg| arg.to_string())).unwrap();
            assert!(start.new, "{list:?}");
        }
        assert!(!parse_args(Vec::<String>::new()).unwrap().new);
    }

    /// 加入的人玩的是主机的世界，不能 `--new`；`--new` 写两次也不行。
    #[test]
    fn new_does_not_go_with_join() {
        for wrong in [
            &["--join", "--new"][..],
            &["--new", "--join", "1.2.3.4"],
            &["--new", "--new"],
        ] {
            assert!(args(wrong).is_err(), "{wrong:?}");
        }
    }

    /// 没有 `--map`、不是加入时先选地图（M12c）。
    #[test]
    fn the_menu_shows_without_a_map_and_not_when_joining() {
        let start = |list: &[&str]| parse_args(list.iter().map(|arg| arg.to_string())).unwrap();
        for list in [&[][..], &["--host"]] {
            assert!(start(list).needs_menu(), "{list:?}");
        }
        for list in [
            &["--map", "arena"][..],
            &["--host", "--map", "castle"],
            &["--join"],
            &["--join", "1.2.3.4"],
        ] {
            assert!(!start(list).needs_menu(), "{list:?}");
        }
    }

    /// `--new` 要和 `--map` 一起：不选地图时，菜单自己会问接着玩还是从头开始（M12c）。
    #[test]
    fn new_needs_a_map() {
        for wrong in [&["--new"][..], &["--new", "--host"]] {
            let err = args(wrong).unwrap_err();
            assert!(err.contains("--new goes with --map"), "{err}");
        }
    }

    /// 没有的地图：说清楚有哪些。
    #[test]
    fn an_unknown_map_lists_the_maps() {
        let err = args(&["--map", "nosuch"]).unwrap_err();
        assert!(err.contains("no map called nosuch"), "{err}");
        assert!(err.contains(&crate::maps::ids()), "{err}");
    }

    /// 加入的人玩主机的地图，自己不能选；`--map` 后面没写、写了两次也不行。
    #[test]
    fn map_does_not_go_with_join() {
        for wrong in [
            &["--join", "--map", "arena"][..],
            &["--map", "arena", "--join", "1.2.3.4"],
            &["--map"],
            &["--map", "arena", "--map", "castle"],
        ] {
            assert!(args(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn unknown_arguments_are_an_error() {
        for wrong in [
            &["--hots"][..],
            &["--join", "nonsense"],
            &["--host", "extra"],
            &["--join", "1.2.3.4", "extra"],
        ] {
            assert!(args(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn alone_nothing_is_networked() {
        let mut alone = Session::alone(map("arena"));
        assert_eq!((alone.me, alone.map().id), (0, "arena"));
        for _ in 0..3 {
            alone.step(
                state_at(1.0),
                &Mobs::new(1, crate::maps::Monsters::hills()),
                &[],
            );
        }
        assert!(alone.poll(&no_edits()).is_empty());
        let mut out = Vec::new();
        alone.figures(Instant::now(), &mut out);
        assert!(out.is_empty());
        assert!(alone.others_feet(Instant::now()).is_empty());
        // 窗口看不见时也不用醒过来。
        assert_eq!(alone.idle(Instant::now()), None);
    }

    // ---- 主机和加入的一方（本机上真的连起来）----

    fn state_at(x: f32) -> PlayerState {
        PlayerState {
            feet: Vec3::new(x, 70.0, 5.0),
            yaw: 0.0,
            pitch: 0.0,
            walked: 0.0,
            held: Held::Sword(None),
            alive: true,
            vulnerable: true,
            on_ground: true,
            health: MAX_HEALTH,
        }
    }

    /// 本机 127.0.0.1 上玩地图 `id` 的主机，和它的 TCP 地址。
    fn host_for_test(id: &str) -> (Session, SocketAddr) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let finder = UdpSocket::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        (Session::host_on(map(id), listener, finder).unwrap(), addr)
    }

    /// 在另一个线程里连主机；主机这边一直 poll（安排座位、回"欢迎"），直到连上或者被拒绝。
    fn join_test(host: &mut Session, addr: SocketAddr) -> Result<Session, JoinError> {
        join_into(host, addr, &no_edits())
    }

    /// 同上，主机的世界是 `world`（新来的人先收到它的改动清单）。
    fn join_into(
        host: &mut Session,
        addr: SocketAddr,
        world: &World,
    ) -> Result<Session, JoinError> {
        let joining = thread::spawn(move || Session::connect(addr));
        let deadline = Instant::now() + Duration::from_secs(3);
        while !joining.is_finished() {
            assert!(Instant::now() < deadline, "joining took over 3 s");
            host.poll(world);
            thread::sleep(Duration::from_millis(5));
        }
        joining.join().unwrap()
    }

    /// 反复 `poll`，把收到的方块改动攒起来，直到攒够 `n` 批（2 秒为限）。
    fn edits_from(session: &mut Session, n: usize) -> Vec<Edits> {
        let world = no_edits();
        let mut got = Vec::new();
        until(|| {
            got.extend(session.poll(&world));
            got.len() >= n
        });
        got
    }

    /// 挖掉 (x, 60, 0) 那一格。
    fn dig(x: i32) -> BlockChange {
        BlockChange {
            pos: IVec3::new(x, 60, 0),
            block: Block::Air,
        }
    }

    /// 反复做 `poll`，直到它返回 true（2 秒为限）。
    fn until(mut poll: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(2);
        while !poll() {
            assert!(Instant::now() < deadline, "condition not met in 2 s");
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// 这一方在画谁：报过状态的人（主机的座位要等报过，加入的一方名单上的人都报过）。
    fn tracked(session: &Session) -> Vec<u8> {
        session
            .others()
            .into_iter()
            .filter(|(_, track)| track.latest().is_some())
            .map(|(id, _)| id)
            .collect()
    }

    /// 反复 `poll`，直到这一方画的正好是 `ids` 这几个人（2 秒为限）。
    fn sees(session: &mut Session, ids: &[u8]) {
        until(|| {
            session.poll(&no_edits());
            tracked(session) == ids
        });
    }

    /// 主机上坐着人的座位（编号）。
    fn seated(host: &Session) -> Vec<u8> {
        match &host.role {
            Role::Host(host) => host.occupied().map(|(id, _)| id).collect(),
            _ => panic!("not a host"),
        }
    }

    fn steps(session: &mut Session, state: PlayerState) {
        for _ in 0..SEND_EVERY {
            session.step(state, &Mobs::new(1, crate::maps::Monsters::hills()), &[]);
        }
    }

    // ---- 怪物（M11c）----

    #[test]
    fn the_host_sends_mob_frames_to_guests() {
        let (mut host, addr) = host_for_test("hills");
        let mut guest = join_test(&mut host, addr).unwrap();
        let mut mobs = Mobs::new(1, crate::maps::Monsters::hills());
        mobs.add(MobKind::Mudling, Vec3::new(3.0, 70.0, 5.0));
        let lit = Event::Lit(Vec3::new(1.0, 65.0, 2.0));
        let hurt = Event::Hurt {
            id: 1,
            amount: 2,
            push: Vec3::X,
            up: 5.0,
            by_player: false,
        };
        // 3 步里发生的事，第 3 步跟着"怪物的样子"一起发出去。
        host.step(state_at(0.0), &mobs, &[lit]);
        host.step(state_at(0.0), &mobs, &[]);
        host.step(state_at(0.0), &mobs, &[hurt]);
        let mut got = Vec::new();
        until(|| {
            guest.poll(&no_edits());
            got.extend(guest.mob_events(Instant::now() + DELAY));
            !got.is_empty()
        });
        assert_eq!(got, [lit, hurt]);
        let now = Instant::now() + DELAY;
        assert_eq!(guest.mob_count(now), 1);
        let mut drawn = Vec::new();
        guest.mob_vertices(now, &mut drawn);
        assert!(!drawn.is_empty());
        // 主机画自己的 `Mobs`，不从联机这边画。
        let mut on_host = Vec::new();
        host.mob_vertices(now, &mut on_host);
        assert!(on_host.is_empty());
        assert!(host.mob_events(now).is_empty());
    }

    // ---- 一起打怪（M11d）----

    /// 加入的人挥剑、射箭的眼睛：对着 (3, 70, 5) 的泥巴人，平视 +X 时离它 2.65 格。
    const EYE: Vec3 = Vec3::new(0.0, 71.0, 5.0);

    /// 主机有一只 0 号泥巴人（脚在 (3, 70, 5)），加入的人已经画着它了：
    /// (主机, 主机的怪物, 加入的人, 画它的时刻)。
    fn guest_sees_a_mudling() -> (Session, Mobs, Session, Instant) {
        let (mut host, addr) = host_for_test("hills");
        let mut guest = join_test(&mut host, addr).unwrap();
        let mut mobs = Mobs::new(1, crate::maps::Monsters::hills());
        mobs.add(MobKind::Mudling, Vec3::new(3.0, 70.0, 5.0));
        // 主机站在 x = -5：不在加入的人挥剑、射箭的那条线上（M13 起人也挡剑、挡箭）。
        for _ in 0..3 {
            host.step(state_at(-5.0), &mobs, &[]);
        }
        until(|| {
            guest.poll(&no_edits());
            guest.mob_count(Instant::now() + DELAY) > 0
        });
        (host, mobs, guest, Instant::now() + DELAY)
    }

    /// 加入的人自己的 `Mobs`：从来不走、一直是空的（怪物在主机上），挥剑、射箭都不碰它。
    fn not_run() -> Mobs {
        Mobs::new(1, crate::maps::Monsters::hills())
    }

    /// 主机等到收到第一个"打中了"，返回这一次收到的全部。
    fn strikes_on(host: &mut Session) -> Vec<(u8, Strike)> {
        let mut strikes = Vec::new();
        until(|| {
            host.poll(&no_edits());
            strikes.extend(host.take_strikes());
            !strikes.is_empty()
        });
        strikes
    }

    #[test]
    fn a_guest_swing_at_a_drawn_mob_reaches_the_host() {
        let (mut host, mut mobs, mut guest, now) = guest_sees_a_mudling();
        let mut sword = Sword::default();
        assert_eq!(
            guest.swing(now, &mut not_run(), EYE, Vec3::X, SWORD_REACH, &mut sword),
            Swing::Hit { id: 0 }
        );
        // 砍中了才开始冷却，和一个人玩一样。
        assert!(!sword.ready());
        assert_eq!(
            strikes_on(&mut host),
            [(
                1,
                Strike {
                    id: 0,
                    hit: Hit::Sword { crit: false },
                    dir: Vec3::X
                }
            )]
        );
        // 主机对着自己的 `Mobs` 挥剑，直接砍中，不发也不收"打中了"。
        assert_eq!(
            host.swing(
                now,
                &mut mobs,
                EYE,
                Vec3::X,
                SWORD_REACH,
                &mut Sword::default()
            ),
            Swing::Hit { id: 0 }
        );
        assert!(host.take_strikes().is_empty());
        assert!(guest.take_strikes().is_empty());
    }

    #[test]
    fn a_guest_swing_in_cooldown_sends_nothing() {
        let (mut host, _, mut guest, now) = guest_sees_a_mudling();
        let mut cooling = Sword::default();
        cooling.struck();
        assert_eq!(
            guest.swing(now, &mut not_run(), EYE, Vec3::X, SWORD_REACH, &mut cooling),
            Swing::Cooldown
        );
        // 没对着怪物：照常挖方块，也不发。
        let mut ready = Sword::default();
        assert_eq!(
            guest.swing(now, &mut not_run(), EYE, Vec3::Z, SWORD_REACH, &mut ready),
            Swing::Miss
        );
        // 再射一箭当记号：主机收到的第一个就是它，前面两下什么也没发。
        assert!(guest.arrow_hit(now, &mut not_run(), EYE, Vec3::X, 10.0, 0.5));
        assert_eq!(
            strikes_on(&mut host),
            [(
                1,
                Strike {
                    id: 0,
                    hit: Hit::Arrow { draw: 0.5 },
                    dir: Vec3::X
                }
            )]
        );
    }

    #[test]
    fn a_guest_arrow_hit_reaches_the_host() {
        let (mut host, mut mobs, mut guest, now) = guest_sees_a_mudling();
        // 这一段够不着（离它 2.65 格），或者没对着它：箭接着飞。
        assert!(!guest.arrow_hit(now, &mut not_run(), EYE, Vec3::X, 2.0, 1.0));
        assert!(!guest.arrow_hit(now, &mut not_run(), EYE, Vec3::Z, 10.0, 1.0));
        assert!(guest.arrow_hit(now, &mut not_run(), EYE, Vec3::X, 3.0, 1.0));
        assert_eq!(
            strikes_on(&mut host),
            [(
                1,
                Strike {
                    id: 0,
                    hit: Hit::Arrow { draw: 1.0 },
                    dir: Vec3::X
                }
            )]
        );
        // 主机的箭射自己的 `Mobs`。
        assert!(host.arrow_hit(now, &mut mobs, EYE, Vec3::X, 3.0, 1.0));
        assert!(host.take_strikes().is_empty());
    }

    /// 别人的箭在这台电脑上飞（M11e）：加入的一方看它碰没碰到这一刻画着的主机的怪物，
    /// 主机看自己的 `Mobs`。碰到了箭消失，但不算打中（`&Mobs`：谁也不挨打）。
    #[test]
    fn a_guest_s_arrow_touches_the_mobs_it_draws() {
        let (host, mobs, guest, now) = guest_sees_a_mudling();
        assert!(!guest.arrow_touches(now, &not_run(), 0, EYE, Vec3::X, 2.0));
        assert!(!guest.arrow_touches(now, &not_run(), 0, EYE, Vec3::Z, 10.0));
        assert!(guest.arrow_touches(now, &not_run(), 0, EYE, Vec3::X, 3.0));
        assert!(host.arrow_touches(now, &mobs, 0, EYE, Vec3::X, 3.0));
        assert!(!host.arrow_touches(now, &mobs, 0, EYE, Vec3::Z, 10.0));
    }

    /// 别人射死怪物的那一箭（M11e 审查）：主机上他的"打中了"马上算，怪物已经在倒下了，这里的这支箭
    /// 晚 0.1 秒才飞到。它要停在倒下的怪物身上，不能穿过去插到后面的地上。
    #[test]
    fn an_arrow_copy_stops_on_a_falling_mob() {
        let (host, mut mobs, _guest, now) = guest_sees_a_mudling();
        // 拉满的箭一下 6 点，泥巴人 20 点血：四箭射死，开始倒下。
        for _ in 0..4 {
            assert!(mobs.arrow_hit(1, EYE, Vec3::X, 3.0, 1.0));
        }
        assert!(
            !mobs.arrow_hit(1, EYE, Vec3::X, 3.0, 1.0),
            "the mudling is falling"
        );
        assert!(host.arrow_touches(now, &mobs, 0, EYE, Vec3::X, 3.0));
    }

    /// 打着打着和主机断了（M11d 审查）：变回一个人玩，挥剑、射箭都打自己的 `Mobs`，
    /// 记在自己（还是 1 号）名下，什么也不发。
    #[test]
    fn a_guest_that_lost_the_host_fights_its_own_mobs() {
        let (mut host, addr) = host_for_test("hills");
        let mut guest = join_test(&mut host, addr).unwrap();
        drop(host);
        until(|| {
            guest.poll(&no_edits());
            matches!(guest.role, Role::Alone)
        });
        let mut own = Mobs::new(1, crate::maps::Monsters::hills());
        own.add(MobKind::Mudling, Vec3::new(3.0, 70.0, 5.0));
        let now = Instant::now();
        let mut sword = Sword::default();
        assert_eq!(
            guest.swing(now, &mut own, EYE, Vec3::X, SWORD_REACH, &mut sword),
            Swing::Hit { id: 0 }
        );
        assert!(guest.arrow_hit(now, &mut own, EYE, Vec3::X, 3.0, 1.0));
        let by: Vec<u8> = own
            .update(&no_edits(), &[], 1.0 / 60.0)
            .into_iter()
            .filter_map(|event| match event {
                Event::Struck { by, .. } => Some(by),
                _ => None,
            })
            .collect();
        assert_eq!(by, [1, 1]);
    }

    // ---- 互相打（M13）----

    /// 主机等到收到"我打了几号人"并检查完，返回第一次不是空的 `take_hurts`。
    fn hurts_on(host: &mut Session) -> Vec<Event> {
        let mut hurts = Vec::new();
        until(|| {
            host.poll(&no_edits());
            hurts.extend(host.take_hurts());
            !hurts.is_empty()
        });
        hurts
    }

    /// 主机和一个加入的人：加入的人站在 x = 0（眼睛 `EYE`），主机站在 `host_x`，两边互相画着。
    fn face_to_face(host_x: f32) -> (Session, Session) {
        let (mut host, addr) = host_for_test("hills");
        let mut guest = join_test(&mut host, addr).unwrap();
        steps(&mut guest, state_at(0.0));
        sees(&mut host, &[1]);
        steps(&mut host, state_at(host_x));
        sees(&mut guest, &[0]);
        (host, guest)
    }

    fn hurt(id: u8, dir: Vec3) -> Event {
        crate::pvp::hurt(id, Hit::Sword { crit: false }, dir).unwrap()
    }

    #[test]
    fn a_guest_sword_hit_on_the_host_hurts_the_host() {
        let (mut host, mut guest) = face_to_face(2.0);
        let now = Instant::now() + DELAY;
        let mut sword = Sword::default();
        assert_eq!(
            guest.swing(now, &mut not_run(), EYE, Vec3::X, SWORD_REACH, &mut sword),
            Swing::HitPlayer { id: 0 }
        );
        // 砍中了人也开始冷却，和砍中怪物一样。
        assert!(!sword.ready());
        assert_eq!(hurts_on(&mut host), [hurt(0, Vec3::X)]);
    }

    /// 主机自己砍中的不用检查；记下的那一下跟着"怪物的样子"发给加入的人（M11c 的路）。
    #[test]
    fn the_host_s_hit_reaches_the_guest() {
        let (mut host, mut guest) = face_to_face(-5.0);
        // 换个方向：主机在 x = -5 的眼睛往 +X 看，加入的人在 x = 0。
        let host_eye = Vec3::new(-2.5, 71.0, 5.0);
        let now = Instant::now() + DELAY;
        assert_eq!(
            host.swing(
                now,
                &mut not_run(),
                host_eye,
                Vec3::X,
                SWORD_REACH,
                &mut Sword::default()
            ),
            Swing::HitPlayer { id: 1 }
        );
        let hurts = host.take_hurts();
        assert_eq!(hurts, [hurt(1, Vec3::X)]);
        assert!(host.take_hurts().is_empty());
        let mobs = not_run();
        host.step(state_at(-5.0), &mobs, &hurts);
        for _ in 1..SEND_EVERY {
            host.step(state_at(-5.0), &mobs, &[]);
        }
        let mut got = Vec::new();
        until(|| {
            guest.poll(&no_edits());
            got.extend(guest.mob_events(Instant::now() + DELAY));
            !got.is_empty()
        });
        assert_eq!(got, hurts);
    }

    /// 剑够不着（主机检查时被打的人已经走开了）：不算。后面再射一箭当记号，算数的只有那一箭。
    #[test]
    fn the_host_ignores_a_guest_hit_from_too_far() {
        let (mut host, mut guest) = face_to_face(2.0);
        let now = Instant::now() + DELAY;
        assert_eq!(
            guest.swing(
                now,
                &mut not_run(),
                EYE,
                Vec3::X,
                SWORD_REACH,
                &mut Sword::default()
            ),
            Swing::HitPlayer { id: 0 }
        );
        let marker = Vec3::new(1.0, 0.0, 0.05).normalize();
        assert!(guest.arrow_hit(now, &mut not_run(), EYE, marker, 10.0, 1.0));
        // 主机在检查以前走到了 20 格外。
        steps(&mut host, state_at(20.0));
        assert_eq!(hurts_on(&mut host), [hurt(0, marker)]);
    }

    // ---- 跳劈（M14b）----

    /// 加入的人砍中了主机的怪物，主机把那一下交给游戏（`apply_strikes`）以后怪物还剩多少血。
    fn health_after(mobs: &mut Mobs, by: u8, strike: Strike) -> Option<u32> {
        assert!(mobs.struck_by(by, Some(EYE), strike));
        mobs.update(&no_edits(), &[], 0.0)
            .into_iter()
            .find_map(|event| match event {
                Event::Struck { health, .. } => Some(health),
                _ => None,
            })
    }

    /// 加入的人往下落时挥剑砍中一只怪物（他自己说的跳劈）：主机按他最新报来的样子检查，
    /// 他在走（能挨打），跳劈照样算，泥巴人挨 8 点，剩 12。
    #[test]
    fn a_guest_falling_hit_on_a_mob_takes_8_on_the_host() {
        let (mut host, mut mobs, mut guest, now) = guest_sees_a_mudling();
        steps(&mut guest, state_at(0.0));
        sees(&mut host, &[1]);
        let mut sword = Sword::default();
        sword.swing(true);
        assert_eq!(
            guest.swing(now, &mut not_run(), EYE, Vec3::X, SWORD_REACH, &mut sword),
            Swing::Hit { id: 0 }
        );
        let [(by, strike)] = strikes_on(&mut host)[..] else {
            panic!("one strike");
        };
        assert_eq!(strike.hit, Hit::Sword { crit: true });
        assert_eq!(health_after(&mut mobs, by, strike), Some(12));
    }

    /// 他最新报来的样子不能挨打（飞着；死了也一样）：飞着没有往下落这回事，他说的跳劈
    /// 主机当平常的一下算，砍怪物、砍人都是。
    #[test]
    fn the_host_counts_a_flying_falling_hit_as_a_normal_one() {
        let flying = PlayerState {
            vulnerable: false,
            ..state_at(0.0)
        };
        let (mut host, mut mobs, mut guest, now) = guest_sees_a_mudling();
        steps(&mut guest, flying);
        sees(&mut host, &[1]);
        let mut sword = Sword::default();
        sword.swing(true);
        assert_eq!(
            guest.swing(now, &mut not_run(), EYE, Vec3::X, SWORD_REACH, &mut sword),
            Swing::Hit { id: 0 }
        );
        let [(by, strike)] = strikes_on(&mut host)[..] else {
            panic!("one strike");
        };
        assert_eq!(strike.hit, Hit::Sword { crit: false });
        assert_eq!(health_after(&mut mobs, by, strike), Some(15));

        let (mut host, mut guest) = face_to_face(2.0);
        steps(&mut guest, flying);
        let mut sword = Sword::default();
        sword.swing(true);
        let now = Instant::now() + DELAY;
        assert_eq!(
            guest.swing(now, &mut not_run(), EYE, Vec3::X, SWORD_REACH, &mut sword),
            Swing::HitPlayer { id: 0 }
        );
        assert_eq!(hurts_on(&mut host), [hurt(0, Vec3::X)]);
    }

    /// 加入的人跳劈砍中主机：主机掉一颗心（2 点）。
    #[test]
    fn a_guest_falling_hit_on_the_host_takes_a_heart() {
        let (mut host, mut guest) = face_to_face(2.0);
        let mut sword = Sword::default();
        sword.swing(true);
        let now = Instant::now() + DELAY;
        assert_eq!(
            guest.swing(now, &mut not_run(), EYE, Vec3::X, SWORD_REACH, &mut sword),
            Swing::HitPlayer { id: 0 }
        );
        match hurts_on(&mut host)[..] {
            [Event::Hurt { id: 0, amount, .. }] => assert_eq!(amount, 2),
            ref other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_guest_arrow_hits_another_guest_through_the_host() {
        let (mut host, _, mut first, mut second) = two_guests();
        steps(&mut second, state_at(4.0));
        sees(&mut host, &[1, 2]);
        // 主机走开，别挡在 1 号的箭前面。
        steps(&mut host, state_at(-5.0));
        sees(&mut first, &[0, 2]);
        let now = Instant::now() + DELAY;
        assert!(first.arrow_hit(now, &mut not_run(), EYE, Vec3::X, 10.0, 1.0));
        assert_eq!(hurts_on(&mut host), [hurt(2, Vec3::X)]);
    }

    /// 怪物和人在同一条线上：近的那个挨打（剑和箭都是）。
    #[test]
    fn the_nearer_of_a_mob_and_a_player_is_struck() {
        let (mut host, mobs, mut guest, _) = guest_sees_a_mudling();
        // 主机站在泥巴人（x = 3）后面。
        for _ in 0..SEND_EVERY {
            host.step(state_at(5.0), &mobs, &[]);
        }
        until(|| {
            guest.poll(&no_edits());
            guest.others_feet(Instant::now() + DELAY) == [state_at(5.0).feet]
        });
        let now = Instant::now() + DELAY;
        assert_eq!(
            guest.swing(
                now,
                &mut not_run(),
                EYE,
                Vec3::X,
                SWORD_REACH,
                &mut Sword::default()
            ),
            Swing::Hit { id: 0 }
        );
        assert!(guest.arrow_hit(now, &mut not_run(), EYE, Vec3::X, 10.0, 1.0));
        // 剑和箭的两条"打中了"可能分两次收到。
        let mut strikes = Vec::new();
        until(|| {
            host.poll(&no_edits());
            strikes.extend(host.take_strikes());
            strikes.len() >= 2
        });
        assert_eq!(strikes.len(), 2);
        assert!(host.take_hurts().is_empty());

        // 主机站到泥巴人前面（x = 2）：砍中的是主机。
        for _ in 0..SEND_EVERY {
            host.step(state_at(2.0), &mobs, &[]);
        }
        until(|| {
            guest.poll(&no_edits());
            guest.others_feet(Instant::now() + DELAY) == [state_at(2.0).feet]
        });
        let now = Instant::now() + DELAY;
        assert_eq!(
            guest.swing(
                now,
                &mut not_run(),
                EYE,
                Vec3::X,
                SWORD_REACH,
                &mut Sword::default()
            ),
            Swing::HitPlayer { id: 0 }
        );
    }

    /// 飞着的人（不能挨打）不挡剑：剑从他身上穿过去，什么也没砍着。
    #[test]
    fn flying_players_are_not_struck() {
        let (mut host, addr) = host_for_test("hills");
        let mut guest = join_test(&mut host, addr).unwrap();
        steps(
            &mut host,
            PlayerState {
                vulnerable: false,
                ..state_at(2.0)
            },
        );
        sees(&mut guest, &[0]);
        let now = Instant::now() + DELAY;
        assert_eq!(
            guest.swing(
                now,
                &mut not_run(),
                EYE,
                Vec3::X,
                SWORD_REACH,
                &mut Sword::default()
            ),
            Swing::Miss
        );
    }

    /// 别人的箭在这台电脑上飞的那一支：从射的人的眼睛（他身体里面）出发，射的人不挡它；
    /// 别人挡它；碰到我（能挨打时）也消失。
    #[test]
    fn an_arrow_copy_is_not_stopped_by_its_shooter() {
        let (mut host, addr) = host_for_test("hills");
        let mut guest = join_test(&mut host, addr).unwrap();
        steps(&mut host, state_at(0.0));
        sees(&mut guest, &[0]);
        // 我（加入的人）站在 x = 3：身体从 2.7 开始。
        steps(&mut guest, state_at(3.0));
        let now = Instant::now() + DELAY;
        let mobs = not_run();
        // 箭这一步从主机身后 1 格（x = −1）出发：0 号射的不挡，别人射的主机挡（身体从 −0.3 开始）。
        let behind = EYE - Vec3::X;
        assert!(!guest.arrow_touches(now, &mobs, 0, behind, Vec3::X, 2.0));
        assert!(guest.arrow_touches(now, &mobs, 2, behind, Vec3::X, 2.0));
        // 从主机眼睛里出发：射的是谁都不挡（`pvp::aim` 不算出发点所在的身体），往前飞到我才挡。
        assert!(!guest.arrow_touches(now, &mobs, 2, EYE, Vec3::X, 1.0));
        assert!(guest.arrow_touches(now, &mobs, 0, EYE, Vec3::X, 5.0));
        // 我在飞：不挡。
        steps(
            &mut guest,
            PlayerState {
                vulnerable: false,
                ..state_at(3.0)
            },
        );
        assert!(!guest.arrow_touches(now, &mobs, 0, EYE, Vec3::X, 5.0));
    }

    #[test]
    fn only_the_host_and_alone_run_mobs() {
        assert!(Session::alone(map("hills")).runs_mobs());
        let (mut host, addr) = host_for_test("hills");
        assert!(host.runs_mobs());
        let mut guest = join_test(&mut host, addr).unwrap();
        assert!(!guest.runs_mobs());
        // 和主机断了：接着一个人玩，自己算怪物。
        drop(host);
        until(|| {
            guest.poll(&no_edits());
            guest.runs_mobs()
        });
    }

    #[test]
    fn remote_players_are_the_guests_latest_states() {
        let (mut host, addr) = host_for_test("hills");
        let mut guest = join_test(&mut host, addr).unwrap();
        let dead = PlayerState {
            alive: false,
            vulnerable: false,
            ..state_at(7.0)
        };
        steps(&mut guest, dead);
        until(|| {
            host.poll(&no_edits());
            host.remote_players() == [(1, dead)]
        });
        assert!(guest.remote_players().is_empty());
        assert!(Session::alone(map("hills")).remote_players().is_empty());
    }

    #[test]
    fn a_guest_gets_the_next_id_and_the_hosts_map() {
        let (mut host, addr) = host_for_test("arena");
        let first = join_test(&mut host, addr).unwrap();
        assert_eq!((first.me, first.map().id), (1, "arena"));
        assert_eq!(first.map().revision, host.map().revision);
        let second = join_test(&mut host, addr).unwrap();
        assert_eq!(second.me, 2);
    }

    #[test]
    fn a_fifth_player_is_turned_away() {
        let (mut host, addr) = host_for_test("hills");
        let _guests: Vec<_> = (0..MAX_PLAYERS - 1)
            .map(|_| join_test(&mut host, addr).unwrap())
            .collect();
        let fifth = join_test(&mut host, addr);
        assert!(
            matches!(fifth, Err(JoinError::Refused(Refusal::Full))),
            "{:?}",
            fifth.err()
        );
    }

    #[test]
    fn a_wrong_version_is_turned_away() {
        let (_host, addr) = host_for_test("hills");
        let mut stream = TcpStream::connect(addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        write_frame(
            &mut stream,
            &ToHost::Hello {
                version: NET_VERSION + 1,
            },
        )
        .unwrap();
        assert_eq!(
            read_frame::<ToGuest>(&mut stream).unwrap(),
            Some(ToGuest::Refused(Refusal::WrongVersion {
                host: NET_VERSION
            }))
        );
    }

    #[test]
    fn the_guest_sees_the_host_walk() {
        let (mut host, addr) = host_for_test("hills");
        let mut guest = join_test(&mut host, addr).unwrap();
        // 加入的一方还没报过状态：主机这边没人可画。
        let mut out = Vec::new();
        host.figures(Instant::now(), &mut out);
        assert!(out.is_empty());

        steps(&mut host, state_at(5.0));
        sees(&mut guest, &[0]);
        guest.figures(Instant::now() + Duration::from_secs(1), &mut out);
        assert!(!out.is_empty());
    }

    /// 主机和两个加入的人：1 号报了一次样子，主机转了一次"大家的样子"，2 号看见了 0 号和 1 号。
    fn two_guests() -> (Session, SocketAddr, Session, Session) {
        let (mut host, addr) = host_for_test("hills");
        let mut first = join_test(&mut host, addr).unwrap();
        let mut second = join_test(&mut host, addr).unwrap();
        steps(&mut first, state_at(1.0));
        sees(&mut host, &[1]);
        steps(&mut host, state_at(0.0));
        sees(&mut second, &[0, 1]);
        (host, addr, first, second)
    }

    /// 挥剑：眼睛在 x 那里。
    fn swing_at(x: f32) -> Act {
        Act::Swing {
            eye: Vec3::new(x, 71.6, 5.0),
        }
    }

    /// 反复 `poll`，把显示的时刻已经走到的"做了什么"攒起来，直到攒够 `n` 条（2 秒为限）。
    fn acts_of(session: &mut Session, n: usize) -> Vec<(u8, Act)> {
        let world = no_edits();
        let mut got = Vec::new();
        until(|| {
            session.poll(&world);
            got.extend(session.take_acts(Instant::now() + DELAY));
            got.len() >= n
        });
        got
    }

    /// 1 号挥剑：主机自己做，也转给 2 号（M11e）。
    #[test]
    fn a_guest_s_act_reaches_the_host_and_the_other_guest() {
        let (mut host, _, first, mut second) = two_guests();
        first.act(swing_at(1.0));
        assert_eq!(acts_of(&mut host, 1), [(1, swing_at(1.0))]);
        assert_eq!(acts_of(&mut second, 1), [(1, swing_at(1.0))]);
    }

    #[test]
    fn the_host_s_act_reaches_every_guest() {
        let (host, _, mut first, mut second) = two_guests();
        host.act(swing_at(0.0));
        assert_eq!(acts_of(&mut first, 1), [(0, swing_at(0.0))]);
        assert_eq!(acts_of(&mut second, 1), [(0, swing_at(0.0))]);
    }

    /// 主机不把 1 号的"做了什么"转回给 1 号：不然他自己的"嗖"要响两遍。
    #[test]
    fn a_guest_does_not_get_its_own_act_back() {
        let (mut host, _, mut first, mut second) = two_guests();
        first.act(swing_at(1.0));
        assert_eq!(acts_of(&mut host, 1), [(1, swing_at(1.0))]);
        assert_eq!(acts_of(&mut second, 1), [(1, swing_at(1.0))]);
        // 主机转发的在它自己的这一条之前发出：1 号收到这一条时，转回来的（要是有）也早到了。
        host.act(swing_at(0.0));
        assert_eq!(acts_of(&mut first, 1), [(0, swing_at(0.0))]);
    }

    #[test]
    fn acting_alone_does_nothing() {
        let mut alone = Session::alone(map("hills"));
        alone.act(swing_at(0.0));
        assert_eq!(alone.take_acts(Instant::now() + DELAY), []);
    }

    #[test]
    fn the_host_sees_the_guest_and_relays_it() {
        let (_host, _, mut first, _second) = two_guests();
        // 1 号收到的名单里没有他自己。
        sees(&mut first, &[0]);
    }

    #[test]
    fn a_guest_that_leaves_frees_its_id() {
        let (mut host, addr, first, mut second) = two_guests();
        drop(first);
        until(|| {
            host.poll(&no_edits());
            seated(&host) == [2]
        });
        let third = join_test(&mut host, addr).unwrap();
        assert_eq!(third.me, 1);
        // 新来的 1 号还没报过状态：名单上只有主机，原来的 1 号不见了。
        steps(&mut host, state_at(0.0));
        sees(&mut second, &[0]);
    }

    /// 加入的一方收到的 `id` 号最新的样子在哪（x 坐标）。
    fn latest_x(guest: &Session, id: u8) -> Option<f32> {
        match &guest.role {
            Role::Guest(guest) => guest.others.get(&id)?.latest().map(|state| state.feet.x),
            _ => panic!("not a guest"),
        }
    }

    /// 主机的窗口最小化了：不画、不走物理步，只每隔一会儿 `poll` 一次、再 `idle` 一次
    /// （见 app.rs 的 `about_to_wait`）。
    fn hidden(host: &mut Session) {
        host.poll(&no_edits());
        host.idle(Instant::now());
    }

    #[test]
    fn a_hidden_host_still_relays_the_others() {
        let (mut host, _, mut first, mut second) = two_guests();
        steps(&mut first, state_at(2.0));
        until(|| {
            hidden(&mut host);
            second.poll(&no_edits());
            latest_x(&second, 1) == Some(2.0)
        });
    }

    #[test]
    fn a_hidden_host_still_seats_a_new_player() {
        let (mut host, addr) = host_for_test("hills");
        let joining = thread::spawn(move || Session::connect(addr));
        until(|| {
            hidden(&mut host);
            joining.is_finished()
        });
        assert_eq!(joining.join().unwrap().unwrap().me, 1);
    }

    #[test]
    fn losing_the_host_leaves_the_guest_alone() {
        let (mut host, addr) = host_for_test("hills");
        let mut guest = join_test(&mut host, addr).unwrap();
        steps(&mut host, state_at(0.0));
        sees(&mut guest, &[0]);
        drop(host);
        until(|| {
            guest.poll(&no_edits());
            matches!(guest.role, Role::Alone)
        });
        // 还穿着自己的外套，接着一个人玩。
        assert_eq!(guest.jacket(), JACKETS[1]);
        steps(&mut guest, state_at(2.0));
        guest.poll(&no_edits());
    }

    // ---- 方块（M11b）----

    #[test]
    fn alone_and_the_host_decide_blocks_themselves() {
        let edits = Edits::one(dig(1));
        assert_eq!(
            Session::alone(map("hills")).propose(edits.clone()),
            Some(edits.clone())
        );
        let (host, _) = host_for_test("hills");
        assert_eq!(host.propose(edits.clone()), Some(edits));
    }

    #[test]
    fn a_guest_asks_the_host_instead_of_changing_blocks() {
        let (mut host, addr) = host_for_test("hills");
        let guest = join_test(&mut host, addr).unwrap();
        let (first, second) = (Edits::one(dig(1)), Edits::quiet(vec![dig(2), dig(3)]));
        assert_eq!(guest.propose(first.clone()), None);
        assert_eq!(guest.propose(second.clone()), None);
        // 主机按收到的先后交给游戏去改。
        assert_eq!(edits_from(&mut host, 2), [first, second]);
    }

    /// 两个人的请求按到主机的先后排，不按座位：后到的那个算数（spec「方块（M11b）」）。
    #[test]
    fn requests_from_two_guests_come_back_in_arrival_order() {
        let (mut host, _, first, second) = two_guests();
        let (early, late) = (Edits::one(dig(2)), Edits::one(dig(1)));
        second.propose(early.clone());
        thread::sleep(Duration::from_millis(50));
        first.propose(late.clone());
        thread::sleep(Duration::from_millis(50));
        assert_eq!(host.poll(&no_edits()), [early, late]);
    }

    #[test]
    fn what_the_host_shares_reaches_every_guest() {
        let (host, _, mut first, mut second) = two_guests();
        // 什么也没改的一批不发。
        host.share(&Edits::quiet(Vec::new()));
        let edits = Edits::quiet(vec![dig(1), dig(2)]);
        host.share(&edits);
        assert_eq!(edits_from(&mut first, 1), std::slice::from_ref(&edits));
        assert_eq!(edits_from(&mut second, 1), [edits]);
    }

    #[test]
    fn a_new_guest_first_gets_every_earlier_change() {
        let mut world = no_edits();
        world.set_block(IVec3::new(1, 60, 0), Block::Air);
        world.set_block(IVec3::new(-40, 61, 9), Block::Planks);
        let (mut host, addr) = host_for_test("hills");
        let mut guest = join_into(&mut host, addr, &world).unwrap();
        let got = edits_from(&mut guest, 1);
        assert_eq!(got.len(), 1);
        assert!(!got[0].noisy);
        let changes: HashSet<BlockChange> = got[0].changes.iter().copied().collect();
        assert_eq!(changes, world.edits().collect());
    }

    #[test]
    fn the_catch_up_comes_in_batches_of_4096() {
        let mut world = no_edits();
        for x in 0..5000 {
            world.set_block(IVec3::new(x, 60, 0), Block::Stone);
        }
        let (mut host, addr) = host_for_test("hills");
        let mut guest = join_into(&mut host, addr, &world).unwrap();
        let got = edits_from(&mut guest, 2);
        let sizes: Vec<usize> = got.iter().map(|edits| edits.changes.len()).collect();
        assert_eq!(sizes, [CATCH_UP_BATCH, 5000 - CATCH_UP_BATCH]);
        assert!(got.iter().all(|edits| !edits.noisy));
    }

    #[test]
    fn a_guest_that_lost_the_host_decides_blocks_itself() {
        let (mut host, addr) = host_for_test("hills");
        let mut guest = join_test(&mut host, addr).unwrap();
        drop(host);
        until(|| {
            guest.poll(&no_edits());
            matches!(guest.role, Role::Alone)
        });
        let edits = Edits::one(dig(1));
        assert_eq!(guest.propose(edits.clone()), Some(edits));
    }

    /// 放方块时挡路的别人：按这一帧画他的位置（晚 0.1 秒的那个）。
    #[test]
    fn others_feet_are_where_they_are_drawn() {
        let (mut host, addr) = host_for_test("hills");
        let mut guest = join_test(&mut host, addr).unwrap();
        assert!(guest.others_feet(Instant::now()).is_empty());
        steps(&mut host, state_at(5.0));
        sees(&mut guest, &[0]);
        steps(&mut guest, state_at(2.0));
        sees(&mut host, &[1]);
        let later = Instant::now() + Duration::from_secs(1);
        assert_eq!(guest.others_feet(later), [state_at(5.0).feet]);
        assert_eq!(host.others_feet(later), [state_at(2.0).feet]);
    }

    #[test]
    fn hosting_on_a_taken_port_is_an_error() {
        let taken = TcpListener::bind("127.0.0.1:0").unwrap();
        assert!(bind_host(taken.local_addr().unwrap()).is_err());
    }

    /// 一个假主机：收下"你好"，然后按顺序发 `replies`。
    fn fake_host(replies: Vec<ToGuest>) -> SocketAddr {
        slow_fake_host(replies, Duration::ZERO)
    }

    /// 同上，每条回答之前先停 `pause`（第一条也是）。
    fn slow_fake_host(replies: Vec<ToGuest>, pause: Duration) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _hello: Option<ToHost> = read_frame(&mut stream).unwrap();
            for reply in replies {
                thread::sleep(pause);
                write_frame(&mut stream, &reply).unwrap();
            }
            thread::sleep(Duration::from_millis(500));
        });
        addr
    }

    /// 主机说"后面还有 2 格以前的改动"，过一会儿才一批一批发来：`connect` 要等收齐了才返回，
    /// 第一次 `poll` 马上就有。游戏开局算出生点时地形就是改过的（不会掉进出生点挖的深坑里）。
    #[test]
    fn joining_waits_for_every_earlier_change() {
        let addr = slow_fake_host(
            vec![
                ToGuest::Welcome {
                    id: 1,
                    map: "hills".into(),
                    revision: 1,
                    earlier: 2,
                },
                ToGuest::Blocks(Edits::quiet(vec![dig(1)])),
                ToGuest::Blocks(Edits::quiet(vec![dig(2)])),
            ],
            Duration::from_millis(100),
        );
        let mut guest = Session::connect(addr).unwrap();
        assert_eq!(
            guest.poll(&no_edits()),
            [Edits::quiet(vec![dig(1)]), Edits::quiet(vec![dig(2)])]
        );
    }

    /// 说好的改动没发完主机就不说话了：和握手一样，5 秒后算加入失败。
    #[test]
    fn a_catch_up_that_never_finishes_fails_the_join() {
        let addr = fake_host(vec![ToGuest::Welcome {
            id: 1,
            map: "hills".into(),
            revision: 1,
            earlier: 3,
        }]);
        let joined = Session::connect(addr);
        assert!(
            matches!(joined, Err(JoinError::Io(_))),
            "{:?}",
            joined.err()
        );
    }

    #[test]
    fn a_welcome_with_an_impossible_id_is_unexpected() {
        let addr = fake_host(vec![ToGuest::Welcome {
            id: 9,
            map: "hills".into(),
            revision: 1,
            earlier: 0,
        }]);
        let joined = Session::connect(addr);
        assert!(
            matches!(joined, Err(JoinError::Unexpected)),
            "{:?}",
            joined.err()
        );
    }

    #[test]
    fn players_with_an_impossible_id_are_ignored() {
        let addr = fake_host(vec![
            ToGuest::Welcome {
                id: 1,
                map: "hills".into(),
                revision: 1,
                earlier: 0,
            },
            ToGuest::Players(vec![(9, state_at(0.0)), (0, state_at(1.0))]),
        ]);
        let mut guest = Session::connect(addr).unwrap();
        sees(&mut guest, &[0]);
        let mut out = Vec::new();
        guest.figures(Instant::now() + Duration::from_secs(1), &mut out);
        assert!(!out.is_empty());
    }

    /// 主机的地图这边没有（`id` 不认识，或者 `revision` 不一样：两边的游戏版本不一样）：加入失败。
    #[test]
    fn joining_a_host_with_an_unknown_map_fails() {
        for (id, revision) in [("nosuch", 1), ("arena", 99)] {
            let addr = fake_host(vec![ToGuest::Welcome {
                id: 1,
                map: id.into(),
                revision,
                earlier: 0,
            }]);
            let joined = Session::connect(addr);
            assert!(
                matches!(&joined, Err(JoinError::UnknownMap { id: got, revision: r }) if got == id && *r == revision),
                "{:?}",
                joined.err()
            );
        }
        let err = JoinError::UnknownMap {
            id: "arena".into(),
            revision: 99,
        };
        assert!(
            err.to_string().contains("map 'arena' (revision 99)"),
            "{err}"
        );
    }

    // ---- 目标（M12d）----

    #[test]
    fn the_host_shares_the_goal_score_with_guests() {
        let (mut host, addr) = host_for_test("arena");
        let mut guest = join_test(&mut host, addr).unwrap();
        let score = Score {
            done: 3,
            outcome: None,
        };
        host.share_goal(score);
        until(|| {
            guest.poll(&no_edits());
            guest.goal() == score
        });
        let won = Score {
            done: 30,
            outcome: Some(Outcome::Won),
        };
        host.share_goal(won);
        until(|| {
            guest.poll(&no_edits());
            guest.goal() == won
        });
        // 主机自己不收：它有自己的一局（`Round`）。
        assert_eq!(host.goal(), Score::default());
    }

    #[test]
    fn a_newcomer_gets_the_current_goal_score() {
        let (mut host, addr) = host_for_test("arena");
        let mut first = join_test(&mut host, addr).unwrap();
        let score = Score {
            done: 7,
            outcome: Some(Outcome::Lost),
        };
        host.share_goal(score);
        until(|| {
            first.poll(&no_edits());
            first.goal() == score
        });
        // 坐下时（主机的 `poll`）就发现在的分数，不等下一帧的 `share_goal`：主机的窗口藏着、
        // 游戏停着时（只有 `idle` 在收人），新来的人也马上看到进度和输赢。
        let mut second = join_test(&mut host, addr).unwrap();
        until(|| {
            second.poll(&no_edits());
            second.goal() == score
        });
    }

    #[test]
    fn the_score_comes_after_the_earlier_changes() {
        // 加入的一方收齐以前的改动之前只认 `Blocks`：分数要排在它们后面，加入才不会失败。
        let mut world = no_edits();
        world.set_block(IVec3::new(1, 60, 0), Block::Air);
        let (mut host, addr) = host_for_test("arena");
        let score = Score {
            done: 4,
            outcome: None,
        };
        host.share_goal(score);
        let mut guest = join_into(&mut host, addr, &world).unwrap();
        until(|| {
            guest.poll(&no_edits());
            guest.goal() == score
        });
    }
}
