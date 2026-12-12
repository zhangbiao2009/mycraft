//! 存档（M12b）：每张地图一个存档，记着玩的时候改了哪些方块。
//!
//! ## 存什么
//!
//! 地图本身永远不变（它写在代码里，见 maps/）。玩的时候挖了哪格、放了什么（包括联机时别人改的），
//! 就是世界的改动清单（`World::edits`，和联机时发给后加入的人的是同一份）。存档只存这份清单：
//!
//! ```text
//!  saves/arena.save = postcard 编码的 { 格式版本 1, 地图 id "arena", 地图 revision 1, 改动清单 }
//! ```
//!
//! 人在哪、血量、怪物都不存：每次都从出生点开始，怪物重新出。所以"恢复地图"很简单：
//! 不读存档（`--new`），地图就是原来的样子。
//!
//! ## 文件
//!
//! | 文件 | 什么时候有 |
//! |---|---|
//! | `<id>.save` | 存档 |
//! | `<id>.save.tmp` | 正在写（写完改名成 `.save`） |
//! | `<id>.old` | `--new` 以前的存档；或者地图改了样子（`revision` 不一样）时的旧存档。只留最近一份 |
//! | `<id>.bad` | 读不出来的存档（坏了、格式版本不对、不是这张地图的），留着看 |
//!
//! ## 先写 `.tmp` 再改名
//!
//! 直接写 `.save` 的话，写到一半断电、程序被杀掉，文件就只有半截，旧的存档也没了。
//! 先写到 `.tmp`、写完让系统真的写到盘上（`sync_all`），再改名成 `.save`：
//! 改名是一下子完成的（同一个文件夹里改名，要么还是旧的，要么已经是新的），
//! 所以任何时候 `.save` 都是一份完整的存档。上次留下的半截 `.tmp` 下次写的时候直接盖掉。
//!
//! ## 自动存档（`Autosave`）
//!
//! ```text
//!  每一帧 tick ──→ 到 30 秒了吗？──否──→ 什么也不做
//!                      │是
//!                      ↓
//!     有新的改动（World::edit_count 变了），上一次也写完了？──否──→ 等下一个 30 秒
//!                      │是
//!                      ↓
//!     主线程：把改动清单编码成字节（很快）──→ 后台线程 "save writer"：写 .tmp、改名（要等磁盘）
//! ```
//!
//! 编码在主线程上做：要读世界，世界只在主线程上。写文件要等磁盘（几毫秒到几百毫秒），
//! 放在主线程上画面会卡一下，所以交给一个后台线程，主线程不等它，下一帧看它写完没有。
//! 关窗口时在主线程上再存一次：先等正在写的写完（不然两个人同时写一个 `.tmp`），存完再退出。
//!
//! ## 读不出来也能玩
//!
//! 存档有问题时不让游戏打不开：日志写一条警告，把它改名留着（`.bad` 或 `.old`），地图从头开始。

use std::fs;
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::maps::Map;
use crate::world::{BlockChange, World};

/// 存档的格式版本：文件里的东西变了就加 1，旧的读不出来就当坏了。
pub const FORMAT: u32 = 1;

/// 存档文件里的东西（postcard 编码，见 net/protocol.rs 的模块注释）。
#[derive(Serialize, Deserialize)]
struct SaveFile {
    format: u32,
    /// 地图的 `id`：拷错了文件（别的地图的存档）认得出来。
    map: String,
    /// 地图的 `revision`：地图改了样子，旧的改动放上去会对不上。
    revision: u32,
    edits: Vec<BlockChange>,
}

/// 存档放在哪个文件夹里。
#[derive(Clone, Debug)]
pub struct Saves {
    dir: PathBuf,
}

/// 存档为什么不能用。
enum Problem {
    /// 读不出来：坏了、格式版本不对、不是这张地图的。
    Bad(String),
    /// 是这张地图以前的样子（`revision` 不一样）。
    Old(u32),
}

impl Saves {
    pub fn new(dir: PathBuf) -> Saves {
        Saves { dir }
    }

    /// 启动时的当前文件夹下的 `saves/`（和 `mycraft.log` 在一起）。
    pub fn here() -> Saves {
        Saves::new(PathBuf::from("saves"))
    }

