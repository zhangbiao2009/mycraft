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
//! 主机说了算：以后的方块改动、怪物、打没打中都在主机上算（M11b–M11d）。
//! M11a 只有"大家的样子"：每台电脑的方块改动和怪物还是各算各的。
//!
//! ## 启动的顺序（main.rs）
//!
//! 1. 看启动参数（`parse_args`）：不加参数一个人玩，`--host` 当主机，`--join` 加入；
//! 2. 主机：绑好 TCP、UDP 41730（`Session::host`）；后台一个线程等人连进来、握手，
//!    另一个线程回答"主机在哪"（find.rs）；
//! 3. 加入的一方：先找主机（find.rs），连上、握手（`Session::connect`），拿到自己的编号和世界种子，
//!    然后才打开窗口、用这个种子生成世界：地形和主机的一模一样；
//! 4. 游戏里每个物理步调一次 `step`（每 3 步发一次自己的样子），每帧调一次 `poll`（收消息、
//!    安排新来的人、发现谁走了）和 `figures`（画别人）。
//!
//! ## 座位和外套
//!
//! 最多 4 个人：主机是 0 号；加入的人按先来后到坐最小的空位（1–3 号），走了的人的位子空出来。
//! 编号决定外套的颜色（`JACKETS`）。
//!
//! 网络上来的东西不能让程序 panic：编号不在 0–3 里的"欢迎"当作握手失败，
//! 名单里编号不对的人不理（不然拿它去 `JACKETS` 里取颜色就越界了）。

pub mod find;
pub mod link;
pub mod protocol;
pub mod track;

use std::collections::BTreeMap;
use std::fmt;
use std::io::{self, ErrorKind};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use crate::mobs::model::{EntityVertex, JACKETS, figure_vertices};
use find::{Answerer, find_host};
use link::{Link, Received};
use protocol::{NET_VERSION, PlayerState, Refusal, ToGuest, ToHost};
use track::Track;

/// 游戏用的端口：TCP 用来玩，UDP 用来找主机（TCP 和 UDP 的端口号是分开的两套，可以用同一个数）。
pub const PORT: u16 = 41730;
/// 最多几个人：每人一件外套，有几种外套就最多几个人。
pub const MAX_PLAYERS: usize = JACKETS.len();
/// 每几个物理步报一次自己的样子：物理每秒 60 步，所以每秒 20 次。
const SEND_EVERY: u32 = 3;
/// 窗口看不见、游戏停住时（`idle`），每隔多久收发一次：和走物理步时一样，每秒 20 次。
const IDLE_EVERY: Duration = Duration::from_millis(50);
/// `--join` 找主机最多找多久。
const FIND_TIMEOUT: Duration = Duration::from_secs(10);
/// 连主机、握手最多等多久。
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
/// 启动参数写错时日志里的那一行。
pub const USAGE: &str = "usage: mycraft [--host | --join [ADDRESS[:PORT]]]";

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

/// 看启动参数（不含程序名）：`--host`、`--join`、`--join 地址[:端口]`，或者什么都不加。
/// 写错了是 `Err`，里面是给日志的一行话。
pub fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Mode, String> {
    let args: Vec<String> = args.into_iter().collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        [] => Ok(Mode::Alone),
        ["--host"] => Ok(Mode::Host),
        ["--join"] => Ok(Mode::Join(None)),
        ["--join", address] => parse_address(address)
            .map(|addr| Mode::Join(Some(addr)))
            .ok_or_else(|| format!("not an address: {address}; {USAGE}")),
        _ => Err(USAGE.to_string()),
    }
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
                "no host answered on the LAN within {} s; is a game running with --host? \
                 You can also give its address: --join 192.168.1.5",
                FIND_TIMEOUT.as_secs()
            ),
            JoinError::Io(err) => write!(f, "could not join the host: {err}"),
            JoinError::Refused(why) => write!(f, "the host turned us away: {why}"),
            JoinError::Unexpected => write!(f, "the host sent something unexpected while joining"),
        }
    }
}

/// 主机要的两个端口：TCP 等人连进来，UDP 回答"主机在哪"。有一个被占用（比如这台电脑上
/// 已经有一个主机）就是错误。
fn bind_host(addr: SocketAddr) -> io::Result<(TcpListener, UdpSocket)> {
    Ok((TcpListener::bind(addr)?, UdpSocket::bind(addr)?))
}

/// 联机在主线程上的这一头：我是几号、世界种子，和别人的样子。
/// 所有方法都不等网络（网络在 link.rs 的后台线程上），可以每帧调用。
pub struct Session {
    me: u8,
    seed: u32,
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
}

/// 主机上一个加入的人。
struct Seat {
    link: Link<ToGuest, ToHost>,
    /// 他报来的样子：主机自己画他用，最新的一个转给别人（还没报过就不转）。
    track: Track,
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
}

