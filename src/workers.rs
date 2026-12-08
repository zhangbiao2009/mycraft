//! 后台的工作线程：把慢的活（生成区块、建网格）从主线程上挪走（spec §6「区块加载」）。
//!
//! 主线程把活放进一个任务队列，几个工作线程从队列里取活来做，做完把结果放进结果队列；
//! 主线程每帧不等待地看一眼（`try_recv`），有就拿走。干什么活由创建时给的 `work` 决定，
//! 这个模块不知道区块是什么，只管线程和队列。
//!
//! **任务队列的接收端为什么要包成 `Arc<Mutex<Receiver>>`**：标准库的 `mpsc` 是"多个发送端、
//! 一个接收端"，`Receiver` 不能复制，也不能被几个线程同时用。几个线程要从同一个队列里取活，
//! 就把它放进 `Mutex`（同一时刻只有一个线程在取），再用 `Arc` 让每个线程都拿着它。
//! 结果队列正好反过来：每个线程一个 `Sender` 的克隆，主线程拿唯一的 `Receiver`，用不着锁。
//!
//! **取活和干活要分开**：取活是 `let job = queue.lock().expect(…).recv();` 单独一句，
//! 锁（`MutexGuard`）在这一句结束时就放开了，然后才干活。如果写成
//! `while let Ok(job) = queue.lock().unwrap().recv() { … }`，`while let` 里的临时值要活到循环体结束，
//! 锁就一直拿着：别的线程连下一个活都取不到，几个线程只能轮流干活，和只有一个线程一样。
//!
//! **怎么结束**：`Workers` 被 drop 时先 drop 任务队列的发送端。队列里剩下的活做完以后，
//! 线程的 `recv` 返回错误，退出循环。然后逐个 `join`，等线程真正结束：程序退出时没有线程还在半路上。
//!
//! **工作线程 panic 了怎么办**：一个线程 panic 了，别的线程照样干活，主线程却永远等不到那个结果，
//! 那个区块就一直缺着，还很难查。所以每个线程一开始放一个"守卫"：线程因为 panic 退出时，
//! 守卫的 `Drop` 把 `crashed` 设成 true；主线程下一次 `try_recv` 看到它就跟着 panic。
//! 效果和 bug 出在主线程上一样：终端（stderr）里有原来那条 panic 信息，游戏停下来。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

/// 最多几个工作线程。区块的活不多（在途的请求有上限），再多线程也闲着。
pub const MAX_WORKERS: usize = 4;

/// 有 `available` 个 CPU 核时开几个工作线程：留一个给主线程，最少 1 个，最多 `MAX_WORKERS` 个。
pub fn worker_count(available: usize) -> usize {
    available.saturating_sub(1).clamp(1, MAX_WORKERS)
}

/// 一组工作线程，从同一个任务队列里取 `J`，做完送回 `R`（见模块文档）。
pub struct Workers<J, R> {
    /// 任务队列的发送端。只有 drop 时才拿走（`take`），平时一定有。
    jobs: Option<Sender<J>>,
    /// 结果队列的接收端。
    results: Receiver<R>,
    threads: Vec<JoinHandle<()>>,
    /// 有工作线程 panic 过就是 true。
    crashed: Arc<AtomicBool>,
}

impl<J: Send + 'static, R: Send + 'static> Workers<J, R> {
    /// 开 `count` 个线程（名字 `chunk-worker-0` …，看门狗日志、调试器里看得到），每个都用 `work` 处理任务。
    pub fn new(count: usize, work: impl Fn(J) -> R + Send + Sync + 'static) -> Workers<J, R> {
        let (jobs, queue) = mpsc::channel::<J>();
        let queue = Arc::new(Mutex::new(queue));
        let (done, results) = mpsc::channel::<R>();
        // 所有线程共用同一个 `work`：放进 `Arc`，不用复制闭包
        let work = Arc::new(work);
        let crashed = Arc::new(AtomicBool::new(false));
        let threads = (0..count)
            .map(|i| {
                let queue = Arc::clone(&queue);
                let done = done.clone();
                let work = Arc::clone(&work);
                let guard = CrashGuard(Arc::clone(&crashed));
                thread::Builder::new()
                    .name(format!("chunk-worker-{i}"))
                    .spawn(move || {
                        let _guard = guard;
                        loop {
                            // 单独一句：锁在这一句结束时就放开，别的线程马上可以取下一个活（见模块文档）
                            let job = queue
                                .lock()
                                .expect("the chunk job queue lock is never poisoned")
                                .recv();
                            // 发送端没了（`Workers` 被 drop 了）：退出
                            let Ok(job) = job else { break };
                            // 主线程那头没人收了：也退出
                            if done.send(work(job)).is_err() {
                                break;
                            }
                        }
                    })
                    .expect("failed to start a chunk worker thread")
            })
            .collect();
        Workers {
            jobs: Some(jobs),
            results,
            threads,
            crashed,
        }
    }

    /// 有几个工作线程。
    pub fn count(&self) -> usize {
        self.threads.len()
    }

