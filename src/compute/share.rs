//! Sharing one calculation of many like parts between the processor and the graphics card.
//!
//! The processor's threads take one part after another from the front. Once a while of the
//! calculation is left at their pace, the card is opened, beside them, and takes parts from the
//! back, many at a time: few at first, then as many as its measured pace says it will do by the
//! time the processor has done the rest ([`next_chunk`]). It is let go when it adds little.
//!
//! When no part is left to take, the processor does again those the card still has, the card
//! those the processor is slow over, and the first to finish counts. So a card that turns out
//! slow, fails or hangs holds nothing up, nor does the processor hold up a much faster card: the
//! whole takes about as long as on the better of the two, or less.
//!
//! Which device a part ran on depends on their pace, so it must not matter for it: a part is its
//! number, with its own random numbers.

use std::collections::BTreeSet;
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::{Off, Status};

/// [`Work::worth`]: opening the card and compiling its programs takes up to a second.
pub const WORTH: Duration = Duration::from_millis(1500);
/// The processor's pace is judged after this part of [`Work::worth`].
const SETTLE: f64 = 0.15;
/// How often what is going on is looked at.
const TICK: Duration = Duration::from_millis(10);
/// The card must do at least this part of what the processor does.
const HELPS: f64 = 0.25;
/// At most so many times as many parts as the last time.
const GROWTH: f64 = 4.0;
/// How long a cancelled calculation waits for the card.
const GRACE: Duration = Duration::from_millis(300);
/// How long one that is over waits for the processor's threads. They end soon by themselves,
/// unless other calculations have all of the library's.
const THREADS_GRACE: Duration = Duration::from_secs(3);

/// How many parts the card may take at once.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    /// The first time.
    pub first: usize,
    /// Fewer are not worth it.
    pub least: usize,
    /// More would keep it from drawing the screen for too long.
    pub most: usize,
}

/// A calculation of [`Work::parts`] parts.
pub trait Work: Send + Sync + 'static {
    fn parts(&self) -> usize;

    /// Do `part` on the processor and keep its result. Soon after `stop` is raised it returns,
    /// `false` if there is no result.
    fn on_cpu(&self, part: usize, stop: &AtomicBool) -> bool;

    /// The parts the processor has done, with what is done of those under way, where that is
    /// known.
    fn cpu_done(&self) -> Option<f64> {
        None
    }

    /// The card is opened only where the processor alone would need this much longer.
    fn worth(&self) -> Duration {
        WORTH
    }

    /// Open the card (on the thread that then uses it) and use it through `take` until that
    /// returns `None`: `take` is told what became of the last parts and gives the next.
    fn on_gpu(&self, lane: &mut Lane<'_>);

    /// Called about a hundred times a second while the calculation runs.
    fn tick(&self, status: &Status) {
        let _ = status;
    }
}

/// What the card did last.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pace {
    pub parts: usize,
    pub took: Duration,
}

impl Pace {
    fn per_second(&self) -> f64 {
        self.parts as f64 / self.took.as_secs_f64().max(1.0e-6)
    }
}

/// How the parts go to the card, seen from its thread.
pub struct Lane<'a> {
    shared: &'a Shared,
    limits: Option<Limits>,
    /// The best pace so far.
    best: f64,
}

/// What [`next_chunk`] decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Next {
    Take(usize),
    /// Too few parts left.
    Done,
    Slower,
}

/// How many of the `left` parts the card takes, with the processor doing `cpu` parts a second.
fn next_chunk(left: usize, cpu: f64, limits: &Limits, last: Option<&Pace>, best: f64) -> Next {
    let take = |parts: f64| match parts as usize {
        n if n >= limits.least.max(1) => Next::Take(n),
        _ => Next::Done,
    };
    let Some(last) = last else {
        // Nothing is known of the card: not more than half.
        return take(limits.first.min(left.div_ceil(2)) as f64);
    };
    let room = limits.most as f64 / last.parts.max(1) as f64;
    let most = last.parts as f64 * room.min(GROWTH);
    let pace = last.per_second();
    // A card is faster the more it has at once, up to a point: only judged there, unless it could
    // not help even were it twice as fast with twice as many.
    let growing = room >= 2.0 && (best <= 0.0 || pace > 1.2 * best) && pace * room >= HELPS * cpu;
    if pace >= HELPS * cpu {
        // Both done at the same time, if they keep their pace.
        take((left as f64 * pace / (pace + cpu)).min(most))
    } else if growing {
        take((left as f64 / GROWTH).min(most))
    } else {
        Next::Slower
    }
}

