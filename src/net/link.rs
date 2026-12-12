//! 一条 TCP 连接：一个收信线程、一个发信线程（M11，见 spec「局域网联机（M11）」的"连接"）。
//!
//! ## 为什么要两个线程
//!
//! 读 socket 是"阻塞"的：`read` 会一直等到有字节来。主线程每秒要画 60 帧，绝不能停下来等网络，
//! 所以收、发都交给后台线程，和主线程之间用队列（`std::sync::mpsc`）传，和 workers.rs 是同一个思路：
//!
//! ```text
//!               收信线程：read_frame 一直等 ──→ 收齐一条，记下时刻 ──→ 队列 ──→ 主线程每帧 drain
//!  TCP 连接 ──┤
//!               发信线程：write_frame      ←── 队列 ←── 主线程 send（马上返回，不等）
//! ```
//!
//! WiFi 抖一下，最多是别人在你屏幕上停一下；你自己的画面照样流畅。
//!
//! 收到的时刻由收信线程记（`Received::at`），不是主线程取的时候记：主线程每帧才取一次，
//! 用取的时刻，同一帧里取到的几条消息时刻就全一样了，插值（track.rs）会不准。
//!
//! ## 报平安和超时
//!
//! 对方的电脑突然断电、WiFi 断了的时候，TCP 自己要好几分钟才发现连接没了。所以：
//! - 发信线程 `keepalive`（1 秒）没有要发的消息，就发一条空消息（长度 0，见 protocol.rs）报平安；
//! - socket 的读超时设成 `silence`（5 秒）：这么久连空消息都没收到，`read` 就返回错误，当作断开了。
//!
//! 这些都在后台线程里做，和主线程跑不跑无关：一台电脑的窗口最小化、游戏停住时，
//! 它的发信线程照样报平安，连接不会断。
//!
//! ## 怎么结束：主线程从不等
//!
//! `Link` 没有自己的 `Drop`。丢掉一个 `Link`，只是丢掉了发消息的队列口（`Sender`）：
//! 1. 发信线程把队列里剩下的消息写完（`recv` 先把排着的消息给完，才报"对方没了"），
//!    然后 `shutdown` 这个连接、退出。所以"人满了"这种发完就断的消息也能送到；
//! 2. `shutdown` 让收信线程的 `read` 马上返回，它也退出。
//!
//! 主线程不 `join` 这两个线程：对方卡死时，发信线程可能要等写超时（5 秒）才退出，
//! 主线程要是等它，锁着鼠标的话看门狗 3 秒就会把游戏结束掉（见 watchdog.rs）。
//!
//! 对方断开、发来坏数据、超时：收信线程退出，它手里的队列口跟着没了，
//! 主线程的 `drain` 就会发现连接断了。

use std::io;
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::net::protocol::{read_frame, write_frame, write_keepalive};

/// 多久没有要发的消息，就发一条空消息报平安。
pub const KEEPALIVE: Duration = Duration::from_secs(1);
/// 多久什么也没收到（空消息也算收到），就当作断开了。
pub const SILENCE_LIMIT: Duration = Duration::from_secs(5);

/// 收到的一条消息，和收信线程收齐它的时刻。
#[derive(Debug)]
pub struct Received<T> {
    pub at: Instant,
    pub msg: T,
}

/// 一条连接：主线程往里 `send` 要发的消息（`Out`），从里面 `drain` 收到的消息（`In`）。
/// 主机这头是 `Link<ToGuest, ToHost>`，加入的一方是 `Link<ToHost, ToGuest>`。
pub struct Link<Out, In> {
    outgoing: Sender<Out>,
    incoming: Receiver<Received<In>>,
    peer: SocketAddr,
}