    /// `<文件夹>/<id>.<ending>`。
    fn file(&self, id: &str, ending: &str) -> PathBuf {
        self.dir.join(format!("{id}.{ending}"))
    }

    /// 这张地图有存档（M12c 的菜单上写 `saved`）。
    pub fn exists(&self, id: &str) -> bool {
        self.file(id, "save").is_file()
    }

    /// 开始时读 `map` 的存档，交出改动清单。没有存档、存档不能用时是空的（地图从头开始），
    /// 不能用的存档改名留着（见模块注释）。
    pub fn load(&self, map: &Map) -> Vec<BlockChange> {
        let path = self.file(map.id, "save");
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == ErrorKind::NotFound => return Vec::new(),
            Err(err) => return self.set_aside(map, &path, Problem::Bad(err.to_string())),
        };
        match check(&bytes, map) {
            Ok(edits) => {
                log::info!(
                    "Loaded {} block changes from {}",
                    edits.len(),
                    path.display()
                );
                edits
            }
            Err(problem) => self.set_aside(map, &path, problem),
        }
    }

    /// 不能用的存档改名留着，写一条警告。交出空的改动清单：地图从头开始。
    fn set_aside(&self, map: &Map, path: &Path, problem: Problem) -> Vec<BlockChange> {
        let (ending, why) = match problem {
            Problem::Bad(why) => ("bad", format!("it can't be read: {why}")),
            Problem::Old(revision) => (
                "old",
                format!(
                    "it is for revision {revision} of the map, which is now at {}",
                    map.revision
                ),
            ),
        };
        let kept = self.file(map.id, ending);
        log::warn!(
            "The save {} is not used ({why}); it is kept as {} and {} starts fresh",
            path.display(),
            kept.display(),
            map.name
        );
        rename(path, &kept);
        Vec::new()
    }

    /// `--new`：有存档就改名成 `.old`（换掉以前的 `.old`），这张地图从头开始。
    pub fn start_over(&self, id: &str) {
        let path = self.file(id, "save");
        if path.is_file() {
            let old = self.file(id, "old");
            log::info!(
                "Started {id} over; the old save is kept as {}",
                old.display()
            );
            rename(&path, &old);
        }
    }

    /// 把 `map` 的改动清单编码成存档文件的内容（在主线程上做，很快）。
    pub fn encode(map: &Map, edits: Vec<BlockChange>) -> Vec<u8> {
        postcard::to_stdvec(&SaveFile {
            format: FORMAT,
            map: map.id.to_string(),
            revision: map.revision,
            edits,
        })
        .expect("a save always encodes")
    }

    /// 写存档：先写 `<id>.save.tmp`，写到盘上，再改名成 `<id>.save`（见模块注释）。
    /// 会等磁盘，所以玩的时候在后台线程上调用（见 `Autosave`）。
    pub fn write(&self, id: &str, bytes: &[u8]) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let tmp = self.file(id, "save.tmp");
        let mut file = fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, self.file(id, "save"))
    }
}

/// 多久存一次（有新的改动时）。
pub const AUTOSAVE_EVERY: Duration = Duration::from_secs(30);

/// 玩的时候自动存档（见模块注释"自动存档"）。一个人玩和主机有，加入的人没有。
pub struct Autosave {
    saves: Saves,
    /// 哪张地图的存档（存档文件名用它的 `id`，存档里还写着它的 `revision`）。
    map: Arc<Map>,
    /// 已经写进存档的时候，世界一共记过几次改动（`World::edit_count`）。
    saved: u64,
    /// 下一次看要不要存的时刻。
    due: Instant,
    /// 后台正在写的那一次。
    writing: Option<Writing>,
}

/// 后台正在写的一次存档。
struct Writing {
    handle: JoinHandle<io::Result<()>>,
    /// 编码的时候世界一共记过几次改动：写成功了，`saved` 就是它。
    count: u64,
    /// 存了几格（只是写日志用）。
    edits: usize,
}

impl Autosave {
    /// 世界里已经有的改动（刚从存档读进来的）算存过了；`now` 以后 30 秒第一次看。
    pub fn new(saves: Saves, map: Arc<Map>, world: &World, now: Instant) -> Autosave {
        Autosave {
            saves,
            map,
            saved: world.edit_count(),
            due: now + AUTOSAVE_EVERY,
            writing: None,
        }
    }