struct State {
    /// Parts not given out: from `front` to `back`, and those the card gave back.
    front: usize,
    back: usize,
    returned: Vec<usize>,
    /// What the card has, and how many of it (from its start) the processor does again.
    gpu: Option<(Range<usize>, usize)>,
    /// What the processor has.
    cpu: BTreeSet<usize>,
    done: Vec<bool>,
    left: usize,
    by_cpu: usize,
    by_gpu: usize,
    lanes: usize,
    gpu_gone: bool,
    gpu_wanted: bool,
    status: Status,
    panicked: Option<String>,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    /// The calculation is to end: done, or cancelled.
    stop: AtomicBool,
    started: Instant,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn end(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.changed.notify_all();
    }

    fn mark(&self, state: &mut State, parts: Range<usize>, gpu: bool) {
        for part in parts {
            // Nobody waits for it any more.
            state.cpu.remove(&part);
            if !std::mem::replace(&mut state.done[part], true) {
                state.left -= 1;
                *(if gpu {
                    &mut state.by_gpu
                } else {
                    &mut state.by_cpu
                }) += 1;
            }
        }
        let all = state.by_cpu + state.by_gpu;
        state.status.share = state.by_gpu as f64 / all.max(1) as f64;
        if state.left == 0 {
            self.end();
        }
    }