impl<Out, In> Link<Out, In>
where
    Out: Serialize + Send + 'static,
    In: DeserializeOwned + Send + 'static,
{
    /// 接管一个连好的 TCP 连接，开始收发。
    pub fn new(stream: TcpStream) -> io::Result<Self> {
        Self::with_timing(stream, KEEPALIVE, SILENCE_LIMIT)
    }

    /// 和 `new` 一样，但报平安的间隔和超时可以自己定（测试里用短的，不用等 5 秒）。
    pub fn with_timing(
        stream: TcpStream,
        keepalive: Duration,
        silence: Duration,
    ) -> io::Result<Self> {
        // 小消息马上发，不攒（TCP 默认的 Nagle 算法会攒一攒再发，动作就慢半拍）。
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(silence))?;
        // 对方不收（卡死了）时，写最多等这么久，发信线程不会永远卡在 `write` 里。
        stream.set_write_timeout(Some(silence))?;
        let peer = stream.peer_addr()?;
        // 同一个连接的两个句柄：一个给收信线程读，一个给发信线程写。
        let reading = stream.try_clone()?;
        let (outgoing, queue) = mpsc::channel();
        let (arrived, incoming) = mpsc::channel();
        thread::Builder::new()
            .name(format!("net read {peer}"))
            .spawn(move || read_loop(reading, &arrived, peer))?;
        thread::Builder::new()
            .name(format!("net write {peer}"))
            .spawn(move || write_loop(stream, &queue, keepalive, peer))?;
        Ok(Link {
            outgoing,
            incoming,
            peer,
        })
    }
}

impl<Out, In> Link<Out, In> {
    /// 排一条要发的消息，马上返回。连接已经断了的话什么也不做：`drain` 会发现。
    pub fn send(&self, msg: Out) {
        let _ = self.outgoing.send(msg);
    }

    /// 不等待地取出已经收到的所有消息，一条一条交给 `each`。
    /// 返回连接还在不在：`false` 是断了（对方关了、坏数据、超时），收到的消息也都取完了。
    pub fn drain(&self, mut each: impl FnMut(Received<In>)) -> bool {
        loop {
            match self.incoming.try_recv() {
                Ok(received) => each(received),
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => return false,
            }
        }
    }

    /// 等下一条消息，最多等 `timeout`。会卡住调用的线程，所以只在握手时用：
    /// 加入的一方那时还没开窗口，主机那边是在等人连进来的后台线程上。
    pub fn recv_timeout(&self, timeout: Duration) -> Result<Received<In>, RecvTimeoutError> {
        self.incoming.recv_timeout(timeout)
    }

    /// 对方的地址（写日志用）。
    pub fn peer(&self) -> SocketAddr {
        self.peer
    }
}

/// 收信线程：一条一条地读，收齐就记下时刻交给主线程。出错（断开、坏数据、超时）就结束。
fn read_loop<In: DeserializeOwned>(
    mut stream: TcpStream,
    arrived: &Sender<Received<In>>,
    peer: SocketAddr,
) {
    loop {
        match read_frame(&mut stream) {
            Ok(Some(msg)) => {
                let received = Received {
                    at: Instant::now(),
                    msg,
                };
                // 主线程已经不要这条连接了。
                if arrived.send(received).is_err() {
                    break;
                }
            }
            // 空消息：对方报平安，只是让读超时重新计时。
            Ok(None) => {}
            Err(err) => {
                log::debug!("Stopped reading from {peer}: {err}");
                break;
            }
        }
    }
    // 让发信线程下一次写马上失败、退出，不用等到它自己发现。
    let _ = stream.shutdown(Shutdown::Both);
}

