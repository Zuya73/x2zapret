//! A fixed group of scoped workers, each with a disjoint slice. The coordinator
//! waits for every worker between fill, transformation and verification. No
//! worker depends on a barrier that could be left waiting after an error.
use super::{
    CHUNK, Checked,
    patterns::{Fault, Pattern, Test},
};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};

pub(super) trait Control: Sync {
    fn active(&self) -> Checked<bool>;
    fn headroom(&self) -> Checked<()>;
    fn phase(&self, pass: usize, name: &'static str);
    fn mismatch(&self, fault: Fault, test: Test, number: usize) -> Checked<()>;
}

#[derive(Default, Debug)]
pub(super) struct Progress {
    pub passes: usize,
    pub words: u64,
}

#[derive(Clone, Copy)]
enum Stage {
    Fill,
    Transform,
    Verify,
}
#[derive(Clone, Copy)]
struct Task {
    test: Test,
    number: usize,
    stage: Stage,
}

struct Worker {
    commands: SyncSender<Task>,
    results: Receiver<Checked<usize>>,
}

fn process(
    task: Task,
    shard: &mut [u64],
    start: usize,
    ctrl: &impl Control,
    stop: &AtomicBool,
    last: &mut Instant,
) -> Checked<usize> {
    let mut words = 0;
    for (n, block) in shard.as_chunks_mut::<CHUNK>().0.iter_mut().enumerate() {
        if stop.load(Ordering::Acquire) || !ctrl.active()? {
            break;
        }
        if last.elapsed() >= Duration::from_millis(150) {
            ctrl.headroom()?;
            *last = Instant::now();
        }
        let base = start + n * CHUNK;
        match task.stage {
            Stage::Fill => task.test.fill(block, base),
            Stage::Transform => task.test.transform(block, base),
            Stage::Verify => task.test.verify(block, base, |fault| {
                ctrl.mismatch(fault, task.test, task.number)
            })?,
        }
        words += CHUNK;
    }
    Ok(words)
}

fn dispatch(task: Task, pool: &[Worker]) -> Checked<usize> {
    let error = "Рабочий поток RAM остановился.";
    for worker in pool {
        worker.commands.send(task).map_err(|_| error)?;
    }
    let mut words = 0;
    for worker in pool {
        words += worker.results.recv().map_err(|_| error)??;
    }
    Ok(words)
}

fn sequence(
    suite: &[Pattern],
    cycles: usize,
    pool: &[Worker],
    len: usize,
    ctrl: &impl Control,
) -> Checked<Progress> {
    let mut progress = Progress::default();
    while (cycles == 0 || progress.passes / suite.len() < cycles) && ctrl.active()? {
        let n = progress.passes % suite.len();
        let test = Test {
            pattern: suite[n],
            cycle: progress.passes / suite.len(),
        };
        ctrl.phase(progress.passes + 1, test.pattern.name());
        let task = |stage| Task {
            test,
            number: n + 1,
            stage,
        };
        if dispatch(task(Stage::Fill), pool)? != len {
            break;
        }
        if test.pattern.modifies() && dispatch(task(Stage::Transform), pool)? != len {
            break;
        }
        if test.pattern.hold() {
            let since = Instant::now();
            while since.elapsed() < Duration::from_secs(2) {
                if !ctrl.active()? {
                    return Ok(progress);
                }
                ctrl.headroom()?;
                thread::sleep(Duration::from_millis(20));
            }
        }
        let verified = dispatch(task(Stage::Verify), pool)?;
        progress.words += verified as u64;
        if verified != len {
            break;
        }
        progress.passes += 1;
    }
    Ok(progress)
}

pub(super) fn exercise(
    data: &mut [u64],
    suite: &[Pattern],
    cycles: usize,
    count: usize,
    ctrl: &impl Control,
) -> Checked<Progress> {
    let len = data.len();
    let blocks = len / CHUNK;
    if suite.is_empty() || count == 0 || count > blocks || count > 8 || !len.is_multiple_of(CHUNK) {
        return Err("Не удалось разделить буфер RAM на блоки.".into());
    }
    let stop = AtomicBool::new(false);
    thread::scope(|scope| {
        let mut handles = Vec::with_capacity(count);
        let mut pool = Vec::with_capacity(count);
        let mut rest = data;
        let mut start = 0;
        for id in 0..count {
            let size = (blocks / count + usize::from(id < blocks % count)) * CHUNK;
            let (shard, tail) = rest.split_at_mut(size);
            rest = tail;
            let (commands, rx) = mpsc::sync_channel(1);
            let (tx, results) = mpsc::sync_channel(1);
            let stop = &stop;
            let handle = thread::Builder::new()
                .name(format!("x2-ram-{id}"))
                .spawn_scoped(scope, move || {
                    let mut last = Instant::now();
                    while let Ok(task) = rx.recv() {
                        let result = process(task, shard, start, ctrl, stop, &mut last);
                        if result.is_err() {
                            stop.store(true, Ordering::Release);
                        }
                        if tx.send(result).is_err() {
                            break;
                        }
                    }
                })
                .map_err(|_| "Не удалось запустить рабочий поток RAM.")?;
            handles.push(handle);
            pool.push(Worker { commands, results });
            start += size;
        }
        let result = sequence(suite, cycles, &pool, len, ctrl);
        stop.store(true, Ordering::Release);
        drop(pool);
        let mut failed = false;
        for handle in handles {
            failed |= handle.join().is_err();
        }
        if failed {
            return Err("Ошибка рабочего потока RAM.".into());
        }
        result
    })
}