    /// The next part for the processor, `None` when there is nothing it could still do.
    /// It counts as the processor's until it is [`Shared::mark`]ed or [`Shared::next_cpu`] fails.
    /// `yields`: this thread rests while the card computes, for its driver and the window.
    fn next_cpu(&self, yields: bool) -> Option<usize> {
        let mut state = self.lock();
        loop {
            if self.stopped() {
                return None;
            }
            if yields && state.gpu.is_some() {
                state = self
                    .changed
                    .wait_timeout(state, TICK)
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
                continue;
            }
            if state.front < state.back {
                state.front += 1;
                let part = state.front - 1;
                state.cpu.insert(part);
                return Some(part);
            }
            if let Some(part) = state.returned.pop() {
                state.cpu.insert(part);
                return Some(part);
            }
            if let Some((parts, again)) = &mut state.gpu
                && parts.start + *again < parts.end
            {
                *again += 1;
                return Some(parts.start + *again - 1);
            }
            // The card may still give some back.
            if state.gpu.is_none() && (state.gpu_gone || !state.gpu_wanted) {
                return None;
            }
            state = self
                .changed
                .wait_timeout(state, TICK)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    /// Parts the processor has done, those under way counted as far as they are.
    fn cpu_done(&self, work: &dyn Work, state: &State) -> f64 {
        work.cpu_done().unwrap_or(0.0).max(state.by_cpu as f64)
    }

    /// Parts a second the processor does.
    fn cpu_pace(&self, work: &dyn Work, state: &State) -> f64 {
        self.cpu_done(work, state) / self.started.elapsed().as_secs_f64().max(1.0e-6)
    }

    /// How long (s) the processor still needs for the parts it has.
    fn cpu_needs(&self, work: &dyn Work, state: &State) -> f64 {
        let done = (self.cpu_done(work, state) - state.by_cpu as f64).max(0.0);
        let left = (state.cpu.len() as f64 - done).max(0.0);
        left / self.cpu_pace(work, state).max(1.0e-9)
    }

    /// Wait until the card is worth opening; `false` if it never is.
    fn worth_it(&self, work: &dyn Work) -> bool {
        let mut state = self.lock();
        loop {
            if self.stopped() {
                return false;
            }
            if self.started.elapsed() >= work.worth().mul_f64(SETTLE) {
                let left = (state.back - state.front) as f64;
                let pace = self.cpu_pace(work, &state).max(1.0e-9);
                if left / pace + self.cpu_needs(work, &state) > work.worth().as_secs_f64() {
                    return true;
                }
                if left == 0.0 {
                    return false;
                }
            }
            state = self
                .changed
                .wait_timeout(state, TICK)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

impl Lane<'_> {
    /// Whether the calculation is done or cancelled: the card's work is not wanted any more.
    pub fn stop(&self) -> &AtomicBool {
        &self.shared.stop
    }

    /// Whether the calculation is done or cancelled: waiting for the card is pointless.
    pub fn over(&self) -> bool {
        self.shared.stopped()
    }

    /// The card is not used (any more), because of `off`.
    pub fn off(&mut self, off: Off) {
        let mut state = self.shared.lock();
        state.status.off = Some(off);
        self.give_back(&mut state);
    }

    /// The card is not used, because the least it can be given takes it too long. Not said of a
    /// calculation that is over: then it was the trial that was cut short.
    pub fn too_large(&mut self) {
        if !self.over() {
            self.off(Off::TooLarge);
        }
    }

    /// The card, called `name`, is ready.
    pub fn opened(&mut self, name: &str, limits: Limits) {
        self.limits = Some(limits);
        self.shared.lock().status.gpu = Some(name.to_owned());
    }

    fn give_back(&self, state: &mut State) {
        if let Some((parts, again)) = state.gpu.take() {
            // The processor has the others already.
            let returned: Vec<usize> = (parts.start + again..parts.end).rev().collect();
            state.returned.extend(returned);
            self.shared.changed.notify_all();
        }
    }

    /// The parts the card is to do now. `last` is how it did those it had, which are done.
    pub fn take(&mut self, work: &dyn Work, last: Option<Pace>) -> Option<Range<usize>> {
        let limits = self.limits?;
        let mut state = self.shared.lock();
        if last.is_some()
            && let Some((parts, _)) = state.gpu.take()
        {
            self.shared.mark(&mut state, parts, true);
        }
        if self.shared.stopped() {
            return None;
        }
        let left = state.back - state.front;
        let cpu = self.shared.cpu_pace(work, &state);
        let next = next_chunk(left, cpu, &limits, last.as_ref(), self.best);
        if let Some(pace) = last {
            self.best = self.best.max(pace.per_second());
        }
        match next {
            Next::Take(n) => {
                state.back -= n;
                let parts = state.back..state.back + n;
                state.gpu = Some((parts.clone(), 0));
                Some(parts)
            }
            // Those the processor has, if the card would be done with them first.
            Next::Done if left == 0 => {
                let most = last.map_or(0, |p| {
                    let most = limits.most.max(1);
                    p.parts.saturating_mul(2).min(most)
                });
                let parts = run_of(&state.cpu, limits.first.max(most));
                let needs = parts.len() as f64 / self.best.max(1.0e-9);
                let sooner = last.is_none() || needs < self.shared.cpu_needs(work, &state);
                if parts.len() < limits.least.max(1) || !sooner {
                    return None;
                }
                state.gpu = Some((parts.clone(), parts.len()));
                Some(parts)
            }
            Next::Done => None,
            Next::Slower => {
                state.status.off = Some(Off::Slower);
                None
            }
        }
    }
}

/// The longest run of numbers in `parts`, at most `most` of it.
fn run_of(parts: &BTreeSet<usize>, most: usize) -> Range<usize> {
    let mut best = 0..0;
    let mut run = 0..0;
    for &part in parts {
        if run.end != part || run.is_empty() {
            run = part..part;
        }
        run.end = part + 1;
        if run.len() > best.len() {
            best = run.clone();
        }
    }
    best.start..best.end.min(best.start + most)
}

/// How a calculation ended.
#[derive(Debug, Clone, PartialEq)]
pub struct Ended {
    pub cancelled: bool,
    pub status: Status,
    /// Why it failed, if a part of it panicked.
    pub panicked: Option<String>,
}

/// Do `work` on `lanes` threads of the processor, and on the card if `gpu`; `cancelled` is asked
/// all the time whether to stop. Results that come after this returns are not wanted.
pub fn run(
    work: &Arc<impl Work>,
    lanes: usize,
    gpu: bool,
    status: Status,
    mut cancelled: impl FnMut() -> bool,
) -> Ended {
    let parts = work.parts();
    let lanes = lanes.max(1);
    let shared = Arc::new(Shared {
        state: Mutex::new(State {
            front: 0,
            back: parts,
            returned: Vec::new(),
            gpu: None,
            cpu: BTreeSet::new(),
            done: vec![false; parts],
            left: parts,
            by_cpu: 0,
            by_gpu: 0,
            lanes,
            gpu_gone: false,
            gpu_wanted: gpu,
            status,
            panicked: None,
        }),
        changed: Condvar::new(),
        stop: AtomicBool::new(parts == 0),
        started: Instant::now(),
    });
    for lane in 0..lanes {
        let (work, shared) = (work.clone(), shared.clone());
        std::thread::spawn(move || {
            let done = catch_unwind(AssertUnwindSafe(|| {
                while let Some(part) = shared.next_cpu(lane == 0 && lanes > 2) {
                    let done = work.on_cpu(part, &shared.stop);
                    let mut state = shared.lock();
                    state.cpu.remove(&part);
                    if done {
                        shared.mark(&mut state, part..part + 1, false);
                    }
                }
            }));
            let mut state = shared.lock();
            state.lanes -= 1;
            if let Err(why) = done {
                state.panicked = Some(message(&*why));
                shared.end();
            }
            shared.changed.notify_all();
        });
    }
    if gpu {
        let (work, shared) = (work.clone(), shared.clone());
        std::thread::spawn(move || {
            let mut lane = Lane {
                shared: &shared,
                limits: None,
                best: 0.0,
            };
            if shared.worth_it(&*work)
                && catch_unwind(AssertUnwindSafe(|| work.on_gpu(&mut lane))).is_err()
            {
                lane.off(Off::Failed);
            }
            let mut state = shared.lock();
            lane.give_back(&mut state);
            state.gpu_gone = true;
            shared.changed.notify_all();
        });
    }

    let mut was_cancelled = false;
    let mut grace: Option<Instant> = None;
    let mut over: Option<Instant> = None;
    let mut state = shared.lock();
    loop {
        if shared.stopped() && over.get_or_insert_with(Instant::now).elapsed() >= THREADS_GRACE {
            break;
        }
        if state.lanes == 0 {
            // The card is waited for only as long as its part is wanted, or not long.
            let waited = grace.get_or_insert_with(Instant::now).elapsed();
            let idle = !gpu || state.gpu_gone;
            if idle || (shared.stopped() && (!was_cancelled || waited >= GRACE)) {
                break;
            }
        }
        state = shared
            .changed
            .wait_timeout(state, TICK)
            .unwrap_or_else(|e| e.into_inner())
            .0;
        let status = state.status.clone();
        drop(state);
        if !shared.stopped() && cancelled() {
            was_cancelled = true;
            shared.end();
        }
        work.tick(&status);
        state = shared.lock();
    }
    let ended = Ended {
        cancelled: was_cancelled,
        status: state.status.clone(),
        panicked: state.panicked.take(),
    };
    drop(state);
    shared.end();
    ended
}

fn message(why: &(dyn std::any::Any + Send)) -> String {
    why.downcast_ref::<String>()
        .cloned()
        .or_else(|| why.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .unwrap_or_else(|| "panic".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A calculation whose parts only take time: the pace of either device is made up.
    struct Fake {
        parts: usize,
        /// One part on one thread of the processor.
        cpu: Duration,
        /// One part on the card, and what each time costs it besides.
        gpu: Duration,
        overhead: Duration,
        /// The card panics the so-manieth time (from 1), or hangs.
        fails_at: usize,
        hangs: bool,
        worth: Duration,
        /// [`Limits::most`].
        most: usize,
        /// Ends a hanging card's thread, once the test is over.
        over: AtomicBool,
        /// How often each part's result was kept, per device.
        kept: Mutex<Vec<[usize; 2]>>,
        ticks: Mutex<Vec<Status>>,
    }

    impl Fake {
        fn new(parts: usize, cpu_us: u64, gpu_us: u64) -> Fake {
            Fake {
                parts,
                cpu: Duration::from_micros(cpu_us),
                gpu: Duration::from_micros(gpu_us),
                overhead: Duration::from_millis(2),
                fails_at: 0,
                hangs: false,
                worth: Duration::from_millis(100),
                most: 4000,
                over: AtomicBool::new(false),
                kept: Mutex::new(vec![[0; 2]; parts]),
                ticks: Mutex::default(),
            }
        }

        fn by(&self, device: usize) -> usize {
            self.kept
                .lock()
                .unwrap()
                .iter()
                .filter(|k| k[device] > 0)
                .count()
        }

        fn all_done(&self) -> bool {
            self.kept.lock().unwrap().iter().all(|k| k[0] + k[1] > 0)
        }
    }

    impl Work for Fake {
        fn parts(&self) -> usize {
            self.parts
        }

        fn worth(&self) -> Duration {
            self.worth
        }

        fn on_cpu(&self, part: usize, _: &AtomicBool) -> bool {
            std::thread::sleep(self.cpu);
            self.kept.lock().unwrap()[part][0] += 1;
            true
        }

        fn on_gpu(&self, lane: &mut Lane<'_>) {
            let limits = Limits {
                first: 20,
                least: 5,
                most: self.most,
            };
            lane.opened("fake", limits);
            let (mut last, mut times) = (None, 0);
            while let Some(parts) = lane.take(self, last) {
                times += 1;
                assert!(times != self.fails_at, "the card is lost");
                if self.hangs {
                    while !self.over.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    return;
                }
                let took = self.overhead + self.gpu * parts.len() as u32;
                std::thread::sleep(took);
                let n = parts.len();
                for part in parts {
                    self.kept.lock().unwrap()[part][1] += 1;
                }
                last = Some(Pace { parts: n, took });
            }
        }

        fn tick(&self, status: &Status) {
            self.ticks.lock().unwrap().push(status.clone());
        }
    }

    /// Nothing here says how long it took: the machine may be busy with other tests.
    fn go(fake: Fake, gpu: bool) -> (Arc<Fake>, Ended) {
        let work = Arc::new(fake);
        let ended = run(&work, 4, gpu, Status::default(), || false);
        work.over.store(true, Ordering::Relaxed);
        (work, ended)
    }

    #[test]
    fn without_a_card_the_processor_does_it_all() {
        let (work, ended) = go(Fake::new(100, 1000, 1), false);
        assert!(work.all_done() && work.by(1) == 0);
        assert!(!ended.cancelled && ended.status == Status::default());
        let (_, ended) = go(Fake::new(0, 1000, 1), true);
        assert!(!ended.cancelled);
    }

    /// The sleeps of the processor's threads are at least what is asked: 2000 parts of 2 ms on
    /// 4 threads take a second or more, the card some 50 ms.
    #[test]
    fn a_fast_card_does_most_of_it() {
        let (work, ended) = go(Fake::new(2000, 2000, 25), true);
        assert!(work.all_done());
        assert!(work.by(1) > 1000, "{} of 2000", work.by(1));
        assert_eq!(ended.status.gpu.as_deref(), Some("fake"));
        assert_eq!(ended.status.off, None);
        assert!(ended.status.share > 0.5, "{ended:?}");
        assert!(work.ticks.lock().unwrap().iter().any(|s| s.gpu.is_some()));
    }

    #[test]
    fn a_slow_card_is_let_go() {
        // 20 parts take it as long as the processor needs for several hundred.
        let mut fake = Fake::new(1000, 2000, 20_000);
        fake.most = 20;
        let (work, ended) = go(fake, true);
        assert!(work.all_done());
        assert_eq!(ended.status.off, Some(Off::Slower), "{ended:?}");
        assert!(work.by(1) <= 20, "{}", work.by(1));
    }

    /// Few, long parts: the processor has them all when the card comes, which is done with them
    /// long before.
    #[test]
    fn a_fast_card_takes_over_what_the_processor_is_slow_over() {
        struct Long(Mutex<Vec<usize>>);
        impl Work for Long {
            fn parts(&self) -> usize {
                5
            }
            fn worth(&self) -> Duration {
                Duration::from_millis(100)
            }
            fn on_cpu(&self, _: usize, stop: &AtomicBool) -> bool {
                while !stop.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(1));
                }
                false
            }
            fn on_gpu(&self, lane: &mut Lane<'_>) {
                let limits = Limits {
                    first: 1,
                    least: 1,
                    most: 10,
                };
                lane.opened("fast", limits);
                let mut last = None;
                while let Some(parts) = lane.take(self, last) {
                    let took = Duration::from_millis(10) * parts.len() as u32;
                    std::thread::sleep(took);
                    self.0.lock().unwrap().extend(parts.clone());
                    last = Some(Pace {
                        parts: parts.len(),
                        took,
                    });
                }
            }
        }
        let work = Arc::new(Long(Mutex::default()));
        let ended = run(&work, 4, true, Status::default(), || false);
        let mut done = std::mem::take(&mut *work.0.lock().unwrap());
        done.sort_unstable();
        assert_eq!(done, [0, 1, 2, 3, 4]);
        assert_eq!((ended.cancelled, ended.status.share), (false, 1.0));
        let some = BTreeSet::from([1, 2, 5, 6, 7, 9]);
        assert_eq!((run_of(&some, 9), run_of(&some, 2)), (5..8, 5..7));
        assert!(run_of(&BTreeSet::new(), 3).is_empty());
    }

    #[test]
    fn a_short_calculation_never_opens_the_card() {
        let mut fake = Fake::new(20, 2000, 1);
        fake.worth = Duration::from_secs(60);
        let (work, ended) = go(fake, true);
        assert!(work.all_done() && work.by(1) == 0);
        assert_eq!(ended.status, Status::default());
    }

    #[test]
    fn what_a_failing_card_had_is_done_by_the_processor() {
        for fails_at in [1, 2] {
            let mut fake = Fake::new(1000, 2000, 50);
            fake.fails_at = fails_at;
            let (work, ended) = go(fake, true);
            assert!(work.all_done());
            assert_eq!(ended.status.off, Some(Off::Failed));
            assert_eq!((ended.cancelled, ended.panicked), (false, None));
        }
    }

    #[test]
    fn a_hanging_card_is_not_waited_for() {
        let mut fake = Fake::new(500, 2000, 50);
        fake.hangs = true;
        // It would never return.
        let (work, _) = go(fake, true);
        assert!(work.all_done() && work.by(1) == 0);
    }

    #[test]
    fn cancelling_answers_also_while_the_card_computes() {
        for hangs in [false, true] {
            let mut fake = Fake::new(1_000_000, 2000, 50);
            fake.hangs = hangs;
            let work = Arc::new(fake);
            // Once the card is at it.
            let ended = run(&work, 4, true, Status::default(), || {
                work.ticks.lock().unwrap().iter().any(|s| s.gpu.is_some())
            });
            work.over.store(true, Ordering::Relaxed);
            assert!(ended.cancelled && !work.all_done());
        }
    }

    /// Cancelled while it is tried how much the card can do at once: that says nothing about it.
    #[test]
    fn a_trial_cut_short_is_not_blamed_on_the_card() {
        /// Whether the card is tried to the end.
        struct Tried(bool, AtomicBool);
        impl Work for Tried {
            fn parts(&self) -> usize {
                10
            }
            fn worth(&self) -> Duration {
                Duration::ZERO
            }
            fn on_cpu(&self, _: usize, stop: &AtomicBool) -> bool {
                while !stop.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(1));
                }
                false
            }
            fn on_gpu(&self, lane: &mut Lane<'_>) {
                self.1.store(true, Ordering::Relaxed);
                while !self.0 && !lane.over() {
                    std::thread::sleep(Duration::from_millis(1));
                }
                lane.too_large();
            }
        }
        for (whole, off) in [(false, None), (true, Some(Off::TooLarge))] {
            let work = Arc::new(Tried(whole, AtomicBool::new(false)));
            let seen = Mutex::new(false);
            let ended = run(&work, 2, true, Status::default(), || {
                // Once the card is at it, and a look later.
                let mut seen = seen.lock().unwrap();
                std::mem::replace(&mut *seen, work.1.load(Ordering::Relaxed)) && {
                    std::thread::sleep(Duration::from_millis(50));
                    true
                }
            });
            assert!(ended.cancelled);
            assert_eq!(ended.status.off, off);
        }
    }

    /// The processor's threads may wait for others that have all of the library's.
    #[test]
    fn cancelling_answers_also_when_the_processor_does_not() {
        struct Stuck(AtomicBool);
        impl Work for Stuck {
            fn parts(&self) -> usize {
                10
            }
            fn on_cpu(&self, _: usize, _: &AtomicBool) -> bool {
                while !self.0.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                false
            }
            fn on_gpu(&self, _: &mut Lane<'_>) {}
        }
        let work = Arc::new(Stuck(AtomicBool::new(false)));
        let ended = run(&work, 2, false, Status::default(), || true);
        work.0.store(true, Ordering::Relaxed);
        assert!(ended.cancelled);
    }

    #[test]
    fn a_panic_on_the_processor_ends_it_with_the_reason() {
        struct Bad;
        impl Work for Bad {
            fn parts(&self) -> usize {
                10
            }
            fn on_cpu(&self, _: usize, _: &AtomicBool) -> bool {
                panic!("bad part")
            }
            fn on_gpu(&self, _: &mut Lane<'_>) {}
        }
        let ended = run(&Arc::new(Bad), 2, false, Status::default(), || false);
        assert_eq!(ended.panicked.as_deref(), Some("bad part"));
    }

    #[test]
    fn the_card_takes_what_it_will_do_in_the_time_the_processor_needs_for_the_rest() {
        let limits = Limits {
            first: 100,
            least: 10,
            most: 1000,
        };
        let pace = |parts, millis| Pace {
            parts,
            took: Duration::from_millis(millis),
        };
        let next = |left, cpu, last: Option<Pace>, best| {
            next_chunk(left, cpu, &limits, last.as_ref(), best)
        };
        // Unknown yet: the first time's, at most half of what is left.
        assert_eq!(next(1000, 100.0, None, 0.0), Next::Take(100));
        assert_eq!(next(60, 100.0, None, 0.0), Next::Take(30));
        assert_eq!(next(12, 100.0, None, 0.0), Next::Done);
        // As fast as the processor: half; three times: three quarters.
        let same = pace(100, 1000);
        assert_eq!(next(200, 100.0, Some(same), 100.0), Next::Take(100));
        let faster = pace(300, 1000);
        assert_eq!(next(400, 100.0, Some(faster), 300.0), Next::Take(300));
        // Step by step, and never more than keeps the display going.
        let fast = pace(100, 100);
        assert_eq!(next(100_000, 100.0, Some(fast), 1000.0), Next::Take(400));
        let fast = pace(400, 100);
        assert_eq!(next(100_000, 100.0, Some(fast), 1000.0), Next::Take(1000));
        let fast = pace(1000, 1);
        assert_eq!(next(100_000, 100.0, Some(fast), 1000.0), Next::Take(1000));
        // Slow with few at once: more are tried, then it is let go.
        let slow = pace(100, 10_000);
        assert_eq!(next(10_000, 100.0, Some(slow), 0.0), Next::Take(400));
        assert_eq!(next(10_000, 100.0, Some(slow), 10.0), Next::Slower);
        let slow = pace(1000, 100_000);
        assert_eq!(next(10_000, 100.0, Some(slow), 0.0), Next::Slower);
    }
}
