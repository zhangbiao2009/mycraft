//! 在局域网里找主机（M11，见 spec「局域网联机（M11）」的"找主机"）。
//!
//! ## 为什么用 UDP
//!
//! TCP 要先知道对方的地址才能连。加入的一方还不知道主机是哪台电脑，只能先在局域网里"喊一声"。
//! UDP 不用先连上，一个包（datagram）发出去就完了，可能丢、可能乱序，但正好能做广播：
//! 发给 255.255.255.255 的包，局域网里每台电脑都收得到（路由器不会把它转到外面去）。
//!
//! ```text
//!  加入的一方（每 0.5 秒）                       主机（一直在等）
//!  "mycraft" + Probe  ──广播──→  局域网里每台电脑   收到 → 回一个包，发给问的那个地址
//!                     ←───────────────────────────  "mycraft" + Answer { port: 41730 }
//!  回答从哪儿来（IP），游戏就在那个 IP 的 TCP 41730 上
//! ```
//!
//! 包可能丢，所以每 0.5 秒问一次，一直问到有人回答或者超时。
//!
//! **为什么还问 127.0.0.1**：主机和加入的一方在同一台电脑上时（试玩、冒烟测试），
//! 本机发出去的广播不一定能被本机收到（看系统和网卡），直接问一下本机最保险。
//! 两边都回答了也没关系：用先到的那个。
//!
//! **暗号**：局域网里别的程序也可能往这个端口发东西，所以每个包开头都是 `mycraft` 这 7 个字节，
//! 对不上、或者后面解不出来的包都不理。

use std::io::{self, ErrorKind};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::PORT;

/// 每个包开头的暗号。
pub const MAGIC: [u8; 7] = *b"mycraft";
/// 加入的一方多久问一次。
pub const PROBE_EVERY: Duration = Duration::from_millis(500);
/// 主机的回答线程多久看一眼该不该停。
const STOP_CHECK: Duration = Duration::from_millis(200);
/// 收发出错（不是超时）以后歇一下再试：错误要是一直在，线程不会空转占满一个核。
const ERROR_PAUSE: Duration = Duration::from_millis(20);
/// 我们的包都很短，这么大的缓冲足够；更长的包会被截断，也就解不出来，当作别的程序的包。
const DATAGRAM_SIZE: usize = 64;

/// 找主机的两种包。
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub enum Find {
    /// 加入的一方问："有主机吗？"
    Probe,
    /// 主机答："我在这儿，游戏在这个 TCP 端口上。"
    Answer { port: u16 },
}

/// 编成一个包：暗号，再是 postcard 编码的内容。
pub fn encode(msg: &Find) -> Vec<u8> {
    postcard::to_extend(msg, MAGIC.to_vec()).expect("a Find message always encodes")
}

/// 解一个包。暗号不对、后面解不出来都是 `None`。
pub fn decode(bytes: &[u8]) -> Option<Find> {
    postcard::from_bytes(bytes.strip_prefix(MAGIC.as_slice())?).ok()
}