/// 发信线程：有消息就发，`keepalive` 没有就发一条空消息。主线程丢掉 `Link` 以后，
/// 把排着的消息发完再关掉连接。
fn write_loop<Out: Serialize>(
    mut stream: TcpStream,
    queue: &Receiver<Out>,
    keepalive: Duration,
    peer: SocketAddr,
) {
    loop {
        let written = match queue.recv_timeout(keepalive) {
            Ok(msg) => write_frame(&mut stream, &msg),
            Err(RecvTimeoutError::Timeout) => write_keepalive(&mut stream),
            Err(RecvTimeoutError::Disconnected) => break,
        };
        if let Err(err) = written {
            log::debug!("Stopped writing to {peer}: {err}");
            break;
        }
    }
    let _ = stream.shutdown(Shutdown::Both);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::Held;
    use crate::net::protocol::{Refusal, ToGuest, ToHost};
    use crate::player::PlayerState;
    use glam::Vec3;
    use std::io::Write;
    use std::net::TcpListener;

    /// 本机上一对连好的 TCP 连接：(主机这头, 加入的一方那头)。
    fn connected() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let guest = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (host, _) = listener.accept().unwrap();
        (host, guest)
    }

    /// 本机上一对连好的 `Link`：(主机这头, 加入的一方那头)。
    fn links() -> (Link<ToGuest, ToHost>, Link<ToHost, ToGuest>) {
        let (host, guest) = connected();
        (Link::new(host).unwrap(), Link::new(guest).unwrap())
    }

    /// 等下一条消息，最多 2 秒。`None` 是连接断了。
    fn next<Out, In>(link: &Link<Out, In>) -> Option<Received<In>> {
        match link.recv_timeout(Duration::from_secs(2)) {
            Ok(received) => Some(received),
            Err(RecvTimeoutError::Disconnected) => None,
            Err(RecvTimeoutError::Timeout) => panic!("nothing arrived in 2 s"),
        }
    }

    /// 收到了几条消息（不等）；连接还在。
    fn waiting<Out, In>(link: &Link<Out, In>) -> usize {
        let mut count = 0;
        assert!(link.drain(|_| count += 1), "the link is closed");
        count
    }

    fn state() -> PlayerState {
        PlayerState {
            feet: Vec3::new(1.0, 70.0, 2.0),
            yaw: 0.5,
            pitch: 0.0,
            walked: 3.0,
            held: Held::Sword(None),
            alive: true,
            vulnerable: true,
            on_ground: true,
            health: 20,
        }
    }

    #[test]
    fn messages_go_both_ways_in_order() {
        let (host, guest) = connected();
        let guest_addr = guest.local_addr().unwrap();
        let host: Link<ToGuest, ToHost> = Link::new(host).unwrap();
        let guest: Link<ToHost, ToGuest> = Link::new(guest).unwrap();
        assert_eq!(host.peer(), guest_addr);

        guest.send(ToHost::Hello { version: 1 });
        guest.send(ToHost::State(state()));
        let first = next(&host).unwrap();
        let second = next(&host).unwrap();
        assert_eq!(first.msg, ToHost::Hello { version: 1 });
        assert_eq!(second.msg, ToHost::State(state()));
        assert!(first.at <= second.at);

        host.send(ToGuest::Welcome {
            id: 1,
            map: "arena".into(),
            revision: 1,
            earlier: 0,
        });
        assert_eq!(
            next(&guest).unwrap().msg,
            ToGuest::Welcome {
                id: 1,
                map: "arena".into(),
                revision: 1,
                earlier: 0
            }
        );
    }

    #[test]
    fn closing_one_end_disconnects_the_other() {
        let (host, guest) = links();
        drop(guest);
        assert!(next(&host).is_none());
    }

    #[test]
    fn a_silent_peer_is_disconnected() {
        let (host, _guest_never_writes) = connected();
        let start = Instant::now();
        let host: Link<ToGuest, ToHost> =
            Link::with_timing(host, Duration::from_millis(50), Duration::from_millis(300)).unwrap();
        assert!(next(&host).is_none());
        let waited = start.elapsed();
        assert!(
            waited >= Duration::from_millis(250) && waited < Duration::from_secs(2),
            "disconnected after {waited:?}"
        );
    }

    #[test]
    fn keepalives_keep_an_idle_link_open() {
        let (host, guest) = connected();
        let keepalive = Duration::from_millis(50);
        let silence = Duration::from_millis(300);
        let host: Link<ToGuest, ToHost> = Link::with_timing(host, keepalive, silence).unwrap();
        let guest: Link<ToHost, ToGuest> = Link::with_timing(guest, keepalive, silence).unwrap();

        // 什么都不发，等的时间是"沉默上限"的 3 倍多：只有报平安的空消息在来回。
        thread::sleep(Duration::from_secs(1));
        assert_eq!(waiting(&host), 0);
        assert_eq!(waiting(&guest), 0);

        guest.send(ToHost::Hello { version: 1 });
        assert_eq!(next(&host).unwrap().msg, ToHost::Hello { version: 1 });
    }

    #[test]
    fn a_message_sent_just_before_drop_still_arrives() {
        let (host, guest) = links();
        host.send(ToGuest::Refused(Refusal::Full));
        drop(host);
        assert_eq!(next(&guest).unwrap().msg, ToGuest::Refused(Refusal::Full));
        assert!(next(&guest).is_none());
    }

    #[test]
    fn garbage_from_the_peer_disconnects_without_a_panic() {
        let (host, mut guest) = connected();
        let host: Link<ToGuest, ToHost> = Link::new(host).unwrap();
        guest.write_all(&[3, 0, 0, 0, 0xff, 0xff, 0xff]).unwrap();
        assert!(next(&host).is_none());
    }
}