    /// 每一帧调一次（不等磁盘）：后台写完了就收下结果；到 30 秒了、有新的改动、
    /// 上一次也写完了，就编码，交给一个新的后台线程去写。
    pub fn tick(&mut self, world: &World, now: Instant) {
        self.collect(false);
        if now < self.due {
            return;
        }
        self.due = now + AUTOSAVE_EVERY;
        if world.edit_count() == self.saved || self.writing.is_some() {
            return;
        }
        let (bytes, edits) = encode(&self.map, world);
        let (saves, id) = (self.saves.clone(), self.map.id);
        let spawned = thread::Builder::new()
            .name("save writer".into())
            .spawn(move || saves.write(id, &bytes));
        match spawned {
            Ok(handle) => {
                self.writing = Some(Writing {
                    handle,
                    count: world.edit_count(),
                    edits,
                })
            }
            Err(err) => log::warn!("Could not start writing the save: {err}"),
        }
    }

    /// 关窗口时（在主线程上）：等正在写的写完，有还没存的改动就再存一次，存完才返回。
    pub fn close(&mut self, world: &World) {
        self.collect(true);
        if world.edit_count() == self.saved {
            return;
        }
        let (bytes, edits) = encode(&self.map, world);
        let result = self.saves.write(self.map.id, &bytes);
        self.finished(result, world.edit_count(), edits);
    }

    /// 收下后台写的结果：`block` 时等它写完，不然只在它已经写完时收。
    fn collect(&mut self, block: bool) {
        let Some(writing) = self.writing.take() else {
            return;
        };
        if !block && !writing.handle.is_finished() {
            self.writing = Some(writing);
            return;
        }
        let Writing {
            handle,
            count,
            edits,
        } = writing;
        let result = handle
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("the save writer panicked")));
        self.finished(result, count, edits);
    }

    /// 写完了一次：成功就记下存到了哪儿，失败写一条警告（下一个 30 秒再试）。
    fn finished(&mut self, result: io::Result<()>, count: u64, edits: usize) {
        let path = self.saves.file(self.map.id, "save");
        match result {
            Ok(()) => {
                self.saved = count;
                log::info!("Saved {edits} block changes to {}", path.display());
            }
            Err(err) => log::warn!(
                "Could not save {}: {err}; trying again in {} s",
                path.display(),
                AUTOSAVE_EVERY.as_secs()
            ),
        }
    }
}

/// 把世界的改动清单编码成存档（主线程上）：交出字节和一共几格。
fn encode(map: &Map, world: &World) -> (Vec<u8>, usize) {
    let edits: Vec<BlockChange> = world.edits().collect();
    let count = edits.len();
    (Saves::encode(map, edits), count)
}

/// 开始时打开的存档：存档在哪（以后往那儿存），和从里面读出来、要放进世界的改动。
pub type Opened = (Saves, Vec<BlockChange>);

/// 一个人玩、当主机开始时：当前文件夹下 `saves/` 里 `map` 的存档，和要放进世界的改动。
/// `fresh`（`--new`）时不读：原来的存档改名成 `.old`，地图从头开始。
pub fn open(map: &Map, fresh: bool) -> Opened {
    let saves = Saves::here();
    let saved = if fresh {
        saves.start_over(map.id);
        Vec::new()
    } else {
        saves.load(map)
    };
    (saves, saved)
}

/// 存档能不能用在 `map` 上：能用就交出改动清单。
fn check(bytes: &[u8], map: &Map) -> Result<Vec<BlockChange>, Problem> {
    let file: SaveFile =
        postcard::from_bytes(bytes).map_err(|err| Problem::Bad(format!("not a save ({err})")))?;
    if file.format != FORMAT {
        return Err(Problem::Bad(format!(
            "format {} instead of {FORMAT}",
            file.format
        )));
    }
    if file.map != map.id {
        return Err(Problem::Bad(format!(
            "it belongs to the map {:?}",
            file.map
        )));
    }
    if file.revision != map.revision {
        return Err(Problem::Old(file.revision));
    }
    Ok(file.edits)
}

