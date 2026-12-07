//! 日志：同时写到终端和 `mycraft.log`。
//!
//! 为什么要写文件：游戏要是把整个桌面卡死，只能强制重启，终端连同里面的日志就都没了，
//! 事后查不出卡在哪。写进文件，重启后还能看。
//!
//! 为什么启动时保留上一份：卡死重启后，人往往会先把游戏再打开一次看看。要是新的一次
//! 直接覆盖 `mycraft.log`，卡死那次的记录就没了。所以启动时先把它改名成
//! `mycraft.prev.log`，只留最近两次，文件也不会越积越大。

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

/// 这一次运行的日志。
pub const LOG_FILE: &str = "mycraft.log";
/// 上一次运行的日志。
pub const PREVIOUS_LOG_FILE: &str = "mycraft.prev.log";

/// 在 `dir` 里新建一份空的日志文件；已经有一份的话，先改名成 `PREVIOUS_LOG_FILE`（覆盖更早的那份）。
pub fn open_log_file(dir: &Path) -> io::Result<File> {
    let log = dir.join(LOG_FILE);
    match fs::rename(&log, dir.join(PREVIOUS_LOG_FILE)) {
        // 第一次运行，还没有日志：没什么可保留的。
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        other => other?,
    }
    File::create(log)
}

/// 初始化日志：同时写到终端和当前目录下的 `LOG_FILE`。
///
/// 过滤规则：默认只显示本程序的 info 日志和其他 crate 的 warn 日志。
/// 想看 wgpu 的详细日志时，运行 `RUST_LOG=info cargo run`。
///
/// 返回日志文件的另一个句柄（打不开文件时返回 `None`），交给看门狗在结束进程前强制落盘。
pub fn init() -> Option<File> {
    let mut builder = env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("warn,mycraft=info"),
    );
    match open_log_file(Path::new(".")) {
        Ok(file) => {
            // 两个句柄指向同一个打开的文件：一个交给日志库写，一个留给看门狗调 sync_all。
            let for_watchdog = file.try_clone().ok();
            builder.target(env_logger::Target::Pipe(Box::new(Tee { file })));
            builder.init();
            for_watchdog
        }
        Err(err) => {
            builder.init();
            log::warn!("Could not open {LOG_FILE}: {err}; logging to the terminal only");
            None
        }
    }
}

/// 把写进来的内容同时写到终端（stderr）和文件，像水管上的 T 形接头一分为二。
///
/// env_logger 每条日志先在内存里拼好整行，再一次性交给这里写、然后 flush，
/// 所以每条日志都会马上进到文件里，不会停在缓冲区。
struct Tee {
    file: File,
}

impl Write for Tee {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        // 先写文件：文件是重启后唯一能留下来的记录；终端那边写不进去也不该耽误它。
        let to_file = self.file.write_all(buf);
        let to_terminal = io::stderr().write_all(buf);
        to_file.and(to_terminal).map(|()| buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        let to_file = self.file.flush();
        let to_terminal = io::stderr().flush();
        to_file.and(to_terminal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Write;
    use std::path::PathBuf;

    /// 每个测试用自己的临时目录，测完删掉。
    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mycraft-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn starting_a_new_log_keeps_the_previous_one() {
        let dir = temp_dir("log-rotation");
        fs::write(dir.join(LOG_FILE), "old run\n").unwrap();
        fs::write(dir.join(PREVIOUS_LOG_FILE), "older run\n").unwrap();
        let mut file = open_log_file(&dir).unwrap();
        file.write_all(b"new run\n").unwrap();
        assert_eq!(
            fs::read_to_string(dir.join(PREVIOUS_LOG_FILE)).unwrap(),
            "old run\n"
        );
        assert_eq!(fs::read_to_string(dir.join(LOG_FILE)).unwrap(), "new run\n");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_first_run_starts_an_empty_log() {
        let dir = temp_dir("log-first-run");
        open_log_file(&dir).unwrap();
        assert_eq!(fs::read_to_string(dir.join(LOG_FILE)).unwrap(), "");
        assert!(!dir.join(PREVIOUS_LOG_FILE).exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_missing_directory_is_an_error_not_a_panic() {
        let dir = std::env::temp_dir().join(format!("mycraft-no-such-dir-{}", std::process::id()));
        assert!(open_log_file(&dir).is_err());
    }
}