impl Session {
    /// 一个人玩：0 号，什么网络都不碰。
    pub fn alone(seed: u32) -> Session {
        Session::with_role(0, seed, Role::Alone)
    }

    /// 当主机：在所有网卡的 41730 端口上等人（TCP）、回答"主机在哪"（UDP）。
    pub fn host(seed: u32) -> io::Result<Session> {
        let (listener, finder) = bind_host(SocketAddr::from((Ipv4Addr::UNSPECIFIED, PORT)))?;
        Session::host_on(seed, listener, finder)
    }

    /// 用绑好的两个端口当主机（测试里用本机的随机端口）。
    pub fn host_on(seed: u32, listener: TcpListener, finder: UdpSocket) -> io::Result<Session> {
        let port = listener.local_addr()?.port();
        let answerer = Answerer::start(finder, port)?;
        let (arrived, arrivals) = mpsc::channel();
        // 等人连进来的线程不 join：它一直卡在 `accept` 里，程序结束时跟着结束
        // （主线程这头没了以后，再有人连进来它就发现送不出去，自己退出）。
        thread::Builder::new()
            .name("net accept".into())
            .spawn(move || accept(&listener, &arrived))?;
        log::info!("Hosting a game on port {port}");
        let host = Host {
            _answerer: answerer,
            arrivals,
            seats: Default::default(),
        };
        Ok(Session::with_role(0, seed, Role::Host(Box::new(host))))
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

    /// 连上 `addr` 的主机，握手：发"你好"，等"欢迎"或者"不行"。最多等 5 秒。
    ///
    /// 一连上就交给 `Link`：报平安的空消息它自己就扔掉了，这里只看真正的回答。
    /// 主机的窗口最小化了也照样回答（见 `idle`）；5 秒还没回答就算失败。
    pub fn connect(addr: SocketAddr) -> Result<Session, JoinError> {
        let link = Link::new(TcpStream::connect_timeout(&addr, HANDSHAKE_TIMEOUT)?)?;
        link.send(ToHost::Hello {
            version: NET_VERSION,
        });
        match link
            .recv_timeout(HANDSHAKE_TIMEOUT)
            .map(|received| received.msg)
        {
            Ok(ToGuest::Welcome { id, seed }) if (1..MAX_PLAYERS).contains(&usize::from(id)) => {
                log::info!("Joined as player {id}");
                let guest = Guest {
                    link,
                    others: BTreeMap::new(),
                };
                Ok(Session::with_role(id, seed, Role::Guest(guest)))
            }
            Ok(ToGuest::Refused(why)) => Err(JoinError::Refused(why)),
            Ok(_) => Err(JoinError::Unexpected),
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

    fn with_role(me: u8, seed: u32, role: Role) -> Session {
        Session {
            me,
            seed,
            steps: 0,
            last: None,
            idle_due: Instant::now(),
            role,
        }
    }

    /// 我穿哪件外套：按我的编号（一个人玩和主机都是 0 号）。
    pub fn jacket(&self) -> [f32; 3] {
        JACKETS[usize::from(self.me)]
    }

    /// 世界种子：加入的一方用主机的。
    pub fn seed(&self) -> u32 {
        self.seed
    }

    /// 每个物理步调一次，`me` 是我这一步走完的样子。每 3 步：加入的一方把它报给主机；
    /// 主机给每个加入的人发"大家的样子"。
    pub fn step(&mut self, me: PlayerState) {
        self.last = Some(me);
        self.steps = self.steps.wrapping_add(1);
        if self.steps.is_multiple_of(SEND_EVERY) {
            self.send(me);
        }
    }

    /// 窗口看不见的时候，游戏不画、也不走物理步（`step`、`poll` 都不调了），但联机不能跟着停：
    /// 主机停了，别人互相看着就不动了，新来的人也进不来；收到的消息也会一直攒着。
    /// 所以这时每隔一会儿调一次它：照样收消息、安排新来的人，每 50 毫秒把我最新的样子
    /// （停住时就站在那儿）报一次，主机照样转发大家的样子。
    ///
    /// 返回下一次什么时候再调；一个人玩是 `None`，不用醒过来。
    pub fn idle(&mut self, now: Instant) -> Option<Instant> {
        if matches!(self.role, Role::Alone) {
            return None;
        }
        self.poll();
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

    /// 每帧调一次：收消息。主机还要安排新来的人、发现谁走了；加入的一方发现和主机断了，
    /// 就接着一个人玩。
    pub fn poll(&mut self) {
        match &mut self.role {
            Role::Alone => {}
            Role::Host(host) => host.poll(self.seed),
            Role::Guest(guest) => {
                if !guest.poll() {
                    log::warn!("Lost the connection to the host; playing alone");
                    self.role = Role::Alone;
                }
            }
        }
    }

    /// 把别人这一帧的样子（`now − 0.1 秒` 那一刻，见 track.rs）加到 `out` 后面。
    pub fn figures(&self, now: Instant, out: &mut Vec<EntityVertex>) {
        let mut draw = |id: u8, track: &Track| {
            if let Some(figure) = JACKETS
                .get(id as usize)
                .and_then(|&jacket| track.figure(now, jacket))
            {
                figure_vertices(&figure, out);
            }
        };
        match &self.role {
            Role::Alone => {}
            Role::Host(host) => {
                for (id, seat) in host.occupied() {
                    draw(id, &seat.track);
                }
            }
            Role::Guest(guest) => {
                for (&id, track) in &guest.others {
                    draw(id, track);
                }
            }
        }
    }
}

impl Host {
    /// 新来的人坐最小的空位，回"欢迎"；满了回"不行"。然后收每个人报来的样子，
    /// 连接断了的人让出座位。
    fn poll(&mut self, seed: u32) {
        while let Ok(link) = self.arrivals.try_recv() {
            self.seat(link, seed);
        }
        for (i, slot) in self.seats.iter_mut().enumerate() {
            let Some(seat) = slot else { continue };
            let here = seat.link.drain(|Received { at, msg }| match msg {
                ToHost::State(state) => seat.track.push(at, state),
                // 握手早就做完了，多余的"你好"不理。
                ToHost::Hello { .. } => {}
            });
            if !here {
                log::info!("Player {} left", seat_id(i));
                *slot = None;
            }
        }
    }

    /// 坐着人的座位：(编号, 座位)。
    fn occupied(&self) -> impl Iterator<Item = (u8, &Seat)> {
        self.seats
            .iter()
            .enumerate()
            .filter_map(|(i, seat)| Some((seat_id(i), seat.as_ref()?)))
    }

    fn seat(&mut self, link: Link<ToGuest, ToHost>, seed: u32) {
        match self.seats.iter().position(Option::is_none) {
            Some(i) => {
                let id = seat_id(i);
                link.send(ToGuest::Welcome { id, seed });
                log::info!("Player {id} joined from {}", link.peer());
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
            let others = self
                .occupied()
                .filter(|&(other, _)| other != id)
                .filter_map(|(other, seat)| Some((other, seat.track.latest()?)));
            let players = std::iter::once((0, me)).chain(others).collect();
            seat.link.send(ToGuest::Players(players));
        }
    }
}

impl Guest {
    /// 收主机发来的"大家的样子"。返回和主机还连着没有。
    fn poll(&mut self) -> bool {
        self.link.drain(|Received { at, msg }| match msg {
            ToGuest::Players(players) => update_others(&mut self.others, at, players),
            // 握手以后不该再有"欢迎""不行"：不理。
            ToGuest::Welcome { .. } | ToGuest::Refused(_) => {}
        })
    }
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
    use crate::mobs::model::Held;
    use glam::Vec3;
    use protocol::{read_frame, write_frame};

    fn args(list: &[&str]) -> Result<Mode, String> {
        parse_args(list.iter().map(|arg| arg.to_string()))
    }

    #[test]
    fn no_arguments_is_alone() {
        assert_eq!(args(&[]), Ok(Mode::Alone));
    }

    #[test]
    fn host_and_join() {
        assert_eq!(args(&["--host"]), Ok(Mode::Host));
        assert_eq!(args(&["--join"]), Ok(Mode::Join(None)));
        assert_eq!(
            args(&["--join", "192.168.1.5"]),
            Ok(Mode::Join(Some(SocketAddr::from(([192, 168, 1, 5], PORT)))))
        );
        assert_eq!(
            args(&["--join", "192.168.1.5:5000"]),
            Ok(Mode::Join(Some(SocketAddr::from(([192, 168, 1, 5], 5000)))))
        );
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
        let mut alone = Session::alone(5);
        assert_eq!((alone.me, alone.seed()), (0, 5));
        for _ in 0..3 {
            alone.step(state_at(1.0));
        }
        alone.poll();
        let mut out = Vec::new();
        alone.figures(Instant::now(), &mut out);
        assert!(out.is_empty());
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
        }
    }

    /// 本机 127.0.0.1 上的主机，和它的 TCP 地址。
    fn host_for_test(seed: u32) -> (Session, SocketAddr) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let finder = UdpSocket::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        (Session::host_on(seed, listener, finder).unwrap(), addr)
    }

    /// 在另一个线程里连主机；主机这边一直 poll（安排座位、回"欢迎"），直到连上或者被拒绝。
    fn join_test(host: &mut Session, addr: SocketAddr) -> Result<Session, JoinError> {
        let joining = thread::spawn(move || Session::connect(addr));
        let deadline = Instant::now() + Duration::from_secs(3);
        while !joining.is_finished() {
            assert!(Instant::now() < deadline, "joining took over 3 s");
            host.poll();
            thread::sleep(Duration::from_millis(5));
        }
        joining.join().unwrap()
    }

    /// 反复做 `poll`，直到它返回 true（2 秒为限）。
    fn until(mut poll: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(2);
        while !poll() {
            assert!(Instant::now() < deadline, "condition not met in 2 s");
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// 这一方在画谁：主机是报过状态的座位，加入的一方是名单上的人。
    fn tracked(session: &Session) -> Vec<u8> {
        match &session.role {
            Role::Alone => Vec::new(),
            Role::Host(host) => host
                .occupied()
                .filter(|(_, seat)| seat.track.latest().is_some())
                .map(|(id, _)| id)
                .collect(),
            Role::Guest(guest) => guest.others.keys().copied().collect(),
        }
    }

    /// 反复 `poll`，直到这一方画的正好是 `ids` 这几个人（2 秒为限）。
    fn sees(session: &mut Session, ids: &[u8]) {
        until(|| {
            session.poll();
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
            session.step(state);
        }
    }

    #[test]
    fn a_guest_gets_the_next_id_and_the_seed() {
        let (mut host, addr) = host_for_test(77);
        let first = join_test(&mut host, addr).unwrap();
        assert_eq!((first.me, first.seed()), (1, 77));
        let second = join_test(&mut host, addr).unwrap();
        assert_eq!(second.me, 2);
    }

    #[test]
    fn a_fifth_player_is_turned_away() {
        let (mut host, addr) = host_for_test(77);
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
        let (_host, addr) = host_for_test(77);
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
        let (mut host, addr) = host_for_test(77);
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
        let (mut host, addr) = host_for_test(77);
        let mut first = join_test(&mut host, addr).unwrap();
        let mut second = join_test(&mut host, addr).unwrap();
        steps(&mut first, state_at(1.0));
        sees(&mut host, &[1]);
        steps(&mut host, state_at(0.0));
        sees(&mut second, &[0, 1]);
        (host, addr, first, second)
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
            host.poll();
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

    #[test]
    fn a_hidden_host_still_relays_the_others() {
        // 主机的窗口最小化了：不画、不走物理步，只每隔一会儿 `idle` 一次。
        let (mut host, _, mut first, mut second) = two_guests();
        steps(&mut first, state_at(2.0));
        until(|| {
            host.idle(Instant::now());
            second.poll();
            latest_x(&second, 1) == Some(2.0)
        });
    }

    #[test]
    fn a_hidden_host_still_seats_a_new_player() {
        let (mut host, addr) = host_for_test(77);
        let joining = thread::spawn(move || Session::connect(addr));
        until(|| {
            host.idle(Instant::now());
            joining.is_finished()
        });
        assert_eq!(joining.join().unwrap().unwrap().me, 1);
    }

    #[test]
    fn losing_the_host_leaves_the_guest_alone() {
        let (mut host, addr) = host_for_test(77);
        let mut guest = join_test(&mut host, addr).unwrap();
        steps(&mut host, state_at(0.0));
        sees(&mut guest, &[0]);
        drop(host);
        until(|| {
            guest.poll();
            matches!(guest.role, Role::Alone)
        });
        // 还穿着自己的外套，接着一个人玩。
        assert_eq!(guest.jacket(), JACKETS[1]);
        steps(&mut guest, state_at(2.0));
        guest.poll();
    }

    #[test]
    fn hosting_on_a_taken_port_is_an_error() {
        let taken = TcpListener::bind("127.0.0.1:0").unwrap();
        assert!(bind_host(taken.local_addr().unwrap()).is_err());
    }

    /// 一个假主机：收下"你好"，然后按顺序发 `replies`。
    fn fake_host(replies: Vec<ToGuest>) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _hello: Option<ToHost> = read_frame(&mut stream).unwrap();
            for reply in replies {
                write_frame(&mut stream, &reply).unwrap();
            }
            thread::sleep(Duration::from_millis(500));
        });
        addr
    }

    #[test]
    fn a_welcome_with_an_impossible_id_is_unexpected() {
        let addr = fake_host(vec![ToGuest::Welcome { id: 9, seed: 1 }]);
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
            ToGuest::Welcome { id: 1, seed: 1 },
            ToGuest::Players(vec![(9, state_at(0.0)), (0, state_at(1.0))]),
        ]);
        let mut guest = Session::connect(addr).unwrap();
        sees(&mut guest, &[0]);
        let mut out = Vec::new();
        guest.figures(Instant::now() + Duration::from_secs(1), &mut out);
        assert!(!out.is_empty());
    }
}