    /// 放进任务队列，马上返回。
    pub fn send(&self, job: J) {
        let jobs = self
            .jobs
            .as_ref()
            .expect("the job queue is closed only on drop");
        // 只有线程都退出了，队列的接收端才会没有
        jobs.send(job).expect("chunk worker threads have stopped");
    }

    /// 拿一个做完的结果，没有就返回 `None`，不等待。有工作线程 panic 过就跟着 panic。
    pub fn try_recv(&self) -> Option<R> {
        // 只是一个标志，不靠它传别的数据，`Relaxed` 就够了
        assert!(
            !self.crashed.load(Ordering::Relaxed),
            "a chunk worker thread panicked (see its panic message above)"
        );
        self.results.try_recv().ok()
    }
}

impl<J, R> Drop for Workers<J, R> {
    fn drop(&mut self) {
        // 先关掉任务队列：线程把剩下的活做完，`recv` 就返回错误，退出循环
        drop(self.jobs.take());
        for thread in self.threads.drain(..) {
            // `join` 出错说明这个线程 panic 过。这时可能正因为那个 panic 在退出，不再 panic 一次
            let _ = thread.join();
        }
    }
}

/// 放在每个工作线程开头的守卫：线程因为 panic 退出时，`Drop` 里把标志设成 true。
struct CrashGuard(Arc<AtomicBool>);

impl Drop for CrashGuard {
    fn drop(&mut self) {
        if thread::panicking() {
            self.0.store(true, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Condvar;
    use std::time::{Duration, Instant};

    const WAIT: Duration = Duration::from_secs(5);

    /// 最多等 5 秒拿一个结果。
    fn recv_within<J: Send + 'static, R: Send + 'static>(workers: &Workers<J, R>) -> Option<R> {
        let deadline = Instant::now() + WAIT;
        while Instant::now() < deadline {
            if let Some(result) = workers.try_recv() {
                return Some(result);
            }
            thread::sleep(Duration::from_millis(1));
        }
        None
    }

    #[test]
    fn worker_count_leaves_a_core_for_the_main_thread_and_stops_at_4() {
        assert_eq!([1, 2, 3, 5, 48].map(worker_count), [1, 1, 2, 4, 4]);
    }

    #[test]
    fn every_job_comes_back_exactly_once() {
        let workers = Workers::new(3, |x: u32| x * 2);
        assert_eq!(workers.count(), 3);
        for x in 0..100 {
            workers.send(x);
        }
        let mut results: Vec<u32> = (0..100)
            .map(|_| recv_within(&workers).expect("a result within 5 s"))
            .collect();
        results.sort();
        assert_eq!(results, (0..100).map(|x| x * 2).collect::<Vec<_>>());
        assert!(workers.try_recv().is_none());
    }

    /// 每个任务先报到，再等另一个任务也报到（最多 5 秒）。两个线程真的同时在干活，两个任务都等得到；
    /// 如果拿着锁干活，第二个任务要等第一个做完才能开始，第一个就等不到。
    #[test]
    fn workers_run_jobs_at_the_same_time() {
        let started = Arc::new((Mutex::new(0), Condvar::new()));
        let shared = Arc::clone(&started);
        let workers = Workers::new(2, move |_: ()| {
            let (count, wake) = &*shared;
            let mut count = count.lock().unwrap();
            *count += 1;
            wake.notify_all();
            // 锁守卫要绑定到变量上（`_` 会马上 drop，编译器拒绝）；它活到这个活结束
            let (_count, waited) = wake
                .wait_timeout_while(count, WAIT, |count| *count < 2)
                .unwrap();
            !waited.timed_out()
        });
        workers.send(());
        workers.send(());
        assert_eq!(
            [recv_within(&workers), recv_within(&workers)],
            [Some(true), Some(true)]
        );
    }

    #[test]
    fn dropping_the_workers_ends_their_threads() {
        let alive = Arc::new(());
        let held = Arc::clone(&alive);
        let workers = Workers::new(3, move |x: u32| {
            let _keep = &held;
            x
        });
        workers.send(1);
        assert_eq!(recv_within(&workers), Some(1));
        // 在另一个线程上 drop：线程要是停不下来（`join` 一直等），这里最多等 5 秒就判失败，不会卡住
        let (dropped, done) = mpsc::channel();
        thread::spawn(move || {
            drop(workers);
            dropped.send(()).unwrap();
        });
        assert!(
            done.recv_timeout(WAIT).is_ok(),
            "the worker threads did not end within 5 s of the drop"
        );
        // 线程都结束了，`work` 闭包（连同它拿着的 `held`）也就释放了
        assert_eq!(Arc::strong_count(&alive), 1);
    }

    #[test]
    #[should_panic(expected = "worker thread panicked")]
    fn a_panicking_worker_is_reported_on_the_main_thread() {
        let workers = Workers::new(2, |x: u32| {
            assert_ne!(x, 7, "job 7 is broken");
            x
        });
        workers.send(7);
        // 里面一直调用 `try_recv`，它发现线程 panic 过就跟着 panic；5 秒都没 panic，测试失败
        recv_within(&workers);
    }
}