/// 主机这头：后台线程收到"有主机吗"就回答。丢掉它时线程停下（最多等 0.2 秒，只在退出时）。
pub struct Answerer {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Answerer {
    /// 在 `socket`（主机上绑在 UDP 41730）上回答，告诉对方游戏在 TCP 的 `game_port` 上。
    pub fn start(socket: UdpSocket, game_port: u16) -> io::Result<Answerer> {
        // 读超时：没有包来时 `recv_from` 隔一会儿就返回，线程才有机会看看该不该停。
        socket.set_read_timeout(Some(STOP_CHECK))?;
        let stop = Arc::new(AtomicBool::new(false));
        let thread = thread::Builder::new().name("net answer".into()).spawn({
            let stop = stop.clone();
            move || answer(&socket, game_port, &stop)
        })?;
        Ok(Answerer {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for Answerer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// 回答线程：收到"有主机吗"，就把"我在这儿"发回给问的那个地址。
fn answer(socket: &UdpSocket, game_port: u16, stop: &AtomicBool) {
    let reply = encode(&Find::Answer { port: game_port });
    let mut buf = [0; DATAGRAM_SIZE];
    while !stop.load(Ordering::Relaxed) {
        match socket.recv_from(&mut buf) {
            Ok((len, from)) if decode(&buf[..len]) == Some(Find::Probe) => {
                match socket.send_to(&reply, from) {
                    Ok(_) => log::debug!("Told {from} where the game is"),
                    Err(err) => log::debug!("Could not answer {from}: {err}"),
                }
            }
            // 别的程序的包，不理。
            Ok(_) => {}
            Err(err) if is_timeout(&err) => {}
            Err(err) => {
                log::debug!("While waiting for probes: {err}");
                thread::sleep(ERROR_PAUSE);
            }
        }
    }
}

/// 加入的一方：每 0.5 秒问一遍 `targets` 里的每个地址，等第一个回答。
/// 找到了是主机上游戏的地址（回答的 IP + 回答里的端口）；`timeout` 过去还没有就是 `None`。
/// 某个地址发不出去（比如系统不让发广播）不算失败，照样问别的、接着等。
pub fn find_host(targets: &[SocketAddr], timeout: Duration) -> io::Result<Option<SocketAddr>> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    // 不打开这个开关，系统不让往广播地址发。
    socket.set_broadcast(true)?;
    let probe = encode(&Find::Probe);
    let give_up = Instant::now() + timeout;
    let mut next_probe = Instant::now();
    let mut buf = [0; DATAGRAM_SIZE];
    loop {
        let now = Instant::now();
        if now >= give_up {
            return Ok(None);
        }
        if now >= next_probe {
            for &target in targets {
                if let Err(err) = socket.send_to(&probe, target) {
                    log::debug!("Could not ask {target} for a host: {err}");
                }
            }
            next_probe = now + PROBE_EVERY;
        }
        // 等回答，最多等到下一次该问的时候（或者该放弃的时候）。读超时不能是 0。
        let wait = next_probe.min(give_up).saturating_duration_since(now);
        socket.set_read_timeout(Some(wait.max(Duration::from_millis(1))))?;
        match socket.recv_from(&mut buf) {
            Ok((len, from)) => {
                if let Some(Find::Answer { port }) = decode(&buf[..len]) {
                    return Ok(Some(SocketAddr::new(from.ip(), port)));
                }
            }
            Err(err) if is_timeout(&err) => {}
            Err(err) => {
                log::debug!("While looking for a host: {err}");
                thread::sleep(ERROR_PAUSE);
            }
        }
    }
}

/// 读超时：Linux、macOS 上是 `WouldBlock`，Windows 上是 `TimedOut`。
fn is_timeout(err: &io::Error) -> bool {
    matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
}

/// 这台电脑在局域网里的地址（M13）：主机把它写进日志，别人照着写 `--join 地址`。
///
/// `std` 列不出所有网卡，所以借系统选路由的办法：开一个 UDP socket，"连"一个保留给文档用的地址
/// 192.0.2.1（RFC 5737，不在任何网络上）。UDP 的"连"只是让系统定下"往那儿发走哪块网卡"，
/// 什么也不发；定下以后，socket 自己的地址就是那块网卡的地址，也就是平常上网走的那块
/// （通往路由器），Docker 那些网卡不会被选上。开着让所有流量都走 VPN 的那种 VPN 时，选上的是 VPN：
/// 这是已知的限制。
///
/// 没连网（系统找不到路）、拿到的是 127.x 或者 0.0.0.0 时是 `None`。
pub fn lan_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
}

/// 主机日志里告诉别人怎么加入的那一行（M13）。`ip` 是 `lan_address` 拿到的地址，
/// `port` 是主机的 TCP 端口：是默认的 41730 时不用写，别的端口（只有测试会用）写在地址后面。
pub fn join_hint(ip: Option<IpAddr>, port: u16) -> String {
    match ip {
        Some(ip) if port == PORT => format!("Others can join with: --join {ip}"),
        Some(ip) => format!("Others can join with: --join {}", SocketAddr::new(ip, port)),
        None => "Others on this computer can join with: --join; \
                 from another computer use this computer's LAN address"
            .to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local() -> UdpSocket {
        UdpSocket::bind("127.0.0.1:0").unwrap()
    }

    /// 主机日志里那一行（M13）：别人 `--join` 后面写什么。端口是默认的 41730 时不用写。
    #[test]
    fn the_join_hint_names_the_address() {
        let ip = Some(IpAddr::from([192, 168, 1, 72]));
        assert_eq!(
            join_hint(ip, PORT),
            "Others can join with: --join 192.168.1.72"
        );
        assert_eq!(
            join_hint(ip, 4242),
            "Others can join with: --join 192.168.1.72:4242"
        );
        assert_eq!(
            join_hint(None, PORT),
            "Others on this computer can join with: --join; \
             from another computer use this computer's LAN address"
        );
    }

    /// 拿不到局域网地址（没连网）时是 `None`，拿到的不会是 127.x 或者 0.0.0.0。
    #[test]
    fn the_lan_address_is_never_loopback() {
        if let Some(ip) = lan_address() {
            assert!(!ip.is_loopback() && !ip.is_unspecified(), "{ip}");
        }
    }

    #[test]
    fn a_datagram_starts_with_the_magic() {
        assert!(encode(&Find::Probe).starts_with(b"mycraft"));
        for msg in [Find::Probe, Find::Answer { port: 41730 }] {
            let bytes = encode(&msg);
            assert_eq!(decode(&bytes), Some(msg));
        }
    }

    /// 找主机的包的格式钉在这里（和 protocol.rs 的 `messages_keep_their_bytes` 一样的道理）：
    /// 编了再解回来一样，格式变了也看不出来；格式一变，旧版本的游戏就找不到主机了。
    #[test]
    fn datagrams_keep_their_bytes() {
        let hex = |msg: &Find| -> String {
            encode(msg)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect()
        };
        let now = [hex(&Find::Probe), hex(&Find::Answer { port: 41730 })];
        assert_eq!(
            now,
            ["6d79637261667400", "6d7963726166740182c602"],
            "找主机的包的字节变了。是故意改的格式，就给 NET_VERSION 加 1、在它上面的历史里写一行，再换上新的字节"
        );
    }

    #[test]
    fn a_datagram_without_the_magic_is_ignored() {
        assert_eq!(decode(b"hello"), None);
        assert_eq!(decode(b"mycraf"), None);
        assert_eq!(decode(b"mycraft"), None);
        assert_eq!(
            decode(&[b"mycraft".as_slice(), &[0xff, 0xff]].concat()),
            None
        );
    }

    #[test]
    fn the_host_is_found_on_this_computer() {
        let socket = local();
        let addr = socket.local_addr().unwrap();
        let _answerer = Answerer::start(socket, 4242).unwrap();
        let found = find_host(&[addr], Duration::from_secs(2)).unwrap();
        assert_eq!(found, Some(SocketAddr::from(([127, 0, 0, 1], 4242))));
    }

    #[test]
    fn two_answers_still_give_one_host() {
        let (first, second) = (local(), local());
        let targets = [first.local_addr().unwrap(), second.local_addr().unwrap()];
        let _a = Answerer::start(first, 4242).unwrap();
        let _b = Answerer::start(second, 4343).unwrap();
        let found = find_host(&targets, Duration::from_secs(2))
            .unwrap()
            .unwrap();
        assert!([4242, 4343].contains(&found.port()), "found {found}");
    }

    #[test]
    fn stray_datagrams_do_not_count_as_an_answer() {
        // 一个"假主机"：不管收到什么，都回一句听不懂的话。
        let fake = local();
        let addr = fake.local_addr().unwrap();
        fake.set_read_timeout(Some(Duration::from_millis(50)))
            .unwrap();
        let replier = thread::spawn(move || {
            let until = Instant::now() + Duration::from_secs(1);
            let mut buf = [0; 64];
            while Instant::now() < until {
                if let Ok((_, from)) = fake.recv_from(&mut buf) {
                    fake.send_to(b"nonsense", from).unwrap();
                }
            }
        });
        assert_eq!(
            find_host(&[addr], Duration::from_millis(700)).unwrap(),
            None
        );
        replier.join().unwrap();
    }

    #[test]
    fn no_host_means_none_after_the_timeout() {
        let silent = local();
        let start = Instant::now();
        let found = find_host(&[silent.local_addr().unwrap()], Duration::from_millis(700));
        assert_eq!(found.unwrap(), None);
        let waited = start.elapsed();
        assert!(
            waited >= Duration::from_millis(600) && waited < Duration::from_secs(2),
            "gave up after {waited:?}"
        );
    }
}