/// 改名（换掉已经有的 `to`）。改不了只写一条警告：存档改不了名也不该让游戏打不开。
fn rename(from: &Path, to: &Path) {
    if let Err(err) = fs::rename(from, to) {
        log::warn!(
            "Could not rename {} to {}: {err}",
            from.display(),
            to.display()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::maps::Builder;
    use crate::world::Terrain;
    use crate::world::World;
    use crate::world::block::Block;
    use glam::{IVec2, IVec3};
    use std::time::{Duration, Instant};

    /// 每个测试自己的空文件夹（测试一结束就删掉）；存档在它下面的 `saves/` 里。
    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Dir {
            let path =
                std::env::temp_dir().join(format!("mycraft-save-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Dir(path)
        }

        fn saves(&self) -> Saves {
            Saves::new(self.0.join("saves"))
        }

        fn file(&self, name: &str) -> PathBuf {
            self.0.join("saves").join(name)
        }

        fn put(&self, name: &str, bytes: &[u8]) {
            fs::create_dir_all(self.0.join("saves")).unwrap();
            fs::write(self.file(name), bytes).unwrap();
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// 一张测试用的平地地图，`revision` 是 2。
    fn map(id: &'static str) -> Map {
        let mut map =
            crate::maps::test_map(Builder::new(1, Terrain::Flat { height: 60 }), IVec2::ZERO);
        map.id = id;
        map.revision = 2;
        map
    }

    fn dig(x: i32) -> BlockChange {
        BlockChange {
            pos: IVec3::new(x, 60, 0),
            block: Block::Air,
        }
    }

    fn place(x: i32) -> BlockChange {
        BlockChange {
            pos: IVec3::new(x, 61, 0),
            block: Block::Planks,
        }
    }

    /// 直接写一个存档文件的内容（测试里造各种不对的存档）。
    fn raw(format: u32, map: &str, revision: u32, edits: Vec<BlockChange>) -> Vec<u8> {
        postcard::to_stdvec(&SaveFile {
            format,
            map: map.to_string(),
            revision,
            edits,
        })
        .unwrap()
    }

    #[test]
    fn a_save_round_trips() {
        let dir = Dir::new("round-trip");
        let map = map("test");
        let saves = dir.saves();
        saves
            .write("test", &Saves::encode(&map, vec![dig(1), place(2)]))
            .unwrap();
        assert_eq!(saves.load(&map), [dig(1), place(2)]);
        assert!(dir.file("test.save").is_file());
    }

    /// 存档的格式钉在这里：一份有三格改动的存档（挖掉、放木板、放硬石：方块的编号头、中、尾都在），
    /// 字节和存着的一样。格式变了（加字段、调顺序、`Block` 改了编号），旧存档就读不对，
    /// 可编了再读回来照样一样，上面那个测试看不出来。
    #[test]
    fn a_save_keeps_its_bytes() {
        let hardstone = BlockChange {
            pos: IVec3::new(3, 62, 0),
            block: Block::Hardstone,
        };
        let bytes = Saves::encode(&map("arena"), vec![dig(1), place(2), hardstone]);
        let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(
            hex, "01056172656e61020302780000047a0007067c0008",
            "存档的字节变了。是故意改的格式，就给 FORMAT 加 1、在它上面写一行为什么，再换上新的字节"
        );
    }

    #[test]
    fn no_save_is_a_fresh_start() {
        let dir = Dir::new("fresh");
        assert!(dir.saves().load(&map("test")).is_empty());
        assert!(!dir.0.join("saves").exists());
    }

    /// 坏了的存档：地图从头开始，文件改名成 `.bad` 留着（内容不动），`.save` 没了。
    #[test]
    fn a_corrupt_save_is_set_aside_as_bad() {
        let dir = Dir::new("corrupt");
        dir.put("test.save", &[1, 2, 3]);
        assert!(dir.saves().load(&map("test")).is_empty());
        assert_eq!(fs::read(dir.file("test.bad")).unwrap(), [1, 2, 3]);
        assert!(!dir.file("test.save").exists());
    }

    #[test]
    fn an_empty_file_is_bad() {
        let dir = Dir::new("empty");
        dir.put("test.save", &[]);
        assert!(dir.saves().load(&map("test")).is_empty());
        assert!(dir.file("test.bad").is_file());
    }

    #[test]
    fn a_newer_format_is_bad() {
        let dir = Dir::new("format");
        dir.put("test.save", &raw(FORMAT + 1, "test", 2, vec![dig(1)]));
        assert!(dir.saves().load(&map("test")).is_empty());
        assert!(dir.file("test.bad").is_file());
    }

    /// 别的地图的存档（比如拷错了文件）：不是这张地图的，也算坏了。
    #[test]
    fn another_maps_save_is_bad() {
        let dir = Dir::new("other-map");
        dir.put("test.save", &raw(FORMAT, "arena", 2, vec![dig(1)]));
        assert!(dir.saves().load(&map("test")).is_empty());
        assert!(dir.file("test.bad").is_file());
    }

    /// 地图的旧样子的存档：改名成 `.old`，地图从头开始。
    #[test]
    fn an_old_revision_is_set_aside_as_old() {
        let dir = Dir::new("old-revision");
        dir.put("test.save", &raw(FORMAT, "test", 1, vec![dig(1)]));
        assert!(dir.saves().load(&map("test")).is_empty());
        assert!(dir.file("test.old").is_file());
        assert!(!dir.file("test.save").exists());
    }

    /// `--new`：存档改名成 `.old`，换掉以前的 `.old`（只留最近一份）；没有存档时什么也不做。
    #[test]
    fn start_over_keeps_one_old_copy() {
        let dir = Dir::new("start-over");
        let saves = dir.saves();
        saves.start_over("test");
        assert!(!dir.0.join("saves").exists());
        dir.put("test.old", b"older");
        dir.put("test.save", b"newer");
        saves.start_over("test");
        assert_eq!(fs::read(dir.file("test.old")).unwrap(), b"newer");
        assert!(!dir.file("test.save").exists());
    }

    /// 上次写到一半（`.tmp` 还在）：这次照样写，写完不留 `.tmp`。
    #[test]
    fn a_stale_tmp_file_is_overwritten() {
        let dir = Dir::new("stale-tmp");
        let map = map("test");
        dir.put(
            "test.save.tmp",
            b"half a save from a crash, much longer than the new one",
        );
        dir.saves()
            .write("test", &Saves::encode(&map, vec![dig(3)]))
            .unwrap();
        assert_eq!(dir.saves().load(&map), [dig(3)]);
        assert!(!dir.file("test.save.tmp").exists());
    }

    #[test]
    fn the_saves_of_two_maps_are_separate() {
        let dir = Dir::new("two-maps");
        let (one, two) = (map("test"), map("other"));
        let saves = dir.saves();
        saves
            .write("test", &Saves::encode(&one, vec![dig(1)]))
            .unwrap();
        saves
            .write("other", &Saves::encode(&two, vec![place(2)]))
            .unwrap();
        assert_eq!(saves.load(&one), [dig(1)]);
        assert_eq!(saves.load(&two), [place(2)]);
    }

    // ---- 自动存档 ----

    /// 测试地图 "test" 的世界：平地，区块 -1..=1 加载了。
    fn test_world() -> World {
        World::generate(map("test").land, IVec2::ZERO, 1)
    }

    fn at(t0: Instant, seconds: u64) -> Instant {
        t0 + Duration::from_secs(seconds)
    }

    /// 没有新的改动就不写；改了以后等到 30 秒那一刻才写（在后台线程上）。
    #[test]
    fn autosave_waits_30_seconds_and_only_for_changes() {
        let dir = Dir::new("autosave-wait");
        let t0 = Instant::now();
        let quiet = test_world();
        let mut autosave = Autosave::new(dir.saves(), Arc::new(map("test")), &quiet, t0);
        autosave.tick(&quiet, at(t0, 31));
        autosave.collect(true);
        assert!(!dir.file("test.save").exists());

        let mut world = test_world();
        let mut autosave = Autosave::new(dir.saves(), Arc::new(map("test")), &world, t0);
        world.set_block(dig(0).pos, Block::Air).unwrap();
        autosave.tick(&world, at(t0, 29));
        autosave.collect(true);
        assert!(!dir.file("test.save").exists());
        autosave.tick(&world, at(t0, 30));
        autosave.collect(true);
        assert_eq!(dir.saves().load(&map("test")), [dig(0)]);
    }

    /// 刚从存档读进来的改动（`Autosave` 建好以前就在世界里）不用再存一遍。
    #[test]
    fn autosave_does_not_save_loaded_edits_again() {
        let dir = Dir::new("autosave-loaded");
        let t0 = Instant::now();
        let mut world = test_world();
        world.set_block(dig(0).pos, Block::Air).unwrap();
        let mut autosave = Autosave::new(dir.saves(), Arc::new(map("test")), &world, t0);
        autosave.tick(&world, at(t0, 31));
        autosave.collect(true);
        assert!(!dir.file("test.save").exists());
    }

    /// 上一次还没写完：这一次不再开一个写的线程，等下一个 30 秒。
    #[test]
    fn a_write_in_progress_waits_for_the_next_turn() {
        let dir = Dir::new("autosave-busy");
        let t0 = Instant::now();
        let mut world = test_world();
        let mut autosave = Autosave::new(dir.saves(), Arc::new(map("test")), &world, t0);
        let (release, wait) = std::sync::mpsc::channel::<()>();
        autosave.writing = Some(Writing {
            handle: std::thread::spawn(move || {
                let _ = wait.recv();
                Ok(())
            }),
            count: 0,
            edits: 0,
        });
        world.set_block(dig(0).pos, Block::Air).unwrap();
        autosave.tick(&world, at(t0, 30));
        assert!(!dir.file("test.save").exists());
        release.send(()).unwrap();
        autosave.collect(true);
        assert!(!dir.file("test.save").exists());
        autosave.tick(&world, at(t0, 60));
        autosave.collect(true);
        assert_eq!(dir.saves().load(&map("test")), [dig(0)]);
    }

    /// 写不了（文件夹建不起来）：警告，不算存过，下一个 30 秒再试。
    #[test]
    fn a_failed_write_is_retried_later() {
        let dir = Dir::new("autosave-fails");
        fs::write(dir.0.join("blocker"), b"a file where the folder should be").unwrap();
        let saves = Saves::new(dir.0.join("blocker").join("saves"));
        let t0 = Instant::now();
        let mut world = test_world();
        let mut autosave = Autosave::new(saves.clone(), Arc::new(map("test")), &world, t0);
        world.set_block(dig(0).pos, Block::Air).unwrap();
        autosave.tick(&world, at(t0, 30));
        autosave.collect(true);
        assert_eq!(autosave.saved, 0);
        fs::remove_file(dir.0.join("blocker")).unwrap();
        autosave.tick(&world, at(t0, 60));
        autosave.collect(true);
        assert_eq!(autosave.saved, 1);
        assert_eq!(saves.load(&map("test")), [dig(0)]);
    }

    /// 关窗口：等正在写的写完，再把最新的改动写进去（在这个线程上）。
    #[test]
    fn closing_waits_for_the_running_write_then_saves() {
        let dir = Dir::new("autosave-close");
        let t0 = Instant::now();
        let mut world = test_world();
        let mut autosave = Autosave::new(dir.saves(), Arc::new(map("test")), &world, t0);
        world.set_block(dig(0).pos, Block::Air).unwrap();
        autosave.tick(&world, at(t0, 30));
        world.set_block(dig(1).pos, Block::Air).unwrap();
        autosave.close(&world);
        assert!(autosave.writing.is_none());
        let mut saved = dir.saves().load(&map("test"));
        saved.sort_by_key(|change| change.pos.x);
        assert_eq!(saved, [dig(0), dig(1)]);
    }

    #[test]
    fn closing_with_nothing_new_writes_nothing() {
        let dir = Dir::new("autosave-close-quiet");
        let world = test_world();
        let mut autosave =
            Autosave::new(dir.saves(), Arc::new(map("test")), &world, Instant::now());
        autosave.close(&world);
        assert!(!dir.0.join("saves").exists());
    }

    #[test]
    fn exists_sees_only_this_maps_save() {
        let dir = Dir::new("exists");
        let saves = dir.saves();
        assert!(!saves.exists("test"));
        dir.put("test.old", b"old");
        dir.put("other.save", b"x");
        assert!(!saves.exists("test"));
        dir.put("test.save", b"x");
        assert!(saves.exists("test"));
    }
}
